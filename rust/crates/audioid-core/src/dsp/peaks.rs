//! Peak picking (02 §4).
//!
//! `(t, f)` is a peak iff `BIN_LO <= f <= BIN_HI`, `W[t][f] >= PEAK_FLOOR_DB` and `W[t][f]` is
//! `>=` every value in the window `|t'-t| <= PEAK_NB_T`, `|f'-f| <= PEAK_NB_F`. On equal values
//! the lexicographically smaller `(t', f')` wins, so a plateau yields exactly one peak.
//! Implementation: separable max filter (frequency per frame once, then time per candidate row),
//! O(bins × window) instead of O(window²). Stream delay: `PEAK_NB_T` frames.
//! The neighbourhood and the floor are per detector: robust microphone queries use smaller ones.

use crate::dsp::Peak;
use crate::params::{BIN_HI, BIN_LO, N_BINS, PEAK_FLOOR_DB, PEAK_NB_F, PEAK_NB_T};

pub struct PeakDetector {
    nb_f: usize,
    nb_t: usize,
    floor_db: f32,
    /// Frames kept in the ring: `2*nb_t + 1`.
    rows: usize,
    /// `rows` whitened rows.
    ring: Vec<f32>,
    /// For each ring row, the max over `|f'-f| <= NB_F` (valid for `BIN_LO..=BIN_HI`).
    fmax: Vec<f32>,
    silent: Vec<bool>,
    /// Frame index of the next incoming frame.
    next_t: u64,
}

impl Default for PeakDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl PeakDetector {
    pub fn new() -> Self {
        Self::with_params(PEAK_NB_F, PEAK_NB_T, PEAK_FLOOR_DB)
    }

    /// A detector with its own neighbourhood (`nb_f` bins, `nb_t` frames each way) and floor.
    pub fn with_params(nb_f: usize, nb_t: usize, floor_db: f32) -> Self {
        let rows = 2 * nb_t + 1;
        Self {
            nb_f,
            nb_t,
            floor_db,
            rows,
            ring: vec![f32::NEG_INFINITY; rows * N_BINS],
            fmax: vec![f32::NEG_INFINITY; rows * N_BINS],
            silent: vec![true; rows],
            next_t: 0,
        }
    }

    pub fn reset(&mut self) {
        self.next_t = 0; // stale ring contents are never read: only frames < next_t are used
    }

    /// Adds the next whitened frame (`N_BINS` values) and appends peaks of the frame that
    /// is now `nb_t` frames old.
    pub fn push_frame(&mut self, w: &[f32], out: &mut Vec<Peak>) {
        if w.len() < N_BINS {
            return;
        }
        let k = self.next_t;
        let slot = (k % self.rows as u64) as usize;
        let base = slot * N_BINS;

        self.ring[base..base + N_BINS].copy_from_slice(&w[..N_BINS]);
        let silent = w[..N_BINS].iter().all(|v| *v == f32::NEG_INFINITY);
        self.silent[slot] = silent;

        for f in BIN_LO..=BIN_HI {
            self.fmax[base + f] = if silent {
                f32::NEG_INFINITY
            } else {
                let lo = f.saturating_sub(self.nb_f);
                let hi = (f + self.nb_f).min(N_BINS - 1);
                let mut m = f32::NEG_INFINITY;
                for &v in &self.ring[base + lo..=base + hi] {
                    if v > m {
                        m = v;
                    }
                }
                m
            };
        }

        self.next_t += 1;
        if k >= self.nb_t as u64 {
            self.eval_center(k - self.nb_t as u64, out);
        }
    }

    /// End of stream: evaluates the last `nb_t` centres (missing future frames count as `-inf`).
    pub fn flush(&mut self, out: &mut Vec<Peak>) {
        let first = self.next_t.saturating_sub(self.nb_t as u64);
        for c in first..self.next_t {
            self.eval_center(c, out);
        }
    }

    fn eval_center(&self, c: u64, out: &mut Vec<Peak>) {
        let slot_c = (c % self.rows as u64) as usize;
        if self.silent[slot_c] {
            return;
        }
        let t_lo = c.saturating_sub(self.nb_t as u64);
        let t_hi = (c + self.nb_t as u64).min(self.next_t.saturating_sub(1));

        let center = &self.ring[slot_c * N_BINS..][..N_BINS];
        let fmax_c = &self.fmax[slot_c * N_BINS..][..N_BINS];
        for f in BIN_LO..=BIN_HI {
            let v = center[f];
            // Candidates first (R3): `fmax_c[f]` already includes `v`, so `v < fmax_c[f]` means a
            // stronger cell in the same frame's window. Only the few bins that survive both cheap
            // tests are compared with the other frames of the window.
            if v < self.floor_db || v < fmax_c[f] {
                continue;
            }
            let beaten = (t_lo..=t_hi)
                .filter(|&t| t != c)
                .any(|t| self.fmax[(t % self.rows as u64) as usize * N_BINS + f] > v);
            if beaten || self.has_smaller_equal(c, f, v, t_lo) {
                continue;
            }
            out.push(Peak {
                t: c as u32,
                f: f as u16,
                mag: v,
            });
        }
    }

