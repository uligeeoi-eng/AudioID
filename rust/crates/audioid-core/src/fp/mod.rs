//! `Fingerprinter` — the one pipeline used for DB tracks and for microphone queries (02 §3).
//! `Db` and `Query` differ only in the input rate, the pairing fan-out, the early pairing pass
//! (`Query` only) and the energy gate.

pub mod blob;

use crate::dsp::frontend::Frontend;
use crate::dsp::pairing::Pairer;
use crate::dsp::peaks::PeakDetector;
use crate::dsp::{Hash, Peak};
use crate::error::Result;
use crate::params::{FAN_OUT_DB, FAN_OUT_EARLY, FAN_OUT_QUERY, ZONE_DT_EARLY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpMode {
    Db,
    Query,
}

#[derive(Clone, Copy, Debug)]
pub struct FpConfig {
    pub src_rate: u32,
    pub mode: FpMode,
    /// Used in `Query` mode only (`listen.energy_gate`); `Db` mode always gates.
    pub energy_gate: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FpStats {
    pub silent_frames: u64,
    pub total_frames: u64,
    pub peaks: u64,
    pub clipped_samples: u64,
}

pub struct Fingerprinter {
    frontend: Frontend,
    detector: PeakDetector,
    pairer: Pairer,
    scratch: Vec<Peak>,
    peaks_total: u64,
    finished: bool,
}

impl Fingerprinter {
    pub fn new(cfg: FpConfig) -> Result<Self> {
        let (gate, fan_out) = match cfg.mode {
            FpMode::Db => (true, FAN_OUT_DB),
            FpMode::Query => (cfg.energy_gate, FAN_OUT_QUERY),
        };
        let pairer = match cfg.mode {
            FpMode::Db => Pairer::new(fan_out),
            FpMode::Query => Pairer::new(fan_out).with_early_pass(ZONE_DT_EARLY, FAN_OUT_EARLY),
        };
        Ok(Self {
            frontend: Frontend::new(cfg.src_rate, gate)?,
            detector: PeakDetector::new(),
            pairer,
            scratch: Vec::new(),
            peaks_total: 0,
            finished: false,
        })
    }

    /// Feeds mono `f32` samples at `src_rate`; appends hashes whose anchors have matured.
    pub fn push(&mut self, mono: &[f32], out: &mut Vec<Hash>) {
        if self.finished {
            return;
        }
        let Self {
            frontend,
            detector,
            pairer,
            scratch,
            peaks_total,
            ..
        } = self;
        frontend.push(mono, &mut |k, w| {
            scratch.clear();
            detector.push_frame(w, scratch);
            *peaks_total += scratch.len() as u64;
            pairer.add(scratch);
            pairer.drain_ready(k, out);
        });
    }

    /// Ends the stream: flushes the resampler, the peak detector and all pending anchors.
    pub fn finish(&mut self, out: &mut Vec<Hash>) {
        if self.finished {
            return;
        }
        let Self {
            frontend,
            detector,
            pairer,
            scratch,
            peaks_total,
            ..
        } = self;
        frontend.finish(&mut |k, w| {
            scratch.clear();
            detector.push_frame(w, scratch);
            *peaks_total += scratch.len() as u64;
            pairer.add(scratch);
            pairer.drain_ready(k, out);
        });
        scratch.clear();
        detector.flush(scratch);
        *peaks_total += scratch.len() as u64;
        pairer.add(scratch);
        pairer.flush(out);
        self.finished = true;
    }

    /// Global frame counter (frames consumed by the frontend).
    pub fn frames(&self) -> u64 {
        self.frontend.frames()
    }

    pub fn stats(&self) -> FpStats {
        let f = self.frontend.stats();
        FpStats {
            silent_frames: f.silent_frames,
            total_frames: f.total_frames,
            peaks: self.peaks_total,
            clipped_samples: f.clipped_samples,
        }
    }

    /// Starts a fresh stream (frame counter back to 0) without rebuilding FFT plans / filters.
    pub fn reset(&mut self) {
        self.frontend.reset();
        self.detector.reset();
        self.pairer.reset();
        self.scratch.clear();
        self.peaks_total = 0;
        self.finished = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::synth_track;

    fn db_cfg(rate: u32) -> FpConfig {
        FpConfig {
            src_rate: rate,
            mode: FpMode::Db,
            energy_gate: true,
        }
    }

    fn fingerprint(x: &[f32], rate: u32, chunk: usize) -> Vec<Hash> {
        let mut fp = Fingerprinter::new(db_cfg(rate)).unwrap();
        let mut out = Vec::new();
        for c in x.chunks(chunk) {
            fp.push(c, &mut out);
        }
        fp.finish(&mut out);
        out
    }

    #[test]
    fn deterministic_and_independent_of_chunking() {
        let x = synth_track(3, 20.0, 44_100);
        let a = fingerprint(&x, 44_100, 4410);
        let b = fingerprint(&x, 44_100, 1234);
        assert!(!a.is_empty());
        assert_eq!(a, b);
    }

    #[test]
    fn density_is_in_a_sane_range_on_synthetic_music() {
        // Informational bounds only (02 §5.3 targets real music: 40–80 hashes/s).
        let x = synth_track(4, 30.0, 44_100);
        let h = fingerprint(&x, 44_100, 4410);
        let per_s = h.len() as f32 / 30.0;
        assert!((5.0..400.0).contains(&per_s), "{per_s} hashes/s");
    }

    #[test]
    fn hashes_are_in_anchor_order_and_in_range() {
        let x = synth_track(5, 15.0, 44_100);
        let h = fingerprint(&x, 44_100, 4410);
        assert!(h.windows(2).all(|w| w[0].t <= w[1].t));
        assert!(h.iter().all(|x| x.h < (1 << 24)));
    }

    #[test]
    fn time_shift_by_whole_frames_shifts_hash_times() {
        // At the fingerprint rate there is no resampler; shifting by k*HOP samples shifts frames by k.
        let x = synth_track(6, 20.0, 11_025);
        let k = 40usize;
        let mut shifted = vec![0.0f32; k * crate::params::HOP];
        shifted.extend_from_slice(&x);
        let a = fingerprint(&x, 11_025, 2048);
        let b = fingerprint(&shifted, 11_025, 2048);
        let set_b: std::collections::HashSet<(u32, u32)> = b.iter().map(|h| (h.h, h.t)).collect();
        let found = a
            .iter()
            .filter(|h| set_b.contains(&(h.h, h.t + k as u32)))
            .count();
        let ratio = found as f32 / a.len() as f32;
        assert!(ratio > 0.9, "only {ratio:.3} of hashes survived the shift");
    }

    #[test]
    fn silence_gives_no_hashes() {
        let h = fingerprint(&vec![0.0; 44_100 * 5], 44_100, 4410);
        assert!(h.is_empty());
    }

    #[test]
    fn reset_restarts_the_frame_counter_and_reproduces_output() {
        let x = synth_track(7, 10.0, 44_100);
        let mut fp = Fingerprinter::new(db_cfg(44_100)).unwrap();
        let mut a = Vec::new();
        fp.push(&x, &mut a);
        fp.finish(&mut a);
        assert!(fp.frames() > 0);
        fp.reset();
        assert_eq!(fp.frames(), 0);
        let mut b = Vec::new();
        fp.push(&x, &mut b);
        fp.finish(&mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn query_mode_is_denser_than_db_mode() {
        let x = synth_track(8, 20.0, 44_100);
        let db = fingerprint(&x, 44_100, 4410);
        let mut q = Fingerprinter::new(FpConfig {
            src_rate: 44_100,
            mode: FpMode::Query,
            energy_gate: true,
        })
        .unwrap();
        let mut out = Vec::new();
        q.push(&x, &mut out);
        q.finish(&mut out);
        assert!(out.len() > db.len());
        // every DB hash must be present among the query hashes (same peaks, bigger fan-out)
        let set: std::collections::HashSet<(u32, u32)> = out.iter().map(|h| (h.h, h.t)).collect();
        let covered = db.iter().filter(|h| set.contains(&(h.h, h.t))).count();
        assert!(covered as f32 / db.len() as f32 > 0.99);
    }
}
