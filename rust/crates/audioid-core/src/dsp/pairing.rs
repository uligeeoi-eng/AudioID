//! Pairing of peaks into hashes (02 §5.1–§5.2).
//!
//! Anchor `a` is paired with the `fan_out` strongest peaks `b` of its target zone:
//! `dt = t_b - t_a ∈ [ZONE_DT_MIN, ZONE_DT_MAX]`, `|f_b - f_a| <= ZONE_DF`.
//! `hash24 = (f_a << 15) | (f_b << 6) | dt`, stored as `Hash { h, t: t_a }`.
//! An anchor is processed once the stream has reached `t_a + ZONE_DT_MAX + PEAK_NB_T`
//! (delay ≈ 1.74 s); the tail is flushed by `flush()`.
//!
//! With [`Pairer::with_early_pass`] (microphone queries) each anchor is also paired once with the
//! short zone `dt <= max_dt`, as soon as that zone is complete. The later full pass does not repeat
//! those pairs. Hashes are then no longer emitted in `t` order.

use std::collections::VecDeque;

use crate::dsp::{Hash, Peak};
use crate::params::{PEAK_NB_T, ZONE_DF, ZONE_DT_MAX, ZONE_DT_MIN};

pub struct Pairer {
    fan_out: usize,
    /// Peaks in non-decreasing `t` order; the front is the next anchor.
    peaks: VecDeque<Peak>,
    /// `(max_dt, fan_out)` of the early pass.
    early: Option<(u32, usize)>,
    /// How many peaks at the front of `peaks` already had their early pass.
    early_done: usize,
    /// `(mag, dt, f_b)` of the targets of the current anchor.
    scratch: Vec<(f32, u32, u16)>,
}

/// `hash24` layout (02 §5.2).
pub fn pack_hash(f_a: u16, f_b: u16, dt: u32) -> u32 {
    ((f_a as u32) << 15) | ((f_b as u32) << 6) | dt
}

/// Inverse of [`pack_hash`]: `(f_a, f_b, dt)`.
#[cfg(test)]
pub fn unpack_hash(h: u32) -> (u16, u16, u32) {
    (
        ((h >> 15) & 0x1FF) as u16,
        ((h >> 6) & 0x1FF) as u16,
        h & 0x3F,
    )
}

/// Target order: strongest first; ties: smaller dt, then smaller f_b.
fn target_order(x: &(f32, u32, u16), y: &(f32, u32, u16)) -> std::cmp::Ordering {
    y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2))
}

/// Keeps only the `keep` strongest targets of `c`, in [`target_order`].
fn select_top(c: &mut Vec<(f32, u32, u16)>, keep: usize) {
    if keep == 0 {
        c.clear();
        return;
    }
    if c.len() > keep {
        // The `keep` smallest in `target_order` move to the front; only they get sorted.
        c.select_nth_unstable_by(keep - 1, target_order);
        c.truncate(keep);
    }
    c.sort_unstable_by(target_order);
}

impl Pairer {
    pub fn new(fan_out: usize) -> Self {
        Self {
            fan_out,
            peaks: VecDeque::new(),
            early: None,
            early_done: 0,
            scratch: Vec::new(),
        }
    }

    /// Adds the early pass: up to `fan_out` pairs per anchor with `dt <= max_dt`.
    pub fn with_early_pass(mut self, max_dt: u32, fan_out: usize) -> Self {
        self.early = Some((max_dt, fan_out));
        self
    }

    pub fn reset(&mut self) {
        self.peaks.clear();
        self.early_done = 0;
        self.scratch.clear();
    }

    /// New peaks must arrive in non-decreasing `t` order (the detector guarantees it).
    pub fn add(&mut self, peaks: &[Peak]) {
        self.peaks.extend(peaks.iter().copied());
    }

