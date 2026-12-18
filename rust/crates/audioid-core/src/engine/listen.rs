//! Listen engine (02 §9, 00 §9.3). A pure, deterministic state machine: the only clock is the
//! `now_ms` passed in by the host (`elapsedRealtime`), `Instant::now()` is never used. It does not
//! touch the database or the disk; results leave through a channel (`ListenMsg`), the host acts
//! on the returned `Directive`.
//!
//! `push` and `tick` must stay well under 20 ms: `push` costs one resampler pass, one FFT per
//! 256 samples at 11 025 Hz and, every `eval_interval_ms` of audio, one matcher evaluation.

use std::collections::HashMap;
use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::dsp::Hash;
use crate::error::{warn, ApiError, ErrorCode, Result};
use crate::fp::{Fingerprinter, FpConfig, FpMode};
use crate::index::PostingSource;
use crate::matcher::repeat_guard::{RepeatGuard, Verdict};
use crate::matcher::{Match, Matcher};
use crate::params::{
    eval_interval_ms, preset, Custom, Preset, Sensitivity, EVAL_MS_MAX, EVAL_MS_MIN, HOP, MIC_RATE,
    MIN_LISTEN_MS, SR_FP,
};

/// Microphone samples in one fingerprint frame; the smallest useful evaluation step.
const FRAME_SAMPLES: usize = HOP * (MIC_RATE / SR_FP) as usize;
use crate::util::Shared;

/// `|x| >= 0.99` of full scale counts as clipped.
const CLIP_LEVEL: u16 = 32_440;
const WATCHDOG_MS: i64 = 3_000;
/// Shortest voting window of a robust session: weak evidence needs longer to add up.
const ROBUST_MIN_WINDOW_S: u32 = 20;
const SILENCE_SAMPLES: u64 = 2 * MIC_RATE as u64;
/// `listen.level` is emitted at most 5 times per second of audio.
const LEVEL_SAMPLES: u64 = (MIC_RATE / 5) as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Directive {
    None = 0,
    MicOff = 1,
    MicOn = 2,
    Stop = 3,
}

impl Directive {
    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Preparing,
    Listening,
    Cooldown,
    Stopping,
    Error,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Preparing => "preparing",
            Self::Listening => "listening",
            Self::Cooldown => "cooldown",
            Self::Stopping => "stopping",
            Self::Error => "error",
        }
    }
}

/// The `listen.*` settings (00 §7.4) the engine reads live.
#[derive(Clone, Debug, PartialEq)]
pub struct ListenSettings {
    pub window_s: u32,
    pub pause_s: u32,
    pub sensitivity: Sensitivity,
    /// Used when `sensitivity` is `Custom`.
    pub custom: Custom,
    /// Voting threads (1 = the listening thread only).
    pub threads: u32,
    pub repeat_guard: bool,
    pub repeat_min_gap_s: u32,
    /// Takes effect at the next session start only.
    pub energy_gate: bool,
    pub auto_stop_min: u32,
    /// «Складні умови»: noise, quiet or far music. Takes effect at the next session start only.
    pub robust: bool,
}

impl Default for ListenSettings {
    fn default() -> Self {
        Self {
            window_s: 10,
            pause_s: 5,
            sensitivity: Sensitivity::Balanced,
            custom: Custom::default(),
            threads: 1,
            repeat_guard: true,
            repeat_min_gap_s: 15,
            energy_gate: true,
            auto_stop_min: 0,
            robust: false,
        }
    }
}

impl ListenSettings {
    /// Clamps every value into its documented range (defence in depth, the registry validates too).
    pub fn clamped(mut self) -> Self {
        self.window_s = self.window_s.clamp(8, 60);
        self.pause_s = self.pause_s.min(600);
        self.repeat_min_gap_s = self.repeat_min_gap_s.clamp(5, 120);
        self.auto_stop_min = self.auto_stop_min.min(1440);
        self.threads = self.threads.clamp(1, 4);
        self.custom.eval_ms = self.custom.eval_ms.clamp(EVAL_MS_MIN, EVAL_MS_MAX);
        self.custom.preset.min_votes = self.custom.preset.min_votes.clamp(4, 80);
        self.custom.preset.ratio = self.custom.preset.ratio.clamp(1.0, 6.0);
        self.custom.preset.min_span_ms = self.custom.preset.min_span_ms.clamp(500, 8000);
        self.custom.preset.min_buckets = self.custom.preset.min_buckets.clamp(1, 8);
        self.custom.preset.confirmations = self.custom.preset.confirmations.clamp(1, 5);
        self
    }

    /// Thresholds and evaluation interval (ms of audio) for the chosen sensitivity.
    pub fn tuning(&self) -> (Preset, u32) {
        match self.sensitivity {
            Sensitivity::Custom => (self.custom.preset, self.custom.eval_ms),
            s => (preset(s), eval_interval_ms(s)),
        }
    }

    /// The window a session with these settings uses, in seconds.
    pub fn effective_window_s(&self) -> u32 {
        if self.robust {
            self.window_s.max(ROBUST_MIN_WINDOW_S)
        } else {
            self.window_s
        }
    }

