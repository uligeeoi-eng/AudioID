//! Streaming frontend (02 §3). One code path for DB compilation and microphone queries.
//!
//! mono f32 @ src_rate → resample to 11025 → DC-block → STFT (Hann 1024 / hop 256)
//! → log power → whitening (minus local mean over 41 bins) → energy gate.
//! Frame `k` covers resampled samples `[k*256, k*256 + 1024)`; there is no padding at the start,
//! the tail is zero-padded to a full frame by `finish()`.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use crate::dsp::resample::Resampler;
use crate::error::Result;
use crate::params::{DC_BLOCK_R, GATE_DBFS, HOP, N_BINS, N_FFT, SR_FP, WHITEN_HALF};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrontendStats {
    pub total_frames: u64,
    pub silent_frames: u64,
    pub clipped_samples: u64,
}

pub struct Frontend {
    resampler: Resampler,
    energy_gate: bool,
    dc_x: f32,
    dc_y: f32,
    /// Resampled, DC-blocked samples; `pending[0]` is the first sample of frame `next_frame`.
    pending: Vec<f32>,
    next_frame: u64,
    total_samples: u64,
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f32>>,
    fft_in: Vec<f32>,
    fft_out: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    logspec: Vec<f32>,
    prefix: Vec<f64>,
    /// The whitened row handed to the sink (`-inf` everywhere for a silent frame).
    wbuf: Vec<f32>,
    resampled: Vec<f32>,
    silent_frames: u64,
    clipped: u64,
}

