//! Pairing of peaks into hashes (02 §5.1–§5.2).
//!
//! Anchor `a` is paired with the `fan_out` strongest peaks `b` of its target zone:
//! `dt = t_b - t_a ∈ [ZONE_DT_MIN, ZONE_DT_MAX]`, `|f_b - f_a| <= ZONE_DF`.
//! `hash24 = (f_a << 15) | (f_b << 6) | dt`, stored as `Hash { h, t: t_a }`.
//! An anchor is processed once the stream has reached `t_a + ZONE_DT_MAX + PEAK_NB_T`
//! (delay ≈ 1.74 s); the tail is flushed by `flush()`.

use std::collections::VecDeque;

use crate::dsp::{Hash, Peak};
use crate::params::{PEAK_NB_T, ZONE_DF, ZONE_DT_MAX, ZONE_DT_MIN};

pub struct Pairer {
    fan_out: usize,
    /// Peaks in non-decreasing `t` order; the front is the next anchor.
    peaks: VecDeque<Peak>,
    /// `(mag, dt, f_b)` of the targets of the current anchor.
    scratch: Vec<(f32, u32, u16)>,
}

/// `hash24` layout (02 §5.2).
pub fn pack_hash(f_a: u16, f_b: u16, dt: u32) -> u32 {
    ((f_a as u32) << 15) | ((f_b as u32) << 6) | dt
}

/// Inverse of [`pack_hash`]: `(f_a, f_b, dt)`.
pub fn unpack_hash(h: u32) -> (u16, u16, u32) {
    (
        ((h >> 15) & 0x1FF) as u16,
        ((h >> 6) & 0x1FF) as u16,
        h & 0x3F,
    )
}

impl Pairer {
    pub fn new(fan_out: usize) -> Self {
        Self {
            fan_out,
            peaks: VecDeque::new(),
            scratch: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.peaks.clear();
        self.scratch.clear();
    }

    /// New peaks must arrive in non-decreasing `t` order (the detector guarantees it).
    pub fn add(&mut self, peaks: &[Peak]) {
        self.peaks.extend(peaks.iter().copied());
    }

    /// Emits hashes of all anchors that are ready at stream position `newest_frame`.
    pub fn drain_ready(&mut self, newest_frame: u64, out: &mut Vec<Hash>) {
        let lag = (ZONE_DT_MAX + PEAK_NB_T as u32) as u64;
        while let Some(a) = self.peaks.front() {
            if a.t as u64 + lag > newest_frame {
                break;
            }
            self.pair_front(out);
        }
    }

    /// End of stream: every remaining anchor is paired with what is available.
    pub fn flush(&mut self, out: &mut Vec<Hash>) {
        while !self.peaks.is_empty() {
            self.pair_front(out);
        }
    }

    fn pair_front(&mut self, out: &mut Vec<Hash>) {
        let Some(a) = self.peaks.pop_front() else {
            return;
        };
        self.scratch.clear();
        for b in self.peaks.iter() {
            let dt = b.t.saturating_sub(a.t);
            if dt > ZONE_DT_MAX {
                break; // peaks are time-ordered
            }
            if dt < ZONE_DT_MIN {
                continue;
            }
            if (b.f as i32 - a.f as i32).abs() > ZONE_DF {
                continue;
            }
            self.scratch.push((b.mag, dt, b.f));
        }
        // Strongest first; ties: smaller dt, then smaller f_b.
        self.scratch
            .sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        for &(_, dt, f_b) in self.scratch.iter().take(self.fan_out) {
            out.push(Hash {
                h: pack_hash(a.f, f_b, dt),
                t: a.t,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pk(t: u32, f: u16, mag: f32) -> Peak {
        Peak { t, f, mag }
    }

    #[test]
    fn pack_unpack_roundtrip() {
        for (fa, fb, dt) in [
            (0u16, 0u16, 3u32),
            (511, 511, 63),
            (12, 480, 3),
            (300, 17, 40),
        ] {
            let h = pack_hash(fa, fb, dt);
            assert!(h < (1 << 24));
            assert_eq!(unpack_hash(h), (fa, fb, dt));
        }
    }

    #[test]
    fn takes_strongest_targets_inside_the_zone() {
        let mut p = Pairer::new(2);
        p.add(&[
            pk(10, 100, 9.0),
            pk(11, 105, 50.0), // dt 1 < ZONE_DT_MIN → not a target
            pk(14, 110, 12.0), // dt 4
            pk(20, 120, 30.0), // dt 10, strongest
            pk(30, 130, 20.0), // dt 20
            pk(40, 400, 99.0), // |df| > 100 → not a target
            pk(80, 105, 99.0), // dt 70 > ZONE_DT_MAX → not a target
        ]);
        let mut out = Vec::new();
        p.pair_front(&mut out);
        assert_eq!(
            out,
            vec![
                Hash {
                    h: pack_hash(100, 120, 10),
                    t: 10
                },
                Hash {
                    h: pack_hash(100, 130, 20),
                    t: 10
                },
            ]
        );
    }

    #[test]
    fn equal_strength_prefers_smaller_dt_then_smaller_f() {
        let mut p = Pairer::new(1);
        p.add(&[pk(0, 100, 1.0), pk(4, 140, 10.0), pk(5, 150, 10.0)]);
        let mut out = Vec::new();
        p.pair_front(&mut out);
        assert_eq!(
            out,
            vec![Hash {
                h: pack_hash(100, 140, 4),
                t: 0
            }]
        );
    }

    #[test]
    fn anchors_wait_for_the_stream_to_catch_up() {
        let mut p = Pairer::new(3);
        p.add(&[pk(0, 100, 10.0), pk(10, 110, 10.0)]);
        let mut out = Vec::new();
        p.drain_ready(74, &mut out); // 0 + 63 + 12 = 75 is the first ready frame
        assert!(out.is_empty());
        p.drain_ready(75, &mut out);
        assert_eq!(out.len(), 1); // anchor t=0 → target t=10
        p.flush(&mut out);
        assert_eq!(out.len(), 1); // last anchor has no targets
        assert!(p.peaks.is_empty());
    }

    #[test]
    fn fan_out_limits_hash_count() {
        let mut p = Pairer::new(3);
        let mut v = vec![pk(0, 200, 5.0)];
        for i in 0..10 {
            v.push(pk(5 + i, 210 + i as u16, 10.0 + i as f32));
        }
        p.add(&v);
        let mut out = Vec::new();
        p.pair_front(&mut out);
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|h| h.t == 0));
    }
}