    /// Is there a cell with the same value and a lexicographically smaller `(t', f')` in the window?
    fn has_smaller_equal(&self, c: u64, f: usize, v: f32, t_lo: u64) -> bool {
        let f_lo = f.saturating_sub(self.nb_f);
        let f_hi = (f + self.nb_f).min(N_BINS - 1);
        for t in t_lo..=c {
            let row = &self.ring[(t % self.rows as u64) as usize * N_BINS..][..N_BINS];
            // Same frame: only smaller `f'`; earlier frames: the whole window.
            let f_end = if t == c { f } else { f_hi + 1 };
            if row[f_lo..f_end.max(f_lo)].contains(&v) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const BG: f32 = 0.0;

    fn run(frames: &[Vec<f32>]) -> Vec<Peak> {
        let mut d = PeakDetector::new();
        let mut out = Vec::new();
        for fr in frames {
            d.push_frame(fr, &mut out);
        }
        d.flush(&mut out);
        out
    }

    fn found(mut d: PeakDetector, frames: &[Vec<f32>]) -> Vec<(u32, u16)> {
        let mut out = Vec::new();
        for fr in frames {
            d.push_frame(fr, &mut out);
        }
        d.flush(&mut out);
        out.iter().map(|p| (p.t, p.f)).collect()
    }

    #[test]
    fn a_smaller_frequency_neighbourhood_keeps_a_closer_peak() {
        let mut frames = blank(60);
        frames[30][100] = 30.0;
        frames[30][112] = 20.0; // 12 bins away
        assert_eq!(
            found(PeakDetector::with_params(15, 12, 8.0), &frames),
            [(30, 100)]
        );
        assert_eq!(
            found(PeakDetector::with_params(10, 12, 8.0), &frames),
            [(30, 100), (30, 112)]
        );
    }

    #[test]
    fn a_smaller_time_neighbourhood_keeps_a_closer_peak() {
        let mut frames = blank(70);
        frames[30][100] = 30.0;
        frames[40][100] = 20.0; // 10 frames later
        assert_eq!(
            found(PeakDetector::with_params(15, 12, 8.0), &frames),
            [(30, 100)]
        );
        assert_eq!(
            found(PeakDetector::with_params(15, 8, 8.0), &frames),
            [(30, 100), (40, 100)]
        );
    }

    #[test]
    fn a_lower_floor_keeps_a_weaker_peak() {
        let mut frames = blank(60);
        frames[30][100] = 7.0;
        assert_eq!(found(PeakDetector::with_params(15, 12, 8.0), &frames), []);
        assert_eq!(
            found(PeakDetector::with_params(15, 12, 6.0), &frames),
            [(30, 100)]
        );
    }

    fn blank(n: usize) -> Vec<Vec<f32>> {
        vec![vec![BG; N_BINS]; n]
    }

    #[test]
    fn isolated_spikes_are_found_exactly() {
        let mut frames = blank(120);
        // far apart in both directions (> NB_T frames, > NB_F bins)
        let spikes = [
            (20usize, 100usize),
            (50, 200),
            (80, 300),
            (110, 400),
            (35, 30),
        ];
        for &(t, f) in &spikes {
            frames[t][f] = 20.0 + (t + f) as f32 * 0.001;
        }
        let peaks = run(&frames);
        let mut got: Vec<(u32, u16)> = peaks.iter().map(|p| (p.t, p.f)).collect();
        got.sort();
        let mut want: Vec<(u32, u16)> = spikes.iter().map(|&(t, f)| (t as u32, f as u16)).collect();
        want.sort();
        assert_eq!(got, want);
    }

    #[test]
    fn spike_in_the_last_frames_is_found_by_flush() {
        let mut frames = blank(40);
        frames[39][150] = 25.0; // newest frame: only flush() can evaluate it
        let peaks = run(&frames);
        assert_eq!(peaks.len(), 1);
        assert_eq!((peaks[0].t, peaks[0].f), (39, 150));
    }

    #[test]
    fn below_floor_and_out_of_band_values_are_ignored() {
        let mut frames = blank(60);
        frames[30][100] = PEAK_FLOOR_DB - 0.5; // too weak
        frames[30][BIN_LO - 1] = 40.0; // below the band
        frames[30][BIN_HI + 1] = 40.0; // above the band
        assert!(run(&frames).is_empty());
    }

    #[test]
    fn plateau_gives_one_peak_with_smallest_coordinates() {
        let mut frames = blank(60);
        #[allow(clippy::needless_range_loop)]
        for t in 28..=30 {
            for f in 100..=102 {
                frames[t][f] = 30.0;
            }
        }
        let peaks = run(&frames);
        assert_eq!(peaks.len(), 1);
        assert_eq!((peaks[0].t, peaks[0].f), (28, 100));
    }

    #[test]
    fn stronger_neighbour_suppresses_weaker_one() {
        let mut frames = blank(60);
        frames[30][100] = 30.0;
        frames[33][110] = 20.0; // inside the 25 x 31 window of the stronger one
        let peaks = run(&frames);
        assert_eq!(peaks.len(), 1);
        assert_eq!((peaks[0].t, peaks[0].f), (30, 100));
    }

    #[test]
    fn silent_frames_give_no_peaks() {
        let frames = vec![vec![f32::NEG_INFINITY; N_BINS]; 50];
        assert!(run(&frames).is_empty());
    }

    /// The detector as it was before the candidate-first check (R3): every bin of every window
    /// frame is max-ed first. Kept as the oracle for `peaks_match_reference_detector`.
    mod reference {
        use super::super::*;

        pub struct ReferenceDetector {
            nb_f: usize,
            nb_t: usize,
            floor_db: f32,
            rows: usize,
            ring: Vec<f32>,
            fmax: Vec<f32>,
            silent: Vec<bool>,
            next_t: u64,
        }

        impl ReferenceDetector {
            pub fn new(nb_f: usize, nb_t: usize, floor_db: f32) -> Self {
                let rows = 2 * nb_t + 1;
                Self {
                    nb_f,
                    nb_t,
                    floor_db,
                    rows,
                    ring: vec![f32::NEG_INFINITY; rows * N_BINS],
                    fmax: vec![f32::NEG_INFINITY; rows * N_BINS],
                    silent: vec![true; rows],
                    next_t: 0,
                }
            }

            pub fn push_frame(&mut self, w: &[f32], out: &mut Vec<Peak>) {
                let k = self.next_t;
                let slot = (k % self.rows as u64) as usize;
                let base = slot * N_BINS;
                self.ring[base..base + N_BINS].copy_from_slice(&w[..N_BINS]);
                let silent = w[..N_BINS].iter().all(|v| *v == f32::NEG_INFINITY);
                self.silent[slot] = silent;
                for f in BIN_LO..=BIN_HI {
                    self.fmax[base + f] = if silent {
                        f32::NEG_INFINITY
                    } else {
                        let lo = f.saturating_sub(self.nb_f);
                        let hi = (f + self.nb_f).min(N_BINS - 1);
                        let mut m = f32::NEG_INFINITY;
                        for &v in &self.ring[base + lo..=base + hi] {
                            if v > m {
                                m = v;
                            }
                        }
                        m
                    };
                }
                self.next_t += 1;
                if k >= self.nb_t as u64 {
                    self.eval_center(k - self.nb_t as u64, out);
                }
            }

            pub fn flush(&mut self, out: &mut Vec<Peak>) {
                let first = self.next_t.saturating_sub(self.nb_t as u64);
                for c in first..self.next_t {
                    self.eval_center(c, out);
                }
            }

            fn eval_center(&self, c: u64, out: &mut Vec<Peak>) {
                let slot_c = (c % self.rows as u64) as usize;
                if self.silent[slot_c] {
                    return;
                }
                let t_lo = c.saturating_sub(self.nb_t as u64);
                let t_hi = (c + self.nb_t as u64).min(self.next_t.saturating_sub(1));
                let mut tmax = [f32::NEG_INFINITY; N_BINS];
                for t in t_lo..=t_hi {
                    let row = &self.fmax[(t % self.rows as u64) as usize * N_BINS..][..N_BINS];
                    for f in BIN_LO..=BIN_HI {
                        if row[f] > tmax[f] {
                            tmax[f] = row[f];
                        }
                    }
                }
                let center = &self.ring[slot_c * N_BINS..][..N_BINS];
                for f in BIN_LO..=BIN_HI {
                    let v = center[f];
                    if v < self.floor_db || v < tmax[f] {
                        continue;
                    }
                    if self.has_smaller_equal(c, f, v, t_lo) {
                        continue;
                    }
                    out.push(Peak {
                        t: c as u32,
                        f: f as u16,
                        mag: v,
                    });
                }
            }

            fn has_smaller_equal(&self, c: u64, f: usize, v: f32, t_lo: u64) -> bool {
                let f_lo = f.saturating_sub(self.nb_f);
                let f_hi = (f + self.nb_f).min(N_BINS - 1);
                for t in t_lo..=c {
                    let row = &self.ring[(t % self.rows as u64) as usize * N_BINS..][..N_BINS];
                    let f_end = if t == c { f } else { f_hi + 1 };
                    if row[f_lo..f_end.max(f_lo)].contains(&v) {
                        return true;
                    }
                }
                false
            }
        }
    }

    fn cell() -> impl Strategy<Value = f32> {
        prop_oneof![
            20 => Just(0.0f32),
            3 => Just(PEAK_FLOOR_DB),
            3 => Just(PEAK_FLOOR_DB + 4.0),
            2 => Just(PEAK_FLOOR_DB - 0.01),
            1 => Just(f32::NEG_INFINITY),
            1 => 8.0f32..40.0,
        ]
    }

    /// Frames with plateaus, values on and just under the floor, `-inf` cells and silent frames.
    fn frames() -> impl Strategy<Value = Vec<Vec<f32>>> {
        (30usize..70).prop_flat_map(|n| {
            prop::collection::vec(
                prop_oneof![
                    1 => Just(vec![f32::NEG_INFINITY; N_BINS]),
                    6 => prop::collection::vec(cell(), N_BINS),
                ],
                n,
            )
        })
    }

    /// Quiet frames with a few bumps of equal height: ties across frames and bins decide which
    /// peak survives, which dense noise almost never produces.
    fn sparse_frames() -> impl Strategy<Value = Vec<Vec<f32>>> {
        (30usize..70).prop_flat_map(|n| {
            let bump = (
                0..n,
                BIN_LO - 2..BIN_HI + 3,
                prop_oneof![
                    Just(PEAK_FLOOR_DB),
                    Just(12.0f32),
                    Just(12.0f32),
                    Just(20.0f32)
                ],
            );
            prop::collection::vec(bump, 5..60).prop_map(move |bumps| {
                let mut fr = vec![vec![BG; N_BINS]; n];
                for (t, f, v) in bumps {
                    fr[t][f] = v;
                }
                fr
            })
        })
    }

    fn reference_peaks(fr: &[Vec<f32>]) -> Vec<Peak> {
        reference_peaks_with(fr, PEAK_NB_F, PEAK_NB_T, PEAK_FLOOR_DB)
    }

    fn reference_peaks_with(fr: &[Vec<f32>], nb_f: usize, nb_t: usize, floor: f32) -> Vec<Peak> {
        let mut want = Vec::new();
        let mut d = reference::ReferenceDetector::new(nb_f, nb_t, floor);
        for f in fr {
            d.push_frame(f, &mut want);
        }
        d.flush(&mut want);
        want
    }

    fn key(v: &[Peak]) -> Vec<(u32, u16, u32)> {
        v.iter().map(|p| (p.t, p.f, p.mag.to_bits())).collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn peaks_match_reference_detector(fr in frames()) {
            prop_assert_eq!(key(&run(&fr)), key(&reference_peaks(&fr)));
        }

        #[test]
        fn sparse_ties_match_reference_detector(fr in sparse_frames()) {
            prop_assert_eq!(key(&run(&fr)), key(&reference_peaks(&fr)));
        }

        #[test]
        fn other_neighbourhoods_match_reference_detector(
            fr in sparse_frames(),
            nb_f in 1usize..20,
            nb_t in 1usize..15,
        ) {
            let mut got = Vec::new();
            let mut d = PeakDetector::with_params(nb_f, nb_t, 6.0);
            for f in &fr {
                d.push_frame(f, &mut got);
            }
            d.flush(&mut got);
            prop_assert_eq!(key(&got), key(&reference_peaks_with(&fr, nb_f, nb_t, 6.0)));
        }
    }

    #[test]
    fn reset_allows_reuse_without_leaks_from_old_data() {
        let mut d = PeakDetector::new();
        let mut out = Vec::new();
        let mut loud = vec![BG; N_BINS];
        loud[200] = 50.0;
        for _ in 0..30 {
            d.push_frame(&loud, &mut out);
        }
        d.flush(&mut out);
        d.reset();
        out.clear();
        for fr in blank(40) {
            d.push_frame(&fr, &mut out);
        }
        d.flush(&mut out);
        assert!(out.is_empty());
    }
}
