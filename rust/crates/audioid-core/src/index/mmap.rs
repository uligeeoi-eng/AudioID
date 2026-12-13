//! Read-only memory mapping (02 §7.4). The only module in the crate that may use `unsafe`.

#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::path::Path;

use memmap2::Mmap;

use crate::error::{ApiError, ErrorCode, Result};
use crate::index::format::IndexFile;

/// A file mapped read-only. Index files and blobs are immutable once renamed into place and are
/// replaced only by `rename`, never modified in place, so the mapping never observes a write.
///
/// With `open_ram` the file is read into memory instead (the listening index, when it fits the
/// user's RAM limit); both forms hand out the same bytes.
pub struct MappedFile {
    bytes: Backing,
}

enum Backing {
    Map(Mmap),
    Ram(Vec<u8>),
}

impl MappedFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        if file.metadata()?.len() == 0 {
            // memmap2 maps an empty file as an empty slice instead of failing; no valid index/blob is empty.
            return Err(io::Error::new(io::ErrorKind::InvalidData, "empty file"));
        }
        // SAFETY: the file is opened read-only and, by the storage rules (00 §7.1), is never
        // truncated or modified while mapped: writers create a new file and `rename` it over the
        // old name, which keeps the old inode (and this mapping) intact.
        let map = unsafe { Mmap::map(&file)? };
        #[cfg(unix)]
        {
            // Hint only; a failure changes nothing but performance.
            let _ = map.advise(memmap2::Advice::Random);
        }
        Ok(Self {
            bytes: Backing::Map(map),
        })
    }

    /// Reads the whole file into memory (no mapping, no page faults while listening).
    pub fn open_ram(path: &Path) -> io::Result<Self> {
        let bytes = std::fs::read(path)?;
        if bytes.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "empty file"));
        }
        Ok(Self {
            bytes: Backing::Ram(bytes),
        })
    }

    #[cfg(test)]
    pub fn is_in_ram(&self) -> bool {
        matches!(self.bytes, Backing::Ram(_))
    }

    pub fn as_slice(&self) -> &[u8] {
        match &self.bytes {
            Backing::Map(m) => m,
            Backing::Ram(v) => v,
        }
    }
}

impl AsRef<[u8]> for MappedFile {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

/// Opens and validates an index file. A file that fails validation is deleted (it is only a
/// cache, 00 §7.3) and `E_INDEX_CORRUPT` is returned so the caller can schedule a rebuild.
#[cfg(test)]
pub fn open_index(path: &Path) -> Result<IndexFile<MappedFile>> {
    open_index_with(path, false)
}

/// Like `open_index`; with `in_ram` the file is read into memory, and if that fails (low memory,
/// read error) it is mapped instead, so listening never loses its index to the memory limit.
pub fn open_index_with(path: &Path, in_ram: bool) -> Result<IndexFile<MappedFile>> {
    let opened = if in_ram {
        MappedFile::open_ram(path).or_else(|_| MappedFile::open(path))
    } else {
        MappedFile::open(path)
    };
    let mapped = opened.map_err(|e| {
        let _ = std::fs::remove_file(path);
        ApiError::new(ErrorCode::IndexCorrupt, format!("cannot map index: {e}"))
    })?;
    match IndexFile::parse(mapped) {
        Ok(f) => Ok(f),
        Err(e) => {
            let _ = std::fs::remove_file(path);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_a_file_and_rejects_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.bin");
        std::fs::write(&p, b"abcdefgh").unwrap();
        assert_eq!(MappedFile::open(&p).unwrap().as_slice(), b"abcdefgh");
        let empty = dir.path().join("empty.bin");
        std::fs::write(&empty, b"").unwrap();
        assert!(MappedFile::open(&empty).is_err());
    }

    #[test]
    fn ram_and_mapped_files_hold_the_same_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.bin");
        std::fs::write(&p, b"abcdefgh").unwrap();
        let ram = MappedFile::open_ram(&p).unwrap();
        assert!(ram.is_in_ram());
        assert!(!MappedFile::open(&p).unwrap().is_in_ram());
        assert_eq!(ram.as_slice(), b"abcdefgh");
        let empty = dir.path().join("empty.bin");
        std::fs::write(&empty, b"").unwrap();
        assert!(MappedFile::open_ram(&empty).is_err());
    }

    #[test]
    fn garbage_index_is_deleted_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("index-1.aiix");
        std::fs::write(&p, vec![7u8; 4096]).unwrap();
        let e = open_index(&p).err().unwrap();
        assert_eq!(e.code, ErrorCode::IndexCorrupt);
        assert!(!p.exists());
    }

    #[test]
    fn missing_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let e = open_index(&dir.path().join("none.aiix")).err().unwrap();
        assert_eq!(e.code, ErrorCode::IndexCorrupt);
    }
}
