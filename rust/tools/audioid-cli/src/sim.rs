//! `listen-sim`, `eval`, `eval-fp`. All three drive the real `ListenEngine` (fingerprinter,
//! matcher, repeat-guard, state machine) through its public API with a simulated clock, so what
//! is measured is exactly what the app runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use audioid_core::engine::listen::{
    Directive, ListenEngine, ListenMsg, ListenSettings, MatchAccepted, Phase,
};
use audioid_core::index::PostingSource;
use audioid_core::params::{preset, Custom, Preset, Sensitivity, MIC_RATE};
use audioid_core::synth::Lcg;
use audioid_core::util::Shared;
use crossbeam_channel::{unbounded, Receiver};
use serde::{Deserialize, Serialize};

use crate::audio::{expand_inputs, load, Audio};
use crate::degrade::{self, Degrade};
use crate::lib_engine::Lib;
use crate::trace::Tracer;

const CHUNK: usize = (MIC_RATE / 10) as usize; // 100 ms, like the Android recorder

#[derive(Clone, Debug, clap::Args)]
pub struct SimFlags {
    /// `listen.window_s`
    #[arg(long, default_value_t = 10)]
    pub window: u32,
    /// `listen.pause_s` (0 keeps the microphone open and the engine listening)
    #[arg(long, default_value_t = 0)]
    pub pause: u32,
    /// strict | balanced | sensitive
    #[arg(long, default_value = "balanced")]
    pub sensitivity: String,
    /// Disable the repeat-guard
    #[arg(long)]
    pub no_guard: bool,
    /// Evaluation interval in ms (23..=2000): switches to `custom` with the thresholds of `--sensitivity`
    #[arg(long)]
    pub eval_ms: Option<u32>,
    /// Matcher thresholds (4..=80, 1.0..=6.0, 500..=8000, 1..=8, 1..=5): each one switches to
    /// `custom` and overrides that value of `--sensitivity`, so presets can be compared on a grid
    #[arg(long)]
    pub min_votes: Option<u32>,
    #[arg(long)]
    pub ratio: Option<f32>,
    #[arg(long)]
    pub min_span_ms: Option<u32>,
    #[arg(long)]
    pub min_buckets: Option<u32>,
    #[arg(long)]
    pub confirmations: Option<u32>,
    /// Voting threads (1..=4)
    #[arg(long, default_value_t = 1)]
    pub threads: u32,
    /// `listen.robust`: noise, quiet or far music
    #[arg(long)]
    pub robust: bool,
}

impl SimFlags {
    pub fn settings(&self) -> Result<ListenSettings> {
        let Some(sensitivity) = Sensitivity::parse(&self.sensitivity) else {
            bail!("sensitivity must be strict, balanced, sensitive or custom");
        };
        let mut settings = ListenSettings {
            window_s: self.window,
            pause_s: self.pause,
            sensitivity,
            threads: self.threads,
            repeat_guard: !self.no_guard,
            robust: self.robust,
            ..ListenSettings::default()
        };
        let overridden = self.eval_ms.is_some()
            || self.min_votes.is_some()
            || self.ratio.is_some()
            || self.min_span_ms.is_some()
            || self.min_buckets.is_some()
            || self.confirmations.is_some();
        if overridden {
            let base = preset(sensitivity);
            settings.custom = Custom {
                eval_ms: self
                    .eval_ms
                    .unwrap_or_else(|| audioid_core::params::eval_interval_ms(sensitivity)),
                preset: Preset {
                    min_votes: self.min_votes.unwrap_or(base.min_votes),
                    ratio: self.ratio.unwrap_or(base.ratio),
                    min_span_ms: self.min_span_ms.unwrap_or(base.min_span_ms),
                    min_buckets: self.min_buckets.unwrap_or(base.min_buckets),
                    confirmations: self.confirmations.unwrap_or(base.confirmations),
                },
            };
            settings.sensitivity = Sensitivity::Custom;
        }
        Ok(settings.clamped())
    }
}

/// A listen engine plus the channel it reports into.
pub struct Sim {
    pub engine: ListenEngine,
    rx: Receiver<ListenMsg>,
    now_ms: i64,
}

impl Sim {
    pub fn new(lib: &Lib, settings: ListenSettings) -> Result<Self> {
        let (index, names) = lib.index_snapshot()?;
        Self::with_index(index, names, settings)
    }

