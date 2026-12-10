//! `index/index-<rev>.aiix` (`INDEX_FORMAT = 1`), little-endian, all sections 8-byte aligned.
//!
//! ```text
//! HEADER (80 B)
//!   0 magic "AIIX" | 4 format u16 | 6 algo u16 | 8 library_rev u64 | 16 track_count u32 | 20 reserved u32
//!  24 entry_count u64 | 32 slots_off u64 | 40 buckets_off u64 | 48 entries_off u64 | 56 total_size u64
//!  64 header_crc32 u32 (bytes 0..64) | 68 tables_crc32 u32 (slots + buckets) | 72 reserved u64
//! SLOTS:   track_count × 24 B { track_id i64, group_id i64, frames u32, pad u32 }
//! BUCKETS: 65537 × u64   start of each `h24 >> 8` range; the last one is entry_count
//! ENTRIES: entry_count × u64   (h24 << 36) | (slot16 << 20) | frame20, ascending
//! ```
//! The reader is generic over `AsRef<[u8]>` so it is tested on plain buffers and used on mmap.

use crate::error::{ApiError, ErrorCode, Result};
use crate::index::{lookup_sorted, PostingSource, SlotInfo};
use crate::params::INDEX_FORMAT;

pub const HEADER_LEN: usize = 80;
pub const SLOT_LEN: usize = 24;
pub const N_BUCKETS: usize = 1 << 16;
const MAGIC: &[u8; 4] = b"AIIX";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexHeader {
    pub algo_version: u16,
    pub library_rev: u64,
    pub track_count: u32,
    pub entry_count: u64,
    pub slots_off: u64,
    pub buckets_off: u64,
    pub entries_off: u64,
    pub total_size: u64,
}

/// Section offsets and total size for the given counts: `(slots_off, buckets_off, entries_off, total)`.
pub fn layout(track_count: u32, entry_count: u64) -> (u64, u64, u64, u64) {
    let slots_off = HEADER_LEN as u64;
    let buckets_off = slots_off + SLOT_LEN as u64 * track_count as u64;
    let entries_off = buckets_off + 8 * (N_BUCKETS as u64 + 1);
    (
        slots_off,
        buckets_off,
        entries_off,
        entries_off + 8 * entry_count,
    )
}

fn corrupt(msg: &str) -> ApiError {
    ApiError::new(
        ErrorCode::IndexCorrupt,
        format!("invalid index file: {msg}"),
    )
}

pub fn encode_header(h: &IndexHeader, tables_crc: u32) -> [u8; HEADER_LEN] {
    let mut b = [0u8; HEADER_LEN];
    b[0..4].copy_from_slice(MAGIC);
    b[4..6].copy_from_slice(&INDEX_FORMAT.to_le_bytes());
    b[6..8].copy_from_slice(&h.algo_version.to_le_bytes());
    b[8..16].copy_from_slice(&h.library_rev.to_le_bytes());
    b[16..20].copy_from_slice(&h.track_count.to_le_bytes());
    b[24..32].copy_from_slice(&h.entry_count.to_le_bytes());
    b[32..40].copy_from_slice(&h.slots_off.to_le_bytes());
    b[40..48].copy_from_slice(&h.buckets_off.to_le_bytes());
    b[48..56].copy_from_slice(&h.entries_off.to_le_bytes());
    b[56..64].copy_from_slice(&h.total_size.to_le_bytes());
    let header_crc = crc32fast::hash(&b[0..64]);
    b[64..68].copy_from_slice(&header_crc.to_le_bytes());
    b[68..72].copy_from_slice(&tables_crc.to_le_bytes());
    b
}

