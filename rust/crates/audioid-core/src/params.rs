//! The single place for algorithm parameters (02 §2).
//!
//! Peak / matcher values are INITIAL: they are calibrated in Stage 1 (02 §5.6, §8.4) and then
//! frozen. After the freeze any change here means bumping `ALGO_VERSION`.

pub const ALGO_VERSION: u16 = 1;
pub const FP_BLOB_FORMAT: u16 = 1;
pub const INDEX_FORMAT: u16 = 1;

/// Fingerprint sample rate.
pub const SR_FP: u32 = 11_025;
/// Rate delivered by Kotlin (`AudioRecord`).
pub const MIC_RATE: u32 = 44_100;

pub const N_FFT: usize = 1024;
/// Frame hop: 256 / 11025 s ≈ 23.22 ms.
pub const HOP: usize = 256;
/// Bins 0..511 are kept (9-bit index).
pub const N_BINS: usize = 512;
pub const BIN_LO: usize = 12; // ≈ 129 Hz
pub const BIN_HI: usize = 480; // ≈ 5169 Hz
/// Whitening window = 2 * 20 + 1 bins.
pub const WHITEN_HALF: usize = 20;
pub const DC_BLOCK_R: f32 = 0.995;

pub const PEAK_NB_F: usize = 15;
pub const PEAK_NB_T: usize = 12;
pub const PEAK_FLOOR_DB: f32 = 8.0;

pub const ZONE_DT_MIN: u32 = 3;
pub const ZONE_DT_MAX: u32 = 63;
pub const ZONE_DF: i32 = 100;
pub const FAN_OUT_DB: usize = 3;
/// Microphone queries of a robust session (`listen.robust`). Library fingerprints never use these,
/// so they are not part of `ALGO_VERSION` (DECISIONS_LOG I-48).
pub const ROBUST_PEAK_NB_F: usize = 10;
pub const ROBUST_PEAK_NB_T: usize = 8;
/// Same as `PEAK_FLOOR_DB`: a lower floor changed nothing on the grid in `robust_grid.json`.
pub const ROBUST_PEAK_FLOOR_DB: f32 = 8.0;
pub const ROBUST_FAN_OUT_QUERY: usize = 12;
pub const ROBUST_FAN_OUT_EARLY: usize = 5;
pub const FAN_OUT_QUERY: usize = 6;
/// Query only: targets inside this short zone are looked up early, ≈ 0.84 s after the anchor
/// instead of ≈ 1.74 s. Database fingerprints do not use it.
pub const ZONE_DT_EARLY: u32 = 24;
pub const FAN_OUT_EARLY: usize = 3;

pub const GATE_DBFS: f32 = -65.0;

/// 20 frame bits in blob / index (≈ 6.76 h).
pub const MAX_FRAMES: u32 = (1 << 20) - 1;
pub const MAX_TRACK_S: f32 = 6.0 * 3600.0;
pub const MIN_TRACK_S: f32 = 5.0;
/// Fewer entries than this → `E_NO_FEATURES`.
pub const MIN_ENTRIES: usize = 50;
/// A hash with more occurrences than this is ignored at lookup (stop-list).
pub const MAX_POSTINGS: usize = 512;
pub const MAX_SLOTS: usize = 65_535;

pub const MIN_LISTEN_MS: u32 = 3000;

/// Frames → milliseconds (`frame * HOP / SR_FP`).
pub const fn frames_to_ms(frames: u64) -> u64 {
    frames * HOP as u64 * 1000 / SR_FP as u64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensitivity {
    Strict,
    Balanced,
    Sensitive,
    /// The user's own thresholds (`Custom`); see `ListenSettings::tuning`.
    Custom,
}

impl Sensitivity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Balanced => "balanced",
            Self::Sensitive => "sensitive",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "strict" => Some(Self::Strict),
            "balanced" => Some(Self::Balanced),
            "sensitive" => Some(Self::Sensitive),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// How often the matcher is evaluated, in ms of audio. 500 ms for every preset: a shorter interval
/// lets one borderline candidate confirm itself within a fraction of a second (more false matches
/// on the same thresholds), a longer one only delays the answer (calibration of 2026-12-19, I-49).
pub const fn eval_interval_ms(s: Sensitivity) -> u32 {
    match s {
        Sensitivity::Strict | Sensitivity::Balanced | Sensitivity::Sensitive => 500,
        // Placeholder: `Custom` takes its interval from `Custom::eval_ms`.
        Sensitivity::Custom => 500,
    }
}

/// One fingerprint frame (`HOP / SR_FP`) in ms: new hashes appear once per frame, so evaluating
/// more often than this cannot change the result.
pub const EVAL_MS_MIN: u32 = 23;
pub const EVAL_MS_MAX: u32 = 2000;

/// The user's own recognition tuning (`listen.custom.*`), applied when the sensitivity is `custom`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Custom {
    pub eval_ms: u32,
    pub preset: Preset,
}