    pub fn with_index(
        index: Arc<dyn PostingSource>,
        names: Arc<HashMap<i64, String>>,
        settings: ListenSettings,
    ) -> Result<Self> {
        let (tx, rx) = unbounded();
        let mut engine = ListenEngine::new(index, names, Arc::new(Shared::new(settings)), tx)?;
        engine.start()?;
        Ok(Self {
            engine,
            rx,
            now_ms: 0,
        })
    }

    /// Plays 44.1 kHz mono audio in 100 ms chunks. While the engine is in cooldown the microphone
    /// is "closed": no audio is delivered, only ticks (the audio time still passes).
    /// `on_msg(audio_ms, msg)` sees every message; return `true` from `stop_when` to end early.
    pub fn play(
        &mut self,
        samples: &[f32],
        on_msg: &mut dyn FnMut(i64, &ListenMsg),
        stop_when: &mut dyn FnMut(&ListenMsg) -> bool,
    ) {
        for chunk in samples.chunks(CHUNK) {
            let t = self.now_ms;
            let (_directive, msgs) = self.step(chunk);
            let mut stop = false;
            for msg in &msgs {
                on_msg(t, msg);
                stop |= stop_when(msg);
            }
            if stop {
                return;
            }
        }
    }

    /// One 100 ms step: pushes the chunk (or ticks during cooldown) and returns the directive
    /// and the messages the engine produced.
    pub fn step(&mut self, chunk: &[f32]) -> (Directive, Vec<ListenMsg>) {
        let t = self.now_ms;
        let directive = if self.engine.phase() == Phase::Cooldown {
            self.engine.tick(t)
        } else {
            let pcm: Vec<i16> = chunk
                .iter()
                .map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16)
                .collect();
            self.engine.push(&pcm, t)
        };
        self.now_ms += 100;
        (directive, self.rx.try_iter().collect())
    }
}

fn mic_audio(path: &Path) -> Result<Vec<f32>> {
    load(path)?.at_rate(MIC_RATE)
}

pub fn listen_sim(lib_root: &Path, file: &Path, flags: &SimFlags) -> Result<()> {
    let lib = Lib::open(lib_root)?;
    let mut sim = Sim::new(&lib, flags.settings()?)?;
    let x = mic_audio(file)?;
    println!(
        "{} s of audio, {} tracks in the library",
        x.len() / MIC_RATE as usize,
        lib.tracks()?.len()
    );
    let mut last_report = -1i64;
    let mut matches = 0;
    let mut on_msg = |t: i64, msg: &ListenMsg| match msg {
        ListenMsg::Match(m) => {
            matches += 1;
            println!(
                "{:7.1}s  MATCH  #{} {} @ {:.1}s (score {})",
                t as f64 / 1000.0,
                m.track_id,
                m.name,
                m.position_ms as f64 / 1000.0,
                m.score
            );
        }
        ListenMsg::State(s) if t / 1000 != last_report => {
            last_report = t / 1000;
            println!(
                "{:7.1}s  {:9} listened {:5.1}s conf {:.2}{}",
                t as f64 / 1000.0,
                s.phase.as_str(),
                s.listened_ms as f64 / 1000.0,
                s.confidence,
                if s.degraded.is_empty() {
                    String::new()
                } else {
                    format!("  degraded {:?}", s.degraded)
                },
            );
        }
        ListenMsg::Warning { code, active } => {
            println!("{:7.1}s  WARN   {code} active={active}", t as f64 / 1000.0)
        }
        _ => {}
    };
    sim.play(&x, &mut on_msg, &mut |_| false);
    let info = sim.engine.last_eval();
    println!(
        "last evaluation: track {} v1 {} v2 {} span {} ms buckets {}",
        info.track_id, info.v1, info.v2, info.span_ms, info.buckets
    );
    println!("{matches} match(es)");
    Ok(())
}

