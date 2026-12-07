//! Streaming rational resampler to the fingerprint rate (02 §3 step 2).
//!
//! Behavioural requirements (02 §3): passband flat to ≈ 4.8 kHz (±0.5 dB) and ≥ 80 dB
//! attenuation above the target Nyquist. Implementation: a zero-phase Kaiser-windowed-sinc FIR
//! evaluated per output sample from a precomputed table of `L` phases (`L/M = dst/src`).
//! Zero phase means no group delay, so frame positions are preserved.
//! The design (85 dB Kaiser) was checked numerically: passband ±0.001 dB, stopband ≈ -86 dB
//! just above 5.5 kHz and much better further away (see `docs/DECISIONS_LOG.md`, R-01).

use std::f64::consts::PI;

use crate::error::{ApiError, ErrorCode, Result};

const STOPBAND_DB: f64 = 85.0;
const PASS_EDGE_HZ: f64 = 4_800.0;
const MIN_RATE: u32 = 4_000;
const MAX_RATE: u32 = 192_000;

pub struct Resampler {
    passthrough: bool,
    /// Up factor (dst / gcd) and down factor (src / gcd).
    l: u64,
    m: u64,
    /// `taps = 2 * half` coefficients per phase.
    half: i64,
    taps: usize,
    /// `l * taps` coefficients, phase-major.
    coefs: Vec<f32>,
    /// Input history; `buf[0]` has absolute input index `base`.
    buf: Vec<f32>,
    base: i64,
    next_out: u64,
    total_in: u64,
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// Modified Bessel function I0 (series).
fn bessel_i0(x: f64) -> f64 {
    let q = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..80 {
        term *= q / ((k * k) as f64);
        sum += term;
        if term < 1e-15 * sum {
            break;
        }
    }
    sum
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// Dot product with a fixed summation order (8 lanes) → deterministic and auto-vectorisable.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let ca = a.chunks_exact(8);
    let cb = b.chunks_exact(8);
    let (ra, rb) = (ca.remainder(), cb.remainder());
    let mut acc = [0.0f32; 8];
    for (x, y) in ca.zip(cb) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    let mut s: f32 = acc.iter().sum();
    for (x, y) in ra.iter().zip(rb) {
        s += x * y;
    }
    s
}

impl Resampler {
    pub fn new(src_rate: u32, dst_rate: u32) -> Result<Self> {
        let ok = |r: u32| (MIN_RATE..=MAX_RATE).contains(&r);
        if !ok(src_rate) || !ok(dst_rate) {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                format!("unsupported sample rate {src_rate} -> {dst_rate}"),
            ));
        }
        if src_rate == dst_rate {
            return Ok(Self {
                passthrough: true,
                l: 1,
                m: 1,
                half: 0,
                taps: 0,
                coefs: Vec::new(),
                buf: Vec::new(),
                base: 0,
                next_out: 0,
                total_in: 0,
            });
        }

        let g = gcd(src_rate as u64, dst_rate as u64);
        let l = dst_rate as u64 / g;
        let m = src_rate as u64 / g;

        // Filter design in the source-rate domain.
        let src = src_rate as f64;
        let stop_edge = (src_rate.min(dst_rate) as f64) / 2.0;
        let pass_edge = PASS_EDGE_HZ.min(0.9 * stop_edge);
        let cutoff_hz = (pass_edge + stop_edge) / 2.0;
        let d_omega = 2.0 * PI * (stop_edge - pass_edge) / src;
        let n_est = ((STOPBAND_DB - 7.95) / (2.285 * d_omega)).ceil();
        let half = ((n_est / 2.0).ceil() as i64).max(8);
        let taps = (2 * half) as usize;
        let beta = 0.1102 * (STOPBAND_DB - 8.7);
        let i0_beta = bessel_i0(beta);
        let fc = cutoff_hz / src; // cycles per source sample

        let mut coefs = vec![0.0f32; l as usize * taps];
        let mut row = vec![0.0f64; taps];
        for phase in 0..l as usize {
            let frac = phase as f64 / l as f64;
            let mut sum = 0.0;
            for (j, c) in row.iter_mut().enumerate() {
                let t = (-half + 1 + j as i64) as f64 - frac;
                let x = t / half as f64;
                let w = if x.abs() < 1.0 {
                    bessel_i0(beta * (1.0 - x * x).sqrt()) / i0_beta
                } else {
                    0.0
                };
                *c = 2.0 * fc * sinc(2.0 * fc * t) * w;
                sum += *c;
            }
            // Exact unity gain at DC for every phase.
            for (j, c) in row.iter().enumerate() {
                coefs[phase * taps + j] = (c / sum) as f32;
            }
        }