impl Default for Custom {
    /// Starts from `balanced`.
    fn default() -> Self {
        Self {
            eval_ms: eval_interval_ms(Sensitivity::Balanced),
            preset: preset(Sensitivity::Balanced),
        }
    }
}

/// Matcher thresholds (02 §8.4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preset {
    pub min_votes: u32,
    pub ratio: f32,
    pub min_span_ms: u32,
    pub min_buckets: u32,
    pub confirmations: u32,
}

/// Initial presets. Calibration bounds (02 §8.4): `min_votes ∈ [8,40]`, `ratio ∈ [1.5,4.0]`,
/// `min_span_ms ∈ [1500,6000]`, `confirmations ∈ {1,2,3}`; for `balanced` and `strict`
/// `confirmations >= 2` ALWAYS.
///
/// `min_votes` and `ratio` decide which candidates can be false matches at all, so they stay as
/// calibrated for the false-match rate; `min_span_ms`, `min_buckets`, the confirmations and the
/// interval only set how soon a true candidate is accepted, and were tuned for speed with the same
/// candidates and no loss of recall (I-49).
///
/// I-50 searched all six numbers together for every mode under the rule "no more false candidates,
/// and none that last as long as the confirmation needs, than the previous preset". Only `strict`
/// gained: its `min_votes` 20 -> 16 (ratio 3.0 already blocks the false candidates between 16 and
/// 20 votes). `balanced` and `sensitive` are already at the optimum; lowering `balanced`
/// `min_votes` below 14 admits a false candidate on a 939-track library, so it stays.
pub const fn preset(s: Sensitivity) -> Preset {
    match s {
        Sensitivity::Strict => Preset {
            min_votes: 16,
            ratio: 3.0,
            min_span_ms: 2000,
            min_buckets: 3,
            confirmations: 3,
        },
        Sensitivity::Balanced => Preset {
            min_votes: 14,
            ratio: 2.5,
            min_span_ms: 2000,
            min_buckets: 3,
            confirmations: 2,
        },
        Sensitivity::Sensitive => Preset {
            min_votes: 10,
            ratio: 2.0,
            min_span_ms: 2000,
            min_buckets: 2,
            confirmations: 2,
        },
        // Placeholder: `Custom` takes its thresholds from `Custom::preset`.
        Sensitivity::Custom => Preset {
            min_votes: 14,
            ratio: 2.5,
            min_span_ms: 2000,
            min_buckets: 3,
            confirmations: 2,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_time() {
        // 43 frames ≈ 1 s
        assert_eq!(frames_to_ms(43), 998);
        assert_eq!(frames_to_ms(0), 0);
    }

    #[test]
    fn presets_respect_calibration_bounds() {
        for s in [
            Sensitivity::Strict,
            Sensitivity::Balanced,
            Sensitivity::Sensitive,
        ] {
            let p = preset(s);
            assert!((8..=40).contains(&p.min_votes));
            assert!((1.5..=4.0).contains(&p.ratio));
            assert!((1500..=6000).contains(&p.min_span_ms));
            assert!((1..=3).contains(&p.confirmations));
            if s != Sensitivity::Sensitive {
                assert!(p.confirmations >= 2);
            }
        }
    }

    #[test]
    fn hash_layout_fits_24_bits() {
        // f_a, f_b: 9 bits each; dt: 6 bits.
        const _: () = assert!(BIN_HI < 512);
        const _: () = assert!(ZONE_DT_MAX < 64);
        assert_eq!(9 + 9 + 6, 24);
    }
}