fn default_grid() -> Vec<Degrade> {
    let d = |name: &str, f: &dyn Fn(&mut Degrade)| {
        let mut g = Degrade {
            name: name.into(),
            ..Degrade::default()
        };
        f(&mut g);
        g
    };
    vec![
        Degrade::clean(),
        d("snr20", &|g| g.snr_db = Some(20.0)),
        d("snr10", &|g| g.snr_db = Some(10.0)),
        d("snr5", &|g| g.snr_db = Some(5.0)),
        d("pink10", &|g| {
            g.snr_db = Some(10.0);
            g.pink = true;
        }),
        d("gain-20dB", &|g| g.gain_db = Some(-20.0)),
        d("phone-band", &|g| g.band = Some([300.0, 4000.0])),
        d("clip12dB", &|g| g.clip_db = Some(12.0)),
        d("speed+2%", &|g| g.speed = Some(1.02)),
        d("phone-band+snr10", &|g| {
            g.band = Some([300.0, 4000.0]);
            g.snr_db = Some(10.0);
        }),
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CondReport {
    pub name: String,
    pub queries: usize,
    /// Correct track announced within `window_s` of audio.
    pub recall_in_window: f64,
    /// Correct track announced within the whole clip.
    pub recall_in_clip: f64,
    /// A different track announced (the number that must stay at 0).
    pub wrong: usize,
    pub median_s: Option<f64>,
    pub p95_s: Option<f64>,
}

#[derive(Clone, Debug, clap::Args)]
pub struct EvalArgs {
    #[arg(long)]
    pub lib: PathBuf,
    #[arg(long, default_value_t = 30)]
    pub queries: usize,
    /// Length of each query clip in seconds
    #[arg(long, default_value_t = 20.0)]
    pub clip_s: f32,
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
    /// JSON array of degradation conditions (default: a built-in grid)
    #[arg(long)]
    pub grid: Option<PathBuf>,
    #[arg(long)]
    pub report: Option<PathBuf>,
    /// Record what the matcher sees for every clip (see `trace.rs`) and replay thresholds offline
    #[arg(long)]
    pub trace: Option<PathBuf>,
    /// With `--trace`: skip the engine run and the table
    #[arg(long)]
    pub trace_only: bool,
    #[command(flatten)]
    pub sim: SimFlags,
}

fn percentile(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted.get(idx).copied()
}

pub fn eval(a: &EvalArgs) -> Result<()> {
    let lib = Lib::open(&a.lib)?;
    let tracks: Vec<_> = lib
        .tracks()?
        .into_iter()
        .filter(|t| t.src.is_some())
        .collect();
    if tracks.is_empty() {
        bail!("no tracks with a source file; run `compile` first");
    }
    let mut settings = a.sim.settings()?;
    settings.pause_s = 0;
    let (index, names) = lib.index_snapshot()?;
    let mut tracer = match &a.trace {
        Some(p) => Some(Tracer::create(
            p,
            index.clone(),
            settings.energy_gate,
            settings.robust,
            settings.window_frames(),
        )?),
        None => None,
    };

    let grid: Vec<Degrade> = match &a.grid {
        Some(p) => serde_json::from_slice(&std::fs::read(p)?)
            .with_context(|| format!("parse {}", p.display()))?,
        None => default_grid(),
    };

    // Query material: tracks long enough for a clip, decoded once and cached at the mic rate.
    let clip_samples = (a.clip_s * MIC_RATE as f32) as usize;
    let mut cache: HashMap<i64, Arc<Vec<f32>>> = HashMap::new();
    let mut rng = Lcg::new(a.seed);
    let mut reports = Vec::new();

    println!(
        "{:<20} {:>7} {:>9} {:>9} {:>6} {:>8} {:>8}",
        "condition", "queries", "in-window", "in-clip", "wrong", "median", "p95"
    );
    for (cond_idx, cond) in grid.iter().enumerate() {
        let ir: Option<Vec<f32>> = match &cond.ir {
            Some(path) => Some(load(Path::new(path))?.at_rate(MIC_RATE)?),
            None => None,
        };
        let (mut in_window, mut in_clip, mut wrong, mut n) = (0usize, 0usize, 0usize, 0usize);
        let mut times = Vec::new();
        for _ in 0..a.queries {
            let meta = &tracks[rng.below(tracks.len() as u32) as usize];
            let src = meta.src.clone().unwrap_or_default();
            let audio = match cache.get(&meta.id) {
                Some(x) => x.clone(),
                None => {
                    if cache.len() >= 24 {
                        cache.clear();
                    }
                    let x = Arc::new(
                        mic_audio(Path::new(&src))
                            .with_context(|| format!("track {} ({})", meta.id, src))?,
                    );
                    cache.insert(meta.id, x.clone());
                    x
                }
            };
            if audio.len() < clip_samples {
                continue;
            }
            let start =
                rng.below((audio.len() - clip_samples + 1).min(u32::MAX as usize) as u32) as usize;
            let clip = degrade::apply(
                cond,
                &audio[start..start + clip_samples],
                MIC_RATE,
                ir.as_deref(),
                &mut rng,
            )?;

            if let Some(t) = tracer.as_mut() {
                t.record(cond_idx as u32, meta.id, &clip)?;
                if a.trace_only {
                    continue;
                }
            }
            let mut sim = Sim::with_index(index.clone(), names.clone(), settings.clone())?;
            let mut first: Option<(f64, MatchAccepted)> = None;
            sim.play(
                &clip,
                &mut |t, msg| {
                    if let (None, ListenMsg::Match(m)) = (&first, msg) {
                        first = Some((t as f64 / 1000.0 + 0.1, m.clone()));
                    }
                },
                &mut |msg| matches!(msg, ListenMsg::Match(_)),
            );
            n += 1;
            if let Some((t, m)) = first {
                if m.track_id == meta.id {
                    in_clip += 1;
                    times.push(t);
                    if t <= a.sim.window as f64 {
                        in_window += 1;
                    }
                } else {
                    wrong += 1;
                }
            }
        }
        times.sort_by(|x, y| x.total_cmp(y));
        let r = CondReport {
            name: cond.name.clone(),
            queries: n,
            recall_in_window: in_window as f64 / n.max(1) as f64,
            recall_in_clip: in_clip as f64 / n.max(1) as f64,
            wrong,
            median_s: percentile(&times, 0.5),
            p95_s: percentile(&times, 0.95),
        };
        println!(
            "{:<20} {:>7} {:>8.1}% {:>8.1}% {:>6} {:>8} {:>8}",
            r.name,
            r.queries,
            100.0 * r.recall_in_window,
            100.0 * r.recall_in_clip,
            r.wrong,
            r.median_s.map_or("-".into(), |v| format!("{v:.1}s")),
            r.p95_s.map_or("-".into(), |v| format!("{v:.1}s")),
        );
        reports.push(r);
    }
    if let Some(t) = tracer {
        t.finish()?;
    }
    if let Some(p) = &a.report {
        std::fs::write(p, serde_json::to_vec_pretty(&reports)?)?;
        println!("report written to {}", p.display());
    }
    Ok(())
}

pub fn eval_fp(
    lib_root: &Path,
    negatives: &[PathBuf],
    flags: &SimFlags,
    trace: Option<&Path>,
    trace_seg_s: u32,
) -> Result<()> {
    let lib = Lib::open(lib_root)?;
    let mut settings = flags.settings()?;
    settings.pause_s = 0;
    settings.repeat_guard = false; // count every announcement
    let (index, names) = lib.index_snapshot()?;

    let files = expand_inputs(negatives)?;
    if files.is_empty() {
        bail!("no negative audio found");
    }
    let mut tracer = match trace {
        Some(p) => Some(Tracer::create(
            p,
            index.clone(),
            settings.energy_gate,
            settings.robust,
            settings.window_frames(),
        )?),
        None => None,
    };
    let (mut hours, mut false_matches) = (0.0f64, 0usize);
    for f in &files {
        let Audio { samples, rate } = load(f)?;
        let x = if rate == MIC_RATE {
            samples
        } else {
            crate::audio::resample(&samples, rate, MIC_RATE)?
        };
        if let Some(t) = tracer.as_mut() {
            // Each segment starts from an empty matcher, so segments are independent trials.
            for seg in x.chunks((trace_seg_s.max(4) as usize) * MIC_RATE as usize) {
                if seg.len() >= 4 * MIC_RATE as usize {
                    t.record(0, -1, seg)?;
                }
            }
        }
        let mut sim = Sim::with_index(index.clone(), names.clone(), settings.clone())?;
        let mut hits = 0usize;
        sim.play(
            &x,
            &mut |t, msg| {
                if let ListenMsg::Match(m) = msg {
                    hits += 1;
                    println!(
                        "FALSE MATCH in {} at {:.0}s: #{} {}",
                        f.display(),
                        t as f64 / 1000.0,
                        m.track_id,
                        m.name
                    );
                }
            },
            &mut |_| false,
        );
        hours += x.len() as f64 / MIC_RATE as f64 / 3600.0;
        false_matches += hits;
    }
    if let Some(t) = tracer {
        t.finish()?;
    }
    println!(
        "{false_matches} false match(es) in {hours:.2} h of negative audio ({:.2}/h)",
        false_matches as f64 / hours.max(1e-9)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Args {
        #[command(flatten)]
        sim: SimFlags,
    }

    #[test]
    fn the_robust_flag_reaches_the_engine_settings() {
        let robust = |args: &[&str]| {
            let parsed = Args::try_parse_from(args).map_err(|e| e.to_string());
            parsed.unwrap().sim.settings().unwrap().robust
        };
        assert!(!robust(&["eval"]));
        assert!(robust(&["eval", "--robust"]));
    }
}
