//! Small shared helpers. Files are always written `tmp → fsync → rename` (00 §7.1).

use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::RwLock;

/// A cheap, live snapshot holder: readers clone an `Arc` and keep a consistent view,
/// the writer swaps the whole value (used for settings that change while listening, 02 §9.0).
pub struct Shared<T> {
    inner: RwLock<Arc<T>>,
}

impl<T> Shared<T> {
    pub fn new(value: T) -> Self {
        Self {
            inner: RwLock::new(Arc::new(value)),
        }
    }

    pub fn get(&self) -> Arc<T> {
        self.inner.read().clone()
    }

    pub fn set(&self, value: T) {
        *self.inner.write() = Arc::new(value);
    }
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `dest` atomically: the data goes to a unique file in `tmp_dir`, is flushed and
/// fsynced, then renamed over `dest`. `tmp_dir` must be on the same filesystem as `dest`.
/// Returns the final file size. On any error the temporary file is removed.
pub fn atomic_write<F>(tmp_dir: &Path, dest: &Path, write: F) -> io::Result<u64>
where
    F: FnOnce(&mut BufWriter<fs::File>) -> io::Result<()>,
{
    fs::create_dir_all(tmp_dir)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = dest.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let tmp = tmp_dir.join(format!("{name}.{}.{n}.tmp", std::process::id()));

    let result = (|| -> io::Result<u64> {
        let mut w = BufWriter::new(fs::File::create(&tmp)?);
        write(&mut w)?;
        w.flush()?;
        let file = w.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        let len = file.metadata()?.len();
        drop(file);
        fs::rename(&tmp, dest)?;
        sync_parent_dir(dest);
        Ok(len)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Best effort: make the rename durable.
fn sync_parent_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        if let Ok(dir) = fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_creates_file_and_leaves_no_tmp() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("tmp");
        let dest = dir.path().join("sub").join("a.bin");
        let n = atomic_write(&tmp, &dest, |w| w.write_all(b"hello")).unwrap();
        assert_eq!(n, 5);
        assert_eq!(fs::read(&dest).unwrap(), b"hello");
        assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0);
    }

    #[test]
    fn atomic_write_error_keeps_old_file_and_cleans_tmp() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("tmp");
        let dest = dir.path().join("a.bin");
        fs::write(&dest, b"old").unwrap();
        let r = atomic_write(&tmp, &dest, |_| Err(io::Error::other("boom")));
        assert!(r.is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0);
    }

    #[test]
    fn shared_swaps_value_but_old_snapshot_stays_valid() {
        let s = Shared::new(1u32);
        let old = s.get();
        s.set(2);
        assert_eq!((*old, *s.get()), (1, 2));
    }

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0x00, 0xab, 0xff]), "00abff");
    }
}