        Ok(Self {
            passthrough: false,
            l,
            m,
            half,
            taps,
            coefs,
            buf: vec![0.0; (half - 1) as usize],
            base: -(half - 1),
            next_out: 0,
            total_in: 0,
        })
    }

    /// Feeds input samples; appends every output sample that is fully determined.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.passthrough {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        self.total_in += input.len() as u64;
        self.produce(out, false);
    }

    /// Flushes the tail (zero-padded). The total output count is `ceil(total_in * L / M)`.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.passthrough {
            return;
        }
        let padded = self.buf.len() + self.half as usize;
        self.buf.resize(padded, 0.0);
        self.produce(out, true);
    }

    /// Back to the initial state (same filter, no history).
    pub fn reset(&mut self) {
        if self.passthrough {
            return;
        }
        self.buf.clear();
        self.buf.resize((self.half - 1) as usize, 0.0);
        self.base = -(self.half - 1);
        self.next_out = 0;
        self.total_in = 0;
    }

    fn produce(&mut self, out: &mut Vec<f32>, flushing: bool) {
        loop {
            let num = self.next_out * self.m;
            let i0 = (num / self.l) as i64;
            let phase = (num % self.l) as usize;
            if flushing && i0 >= self.total_in as i64 {
                break;
            }
            let start = i0 - self.half + 1 - self.base;
            let end = start + self.taps as i64;
            if start < 0 || end > self.buf.len() as i64 {
                break;
            }
            let c = &self.coefs[phase * self.taps..(phase + 1) * self.taps];
            let x = &self.buf[start as usize..end as usize];
            out.push(dot(c, x));
            self.next_out += 1;
        }
        // Drop history that no later output needs.
        let next_i0 = ((self.next_out * self.m) / self.l) as i64;
        let drop = (next_i0 - self.half + 1 - self.base).max(0) as usize;
        let drop = drop.min(self.buf.len());
        if drop > 0 {
            self.buf.drain(..drop);
            self.base += drop as i64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f64, rate: u32, secs: f64) -> Vec<f32> {
        let n = (rate as f64 * secs) as usize;
        (0..n)
            .map(|i| (2.0 * PI * freq * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    fn run(src: u32, x: &[f32], chunk: usize) -> Vec<f32> {
        let mut r = Resampler::new(src, 11_025).unwrap();
        let mut out = Vec::new();
        for c in x.chunks(chunk) {
            r.push(c, &mut out);
        }
        r.finish(&mut out);
        out
    }

    fn level_db(y: &[f32]) -> f64 {
        let mid = &y[2000..y.len() - 2000];
        20.0 * (rms(mid) / (1.0 / 2f64.sqrt())).log10()
    }

    #[test]
    fn passband_is_flat_to_4800_hz() {
        for f in [200.0, 1000.0, 3000.0, 4800.0] {
            let y = run(44_100, &tone(f, 44_100, 1.5), 1000);
            assert!(level_db(&y).abs() < 0.5, "{f} Hz: {} dB", level_db(&y));
        }
    }

    #[test]
    fn stopband_is_at_least_80_db_down() {
        for f in [5_600.0, 8_000.0, 12_000.0, 20_000.0] {
            let y = run(44_100, &tone(f, 44_100, 1.5), 1000);
            assert!(level_db(&y) < -80.0, "{f} Hz: {} dB", level_db(&y));
        }
    }

    #[test]
    fn output_length_matches_ratio() {
        let y = run(44_100, &tone(440.0, 44_100, 1.0), 4410);
        assert_eq!(y.len(), 11_025);
        let y = run(48_000, &tone(440.0, 48_000, 1.0), 4800); // 147/640
        assert!((y.len() as i64 - 11_025).abs() <= 1, "{}", y.len());
        let y = run(8_000, &tone(440.0, 8_000, 1.0), 800); // upsampling 441/320
        assert!((y.len() as i64 - 11_025).abs() <= 1, "{}", y.len());
    }

    #[test]
    fn chunking_does_not_change_output() {
        let x = tone(700.0, 44_100, 0.7);
        assert_eq!(run(44_100, &x, 1000), run(44_100, &x, 333));
    }

    #[test]
    fn passthrough_when_rates_equal() {
        let x = tone(300.0, 11_025, 0.1);
        assert_eq!(run(11_025, &x, 100), x);
    }

    #[test]
    fn rejects_absurd_rates() {
        assert!(Resampler::new(100, 11_025).is_err());
        assert!(Resampler::new(44_100, 1_000_000).is_err());
    }

    #[test]
    fn reset_reproduces_the_same_output() {
        let x = tone(500.0, 44_100, 0.5);
        let mut r = Resampler::new(44_100, 11_025).unwrap();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        r.push(&x, &mut a);
        r.finish(&mut a);
        r.reset();
        r.push(&x, &mut b);
        r.finish(&mut b);
        assert_eq!(a, b);
    }
}
