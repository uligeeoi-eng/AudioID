//! Degradations applied to a clean recording to imitate "phone microphone in a room" (02 §17).
//! Order: speed → room impulse response → band limit → noise (SNR) → gain → clipping.

use std::f64::consts::PI;

use anyhow::{bail, Result};
use audioid_core::synth::Lcg;
use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Degrade {
    pub name: String,
    /// White (or pink) noise at this SNR relative to the signal RMS.
    pub snr_db: Option<f32>,
    pub pink: bool,
    pub gain_db: Option<f32>,
    /// `[low_hz, high_hz]` band-pass (4th order each side).
    pub band: Option<[f32; 2]>,
    /// Drive in dB before hard clipping at ±1.
    pub clip_db: Option<f32>,
    /// Playback speed factor, e.g. 1.02 = 2 % faster (and higher pitched).
    pub speed: Option<f32>,
    /// Path of a mono room impulse response (WAV).
    pub ir: Option<String>,
}

impl Degrade {
    pub fn clean() -> Self {
        Self {
            name: "clean".into(),
            ..Self::default()
        }
    }

    #[allow(dead_code)] // kept for the eval grid helpers
    pub fn is_clean(&self) -> bool {
        self.snr_db.is_none()
            && self.gain_db.is_none()
            && self.band.is_none()
            && self.clip_db.is_none()
            && self.speed.is_none()
            && self.ir.is_none()
    }
}

fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt() as f32
}

/// Linear-interpolated speed change.
fn change_speed(x: &[f32], speed: f32) -> Vec<f32> {
    let n = (x.len() as f32 / speed) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f32 * speed;
            let k = pos as usize;
            let frac = pos - k as f32;
            let a = x.get(k).copied().unwrap_or(0.0);
            let b = x.get(k + 1).copied().unwrap_or(a);
            a + (b - a) * frac
        })
        .collect()
}

struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn new(kind: char, fs: f64, f0: f64) -> Self {
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let w0 = 2.0 * PI * f0 / fs;
        let (cos_w, alpha) = (w0.cos(), w0.sin() / (2.0 * q));
        let (b0, b1, b2) = if kind == 'l' {
            ((1.0 - cos_w) / 2.0, 1.0 - cos_w, (1.0 - cos_w) / 2.0)
        } else {
            ((1.0 + cos_w) / 2.0, -(1.0 + cos_w), (1.0 + cos_w) / 2.0)
        };
        let a0 = 1.0 + alpha;
        Self {
            b: [b0 / a0, b1 / a0, b2 / a0],
            a: [-2.0 * cos_w / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y as f32
    }
}

fn band_pass(x: &mut [f32], rate: u32, lo: f32, hi: f32) {
    let fs = rate as f64;
    let mut stages = vec![
        Biquad::new('h', fs, lo as f64),
        Biquad::new('h', fs, lo as f64),
        Biquad::new('l', fs, (hi as f64).min(fs * 0.49)),
        Biquad::new('l', fs, (hi as f64).min(fs * 0.49)),
    ];
    for v in x.iter_mut() {
        *v = stages.iter_mut().fold(*v, |s, f| f.run(s));
    }
}

/// Paul Kellet's economy pink-noise filter.
fn noise(len: usize, pink: bool, rng: &mut Lcg) -> Vec<f32> {
    let mut b = [0.0f32; 7];
    (0..len)
        .map(|_| {
            let w = rng.gauss();
            if !pink {
                return w;
            }
            b[0] = 0.99886 * b[0] + w * 0.0555179;
            b[1] = 0.99332 * b[1] + w * 0.0750759;
            b[2] = 0.96900 * b[2] + w * 0.153852;
            b[3] = 0.86650 * b[3] + w * 0.3104856;
            b[4] = 0.55000 * b[4] + w * 0.5329522;
            b[5] = -0.7616 * b[5] - w * 0.0168980;
            let out = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
            b[6] = w * 0.115926;
            out
        })
        .collect()
}

/// `ir` is the already loaded impulse response at the same rate as `x` (if `spec.ir` is set).
pub fn apply(
    spec: &Degrade,
    x: &[f32],
    rate: u32,
    ir: Option<&[f32]>,
    rng: &mut Lcg,
) -> Result<Vec<f32>> {
    let mut y = match spec.speed {
        Some(s) if (s - 1.0).abs() > 1e-6 => {
            if !(0.5..=2.0).contains(&s) {
                bail!("speed {s} out of range 0.5..2.0");
            }
            change_speed(x, s)
        }
        _ => x.to_vec(),
    };

    if let Some(ir) = ir {
        let before = rms(&y);
        let mut c = convolve(&y, ir)?;
        c.truncate(y.len());
        let after = rms(&c);
        if after > 1e-9 {
            let k = before / after; // keep the level; the room changes colour, not loudness
            c.iter_mut().for_each(|v| *v *= k);
        }
        y = c;
    }

    if let Some([lo, hi]) = spec.band {
        band_pass(&mut y, rate, lo, hi);
    }

    if let Some(snr) = spec.snr_db {
        let target = rms(&y) / 10f32.powf(snr / 20.0);
        let mut n = noise(y.len(), spec.pink, rng);
        let cur = rms(&n).max(1e-12);
        let k = target / cur;
        for (v, nv) in y.iter_mut().zip(n.iter_mut()) {
            *v += *nv * k;
        }
    }

    if let Some(g) = spec.gain_db {
        let k = 10f32.powf(g / 20.0);
        y.iter_mut().for_each(|v| *v *= k);
    }

    if let Some(drive) = spec.clip_db {
        let k = 10f32.powf(drive / 20.0);
        y.iter_mut().for_each(|v| *v = (*v * k).clamp(-1.0, 1.0));
    }

    y.iter_mut().for_each(|v| *v = v.clamp(-1.0, 1.0));
    Ok(y)
}

/// Single-shot FFT convolution (a direct O(n·m) loop is far too slow for a 15 s clip with a
/// half-second impulse response). Output length is `a.len() + b.len() - 1`.
fn convolve(a: &[f32], b: &[f32]) -> Result<Vec<f32>> {
    if a.is_empty() || b.is_empty() {
        return Ok(Vec::new());
    }
    let n = (a.len() + b.len() - 1).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);

    let mut fa = fwd.make_input_vec();
    fa[..a.len()].copy_from_slice(a);
    let mut fb = fwd.make_input_vec();
    fb[..b.len()].copy_from_slice(b);
    let mut sa = fwd.make_output_vec();
    let mut sb = fwd.make_output_vec();
    fwd.process(&mut fa, &mut sa)?;
    fwd.process(&mut fb, &mut sb)?;
    for (x, y) in sa.iter_mut().zip(&sb) {
        *x *= *y;
    }
    let mut out = inv.make_output_vec();
    inv.process(&mut sa, &mut out)?;
    let scale = 1.0 / n as f32;
    out.truncate(a.len() + b.len() - 1);
    out.iter_mut().for_each(|v| *v *= scale);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(f: f64, rate: u32, secs: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize)
            .map(|i| (0.5 * (2.0 * PI * f * i as f64 / rate as f64).sin()) as f32)
            .collect()
    }

    #[test]
    fn clean_spec_is_identity() {
        let x = tone(440.0, 44_100, 0.2);
        let y = apply(&Degrade::clean(), &x, 44_100, None, &mut Lcg::new(1)).unwrap();
        assert_eq!(x, y);
        assert!(Degrade::clean().is_clean());
    }

    #[test]
    fn snr_is_met() {
        let x = tone(440.0, 44_100, 1.0);
        let d = Degrade {
            snr_db: Some(10.0),
            ..Degrade::clean()
        };
        let y = apply(&d, &x, 44_100, None, &mut Lcg::new(1)).unwrap();
        let noise: Vec<f32> = y.iter().zip(&x).map(|(a, b)| a - b).collect();
        let snr = 20.0 * (rms(&x) / rms(&noise)).log10();
        assert!((snr - 10.0).abs() < 0.3, "{snr}");
    }

    #[test]
    fn gain_and_clip_behave() {
        let x = tone(440.0, 44_100, 0.2);
        let g = apply(
            &Degrade {
                gain_db: Some(-20.0),
                ..Degrade::clean()
            },
            &x,
            44_100,
            None,
            &mut Lcg::new(1),
        )
        .unwrap();
        assert!((rms(&g) / rms(&x) - 0.1).abs() < 0.005);
        let c = apply(
            &Degrade {
                clip_db: Some(18.0),
                ..Degrade::clean()
            },
            &x,
            44_100,
            None,
            &mut Lcg::new(1),
        )
        .unwrap();
        assert!(c.iter().any(|v| v.abs() >= 1.0));
        assert!(c.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn band_pass_removes_out_of_band_tones() {
        let low = tone(50.0, 44_100, 1.0);
        let mid = tone(1000.0, 44_100, 1.0);
        let d = Degrade {
            band: Some([300.0, 4000.0]),
            ..Degrade::clean()
        };
        let yl = apply(&d, &low, 44_100, None, &mut Lcg::new(1)).unwrap();
        let ym = apply(&d, &mid, 44_100, None, &mut Lcg::new(1)).unwrap();
        assert!(rms(&yl) < 0.05 * rms(&low));
        assert!(rms(&ym) > 0.9 * rms(&mid));
    }

    #[test]
    fn speed_changes_length() {
        let x = tone(440.0, 44_100, 1.0);
        let y = apply(
            &Degrade {
                speed: Some(1.25),
                ..Degrade::clean()
            },
            &x,
            44_100,
            None,
            &mut Lcg::new(1),
        )
        .unwrap();
        assert_eq!(y.len(), 35_280);
        assert!(apply(
            &Degrade {
                speed: Some(9.0),
                ..Degrade::clean()
            },
            &x,
            44_100,
            None,
            &mut Lcg::new(1)
        )
        .is_err());
    }

    #[test]
    fn impulse_response_keeps_level_and_adds_echo() {
        let x = tone(440.0, 44_100, 0.5);
        let mut ir = vec![0.0f32; 4410];
        ir[0] = 1.0;
        ir[2205] = 0.5;
        let y = apply(
            &Degrade {
                name: "room".into(),
                ir: Some("x".into()),
                ..Degrade::clean()
            },
            &x,
            44_100,
            Some(&ir),
            &mut Lcg::new(1),
        )
        .unwrap();
        assert_eq!(y.len(), x.len());
        assert!((rms(&y) / rms(&x) - 1.0).abs() < 0.01);
        assert_ne!(x, y);
    }
}