    /// Length of the voting window in query frames.
    pub fn window_frames(&self) -> u32 {
        (self.effective_window_s() as u64 * SR_FP as u64 / HOP as u64) as u32
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub track_id: i64,
    pub name: String,
    pub position_ms: u64,
}

/// Everything `ListenState` (00 §8.3) needs from the engine. `since_ms` (wall clock) and the
/// `error` object are added by the API layer.
#[derive(Clone, Debug, PartialEq)]
pub struct ListenSnapshot {
    pub phase: Phase,
    pub window_ms: u32,
    pub listened_ms: u64,
    pub pause_left_ms: Option<i64>,
    pub level_db: Option<f32>,
    pub confidence: f32,
    pub now_playing: Option<NowPlaying>,
    pub degraded: Vec<&'static str>,
    pub index_tracks: u32,
    pub index_entries: u64,
    pub error_code: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatchAccepted {
    pub track_id: i64,
    pub name: String,
    pub score: u32,
    pub position_ms: u64,
    /// Host monotonic time of the match.
    pub now_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListenMsg {
    State(ListenSnapshot),
    Level(f32),
    Match(MatchAccepted),
    /// `system.warning` for conditions detected by the engine (`W_MIC_SILENCED`, `W_MIC_CLIPPING`).
    Warning {
        code: &'static str,
        active: bool,
    },
}

pub struct ListenEngine {
    settings: Arc<Shared<ListenSettings>>,
    /// `listen.robust` as it was when this session was created.
    robust: bool,
    /// Confidence of a repeat the guard suppressed, and when: the votes behind it are dropped (see
    /// `on_match`), but the song is still playing, so the bar fades out instead of falling to zero.
    held_confidence: Option<(f32, i64)>,
    tx: Sender<ListenMsg>,
    names: Arc<HashMap<i64, String>>,
    index: Arc<dyn PostingSource>,
    pending_index: Option<super::IndexSnapshot>,
    fp: Fingerprinter,
    matcher: Matcher,
    guard: RepeatGuard,
    phase: Phase,
    error_code: Option<&'static str>,

    start_ms: Option<i64>,
    last_push_ms: Option<i64>,
    last_now_ms: i64,
    cooldown_until_ms: i64,

    listened_samples: u64,
    eval_acc: u64,
    f32buf: Vec<f32>,
    hashes: Vec<Hash>,

    level_sumsq: f64,
    level_n: u64,
    level_db: Option<f32>,

    zero_run: u64,
    silenced_zero: bool,
    watchdog: bool,
    clip_count: u64,
    sec_samples: u64,
    clipping: bool,
    thermal: bool,
    /// The host (Kotlin `isClientSilenced`) reports that Android silences our audio.
    host_silenced: bool,
    /// `[silenced, clipping, thermal]` as last published.
    reported: [bool; 3],

    now_playing: Option<NowPlaying>,
}

impl ListenEngine {
    /// `names` maps canonical track ids to display names (for `now_playing` / `MatchAccepted`).
    pub fn new(
        index: Arc<dyn PostingSource>,
        names: Arc<HashMap<i64, String>>,
        settings: Arc<Shared<ListenSettings>>,
        tx: Sender<ListenMsg>,
    ) -> Result<Self> {
        let s = settings.get();
        let fp = Fingerprinter::new(FpConfig {
            src_rate: MIC_RATE,
            mode: FpMode::Query,
            // Quiet music is the point of a robust session, so nothing is skipped as silence.
            energy_gate: s.energy_gate && !s.robust,
            robust: s.robust,
        })?;
        let matcher = Matcher::new(index.clone(), s.tuning().0, s.window_frames());
        Ok(Self {
            robust: s.robust,
            held_confidence: None,
            settings,
            tx,
            names,
            index,
            pending_index: None,
            fp,
            matcher,
            guard: RepeatGuard::new(),
            phase: Phase::Preparing,
            error_code: None,
            start_ms: None,
            last_push_ms: None,
            last_now_ms: 0,
            cooldown_until_ms: 0,
            listened_samples: 0,
            eval_acc: 0,
            f32buf: Vec::new(),
            hashes: Vec::new(),
            level_sumsq: 0.0,
            level_n: 0,
            level_db: None,
            zero_run: 0,
            silenced_zero: false,
            watchdog: false,
            clip_count: 0,
            sec_samples: 0,
            clipping: false,
            thermal: false,
            host_silenced: false,
            reported: [false; 3],
            now_playing: None,
        })
    }

    /// `preparing → listening`. The session clock starts at the first `push`/`tick`.
    pub fn start(&mut self) -> Result<()> {
        if self.phase != Phase::Preparing {
            return Err(ApiError::new(
                ErrorCode::State,
                "listen engine already started",
            ));
        }
        self.phase = Phase::Listening;
        self.emit_state();
        Ok(())
    }

    pub fn stop(&mut self) {
        self.phase = Phase::Idle;
        self.emit_state();
    }

    /// Fatal error reported by the host (e.g. the microphone cannot be opened):
    /// `error` state and a `Stop` directive.
    pub fn fail(&mut self, code: &'static str) -> Directive {
        self.phase = Phase::Error;
        self.error_code = Some(code);
        self.emit_state();
        Directive::Stop
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The live settings, except for what stays fixed for the whole session.
    fn live(&self) -> ListenSettings {
        ListenSettings {
            robust: self.robust,
            ..(*self.settings.get()).clone()
        }
    }

    /// The matcher's confidence, or the fading confidence of a suppressed repeat if that is higher.
    fn confidence_at(&self, now_ms: i64) -> f32 {
        let held = self.held_confidence.map_or(0.0, |(value, at_ms)| {
            let fade = 1.0
                - (now_ms - at_ms).max(0) as f32 / (self.live().effective_window_s() * 1000) as f32;
            value * fade.max(0.0)
        });
        self.matcher.confidence().max(held)
    }

    /// Diagnostics of the last matcher evaluation (CLI calibration, logs).
    pub fn last_eval(&self) -> crate::matcher::EvalInfo {
        self.matcher.last_info()
    }

    /// `listen.host_warning W_MIC_SILENCED` from the shell.
    pub fn set_host_silenced(&mut self, active: bool) {
        self.host_silenced = active;
        self.refresh_degraded();
    }

    /// Thermal throttling flag set by the host; shown in `degraded` (the warning itself is the
    /// host's own `system.warning`).
    pub fn set_thermal(&mut self, active: bool) {
        self.thermal = active;
        self.refresh_degraded();
    }

    /// Queues a freshly built index; it is installed at the next safe boundary (evaluation
    /// point or end of cooldown), and the matcher is reset (02 §9.5).
    pub fn swap_index(&mut self, index: Arc<dyn PostingSource>, names: Arc<HashMap<i64, String>>) {
        self.pending_index = Some((index, names));
    }

    pub fn snapshot(&self) -> ListenSnapshot {
        ListenSnapshot {
            phase: self.phase,
            window_ms: self.live().effective_window_s() * 1000,
            listened_ms: self.listened_ms(),
            pause_left_ms: (self.phase == Phase::Cooldown)
                .then(|| (self.cooldown_until_ms - self.last_now_ms).max(0)),
            level_db: self.level_db,
            confidence: self.confidence_at(self.last_now_ms),
            now_playing: self.now_playing.clone(),
            degraded: self.degraded_codes(),
            index_tracks: self.index.slot_count() as u32,
            index_entries: self.index.entry_count(),
            error_code: self.error_code,
        }
    }

    /// 44 100 Hz mono PCM, ~100 ms per call.
    pub fn push(&mut self, pcm: &[i16], now_ms: i64) -> Directive {
        self.last_now_ms = now_ms;
        self.touch(now_ms);
        match self.phase {
            Phase::Listening => {}
            Phase::Cooldown => return self.tick(now_ms),
            _ => return Directive::None,
        }
        if pcm.is_empty() {
            return Directive::None;
        }
        self.last_push_ms = Some(now_ms);
        if self.watchdog {
            self.watchdog = false;
            self.refresh_degraded();
        }
        let settings = self.live();

        self.f32buf.clear();
        self.f32buf.extend(pcm.iter().map(|&s| s as f32 / 32768.0));
        self.track_quality(pcm);
        self.track_level();

        // Feed the block in pieces of one evaluation interval (at least one frame), so intervals
        // shorter than a microphone block really evaluate between its pieces.
        let (tuning, eval_ms) = settings.tuning();
        let eval_samples = (MIC_RATE as u64 * eval_ms as u64 / 1000).max(1);
        let piece = (eval_samples as usize).max(FRAME_SAMPLES);
        let mut directive = Directive::None;
        let mut evaluated = false;
        let mut start = 0;
        while start < self.f32buf.len() {
            let end = (start + piece).min(self.f32buf.len());
            let n = (end - start) as u64;
            self.hashes.clear();
            self.fp.push(&self.f32buf[start..end], &mut self.hashes);
            self.matcher.add_hashes(&self.hashes);
            self.listened_samples += n;
            self.eval_acc += n;
            start = end;
            if self.eval_acc < eval_samples {
                continue;
            }
            self.eval_acc %= eval_samples;

            self.apply_pending_index();
            self.matcher.set_params(tuning, settings.window_frames());
            self.matcher.set_threads(settings.threads);
            evaluated = true;
            if self.listened_ms() >= MIN_LISTEN_MS as u64 {
                if let Some(m) = self.matcher.evaluate(self.fp.frames() as u32) {
                    directive = self.on_match(m, now_ms, &settings);
                }
            }
            if self.phase != Phase::Listening || !matches!(directive, Directive::None) {
                break; // the rest of the block belongs to the cooldown or the stop
            }
        }
        if self.phase == Phase::Listening && evaluated {
            self.emit_state();
        }
        directive
    }

    /// At least every 500 ms, also while the microphone is closed.
    pub fn tick(&mut self, now_ms: i64) -> Directive {
        self.last_now_ms = now_ms;
        self.touch(now_ms);

        if self.phase == Phase::Cooldown && now_ms >= self.cooldown_until_ms {
            self.phase = Phase::Listening;
            self.apply_pending_index();
            self.reset_pipeline();
            self.last_push_ms = Some(now_ms); // grace period for the reopened microphone
            self.emit_state();
            return Directive::MicOn;
        }

        let settings = self.settings.get();
        if matches!(self.phase, Phase::Listening | Phase::Cooldown) && settings.auto_stop_min > 0 {
            if let Some(start) = self.start_ms {
                if now_ms - start >= settings.auto_stop_min as i64 * 60_000 {
                    self.phase = Phase::Stopping;
                    self.emit_state();
                    return Directive::Stop;
                }
            }
        }

        if self.phase == Phase::Listening {
            let base = self.last_push_ms.or(self.start_ms).unwrap_or(now_ms);
            let silent = now_ms - base > WATCHDOG_MS;
            if silent != self.watchdog {
                self.watchdog = silent;
                self.refresh_degraded();
            }
        }
        Directive::None
    }

    fn touch(&mut self, now_ms: i64) {
        if self.start_ms.is_none() {
            self.start_ms = Some(now_ms);
        }
    }

    fn listened_ms(&self) -> u64 {
        self.listened_samples * 1000 / MIC_RATE as u64
    }

    fn apply_pending_index(&mut self) {
        if let Some((index, names)) = self.pending_index.take() {
            self.index = index.clone();
            self.names = names;
            self.matcher.set_index(index);
            self.held_confidence = None;
        }
    }

    /// Clean buffers and votes; the repeat-guard is kept on purpose (00 §9.3).
    fn reset_pipeline(&mut self) {
        self.fp.reset();
        self.matcher.reset();
        self.held_confidence = None;
        self.listened_samples = 0;
        self.eval_acc = 0;
        self.level_sumsq = 0.0;
        self.level_n = 0;
        self.zero_run = 0;
        self.sec_samples = 0;
        self.clip_count = 0;
    }

    fn on_match(&mut self, m: Match, now_ms: i64, s: &ListenSettings) -> Directive {
        let name = self.names.get(&m.track_id).cloned().unwrap_or_default();
        self.now_playing = Some(NowPlaying {
            track_id: m.track_id,
            name: name.clone(),
            position_ms: m.position_ms,
        });
        let verdict = if s.repeat_guard {
            self.guard.check(
                m.track_id,
                now_ms,
                m.position_ms as i64,
                m.duration_ms as i64,
                s.repeat_min_gap_s as i64 * 1000,
            )
        } else {
            Verdict::Fire
        };
        if verdict == Verdict::Suppress {
            // Same playback: only now_playing is refreshed. The long window of a robust session
            // would otherwise fill with votes for this track, and the next one would have to
            // outvote all of them.
            if s.robust {
                self.held_confidence = Some((self.confidence_at(now_ms), now_ms));
                self.matcher.reset();
            }
            return Directive::None;
        }

        let _ = self.tx.send(ListenMsg::Match(MatchAccepted {
            track_id: m.track_id,
            name,
            score: m.score,
            position_ms: m.position_ms,
            now_ms,
        }));
        self.reset_pipeline();
        if s.pause_s > 0 {
            self.phase = Phase::Cooldown;
            self.cooldown_until_ms = now_ms + s.pause_s as i64 * 1000;
            self.emit_state();
            Directive::MicOff
        } else {
            self.emit_state();
            Directive::None
        }
    }

    fn track_quality(&mut self, pcm: &[i16]) {
        for &s in pcm {
            let a = s.unsigned_abs();
            if a <= 1 {
                self.zero_run += 1;
            } else {
                self.zero_run = 0;
            }
            if a >= CLIP_LEVEL {
                self.clip_count += 1;
            }
        }
        self.sec_samples += pcm.len() as u64;
        if self.sec_samples >= MIC_RATE as u64 {
            self.clipping = self.clip_count * 100 > self.sec_samples;
            self.clip_count = 0;
            self.sec_samples = 0;
        }
        self.silenced_zero = self.zero_run >= SILENCE_SAMPLES;
        self.refresh_degraded();
    }

    fn track_level(&mut self) {
        for &x in &self.f32buf {
            self.level_sumsq += (x * x) as f64;
        }
        self.level_n += self.f32buf.len() as u64;
        if self.level_n >= LEVEL_SAMPLES {
            let rms = (self.level_sumsq / self.level_n as f64).sqrt();
            let db = (20.0 * (rms + 1e-9).log10()) as f32;
            self.level_db = Some(db);
            let _ = self.tx.send(ListenMsg::Level(db));
            self.level_sumsq = 0.0;
            self.level_n = 0;
        }
    }

    fn degraded_flags(&self) -> [bool; 3] {
        [
            self.silenced_zero || self.watchdog || self.host_silenced,
            self.clipping,
            self.thermal,
        ]
    }

    fn degraded_codes(&self) -> Vec<&'static str> {
        let codes = [warn::MIC_SILENCED, warn::MIC_CLIPPING, warn::THERMAL];
        self.degraded_flags()
            .iter()
            .zip(codes)
            .filter(|(on, _)| **on)
            .map(|(_, c)| c)
            .collect()
    }

    fn refresh_degraded(&mut self) {
        let now = self.degraded_flags();
        if now == self.reported {
            return;
        }
        // Thermal is the host's own warning; the engine only reports what it detects itself.
        let engine_codes = [warn::MIC_SILENCED, warn::MIC_CLIPPING];
        for (i, code) in engine_codes.iter().enumerate() {
            if now[i] != self.reported[i] {
                let _ = self.tx.send(ListenMsg::Warning {
                    code,
                    active: now[i],
                });
            }
        }
        self.reported = now;
        self.emit_state();
    }

    fn emit_state(&self) {
        let _ = self.tx.send(ListenMsg::State(self.snapshot()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::mem::MemIndex;
    use crate::testutil::{mem_track, mic_signal};
    use crossbeam_channel::{unbounded, Receiver};

    const CHUNK: usize = 4410; // 100 ms

    struct Harness {
        engine: ListenEngine,
        rx: Receiver<ListenMsg>,
        settings: Arc<Shared<ListenSettings>>,
        now: i64,
        msgs: Vec<ListenMsg>,
        directives: Vec<(i64, Directive)>,
    }

    fn to_i16(x: &[f32]) -> Vec<i16> {
        x.iter().map(|v| (v * 32767.0) as i16).collect()
    }

    #[allow(clippy::type_complexity)]
    fn library(
        skip: Option<i64>,
    ) -> (
        Arc<dyn PostingSource>,
        Arc<HashMap<i64, String>>,
        Vec<Vec<f32>>,
    ) {
        let signals: Vec<Vec<f32>> = (0..3).map(|i| mic_signal(200 + i, 40.0)).collect();
        let mut names = HashMap::new();
        let mut tracks = Vec::new();
        for (i, x) in signals.iter().enumerate() {
            let id = i as i64 + 1;
            names.insert(id, format!("Track {id}"));
            if Some(id) != skip {
                tracks.push(mem_track(id, 0, x));
            }
        }
        let idx: Arc<dyn PostingSource> = Arc::new(MemIndex::build(tracks).unwrap());
        (idx, Arc::new(names), signals)
    }

    fn harness(skip: Option<i64>, settings: ListenSettings) -> (Harness, Vec<Vec<f32>>) {
        let (idx, names, signals) = library(skip);
        let settings = Arc::new(Shared::new(settings));
        let (tx, rx) = unbounded();
        let mut engine = ListenEngine::new(idx, names, settings.clone(), tx).unwrap();
        engine.start().unwrap();
        let h = Harness {
            engine,
            rx,
            settings,
            now: 1_000,
            msgs: Vec::new(),
            directives: Vec::new(),
        };
        (h, signals)
    }

    impl Harness {
        /// Plays `x` into the engine in 100 ms chunks like the real host: while the engine is in
        /// cooldown the microphone is closed, so no audio is delivered, only ticks (the audio
        /// time still passes). With `stop_on_directive` it returns at the first directive.
        fn run(&mut self, x: &[f32], stop_on_directive: bool) -> Option<Directive> {
            let pcm = to_i16(x);
            for chunk in pcm.chunks(CHUNK) {
                let t = self.now;
                let d = if self.engine.phase() == Phase::Cooldown {
                    self.engine.tick(t)
                } else {
                    self.engine.push(chunk, t)
                };
                self.now += 100;
                self.drain();
                if d != Directive::None {
                    self.directives.push((t, d));
                    if stop_on_directive {
                        return Some(d);
                    }
                }
            }
            None
        }

        fn feed(&mut self, x: &[f32]) {
            self.run(x, false);
        }

        fn feed_until_directive(&mut self, x: &[f32]) -> Option<Directive> {
            self.run(x, true)
        }

        fn tick(&mut self, advance_ms: i64) -> Directive {
            self.now += advance_ms;
            let d = self.engine.tick(self.now);
            if d != Directive::None {
                self.directives.push((self.now, d));
            }
            self.drain();
            d
        }

        fn drain(&mut self) {
            self.msgs.extend(self.rx.try_iter());
        }

        fn matches(&self) -> Vec<&MatchAccepted> {
            self.msgs
                .iter()
                .filter_map(|m| {
                    if let ListenMsg::Match(x) = m {
                        Some(x)
                    } else {
                        None
                    }
                })
                .collect()
        }

        fn warnings(&self) -> Vec<(&'static str, bool)> {
            self.msgs
                .iter()
                .filter_map(|m| match m {
                    ListenMsg::Warning { code, active } => Some((*code, *active)),
                    _ => None,
                })
                .collect()
        }
    }

    fn clip(x: &[f32], from_s: f32, to_s: f32) -> &[f32] {
        &x[(from_s * 44_100.0) as usize..(to_s * 44_100.0) as usize]
    }

    #[test]
    fn recognises_a_track_and_goes_to_cooldown() {
        let (mut h, sig) = harness(None, ListenSettings::default());
        let d = h.feed_until_directive(clip(&sig[1], 5.0, 25.0));
        assert_eq!(d, Some(Directive::MicOff), "no match within 20 s of audio");
        let hits = h.matches();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].track_id, 2);
        assert_eq!(hits[0].name, "Track 2");
        assert_eq!(h.engine.phase(), Phase::Cooldown);
        // the evidence must not need much more than the window (10 s)
        let audio_s = (h.directives[0].0 - 1_000) as f32 / 1000.0;
        assert!(audio_s <= 12.0, "{audio_s} s of audio before the match");
    }

    #[test]
    fn cooldown_ends_exactly_after_pause_and_reopens_the_mic() {
        let (mut h, sig) = harness(None, ListenSettings::default()); // pause_s = 5
        assert_eq!(
            h.feed_until_directive(clip(&sig[0], 0.0, 25.0)),
            Some(Directive::MicOff)
        );
        let t_match = h.directives[0].0;
        assert!(h.engine.snapshot().pause_left_ms.is_some());

        assert_eq!(h.tick(t_match + 4_900 - h.now), Directive::None);
        assert_eq!(h.engine.phase(), Phase::Cooldown);
        assert_eq!(h.tick(100), Directive::MicOn); // exactly t_match + 5000
        assert_eq!(h.engine.phase(), Phase::Listening);
        assert_eq!(
            h.engine.snapshot().listened_ms,
            0,
            "clean buffers after cooldown"
        );
    }

    #[test]
    fn audio_pushed_during_cooldown_is_ignored() {
        let (mut h, sig) = harness(None, ListenSettings::default());
        assert_eq!(
            h.feed_until_directive(clip(&sig[0], 0.0, 25.0)),
            Some(Directive::MicOff)
        );
        let pcm = to_i16(clip(&sig[1], 0.0, 0.1));
        assert_eq!(h.engine.push(&pcm, h.now), Directive::None);
        assert_eq!(h.engine.snapshot().listened_ms, 0);
        assert_eq!(h.engine.phase(), Phase::Cooldown);
    }

    #[test]
    fn pause_zero_never_closes_the_microphone() {
        let s = ListenSettings {
            pause_s: 0,
            ..ListenSettings::default()
        };
        let (mut h, sig) = harness(None, s);
        h.feed(clip(&sig[2], 3.0, 17.0));
        assert_eq!(h.matches().len(), 1);
        assert_eq!(h.engine.phase(), Phase::Listening);
        assert!(h.directives.is_empty());
    }

    #[test]
    fn repeat_guard_keeps_one_notification_for_one_playback() {
        let s = ListenSettings {
            pause_s: 0,
            ..ListenSettings::default()
        };
        let (mut h, sig) = harness(None, s);
        h.feed(clip(&sig[1], 0.0, 38.0)); // 38 s of the same track playing continuously
        assert_eq!(h.matches().len(), 1, "same playback must be announced once");
    }

    #[test]
    fn without_the_guard_the_same_playback_is_announced_repeatedly() {
        let s = ListenSettings {
            pause_s: 0,
            repeat_guard: false,
            ..ListenSettings::default()
        };
        let (mut h, sig) = harness(None, s);
        h.feed(clip(&sig[1], 0.0, 38.0));
        assert!(h.matches().len() >= 2, "{}", h.matches().len());
    }

    #[test]
    fn unknown_music_is_never_announced() {
        let (mut h, _) = harness(None, ListenSettings::default());
        h.feed(&mic_signal(777, 30.0));
        assert!(h.matches().is_empty());
        assert_eq!(h.engine.phase(), Phase::Listening);
    }

    #[test]
    fn digital_silence_raises_and_clears_the_degraded_flag() {
        let (mut h, sig) = harness(None, ListenSettings::default());
        h.feed(&vec![0.0; 44_100 * 3]);
        assert!(h.engine.snapshot().degraded.contains(&warn::MIC_SILENCED));
        assert!(h.warnings().contains(&(warn::MIC_SILENCED, true)));
        h.feed(clip(&sig[0], 0.0, 1.0));
        assert!(h.engine.snapshot().degraded.is_empty());
        assert!(h.warnings().contains(&(warn::MIC_SILENCED, false)));
    }

    #[test]
    fn clipping_is_flagged() {
        let (mut h, _) = harness(None, ListenSettings::default());
        let square: Vec<f32> = (0..44_100 * 2)
            .map(|i| if (i / 50) % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        h.feed(&square);
        assert!(h.engine.snapshot().degraded.contains(&warn::MIC_CLIPPING));
    }

    #[test]
    fn watchdog_flags_a_source_that_stopped_delivering() {
        let (mut h, sig) = harness(None, ListenSettings::default());
        h.feed(clip(&sig[0], 0.0, 1.0));
        h.tick(2_500);
        assert!(h.engine.snapshot().degraded.is_empty());
        h.tick(1_000); // > 3 s since the last push
        assert!(h.engine.snapshot().degraded.contains(&warn::MIC_SILENCED));
        h.feed(clip(&sig[0], 1.0, 1.5));
        assert!(h.engine.snapshot().degraded.is_empty());
    }

    #[test]
    fn auto_stop_ends_the_session() {
        let s = ListenSettings {
            auto_stop_min: 1,
            ..ListenSettings::default()
        };
        let (mut h, sig) = harness(None, s);
        h.feed(clip(&sig[0], 0.0, 1.0));
        assert_eq!(h.tick(30_000), Directive::None);
        assert_eq!(h.tick(31_000), Directive::Stop);
        assert_eq!(h.engine.phase(), Phase::Stopping);
        assert_eq!(h.engine.push(&[0i16; 4410], h.now), Directive::None);
    }

    #[test]
    fn live_settings_change_applies_without_restart() {
        let (mut h, sig) = harness(None, ListenSettings::default());
        h.settings.set(ListenSettings {
            pause_s: 0,
            ..ListenSettings::default()
        });
        h.feed(clip(&sig[0], 0.0, 14.0));
        assert_eq!(h.matches().len(), 1);
        assert_eq!(
            h.engine.phase(),
            Phase::Listening,
            "new pause_s=0 must be honoured"
        );
    }

    #[test]
    fn index_swap_makes_a_new_track_recognisable() {
        let (mut h, sig) = harness(Some(2), ListenSettings::default()); // track 2 missing
        h.feed(clip(&sig[1], 0.0, 12.0));
        assert!(h.matches().is_empty());
        let (full, names, _) = library(None);
        h.engine.swap_index(full, names);
        h.feed(clip(&sig[1], 12.0, 30.0));
        let hits = h.matches();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].track_id, 2);
    }

    #[test]
    fn level_events_are_throttled_to_about_five_per_second() {
        let (mut h, sig) = harness(None, ListenSettings::default());
        h.feed(clip(&sig[0], 0.0, 3.0));
        let n = h
            .msgs
            .iter()
            .filter(|m| matches!(m, ListenMsg::Level(_)))
            .count();
        assert!((13..=16).contains(&n), "{n} level events in 3 s");
    }

    #[test]
    fn start_twice_is_a_state_error_and_fail_stops() {
        let (mut h, _) = harness(None, ListenSettings::default());
        assert_eq!(h.engine.start().unwrap_err().code, ErrorCode::State);
        assert_eq!(h.engine.fail("E_MIC_UNAVAILABLE"), Directive::Stop);
        assert_eq!(h.engine.snapshot().error_code, Some("E_MIC_UNAVAILABLE"));
        assert_eq!(h.engine.phase(), Phase::Error);
    }

    // `listen.robust` («Складні умови»). It is read once, when the session starts.

    fn robust() -> ListenSettings {
        ListenSettings {
            robust: true,
            ..ListenSettings::default()
        }
    }

    #[test]
    fn robust_listening_uses_a_window_of_at_least_20_s() {
        let window_ms = |s: ListenSettings| harness(None, s).0.engine.snapshot().window_ms;
        assert_eq!(window_ms(ListenSettings::default()), 10_000);
        assert_eq!(window_ms(robust()), 20_000);
        let long = ListenSettings {
            window_s: 35,
            ..robust()
        };
        assert_eq!(window_ms(long), 35_000);
    }

    #[test]
    fn robust_is_fixed_when_listening_starts() {
        let (h, _) = harness(None, ListenSettings::default());
        h.settings.set(robust());
        assert_eq!(h.engine.snapshot().window_ms, 10_000);
        let (h, _) = harness(None, robust());
        h.settings.set(ListenSettings::default());
        assert_eq!(h.engine.snapshot().window_ms, 20_000);
    }

    #[test]
    fn robust_listening_joins_evidence_from_both_sides_of_a_long_interruption() {
        // 4 s of the track, 10 s of something else, 5 s of the track again. Only a window that
        // still holds the first part can see the 8 s span these thresholds ask for.
        let recognised = |robust: bool| {
            let mut s = ListenSettings {
                robust,
                sensitivity: Sensitivity::Custom,
                ..ListenSettings::default()
            };
            s.custom.preset.min_span_ms = 8000;
            let (mut h, sig) = harness(None, s);
            let mut x = clip(&sig[1], 5.0, 9.0).to_vec();
            x.extend(mic_signal(999, 10.0));
            x.extend_from_slice(clip(&sig[1], 19.0, 24.0));
            h.feed_until_directive(&x);
            h.matches().first().map(|m| m.track_id)
        };
        assert_eq!(recognised(false), None);
        assert_eq!(recognised(true), Some(2));
    }

    #[test]
    fn robust_listening_does_not_skip_quiet_music_as_silence() {
        let recognised = |robust: bool| {
            let s = ListenSettings {
                robust,
                ..ListenSettings::default()
            };
            assert!(s.energy_gate, "the user's own setting stays on");
            let (mut h, sig) = harness(None, s);
            let quiet: Vec<f32> = clip(&sig[1], 5.0, 35.0)
                .iter()
                .map(|v| v * 0.0012)
                .collect();
            h.feed_until_directive(&quiet);
            h.matches().first().map(|m| m.track_id)
        };
        assert_eq!(recognised(false), None);
        assert_eq!(recognised(true), Some(2));
    }

    #[test]
    fn robust_listening_fingerprints_the_microphone_more_densely() {
        let peaks = |robust: bool| {
            let s = ListenSettings {
                robust,
                ..ListenSettings::default()
            };
            let (mut h, _) = harness(None, s);
            h.feed(&mic_signal(555, 6.0)); // not in the library: nothing resets the pipeline
            h.engine.fp.stats().peaks
        };
        let (normal, robust) = (peaks(false), peaks(true));
        assert!(robust > normal, "{normal} peaks normally, {robust} robust");
    }

    #[test]
    fn robust_listening_is_not_held_back_by_the_previous_song() {
        // The first song plays long enough to be matched again and again (and suppressed by the
        // repeat guard), then the second one starts. Votes for the first must not fill the window.
        let waited_ms = |s: ListenSettings| {
            let (mut h, sig) = harness(None, s);
            let mut x = clip(&sig[0], 0.0, 38.0).to_vec();
            x.extend_from_slice(clip(&sig[1], 5.0, 35.0));
            h.feed(&x);
            let hits = h.matches();
            let next = hits.iter().find(|m| m.track_id == 2);
            next.expect("the second song was never announced").now_ms - (1_000 + 38_000)
        };
        let normal = waited_ms(ListenSettings::default());
        let robust = waited_ms(robust());
        assert!(
            robust <= normal + 2_500,
            "second song announced after {robust} ms robust, {normal} ms normally"
        );
    }

    #[test]
    fn robust_confidence_does_not_collapse_while_the_same_song_keeps_playing() {
        // A repeat the guard suppresses empties the votes of a robust session. The bar the person
        // watches must not fall back to zero for a song that is still playing.
        let (mut h, sig) = harness(None, robust());
        let song = clip(&sig[0], 0.0, 40.0).to_vec();
        let mut strong = false;
        let mut dips = Vec::new();
        for (sec, chunk) in song.chunks(MIC_RATE as usize).enumerate() {
            h.feed(chunk);
            let snap = h.engine.snapshot();
            if snap.phase != Phase::Listening {
                strong = false; // a pause starts the bar from zero, as always
            } else if snap.confidence >= 0.5 {
                strong = true;
            } else if strong {
                dips.push((sec, snap.confidence));
            }
        }
        assert!(
            dips.is_empty(),
            "confidence fell after a strong match: {dips:?}"
        );
    }

    #[test]
    fn robust_confidence_fades_out_once_the_music_stops() {
        let (mut h, sig) = harness(None, robust());
        h.feed(clip(&sig[0], 0.0, 28.0));
        assert!(
            h.engine.snapshot().confidence > 0.0,
            "the song was never matched"
        );
        h.feed(&vec![0.0; 25 * MIC_RATE as usize]);
        let snap = h.engine.snapshot();
        assert_eq!((snap.phase, snap.confidence), (Phase::Listening, 0.0));
    }

    #[test]
    fn a_settings_change_during_a_session_does_not_switch_robust_mode() {
        // `listen.robust` is latched when the session is created. Flipping it while the session
        // runs must change neither how a repeated match is handled nor the window.
        let waited_ms = |start: ListenSettings, then: ListenSettings| {
            let (mut h, sig) = harness(None, start);
            h.settings.set(then);
            let mut x = clip(&sig[0], 0.0, 38.0).to_vec();
            x.extend_from_slice(clip(&sig[1], 5.0, 35.0));
            h.feed(&x);
            let window_ms = h.engine.snapshot().window_ms;
            let next = h.matches().into_iter().find(|m| m.track_id == 2);
            let at = next.expect("the second song was never announced").now_ms;
            (at - (1_000 + 38_000), window_ms)
        };
        let normal = ListenSettings::default();
        let (steady_normal, window_normal) = waited_ms(normal.clone(), normal.clone());
        let (steady_robust, window_robust) = waited_ms(robust(), robust());
        let (to_normal, window_to_normal) = waited_ms(robust(), normal.clone());
        let (to_robust, window_to_robust) = waited_ms(normal.clone(), robust());
        assert_eq!(
            (to_normal, window_to_normal),
            (steady_robust, window_robust)
        );
        assert_eq!(
            (to_robust, window_to_robust),
            (steady_normal, window_normal)
        );
        assert_ne!(steady_robust, steady_normal);
    }

    #[test]
    fn settings_are_clamped() {
        let s = ListenSettings {
            window_s: 1,
            pause_s: 9999,
            repeat_min_gap_s: 0,
            auto_stop_min: 99_999,
            ..ListenSettings::default()
        }
        .clamped();
        assert_eq!(
            (s.window_s, s.pause_s, s.repeat_min_gap_s, s.auto_stop_min),
            (8, 600, 5, 1440)
        );
        assert_eq!(ListenSettings::default().window_frames(), 430);
    }

    /// Seconds of audio before the first match, for the given settings.
    fn seconds_to_match(settings: ListenSettings) -> f32 {
        let (mut h, sig) = harness(None, settings);
        let d = h.feed_until_directive(clip(&sig[1], 5.0, 25.0));
        assert_eq!(d, Some(Directive::MicOff), "no match within 20 s of audio");
        assert_eq!(h.matches()[0].track_id, 2);
        (h.directives[0].0 - 1_000) as f32 / 1000.0
    }

    #[test]
    fn custom_with_balanced_values_behaves_like_balanced() {
        let custom = ListenSettings {
            sensitivity: Sensitivity::Custom,
            ..ListenSettings::default()
        };
        assert_eq!(
            seconds_to_match(custom),
            seconds_to_match(ListenSettings::default())
        );
    }

    #[test]
    fn a_shorter_custom_interval_evaluates_between_microphone_blocks_and_matches_sooner() {
        let at = |eval_ms: u32| {
            seconds_to_match(ListenSettings {
                sensitivity: Sensitivity::Custom,
                custom: Custom {
                    eval_ms,
                    ..Custom::default()
                },
                ..ListenSettings::default()
            })
        };
        let (slow, fast) = (at(500), at(EVAL_MS_MIN));
        assert!(fast < slow, "{fast} s at 23 ms, {slow} s at 500 ms");
    }

    #[test]
    fn the_thread_count_does_not_change_when_a_track_is_recognised() {
        let at = |threads: u32| {
            seconds_to_match(ListenSettings {
                threads,
                ..ListenSettings::default()
            })
        };
        assert_eq!(at(1), at(4));
    }

    #[test]
    fn custom_values_are_clamped_and_tuning_follows_the_sensitivity() {
        let mut s = ListenSettings {
            sensitivity: Sensitivity::Custom,
            threads: 99,
            ..ListenSettings::default()
        };
        s.custom.eval_ms = 1;
        s.custom.preset.confirmations = 0;
        s.custom.preset.ratio = 99.0;
        let s = s.clamped();
        assert_eq!(s.threads, 4);
        let (p, ms) = s.tuning();
        assert_eq!((ms, p.confirmations, p.ratio), (EVAL_MS_MIN, 1, 6.0));
        let strict = ListenSettings {
            sensitivity: Sensitivity::Strict,
            ..ListenSettings::default()
        };
        assert_eq!(strict.tuning(), (preset(Sensitivity::Strict), 1000));
    }
}
