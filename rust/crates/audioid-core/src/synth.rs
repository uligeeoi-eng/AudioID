//! Deterministic synthetic "music" for tests and the CI corpus (02 §17 `synth-corpus`).
//! Not real music: harmonic notes on a pentatonic scale, a pad, kick and hi-hat, so that the
//! spectrum has stable peaks and rhythm. Distinct seeds give acoustically distinct tracks
//! (different key, tempo and note sequence).

use std::f64::consts::PI;

/// Tiny deterministic PRNG (SplitMix64). No external dependency, stable across platforms.
#[derive(Clone, Debug)]
pub struct Lcg(u64);

impl Lcg {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Uniform in `[0, 1)`.
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Uniform integer in `[0, n)`; `n == 0` returns 0.
    pub fn below(&mut self, n: u32) -> u32 {
        if n == 0 {
            0
        } else {
            self.next_u32() % n
        }
    }

    /// Standard normal (Box–Muller).
    pub fn gauss(&mut self) -> f32 {
        let u1 = (self.next_f32() as f64).max(1e-12);
        let u2 = self.next_f32() as f64;
        ((-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()) as f32
    }
}

fn midi_hz(m: f64) -> f64 {
    440.0 * 2f64.powf((m - 69.0) / 12.0)
}

/// Adds a decaying harmonic note into `out`.
fn add_note(out: &mut [f32], rate: f64, start: usize, len: usize, hz: f64, amp: f32) {
    let end = (start + len).min(out.len());
    let decay = 3.0 / (len as f64 / rate).max(0.05);
    for (k, slot) in out.iter_mut().enumerate().take(end).skip(start) {
        let t = (k - start) as f64 / rate;
        let attack = (t / 0.01).min(1.0);
        let env = attack * (-decay * t).exp();
        let mut s = 0.0;
        for h in 1..=4 {
            let f = hz * h as f64;
            if f < rate / 2.0 * 0.9 {
                s += (2.0 * PI * f * t).sin() / h as f64;
            }
        }
        *slot += amp * (env * s) as f32;
    }
}

/// Mono signal in roughly `[-0.8, 0.8]`.
pub fn synth_track(seed: u64, seconds: f32, rate: u32) -> Vec<f32> {
    let mut rng = Lcg::new(seed);
    let n = (seconds * rate as f32) as usize;
    let rate_f = rate as f64;
    let mut out = vec![0.0f32; n];

    let bpm = 70.0 + rng.below(80) as f64;
    let beat = (60.0 / bpm * rate_f) as usize;
    let root = 40.0 + rng.below(20) as f64;
    const SCALE: [f64; 5] = [0.0, 3.0, 5.0, 7.0, 10.0];
    let note_hz = |rng: &mut Lcg, octave: u32| {
        let step = SCALE[rng.below(5) as usize] + 12.0 * octave as f64;
        midi_hz(root + 12.0 + step)
    };

    let half = (beat / 2).max(1);
    let mut pos = 0usize;
    let mut i = 0u32;
    while pos < n {
        // Melody: a note on most half-beats.
        if rng.below(10) < 7 {
            let octave = 1 + rng.below(2);
            let hz = note_hz(&mut rng, octave);
            let note_len = half * (1 + rng.below(2) as usize);
            add_note(&mut out, rate_f, pos, note_len, hz, 0.25);
        }
        // Bass + pad change every 4 beats.
        if i.is_multiple_of(8) {
            let bass = midi_hz(root - 12.0 + SCALE[rng.below(5) as usize]);
            add_note(&mut out, rate_f, pos, beat * 4, bass, 0.3);
            for _ in 0..3 {
                let hz = note_hz(&mut rng, 1);
                add_note(&mut out, rate_f, pos, beat * 4, hz, 0.08);
            }
        }
        // Kick on every beat, hi-hat on off-beats.
        if i.is_multiple_of(2) {
            let len = (rate_f * 0.12) as usize;
            for k in 0..len.min(n.saturating_sub(pos)) {
                let t = k as f64 / rate_f;
                let f = 50.0 + 100.0 * (-t * 30.0).exp();
                out[pos + k] += 0.4 * ((2.0 * PI * f * t).sin() * (-t * 25.0).exp()) as f32;
            }
        } else {
            let len = (rate_f * 0.05) as usize;
            for k in 0..len.min(n.saturating_sub(pos)) {
                let t = k as f64 / rate_f;
                out[pos + k] += 0.08 * rng.gauss() * (-t * 80.0).exp() as f32;
            }
        }
        pos += half;
        i += 1;
    }

    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    for v in out.iter_mut() {
        *v *= 0.8 / peak;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prng_is_deterministic_and_uniform_enough() {
        let (mut a, mut b) = (Lcg::new(1), Lcg::new(1));
        assert_eq!(a.next_u64(), b.next_u64());
        let mut c = Lcg::new(2);
        assert_ne!(Lcg::new(1).next_u64(), c.next_u64());
        let mean: f32 = (0..10_000).map(|_| a.next_f32()).sum::<f32>() / 10_000.0;
        assert!((mean - 0.5).abs() < 0.02, "{mean}");
        assert!((0..1000).all(|_| a.below(7) < 7));
    }

    #[test]
    fn gauss_has_unit_variance() {
        let mut r = Lcg::new(5);
        let v: Vec<f32> = (0..20_000).map(|_| r.gauss()).collect();
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / v.len() as f32;
        assert!(
            mean.abs() < 0.05 && (var - 1.0).abs() < 0.08,
            "{mean} {var}"
        );
    }

    #[test]
    fn synth_is_deterministic_bounded_and_distinct() {
        let a = synth_track(1, 5.0, 11_025);
        assert_eq!(a, synth_track(1, 5.0, 11_025));
        assert_ne!(a, synth_track(2, 5.0, 11_025));
        assert_eq!(a.len(), 5 * 11_025);
        let peak = a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((0.79..=0.81).contains(&peak), "{peak}");
    }
}
