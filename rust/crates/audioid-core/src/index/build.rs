//! Index build (02 §7.3). The result is an immutable file; it is a cache that can always be rebuilt
//! from the blobs.
//!
//! Memory is bounded by partitioning on the top 4 bits of the 24-bit hash: pass `p` collects only
//! the entries of partition `p` from every blob (blobs are sorted, so each blob contributes one
//! contiguous run found by binary search), sorts them and appends them to the file. The
//! concatenation of the 16 sorted partitions is globally sorted, so peak RAM ≈ index size / 16.

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::error::{ApiError, ErrorCode, Result};
use crate::fp::blob::{self, entry_frame, entry_hash, BlobHeader};
use crate::index::format::{encode_header, encode_slots, layout, IndexHeader, N_BUCKETS};
use crate::index::mmap::MappedFile;
use crate::index::{make_index_entry, SlotInfo};
use crate::params::{ALGO_VERSION, MAX_SLOTS};
use crate::util::atomic_write;

const PARTITIONS: u64 = 16;

pub struct BuildTrack {
    pub track_id: i64,
    pub group_id: i64,
    pub blob_path: PathBuf,
}

#[derive(Debug)]
pub struct BuildResult {
    pub path: PathBuf,
    pub track_count: u32,
    pub entry_count: u64,
    pub bytes: u64,
    /// Blobs that were unusable (missing, failed validation, unsorted, or built by another
    /// `ALGO_VERSION`). They are left out of the index; the caller decides what to do with them.
    pub bad_track_ids: Vec<i64>,
}

pub fn index_file_name(library_rev: u64) -> String {
    format!("index-{library_rev}.aiix")
}

/// Removes every `index-*.aiix` in `index_dir` except `keep` (call it after the new index is live).
pub fn cleanup_old_indexes(index_dir: &Path, keep: &Path) {
    let Ok(rd) = fs::read_dir(index_dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path != keep && name.starts_with("index-") && name.ends_with(".aiix") {
            let _ = fs::remove_file(&path);
        }
    }
}

fn open_blob(t: &BuildTrack) -> Option<(MappedFile, BlobHeader)> {
    let map = MappedFile::open(&t.blob_path).ok()?;
    let hdr = blob::validate_bytes(map.as_slice()).ok()?;
    if hdr.algo_version != ALGO_VERSION {
        return None;
    }
    let sorted = blob::payload(map.as_slice())
        .windows(2)
        .all(|w| w[0] < w[1]);
    sorted.then_some((map, hdr))
}