    /// Emits hashes of all anchors that are ready at stream position `newest_frame`.
    pub fn drain_ready(&mut self, newest_frame: u64, out: &mut Vec<Hash>) {
        self.pair_early(newest_frame, out);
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
        self.pair_early(u64::MAX, out);
        while !self.peaks.is_empty() {
            self.pair_front(out);
        }
    }

    fn pair_early(&mut self, newest_frame: u64, out: &mut Vec<Hash>) {
        let Some((max_dt, fan_out)) = self.early else {
            return;
        };
        let lag = (max_dt + PEAK_NB_T as u32) as u64;
        while let Some(&a) = self.peaks.get(self.early_done) {
            if (a.t as u64).saturating_add(lag) > newest_frame {
                break;
            }
            self.early_done += 1;
            self.rank_targets(a, self.early_done, max_dt, fan_out);
            for &(_, dt, f_b) in self.scratch.iter().take(fan_out) {
                out.push(Hash {
                    h: pack_hash(a.f, f_b, dt),
                    t: a.t,
                });
            }
        }
    }

    /// Fills `scratch` with the `keep` strongest targets of `a` among `peaks[from..]`, strongest first.
    fn rank_targets(&mut self, a: Peak, from: usize, max_dt: u32, keep: usize) {
        self.scratch.clear();
        for b in self.peaks.range(from..) {
            let dt = b.t.saturating_sub(a.t);
            if dt > max_dt {
                break; // peaks are time-ordered
            }
            if dt < ZONE_DT_MIN || (b.f as i32 - a.f as i32).abs() > ZONE_DF {
                continue;
            }
            self.scratch.push((b.mag, dt, b.f));
        }
        select_top(&mut self.scratch, keep);
    }

    fn pair_front(&mut self, out: &mut Vec<Hash>) {
        let Some(a) = self.peaks.pop_front() else {
            return;
        };
        // The early pass has already sent the strongest `sent` targets of the short zone.
        let (early_dt, mut sent) = match self.early {
            Some((dt, n)) if self.early_done > 0 => (dt, n),
            _ => (0, 0),
        };
        self.early_done = self.early_done.saturating_sub(1);
        self.rank_targets(a, 0, ZONE_DT_MAX, self.fan_out);
        for &(_, dt, f_b) in self.scratch.iter().take(self.fan_out) {
            if sent > 0 && dt <= early_dt {
                sent -= 1;
                continue;
            }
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
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Many equal magnitudes, small `dt` and `f`: ties decide the order.
        #[test]
        fn select_top_equals_full_sort(
            v in prop::collection::vec(
                (prop_oneof![Just(1.0f32), Just(2.0f32), Just(2.0f32), Just(3.5f32)], 0u32..6, 0u16..6),
                0..40,
            ),
            keep in 0usize..8,
        ) {
            let mut want = v.clone();
            want.sort_by(target_order);
            want.truncate(keep);
            let mut got = v;
            select_top(&mut got, keep);
            prop_assert_eq!(got, want);
        }
    }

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

    #[test]
    fn early_pass_emits_short_pairs_sooner_and_never_twice() {
        let mut p = Pairer::new(3).with_early_pass(24, 1);
        p.add(&[
            pk(0, 100, 1.0),
            pk(10, 101, 5.0), // short zone, strongest there
            pk(20, 102, 4.0), // short zone
            pk(50, 103, 9.0), // only in the full zone
        ]);
        let of_first = |v: &[Hash]| -> Vec<u32> {
            v.iter()
                .filter(|h| h.t == 0)
                .map(|h| unpack_hash(h.h).2)
                .collect()
        };
        let mut out = Vec::new();
        p.drain_ready(24 + PEAK_NB_T as u64 - 1, &mut out);
        assert!(of_first(&out).is_empty(), "short zone not complete yet");
        p.drain_ready(24 + PEAK_NB_T as u64, &mut out);
        assert_eq!(of_first(&out), vec![10]);
        p.drain_ready((ZONE_DT_MAX + PEAK_NB_T as u32) as u64, &mut out);
        assert_eq!(of_first(&out), vec![10, 50, 20]);
    }
}