pub fn encode_slots(slots: &[SlotInfo]) -> Vec<u8> {
    let mut v = Vec::with_capacity(slots.len() * SLOT_LEN);
    for s in slots {
        v.extend_from_slice(&s.track_id.to_le_bytes());
        v.extend_from_slice(&s.group_id.to_le_bytes());
        v.extend_from_slice(&s.frames.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
    }
    v
}

fn rd_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn rd_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn rd_u64(b: &[u8], at: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(a)
}
fn rd_i64(b: &[u8], at: usize) -> i64 {
    rd_u64(b, at) as i64
}

/// A validated index over any byte container (`Vec<u8>`, `MappedFile`, …).
pub struct IndexFile<B: AsRef<[u8]> + Send + Sync> {
    bytes: B,
    hdr: IndexHeader,
}

impl<B: AsRef<[u8]> + Send + Sync> IndexFile<B> {
    /// The byte container the index was parsed from.
    pub fn container(&self) -> &B {
        &self.bytes
    }

    /// Checks magic/version, `file_len == total_size`, the layout, both CRCs and alignment.
    /// The entries themselves are not scanned (the file is immutable after `rename`).
    pub fn parse(bytes: B) -> Result<Self> {
        let b = bytes.as_ref();
        if b.len() < HEADER_LEN {
            return Err(corrupt("too short"));
        }
        if &b[0..4] != MAGIC {
            return Err(corrupt("bad magic"));
        }
        if rd_u16(b, 4) != INDEX_FORMAT {
            return Err(corrupt("unsupported format version"));
        }
        if crc32fast::hash(&b[0..64]) != rd_u32(b, 64) {
            return Err(corrupt("header crc mismatch"));
        }
        let hdr = IndexHeader {
            algo_version: rd_u16(b, 6),
            library_rev: rd_u64(b, 8),
            track_count: rd_u32(b, 16),
            entry_count: rd_u64(b, 24),
            slots_off: rd_u64(b, 32),
            buckets_off: rd_u64(b, 40),
            entries_off: rd_u64(b, 48),
            total_size: rd_u64(b, 56),
        };
        if hdr.total_size != b.len() as u64 {
            return Err(corrupt("file length does not match total_size"));
        }
        // Reject absurd counts before doing arithmetic on them.
        if hdr.track_count as usize > crate::params::MAX_SLOTS || hdr.entry_count > (1 << 40) {
            return Err(corrupt("implausible counts"));
        }
        let (slots_off, buckets_off, entries_off, total) = layout(hdr.track_count, hdr.entry_count);
        if (slots_off, buckets_off, entries_off, total)
            != (
                hdr.slots_off,
                hdr.buckets_off,
                hdr.entries_off,
                hdr.total_size,
            )
        {
            return Err(corrupt("section offsets do not match the counts"));
        }
        let tables = &b[hdr.slots_off as usize..hdr.entries_off as usize];
        if crc32fast::hash(tables) != rd_u32(b, 68) {
            return Err(corrupt("tables crc mismatch"));
        }

        let this = Self { bytes, hdr };
        let buckets = this.buckets();
        if buckets.len() != N_BUCKETS + 1 {
            return Err(corrupt("bucket table is not aligned"));
        }
        if buckets[0] != 0 || buckets[N_BUCKETS] != this.hdr.entry_count {
            return Err(corrupt("bucket table bounds"));
        }
        if this.entries().len() as u64 != this.hdr.entry_count {
            return Err(corrupt("entries are not aligned"));
        }
        Ok(this)
    }

    pub fn header(&self) -> &IndexHeader {
        &self.hdr
    }

    fn section_u64(&self, off: u64, count: usize) -> &[u64] {
        let b = self.bytes.as_ref();
        let (start, end) = (off as usize, off as usize + count * 8);
        b.get(start..end)
            .and_then(|raw| bytemuck::try_cast_slice::<u8, u64>(raw).ok())
            .unwrap_or(&[])
    }

    fn buckets(&self) -> &[u64] {
        self.section_u64(self.hdr.buckets_off, N_BUCKETS + 1)
    }

    fn entries(&self) -> &[u64] {
        self.section_u64(self.hdr.entries_off, self.hdr.entry_count as usize)
    }
}

impl<B: AsRef<[u8]> + Send + Sync> PostingSource for IndexFile<B> {
    fn lookup(&self, h: u32, out: &mut Vec<(u16, u32)>) {
        let buckets = self.buckets();
        let b = (h >> 8) as usize;
        if b + 1 >= buckets.len() {
            return;
        }
        let (lo, hi) = (buckets[b] as usize, buckets[b + 1] as usize);
        let entries = self.entries();
        if lo > hi || hi > entries.len() {
            return;
        }
        lookup_sorted(&entries[lo..hi], h, out);
    }

    fn slot(&self, s: u16) -> Option<SlotInfo> {
        if s as u32 >= self.hdr.track_count {
            return None;
        }
        let b = self.bytes.as_ref();
        let at = self.hdr.slots_off as usize + s as usize * SLOT_LEN;
        Some(SlotInfo {
            track_id: rd_i64(b, at),
            group_id: rd_i64(b, at + 8),
            frames: rd_u32(b, at + 16),
        })
    }

    fn slot_count(&self) -> usize {
        self.hdr.track_count as usize
    }

    fn entry_count(&self) -> u64 {
        self.hdr.entry_count
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Owns `u64`s so the byte view is 8-aligned (a plain `Vec<u8>` is not guaranteed to be).
    pub struct AlignedBytes {
        words: Vec<u64>,
        len: usize,
    }

    impl AlignedBytes {
        pub fn new(bytes: &[u8]) -> Self {
            let mut words = vec![0u64; bytes.len().div_ceil(8)];
            let dst: &mut [u8] = bytemuck::cast_slice_mut(&mut words);
            dst[..bytes.len()].copy_from_slice(bytes);
            Self {
                words,
                len: bytes.len(),
            }
        }

        pub fn bytes_mut(&mut self) -> &mut [u8] {
            let len = self.len;
            &mut bytemuck::cast_slice_mut::<u64, u8>(&mut self.words)[..len]
        }
    }

    impl AsRef<[u8]> for AlignedBytes {
        fn as_ref(&self) -> &[u8] {
            &bytemuck::cast_slice::<u64, u8>(&self.words)[..self.len]
        }
    }

    /// Builds an in-memory index file image from slots and sorted index entries.
    pub fn image(slots: &[SlotInfo], entries_sorted: &[u64], rev: u64) -> Vec<u8> {
        let (slots_off, buckets_off, entries_off, total) =
            layout(slots.len() as u32, entries_sorted.len() as u64);
        let mut counts = vec![0u64; N_BUCKETS];
        for &e in entries_sorted {
            counts[(e >> 44) as usize] += 1;
        }
        let mut buckets = vec![0u64; N_BUCKETS + 1];
        for i in 0..N_BUCKETS {
            buckets[i + 1] = buckets[i] + counts[i];
        }
        let mut tables = encode_slots(slots);
        tables.extend_from_slice(bytemuck::cast_slice(&buckets));
        let hdr = IndexHeader {
            algo_version: 1,
            library_rev: rev,
            track_count: slots.len() as u32,
            entry_count: entries_sorted.len() as u64,
            slots_off,
            buckets_off,
            entries_off,
            total_size: total,
        };
        let mut v = encode_header(&hdr, crc32fast::hash(&tables)).to_vec();
        v.extend_from_slice(&tables);
        v.extend_from_slice(bytemuck::cast_slice(entries_sorted));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::index::make_index_entry;

    fn sample() -> (Vec<SlotInfo>, Vec<u64>) {
        let slots = vec![
            SlotInfo {
                track_id: 11,
                group_id: 0,
                frames: 500,
            },
            SlotInfo {
                track_id: 12,
                group_id: 11,
                frames: 600,
            },
        ];
        let mut e = vec![
            make_index_entry(0x0001, 0, 10),
            make_index_entry(0x0001, 1, 77),
            make_index_entry(0x01FF, 1, 5),
            make_index_entry(0xAB_CDEF, 0, 1),
            make_index_entry(0xFF_FFFF, 1, 2),
        ];
        e.sort_unstable();
        (slots, e)
    }

    fn open(img: &[u8]) -> Result<IndexFile<AlignedBytes>> {
        IndexFile::parse(AlignedBytes::new(img))
    }

    #[test]
    fn parses_and_looks_up() {
        let (slots, entries) = sample();
        let f = open(&image(&slots, &entries, 42)).unwrap();
        assert_eq!(f.header().library_rev, 42);
        assert_eq!((f.slot_count(), f.entry_count()), (2, 5));
        assert_eq!(f.slot(1), Some(slots[1]));
        assert_eq!(f.slot(2), None);
        let mut out = Vec::new();
        f.lookup(1, &mut out);
        assert_eq!(out, vec![(0, 10), (1, 77)]);
        out.clear();
        f.lookup(0xFF_FFFF, &mut out);
        assert_eq!(out, vec![(1, 2)]);
        out.clear();
        f.lookup(2, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn empty_index_is_valid() {
        let f = open(&image(&[], &[], 1)).unwrap();
        let mut out = Vec::new();
        f.lookup(5, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn corruption_is_detected_everywhere_that_matters() {
        let (slots, entries) = sample();
        let img = image(&slots, &entries, 1);
        // bytes 0..64 (header CRC), the header CRC itself and the tables CRC; only the trailing
        // reserved u64 at 72..80 is outside every check
        for i in 0..72 {
            let mut bad = img.clone();
            bad[i] ^= 0x10;
            let e = open(&bad).err().map(|e| e.code);
            assert_eq!(e, Some(ErrorCode::IndexCorrupt), "header byte {i}");
        }
        // slot and bucket tables
        let (_, _, entries_off, _) = layout(2, 5);
        for i in [
            HEADER_LEN,
            HEADER_LEN + 30,
            HEADER_LEN + 2 * SLOT_LEN + 100,
            entries_off as usize - 1,
        ] {
            let mut bad = img.clone();
            bad[i] ^= 0x01;
            assert!(open(&bad).is_err(), "table byte {i}");
        }
        // truncation / extension
        assert!(open(&img[..img.len() - 8]).is_err());
        let mut longer = img.clone();
        longer.extend_from_slice(&[0u8; 8]);
        assert!(open(&longer).is_err());
        assert!(open(&img[..10]).is_err());
    }

    #[test]
    fn misaligned_buffer_is_rejected_not_a_panic() {
        let (slots, entries) = sample();
        let img = image(&slots, &entries, 1);
        let mut shifted = vec![0u8];
        shifted.extend_from_slice(&img);
        // Whatever the allocator gives us, parse must return Ok or an error, never panic.
        let _ = IndexFile::parse(shifted[1..].to_vec());
    }

    #[test]
    fn bytes_mut_roundtrip_helper() {
        let mut a = AlignedBytes::new(&[1, 2, 3]);
        a.bytes_mut()[1] = 9;
        assert_eq!(a.as_ref(), &[1, 9, 3]);
    }
}
