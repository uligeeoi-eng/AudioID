//! Blob of one track's fingerprint (`fp/<id>.aifp`, `FP_BLOB_FORMAT = 1`, 02 §6).
//!
//! ```text
//! 0  4  magic "AIFP"
//! 4  2  format_version (=1)      6  2  algo_version
//! 8  4  entry_count              12 4  total_frames
//! 16 4  sample_rate (=11025)     20 4  payload_crc32 (IEEE, over the payload)
//! 24 8  reserved (0)
//! 32 8·N payload: u64 LE, ascending, entry = (h << 20) | t
//! ```
//! A blob is valid iff magic/versions match, `32 + 8·N == file_len` and the CRC matches.

use std::borrow::Cow;
use std::io::Write;
use std::path::Path;

use crate::dsp::Hash;
use crate::error::{ApiError, ErrorCode, Result};
use crate::params::{ALGO_VERSION, FP_BLOB_FORMAT, MAX_FRAMES, SR_FP};
use crate::util::atomic_write;

pub const HEADER_LEN: usize = 32;
const MAGIC: &[u8; 4] = b"AIFP";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlobHeader {
    pub algo_version: u16,
    pub entry_count: u32,
    pub total_frames: u32,
    pub sample_rate: u32,
    pub payload_crc: u32,
}

/// What the DB stores about a written blob (`fp_count`, `fp_bytes`, `fp_crc32`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlobInfo {
    pub entry_count: u32,
    pub bytes: u64,
    pub crc32: u32,
}

fn corrupt(msg: &str) -> ApiError {
    ApiError::new(
        ErrorCode::IndexCorrupt,
        format!("invalid fingerprint blob: {msg}"),
    )
}

#[inline]
pub fn make_entry(h: u32, t: u32) -> u64 {
    ((h as u64) << 20) | t as u64
}

#[inline]
pub fn entry_hash(e: u64) -> u32 {
    (e >> 20) as u32
}

#[inline]
pub fn entry_frame(e: u64) -> u32 {
    (e & 0xF_FFFF) as u32
}

/// Hashes → sorted, de-duplicated entries (02 §5.4). `E_TOO_LONG` if a frame does not fit 20 bits.
pub fn encode_entries(hashes: &[Hash]) -> Result<Vec<u64>> {
    let mut v = Vec::with_capacity(hashes.len());
    for h in hashes {
        if h.t > MAX_FRAMES {
            return Err(ApiError::new(
                ErrorCode::TooLong,
                "track exceeds the 20-bit frame limit",
            ));
        }
        v.push(make_entry(h.h, h.t));
    }
    v.sort_unstable();
    v.dedup();
    Ok(v)
}

fn le_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn le_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

/// Serialises header + payload into `w`.
fn write_to<W: Write>(w: &mut W, entries: &[u64], total_frames: u32) -> std::io::Result<BlobInfo> {
    let payload: &[u8] = bytemuck::cast_slice(entries); // little-endian only (compile_error otherwise)
    let crc = crc32fast::hash(payload);
    let mut hdr = [0u8; HEADER_LEN];
    hdr[0..4].copy_from_slice(MAGIC);
    hdr[4..6].copy_from_slice(&FP_BLOB_FORMAT.to_le_bytes());
    hdr[6..8].copy_from_slice(&ALGO_VERSION.to_le_bytes());
    hdr[8..12].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    hdr[12..16].copy_from_slice(&total_frames.to_le_bytes());
    hdr[16..20].copy_from_slice(&SR_FP.to_le_bytes());
    hdr[20..24].copy_from_slice(&crc.to_le_bytes());
    w.write_all(&hdr)?;
    w.write_all(payload)?;
    Ok(BlobInfo {
        entry_count: entries.len() as u32,
        bytes: (HEADER_LEN + payload.len()) as u64,
        crc32: crc,
    })
}

/// Atomic write: `tmp_dir/…tmp → fsync → rename(dest)`.
pub fn write_blob(
    tmp_dir: &Path,
    dest: &Path,
    entries: &[u64],
    total_frames: u32,
) -> Result<BlobInfo> {
    let mut info = None;
    atomic_write(tmp_dir, dest, |w| {
        info = Some(write_to(w, entries, total_frames)?);
        Ok(())
    })?;
    info.ok_or_else(|| ApiError::internal("blob writer produced no info"))
}

/// Serialises a blob in memory (tests).
#[cfg(test)]
pub fn encode_blob(entries: &[u64], total_frames: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(HEADER_LEN + entries.len() * 8);
    // Writing into a Vec cannot fail.
    let _ = write_to(&mut v, entries, total_frames);
    v
}

/// Checks magic, versions and length. Does NOT check the CRC (cheap, used by listings).
pub fn parse_header(bytes: &[u8]) -> Result<BlobHeader> {
    parse_header_parts(bytes, bytes.len() as u64)
}

/// Like [`parse_header`], but from the first bytes and the total file length (no full read).
pub fn parse_header_parts(head: &[u8], total_len: u64) -> Result<BlobHeader> {
    if head.len() < HEADER_LEN {
        return Err(corrupt("too short"));
    }
    if &head[0..4] != MAGIC {
        return Err(corrupt("bad magic"));
    }
    if le_u16(head, 4) != FP_BLOB_FORMAT {
        return Err(corrupt("unsupported format version"));
    }
    let h = BlobHeader {
        algo_version: le_u16(head, 6),
        entry_count: le_u32(head, 8),
        total_frames: le_u32(head, 12),
        sample_rate: le_u32(head, 16),
        payload_crc: le_u32(head, 20),
    };
    if h.sample_rate != SR_FP {
        return Err(corrupt("unexpected sample rate"));
    }
    if HEADER_LEN as u64 + 8 * h.entry_count as u64 != total_len {
        return Err(corrupt("length does not match entry_count"));
    }
    Ok(h)
}

