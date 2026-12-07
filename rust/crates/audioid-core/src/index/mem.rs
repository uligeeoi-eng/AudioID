//! `MemIndex`: the whole index as one sorted `Vec<u64>` (02 §8.1, Stage 1).
//! Behaviourally identical to the file index (see the property test in `build.rs`).

use crate::error::{ApiError, ErrorCode, Result};
use crate::fp::blob::{entry_frame, entry_hash};
use crate::index::{lookup_sorted, make_index_entry, PostingSource, SlotInfo};
use crate::params::MAX_SLOTS;

/// One track as the index builder sees it. `entries` are blob entries `(h << 20) | t`.
#[derive(Clone, Debug)]
pub struct MemTrack {
    pub track_id: i64,
    pub group_id: i64,
    pub frames: u32,
    pub entries: Vec<u64>,
}

pub struct MemIndex {
    slots: Vec<SlotInfo>,
    entries: Vec<u64>,
}

impl MemIndex {
    /// Slots are assigned by ascending `track_id`, like the file index.
    pub fn build(mut tracks: Vec<MemTrack>) -> Result<Self> {
        if tracks.len() > MAX_SLOTS {
            return Err(ApiError::new(
                ErrorCode::Internal,
                format!("{} tracks exceed MAX_SLOTS", tracks.len()),
            ));
        }
        tracks.sort_by_key(|t| t.track_id);
        let total: usize = tracks.iter().map(|t| t.entries.len()).sum();
        let mut entries = Vec::with_capacity(total);
        let mut slots = Vec::with_capacity(tracks.len());
        for (slot, t) in tracks.iter().enumerate() {
            slots.push(SlotInfo {
                track_id: t.track_id,
                group_id: t.group_id,
                frames: t.frames,
            });
            for &e in &t.entries {
                entries.push(make_index_entry(entry_hash(e), slot as u16, entry_frame(e)));
            }
        }
        entries.sort_unstable();
        Ok(Self { slots, entries })
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

impl PostingSource for MemIndex {
    fn lookup(&self, h: u32, out: &mut Vec<(u16, u32)>) {
        lookup_sorted(&self.entries, h, out);
    }

    fn slot(&self, s: u16) -> Option<SlotInfo> {
        self.slots.get(s as usize).copied()
    }

    fn slot_count(&self) -> usize {
        self.slots.len()
    }

    fn entry_count(&self) -> u64 {
        self.entries.len() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fp::blob::make_entry;

    fn track(id: i64, group: i64, pairs: &[(u32, u32)]) -> MemTrack {
        MemTrack {
            track_id: id,
            group_id: group,
            frames: 1000,
            entries: pairs.iter().map(|&(h, t)| make_entry(h, t)).collect(),
        }
    }

    #[test]
    fn slots_follow_ascending_track_id() {
        let idx = MemIndex::build(vec![
            track(30, 0, &[(1, 1)]),
            track(10, 0, &[(1, 2)]),
            track(20, 5, &[(1, 3)]),
        ])
        .unwrap();
        assert_eq!(idx.slot_count(), 3);
        assert_eq!(idx.slot(0).unwrap().track_id, 10);
        assert_eq!(idx.slot(1).unwrap().group_id, 5);
        assert_eq!(idx.slot(2).unwrap().track_id, 30);
        assert!(idx.slot(3).is_none());
        let mut out = Vec::new();
        idx.lookup(1, &mut out);
        assert_eq!(out, vec![(0, 2), (1, 3), (2, 1)]);
    }

    #[test]
    fn lookup_misses_are_empty() {
        let idx = MemIndex::build(vec![track(1, 0, &[(100, 5)])]).unwrap();
        let mut out = Vec::new();
        idx.lookup(101, &mut out);
        assert!(out.is_empty());
        assert_eq!(idx.entry_count(), 1);
    }

    #[test]
    fn empty_input_gives_empty_index() {
        let idx = MemIndex::build(Vec::new()).unwrap();
        assert!(idx.is_empty());
        let mut out = Vec::new();
        idx.lookup(0, &mut out);
        assert!(out.is_empty());
    }
}
