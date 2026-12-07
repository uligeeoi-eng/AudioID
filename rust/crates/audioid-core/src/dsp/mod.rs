//! DSP chain (02 §3–§5): resample → DC-block → STFT → whitening → gate → peaks → pair hashes.
//! The same code is used for DB compilation and for microphone queries (invariant #1).

pub mod frontend;
pub mod pairing;
pub mod peaks;
pub mod resample;

/// One fingerprint hash: 24-bit `h` and the anchor frame `t` (02 §5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hash {
    pub h: u32,
    pub t: u32,
}

/// A spectral peak (02 §4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    pub t: u32,
    pub f: u16,
    pub mag: f32,
}
