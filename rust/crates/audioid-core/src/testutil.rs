//! Shared fixtures for unit tests: synthetic "recordings" at the microphone rate and their
//! fingerprints. Real fingerprint code is used everywhere, nothing is mocked.

use crate::dsp::Hash;
use crate::fp::blob::encode_entries;
use crate::fp::{Fingerprinter, FpConfig, FpMode};
use crate::index::mem::MemTrack;
use crate::params::MIC_RATE;
use crate::synth::synth_track;

pub fn mic_signal(seed: u64, secs: f32) -> Vec<f32> {
    synth_track(seed, secs, MIC_RATE)
}

fn fingerprint(x: &[f32], mode: FpMode) -> (Vec<Hash>, u32) {
    let mut fp = Fingerprinter::new(FpConfig {
        src_rate: MIC_RATE,
        mode,
        energy_gate: true,
        robust: false,
    })
    .unwrap();
    let mut out = Vec::new();
    for c in x.chunks(4410) {
        fp.push(c, &mut out);
    }
    fp.finish(&mut out);
    (out, fp.frames() as u32)
}

/// A library track made from `x` (Db mode, exactly what compilation stores).
pub fn mem_track(track_id: i64, group_id: i64, x: &[f32]) -> MemTrack {
    let (hashes, frames) = fingerprint(x, FpMode::Db);
    MemTrack {
        track_id,
        group_id,
        frames,
        entries: encode_entries(&hashes).unwrap(),
    }
}

/// Query-mode hashes of a whole clip and the frame counter after it.
pub fn query_hashes(x: &[f32]) -> (Vec<Hash>, u32) {
    fingerprint(x, FpMode::Query)
}