/// Builds `index_dir/index-<library_rev>.aiix`. `progress` receives each percent 0..=100 at most once,
/// in increasing order (the build makes `16 * tracks` steps, far more than 100).
pub fn build_index(
    mut tracks: Vec<BuildTrack>,
    library_rev: u64,
    index_dir: &Path,
    tmp_dir: &Path,
    progress: &mut dyn FnMut(u32),
) -> Result<BuildResult> {
    tracks.sort_by_key(|t| t.track_id);

    let mut kept: Vec<(BuildTrack, MappedFile, BlobHeader)> = Vec::with_capacity(tracks.len());
    let mut bad_track_ids = Vec::new();
    for t in tracks {
        match open_blob(&t) {
            Some((map, hdr)) => kept.push((t, map, hdr)),
            None => bad_track_ids.push(t.track_id),
        }
    }
    if kept.is_empty() {
        return Err(ApiError::new(
            ErrorCode::IndexEmpty,
            "no usable fingerprint blobs",
        ));
    }
    if kept.len() > MAX_SLOTS {
        return Err(ApiError::internal(format!(
            "{} tracks exceed MAX_SLOTS",
            kept.len()
        )));
    }

    let track_count = kept.len() as u32;
    let entry_count: u64 = kept.iter().map(|(_, _, h)| h.entry_count as u64).sum();
    let (slots_off, buckets_off, entries_off, total_size) = layout(track_count, entry_count);
    let slots: Vec<SlotInfo> = kept
        .iter()
        .map(|(t, _, h)| SlotInfo {
            track_id: t.track_id,
            group_id: t.group_id,
            frames: h.total_frames,
        })
        .collect();

    let dest = index_dir.join(index_file_name(library_rev));
    let steps = PARTITIONS as usize * kept.len();
    let mut last_percent = None;
    let mut report = |done: usize| {
        let percent = (done * 100 / steps) as u32;
        if last_percent != Some(percent) {
            last_percent = Some(percent);
            progress(percent);
        }
    };

    let bytes = atomic_write(tmp_dir, &dest, |w| {
        let mut counts = vec![0u64; N_BUCKETS];
        w.seek(SeekFrom::Start(entries_off))?;
        let mut part: Vec<u64> = Vec::new();
        for p in 0..PARTITIONS {
            part.clear();
            for (slot, (_, map, _)) in kept.iter().enumerate() {
                let payload = blob::payload(map.as_slice());
                let lo = payload.partition_point(|&e| e < (p << 40));
                let hi = payload.partition_point(|&e| e < ((p + 1) << 40));
                for &e in &payload[lo..hi] {
                    part.push(make_index_entry(entry_hash(e), slot as u16, entry_frame(e)));
                }
                report(p as usize * kept.len() + slot + 1);
            }
            part.sort_unstable();
            for &e in &part {
                counts[(e >> 44) as usize] += 1;
            }
            w.write_all(bytemuck::cast_slice(&part))?;
        }

        let mut buckets = vec![0u64; N_BUCKETS + 1];
        for i in 0..N_BUCKETS {
            buckets[i + 1] = buckets[i] + counts[i];
        }
        if buckets[N_BUCKETS] != entry_count {
            return Err(std::io::Error::other(
                "partition sizes do not add up to the entry count",
            ));
        }
        let mut tables = encode_slots(&slots);
        tables.extend_from_slice(bytemuck::cast_slice(&buckets));
        let header = IndexHeader {
            algo_version: ALGO_VERSION,
            library_rev,
            track_count,
            entry_count,
            slots_off,
            buckets_off,
            entries_off,
            total_size,
        };
        w.seek(SeekFrom::Start(0))?;
        w.write_all(&encode_header(&header, crc32fast::hash(&tables)))?;
        w.write_all(&tables)?;
        Ok(())
    })?;

    report(steps);
    Ok(BuildResult {
        path: dest,
        track_count,
        entry_count,
        bytes,
        bad_track_ids,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::Hash;
    use crate::fp::blob::{encode_entries, write_blob};
    use crate::index::mem::{MemIndex, MemTrack};
    use crate::index::mmap::{open_index, open_index_with};
    use crate::index::PostingSource;
    use proptest::prelude::*;

    const POOL: usize = 24;

    /// 24 hashes spread over all 16 partitions and many buckets (Fibonacci hashing).
    fn pool_hash(i: usize) -> u32 {
        (i as u32).wrapping_mul(0x9E37_79B1) >> 8
    }

    fn write_track(dir: &Path, id: i64, pairs: &[(usize, u32)]) -> (BuildTrack, MemTrack) {
        let hashes: Vec<Hash> = pairs
            .iter()
            .map(|&(h, t)| Hash { h: pool_hash(h), t })
            .collect();
        let entries = encode_entries(&hashes).unwrap();
        let path = dir.join(format!("{id}.aifp"));
        write_blob(&dir.join("tmp"), &path, &entries, 1000).unwrap();
        (
            BuildTrack {
                track_id: id,
                group_id: 0,
                blob_path: path,
            },
            MemTrack {
                track_id: id,
                group_id: 0,
                frames: 1000,
                entries,
            },
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        /// The file index and the memory index answer every lookup identically (02 §7.4).
        #[test]
        fn file_index_equals_mem_index(
            tracks in prop::collection::vec(
                prop::collection::vec((0usize..POOL, 0u32..(1 << 20)), 1..80), 1..6)
        ) {
            let dir = tempfile::tempdir().unwrap();
            let (mut build, mut mem) = (Vec::new(), Vec::new());
            for (i, pairs) in tracks.iter().enumerate() {
                let (b, m) = write_track(dir.path(), (i as i64 + 1) * 10, pairs);
                build.push(b);
                mem.push(m);
            }
            let res = build_index(build, 7, &dir.path().join("index"), &dir.path().join("tmp"), &mut |_| {}).unwrap();
            let file = open_index(&res.path).unwrap();
            let ram = open_index_with(&res.path, true).unwrap();
            let memi = MemIndex::build(mem).unwrap();
            prop_assert_eq!(file.slot_count(), memi.slot_count());
            prop_assert_eq!(file.entry_count(), memi.entry_count());
            for s in 0..memi.slot_count() as u16 {
                prop_assert_eq!(file.slot(s), memi.slot(s));
            }
            for i in 0..POOL + 4 {
                let h = pool_hash(i);
                let (mut a, mut b) = (Vec::new(), Vec::new());
                file.lookup(h, &mut a);
                memi.lookup(h, &mut b);
                let mut c = Vec::new();
                ram.lookup(h, &mut c);
                prop_assert_eq!(&a, &b);
                prop_assert_eq!(a, c);
            }
        }
    }

    #[test]
    fn slots_are_assigned_by_ascending_track_id_and_bad_blobs_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (b30, _) = write_track(dir.path(), 30, &[(1, 5), (2, 6)]);
        let (b10, _) = write_track(dir.path(), 10, &[(1, 7)]);
        let (b20, _) = write_track(dir.path(), 20, &[(3, 8)]);
        // corrupt track 20 on disk
        let mut raw = std::fs::read(&b20.blob_path).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xFF;
        std::fs::write(&b20.blob_path, raw).unwrap();
        let missing = BuildTrack {
            track_id: 40,
            group_id: 0,
            blob_path: dir.path().join("nope.aifp"),
        };

        let res = build_index(
            vec![b30, b10, b20, missing],
            3,
            &dir.path().join("index"),
            &dir.path().join("tmp"),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(res.track_count, 2);
        assert_eq!(res.entry_count, 3);
        let mut bad = res.bad_track_ids.clone();
        bad.sort_unstable();
        assert_eq!(bad, vec![20, 40]);
        assert!(res.path.ends_with("index-3.aiix"));

        let f = open_index(&res.path).unwrap();
        assert_eq!(f.slot(0).unwrap().track_id, 10);
        assert_eq!(f.slot(1).unwrap().track_id, 30);
        assert_eq!(f.header().library_rev, 3);
    }

    #[test]
    fn no_usable_blobs_is_index_empty() {
        let dir = tempfile::tempdir().unwrap();
        let t = BuildTrack {
            track_id: 1,
            group_id: 0,
            blob_path: dir.path().join("x.aifp"),
        };
        let e = build_index(
            vec![t],
            1,
            &dir.path().join("i"),
            &dir.path().join("t"),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(e.code, ErrorCode::IndexEmpty);
        let e = build_index(
            Vec::new(),
            1,
            &dir.path().join("i"),
            &dir.path().join("t"),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(e.code, ErrorCode::IndexEmpty);
    }

    #[test]
    fn progress_reaches_100_and_never_decreases() {
        let dir = tempfile::tempdir().unwrap();
        let (a, _) = write_track(dir.path(), 1, &[(1, 1)]);
        let (b, _) = write_track(dir.path(), 2, &[(2, 2)]);
        let mut seen = Vec::new();
        build_index(
            vec![a, b],
            1,
            &dir.path().join("i"),
            &dir.path().join("t"),
            &mut |p| seen.push(p),
        )
        .unwrap();
        assert_eq!(seen.last(), Some(&100));
        assert!(seen.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn progress_is_reported_once_per_percent() {
        let dir = tempfile::tempdir().unwrap();
        let tracks: Vec<BuildTrack> = (1..=50)
            .map(|i| write_track(dir.path(), i, &[(i as usize % POOL, i as u32)]).0)
            .collect();
        let mut seen = Vec::new();
        build_index(
            tracks,
            1,
            &dir.path().join("i"),
            &dir.path().join("t"),
            &mut |p| seen.push(p),
        )
        .unwrap();
        assert_eq!(seen.last(), Some(&100));
        assert!(
            seen.windows(2).all(|w| w[0] < w[1]),
            "every report is a new percent: {seen:?}"
        );
        assert!(seen.len() <= 101, "{} reports", seen.len());
    }

    #[test]
    fn cleanup_keeps_only_the_named_index() {
        let dir = tempfile::tempdir().unwrap();
        for rev in [1u64, 2, 3] {
            std::fs::write(dir.path().join(index_file_name(rev)), b"x").unwrap();
        }
        std::fs::write(dir.path().join("other.txt"), b"x").unwrap();
        let keep = dir.path().join(index_file_name(3));
        cleanup_old_indexes(dir.path(), &keep);
        assert!(keep.exists());
        assert!(!dir.path().join(index_file_name(1)).exists());
        assert!(dir.path().join("other.txt").exists());
    }

    #[test]
    fn outdated_algo_blob_is_not_indexed() {
        let dir = tempfile::tempdir().unwrap();
        let (b, _) = write_track(dir.path(), 1, &[(1, 1)]);
        let mut raw = std::fs::read(&b.blob_path).unwrap();
        raw[6..8].copy_from_slice(&(ALGO_VERSION + 1).to_le_bytes()); // algo_version is not CRC-covered
        std::fs::write(&b.blob_path, raw).unwrap();
        let e = build_index(
            vec![b],
            1,
            &dir.path().join("i"),
            &dir.path().join("t"),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(e.code, ErrorCode::IndexEmpty);
    }
}