impl Frontend {
    pub fn new(src_rate: u32, energy_gate: bool) -> Result<Self> {
        let resampler = Resampler::new(src_rate, SR_FP)?;
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(N_FFT);
        let fft_in = fft.make_input_vec();
        let fft_out = fft.make_output_vec();
        let fft_scratch = fft.make_scratch_vec();
        // Periodic Hann.
        let window = (0..N_FFT)
            .map(|i| {
                (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N_FFT as f64).cos()) as f32
            })
            .collect();
        Ok(Self {
            resampler,
            energy_gate,
            dc_x: 0.0,
            dc_y: 0.0,
            pending: Vec::with_capacity(N_FFT * 4),
            next_frame: 0,
            total_samples: 0,
            window,
            fft,
            fft_in,
            fft_out,
            fft_scratch,
            logspec: vec![0.0; N_BINS],
            prefix: vec![0.0; N_BINS + 1],
            wbuf: vec![f32::NEG_INFINITY; N_BINS],
            resampled: Vec::new(),
            silent_frames: 0,
            clipped: 0,
        })
    }

    /// Number of frames emitted so far (global frame counter).
    pub fn frames(&self) -> u64 {
        self.next_frame
    }

    pub fn stats(&self) -> FrontendStats {
        FrontendStats {
            total_frames: self.next_frame,
            silent_frames: self.silent_frames,
            clipped_samples: self.clipped,
        }
    }

    /// Feeds mono samples in `[-1, 1]` at the source rate. `sink(frame_index, whitened_row)` is
    /// called for every completed frame; the row has `N_BINS` values.
    pub fn push(&mut self, mono: &[f32], sink: &mut dyn FnMut(u64, &[f32])) {
        self.clipped += mono.iter().filter(|x| x.abs() >= 0.999).count() as u64;
        self.resampled.clear();
        self.resampler.push(mono, &mut self.resampled);
        self.absorb_resampled();
        self.run_frames(false, sink);
    }

    /// Flushes the resampler and emits the zero-padded tail frames.
    pub fn finish(&mut self, sink: &mut dyn FnMut(u64, &[f32])) {
        self.resampled.clear();
        self.resampler.finish(&mut self.resampled);
        self.absorb_resampled();
        self.run_frames(false, sink);
        self.run_frames(true, sink);
    }

    /// Back to the initial state, keeping FFT plans and filter tables.
    pub fn reset(&mut self) {
        self.resampler.reset();
        self.dc_x = 0.0;
        self.dc_y = 0.0;
        self.pending.clear();
        self.next_frame = 0;
        self.total_samples = 0;
        self.silent_frames = 0;
        self.clipped = 0;
    }

    fn absorb_resampled(&mut self) {
        for &x in &self.resampled {
            let mut y = x - self.dc_x + DC_BLOCK_R * self.dc_y;
            if y.abs() < 1e-30 {
                y = 0.0; // keep denormals out of the loop
            }
            self.dc_x = x;
            self.dc_y = y;
            self.pending.push(y);
        }
        self.total_samples += self.resampled.len() as u64;
    }

    fn run_frames(&mut self, flush: bool, sink: &mut dyn FnMut(u64, &[f32])) {
        loop {
            if flush {
                if self.next_frame * HOP as u64 >= self.total_samples {
                    break;
                }
                if self.pending.len() < N_FFT {
                    self.pending.resize(N_FFT, 0.0);
                }
            } else if self.pending.len() < N_FFT {
                break;
            }
            self.analyze_frame();
            sink(self.next_frame, &self.wbuf);
            self.pending.drain(..HOP);
            self.next_frame += 1;
        }
    }

    /// Fills `wbuf` from the first `N_FFT` samples of `pending`.
    fn analyze_frame(&mut self) {
        let frame = &self.pending[..N_FFT];
        let mut sum_sq = 0.0f32;
        for &s in frame {
            sum_sq += s * s;
        }
        let rms_db = 10.0 * (sum_sq / N_FFT as f32 + 1e-20).log10();
        if self.energy_gate && rms_db < GATE_DBFS {
            self.mark_silent();
            return;
        }

        #[allow(clippy::needless_range_loop)] // three arrays share the index
        for i in 0..N_FFT {
            self.fft_in[i] = frame[i] * self.window[i];
        }
        let fft_ok = self
            .fft
            .process_with_scratch(&mut self.fft_in, &mut self.fft_out, &mut self.fft_scratch)
            .is_ok();
        if !fft_ok {
            // Cannot happen with correctly sized buffers; treat as silence instead of panicking.
            self.mark_silent();
            return;
        }

        for f in 0..N_BINS {
            let c = self.fft_out[f];
            self.logspec[f] = 10.0 * (c.re * c.re + c.im * c.im + 1e-10).log10();
        }
        // Prefix sums in f64 (R-03): local means over 2*WHITEN_HALF+1 bins, clipped at the edges.
        self.prefix[0] = 0.0;
        for f in 0..N_BINS {
            self.prefix[f + 1] = self.prefix[f] + self.logspec[f] as f64;
        }
        for f in 0..N_BINS {
            let lo = f.saturating_sub(WHITEN_HALF);
            let hi = (f + WHITEN_HALF).min(N_BINS - 1);
            let mean = (self.prefix[hi + 1] - self.prefix[lo]) / (hi - lo + 1) as f64;
            self.wbuf[f] = (self.logspec[f] as f64 - mean) as f32;
        }
    }

    fn mark_silent(&mut self) {
        self.wbuf.fill(f32::NEG_INFINITY);
        self.silent_frames += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f64, rate: u32, secs: f64, amp: f32) -> Vec<f32> {
        let n = (rate as f64 * secs) as usize;
        (0..n)
            .map(|i| {
                amp * (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin() as f32
            })
            .collect()
    }

    fn collect(fe: &mut Frontend, x: &[f32]) -> Vec<(u64, Vec<f32>)> {
        let mut rows = Vec::new();
        let mut sink = |k: u64, w: &[f32]| rows.push((k, w.to_vec()));
        for c in x.chunks(1000) {
            fe.push(c, &mut sink);
        }
        fe.finish(&mut sink);
        rows
    }

    fn argmax(row: &[f32]) -> usize {
        let mut best = 0;
        for (i, v) in row.iter().enumerate() {
            if *v > row[best] {
                best = i;
            }
        }
        best
    }

    #[test]
    fn sine_lands_in_the_expected_bin() {
        // 1000 Hz at 11025 Hz / 1024 → bin 92.9
        let mut fe = Frontend::new(44_100, true).unwrap();
        let rows = collect(&mut fe, &tone(1000.0, 44_100, 2.0, 0.5));
        let (_, row) = &rows[rows.len() / 2];
        let b = argmax(row);
        assert!((92..=93).contains(&b), "bin {b}");
        assert!(row[b] > 15.0, "whitened peak should stand out: {}", row[b]);
    }

    #[test]
    fn frame_count_covers_all_samples() {
        let mut fe = Frontend::new(11_025, true).unwrap();
        let n = 11_025usize; // exactly one second at the fingerprint rate
        let rows = collect(&mut fe, &tone(500.0, 11_025, 1.0, 0.5));
        // frames needed so that every sample is covered: start of last frame < n
        let expected = n.div_ceil(HOP);
        assert_eq!(rows.len(), expected);
        assert_eq!(fe.frames() as usize, expected);
    }

    #[test]
    fn digital_silence_is_gated() {
        let mut fe = Frontend::new(44_100, true).unwrap();
        let rows = collect(&mut fe, &vec![0.0f32; 44_100]);
        assert!(!rows.is_empty());
        assert!(rows
            .iter()
            .all(|(_, r)| r.iter().all(|v| *v == f32::NEG_INFINITY)));
        assert_eq!(fe.stats().silent_frames, fe.stats().total_frames);
    }

    #[test]
    fn gate_off_keeps_quiet_frames_but_they_have_no_peaks() {
        let mut fe = Frontend::new(44_100, false).unwrap();
        let rows = collect(&mut fe, &vec![0.0f32; 44_100]);
        assert_eq!(fe.stats().silent_frames, 0);
        // flat spectrum → whitened values ≈ 0, far below PEAK_FLOOR_DB
        assert!(rows.iter().all(|(_, r)| r.iter().all(|v| v.abs() < 1.0)));
    }

    #[test]
    fn loudness_does_not_change_whitened_values() {
        // Broadband signal: a pure tone would not do, the 1e-10 floor of the log does not scale.
        // That floor binds where the resampler's stop band leaves almost no power, i.e. in the topmost bins. Measured on this
        // signal: −20 dB → only bins 510–511 differ (0.07 / 0.34), −40 dB → the top 25 bins, +6 dB → none. Those bins sit far
        // below their local mean and never carry peaks, so the invariance is required below them and only bounded above (I-14).
        let mut rng = crate::synth::Lcg::new(7);
        let x: Vec<f32> = (0..44_100)
            .map(|_| (rng.next_f32() * 2.0 - 1.0) * 0.3)
            .collect();
        let quiet: Vec<f32> = x.iter().map(|v| v * 0.1).collect(); // -20 dB
        let mut a = Frontend::new(44_100, true).unwrap();
        let mut b = Frontend::new(44_100, true).unwrap();
        let (ra, rb) = (collect(&mut a, &x), collect(&mut b, &quiet));
        let k = ra.len() / 2;
        let (va, vb) = (&ra[k].1, &rb[k].1);
        let floor_limited = N_BINS - 8;
        for f in 0..N_BINS {
            let limit = if f < floor_limited { 0.1 } else { 0.5 };
            assert!(
                (va[f] - vb[f]).abs() < limit,
                "bin {f}: {} vs {}",
                va[f],
                vb[f]
            );
        }
    }

    #[test]
    fn reset_reproduces_the_same_frames() {
        let x = tone(800.0, 44_100, 0.8, 0.4);
        let mut fe = Frontend::new(44_100, true).unwrap();
        let first = collect(&mut fe, &x);
        fe.reset();
        let second = collect(&mut fe, &x);
        assert_eq!(first, second);
    }

    #[test]
    fn clipped_samples_are_counted() {
        let mut fe = Frontend::new(44_100, true).unwrap();
        let mut sink = |_: u64, _: &[f32]| {};
        fe.push(&[1.0, -1.0, 0.5, 0.9995], &mut sink);
        assert_eq!(fe.stats().clipped_samples, 3);
    }
}