/// Header check of a file on disk without reading the payload (used at process start).
pub fn parse_header_file(path: &Path) -> Result<BlobHeader> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let mut head = [0u8; HEADER_LEN];
    f.read_exact(&mut head).map_err(|_| corrupt("too short"))?;
    parse_header_parts(&head, len)
}

/// CRC-32 of the payload part of a blob image (what `payload_crc` in the header must equal).
pub fn payload_crc(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes.get(HEADER_LEN..).unwrap_or(&[]))
}

/// Full validation: header + payload CRC. (`algo_version` is the caller's business: an old blob is
/// valid but not index-eligible.)
pub fn validate_bytes(bytes: &[u8]) -> Result<BlobHeader> {
    let h = parse_header(bytes)?;
    if crc32fast::hash(&bytes[HEADER_LEN..]) != h.payload_crc {
        return Err(corrupt("payload crc mismatch"));
    }
    Ok(h)
}

#[cfg(test)]
pub fn validate_file(path: &Path) -> Result<BlobHeader> {
    let bytes = std::fs::read(path)?;
    validate_bytes(&bytes)
}

/// The payload as `u64`s. Borrowed when the bytes are 8-aligned (mmap: always), copied otherwise.
/// The blob must have been validated.
pub fn payload(bytes: &[u8]) -> Cow<'_, [u64]> {
    let raw = bytes.get(HEADER_LEN..).unwrap_or(&[]);
    let raw = &raw[..raw.len() / 8 * 8];
    match bytemuck::try_cast_slice::<u8, u64>(raw) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => Cow::Owned(
            raw.chunks_exact(8)
                .map(|c| u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<u64> {
        let hashes = [
            Hash { h: 5, t: 9 },
            Hash { h: 1, t: 2 },
            Hash { h: 5, t: 9 }, // duplicate
            Hash {
                h: 0xFF_FFFF,
                t: MAX_FRAMES,
            },
        ];
        encode_entries(&hashes).unwrap()
    }

    #[test]
    fn encode_sorts_and_dedups() {
        let e = sample_entries();
        assert_eq!(e.len(), 3);
        assert!(e.windows(2).all(|w| w[0] < w[1]));
        assert_eq!((entry_hash(e[0]), entry_frame(e[0])), (1, 2));
        assert_eq!(
            (entry_hash(e[2]), entry_frame(e[2])),
            (0xFF_FFFF, MAX_FRAMES)
        );
    }

    #[test]
    fn too_long_track_is_rejected() {
        let r = encode_entries(&[Hash {
            h: 1,
            t: MAX_FRAMES + 1,
        }]);
        assert_eq!(r.unwrap_err().code, ErrorCode::TooLong);
    }

    #[test]
    fn roundtrip_in_memory() {
        let e = sample_entries();
        let bytes = encode_blob(&e, 1234);
        assert_eq!(bytes.len(), HEADER_LEN + 8 * e.len());
        let h = validate_bytes(&bytes).unwrap();
        assert_eq!(h.entry_count as usize, e.len());
        assert_eq!(h.total_frames, 1234);
        assert_eq!(h.algo_version, ALGO_VERSION);
        assert_eq!(&*payload(&bytes), &e[..]);
    }

    #[test]
    fn write_and_validate_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("fp").join("1.aifp");
        let e = sample_entries();
        let info = write_blob(&dir.path().join("tmp"), &dest, &e, 77).unwrap();
        assert_eq!(info.entry_count as usize, e.len());
        assert_eq!(info.bytes, std::fs::metadata(&dest).unwrap().len());
        let h = validate_file(&dest).unwrap();
        assert_eq!(h.payload_crc, info.crc32);
    }

    #[test]
    fn every_single_byte_flip_is_detected() {
        let bytes = encode_blob(&sample_entries(), 10);
        // Not covered by validation on purpose: algo_version (6..8, the caller compares it with
        // the current one so an old blob stays valid but "outdated"), total_frames (12..16,
        // plain metadata) and the reserved bytes (24..32).
        let unchecked =
            |i: usize| (6..8).contains(&i) || (12..16).contains(&i) || (24..32).contains(&i);
        for i in (0..bytes.len()).filter(|&i| !unchecked(i)) {
            let mut bad = bytes.clone();
            bad[i] ^= 0x40;
            assert!(
                validate_bytes(&bad).is_err(),
                "flip at byte {i} went unnoticed"
            );
        }
    }

    #[test]
    fn truncated_or_extended_blob_is_invalid() {
        let bytes = encode_blob(&sample_entries(), 10);
        assert!(validate_bytes(&bytes[..bytes.len() - 1]).is_err());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(validate_bytes(&longer).is_err());
        assert!(validate_bytes(&bytes[..10]).is_err());
    }

    #[test]
    fn payload_copes_with_misaligned_input() {
        let e = sample_entries();
        let bytes = encode_blob(&e, 1);
        let mut shifted = vec![0u8];
        shifted.extend_from_slice(&bytes);
        assert_eq!(&*payload(&shifted[1..]), &e[..]);
    }
}
