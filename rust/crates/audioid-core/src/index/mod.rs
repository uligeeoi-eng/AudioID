//! Search index (02 §7, §8.1).
//!
//! Two implementations of [`PostingSource`] with identical behaviour (property-tested):
//! * [`mem::MemIndex`] — sorted `Vec<u64>` in RAM (CLI `eval`, tests, calibration);
//! * [`format::IndexFile`] over [`mmap::MappedFile`] — the immutable index file (`index-<rev>.aiix`).
//!
//! Index entry (60 bits): `(h24 << 36) | (slot16 << 20) | frame20`. Slots are positions of tracks
//! sorted by ascending `track_id`.

pub mod build;
pub mod format;
#[cfg(test)]
pub mod mem;
pub mod mmap;

use crate::params::MAX_POSTINGS;

/// What the matcher needs to know about a track slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotInfo {
    pub track_id: i64,
    /// Canonical track id of the acoustic-duplicate group, or 0 when the track is unique.
    pub group_id: i64,
    /// Length in frames (duration = `frames * HOP / SR_FP`).
    pub frames: u32,
}

impl SlotInfo {
    /// The id reported to the user: the group's canonical track, or the track itself (00 §9.4).
    pub fn canonical_id(&self) -> i64 {
        if self.group_id != 0 {
            self.group_id
        } else {
            self.track_id
        }
    }
}

pub trait PostingSource: Send + Sync {
    /// Appends `(slot, frame)` for every occurrence of hash `h`. A hash with more than
    /// `MAX_POSTINGS` occurrences is ignored (stop-list): nothing is appended.
    fn lookup(&self, h: u32, out: &mut Vec<(u16, u32)>);
    fn slot(&self, s: u16) -> Option<SlotInfo>;
    fn slot_count(&self) -> usize;
    fn entry_count(&self) -> u64;
}

#[inline]
pub fn make_index_entry(h24: u32, slot: u16, frame: u32) -> u64 {
    ((h24 as u64) << 36) | ((slot as u64) << 20) | (frame as u64 & 0xF_FFFF)
}

/// Lookup in a slice of index entries sorted ascending (the whole index or one bucket of it).
pub fn lookup_sorted(range: &[u64], h: u32, out: &mut Vec<(u16, u32)>) {
    let lo_key = (h as u64) << 36;
    let hi_key = (h as u64 + 1) << 36;
    let lo = range.partition_point(|&e| e < lo_key);
    let hi = lo + range[lo..].partition_point(|&e| e < hi_key);
    if hi - lo > MAX_POSTINGS {
        return;
    }
    for &e in &range[lo..hi] {
        out.push((((e >> 20) & 0xFFFF) as u16, (e & 0xF_FFFF) as u32));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_id_prefers_group() {
        let a = SlotInfo {
            track_id: 7,
            group_id: 0,
            frames: 1,
        };
        let b = SlotInfo {
            track_id: 9,
            group_id: 3,
            frames: 1,
        };
        assert_eq!((a.canonical_id(), b.canonical_id()), (7, 3));
    }

    #[test]
    fn lookup_sorted_finds_exact_hash_only() {
        let mut v = vec![
            make_index_entry(5, 1, 10),
            make_index_entry(5, 0, 99),
            make_index_entry(6, 2, 1),
            make_index_entry(4, 3, 7),
            make_index_entry(0xFF_FFFF, 65_535, 0xF_FFFF),
        ];
        v.sort_unstable();
        let mut out = Vec::new();
        lookup_sorted(&v, 5, &mut out);
        assert_eq!(out, vec![(0, 99), (1, 10)]);
        out.clear();
        lookup_sorted(&v, 0xFF_FFFF, &mut out);
        assert_eq!(out, vec![(65_535, 0xF_FFFF)]);
        out.clear();
        lookup_sorted(&v, 7, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn stop_list_hides_very_common_hashes() {
        let mut v: Vec<u64> = (0..=MAX_POSTINGS as u32)
            .map(|f| make_index_entry(9, 0, f))
            .collect();
        v.sort_unstable();
        let mut out = Vec::new();
        lookup_sorted(&v, 9, &mut out);
        assert!(out.is_empty(), "{} > MAX_POSTINGS must be dropped", v.len());
        // exactly MAX_POSTINGS is still returned
        v.pop();
        lookup_sorted(&v, 9, &mut out);
        assert_eq!(out.len(), MAX_POSTINGS);
    }
}
