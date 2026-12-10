//! Owns the current search index. The index file is derived data: it is rebuilt from the blobs
//! whenever `library_rev` moves, and a file that fails validation is deleted and rebuilt (02 §7.4).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use parking_lot::Mutex;
use rusqlite::params;
use serde_json::{json, Value};

use crate::ctx::Ctx;
use crate::db::tracks::indexable_sql;
use crate::db::{bump_library_rev, library_rev};
use crate::error::{ApiError, ErrorCode, Result};
use crate::events::now_ms;
use crate::index::build::{build_index, cleanup_old_indexes, index_file_name, BuildTrack};
use crate::index::mmap::open_index_with;
use crate::index::PostingSource;
use crate::params::ALGO_VERSION;

/// A loaded index with everything the matcher / listen engine needs.
pub struct LoadedIndex {
    pub source: Arc<dyn PostingSource>,
    /// Display names by track id (canonical ids resolve to their own name).
    pub names: Arc<HashMap<i64, String>>,
    pub rev: i64,
    pub tracks: u32,
    pub entries: u64,
    pub bytes: u64,
    pub built_at_ms: i64,
}

pub struct IndexManager {
    ctx: Arc<Ctx>,
    current: Mutex<Option<Arc<LoadedIndex>>>,
    building: AtomicBool,
    /// Held for the whole of a load or build; `building` mirrors it for `status()`.
    gate: Mutex<()>,
}

struct BuildingGuard<'a>(&'a AtomicBool);

impl Drop for BuildingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl IndexManager {
    pub fn new(ctx: Arc<Ctx>) -> Self {
        Self {
            ctx,
            current: Mutex::new(None),
            building: AtomicBool::new(false),
            gate: Mutex::new(()),
        }
    }

    pub fn is_building(&self) -> bool {
        self.building.load(Ordering::SeqCst)
    }

    pub fn current(&self) -> Option<Arc<LoadedIndex>> {
        self.current.lock().clone()
    }

    /// Is the loaded index built from the current library revision?
    pub fn is_current(&self) -> bool {
        let rev = self.ctx.db.read(library_rev).unwrap_or(-1);
        self.current().is_some_and(|c| c.rev == rev)
    }

    /// `library.stats.index`.
    pub fn status(&self) -> Value {
        let rev = self.ctx.db.read(library_rev).unwrap_or(0);
        let cur = self.current();
        let file = self.ctx.paths.index.join(index_file_name(rev as u64));
        let state = if self.is_building() {
            "building"
        } else if cur.as_ref().is_some_and(|c| c.rev == rev) || (cur.is_none() && file.exists()) {
            "ready"
        } else if cur.is_some() {
            "stale"
        } else {
            "none"
        };
        match &cur {
            Some(c) => json!({
                "state": state, "tracks": c.tracks, "entries": c.entries, "bytes": c.bytes, "built_at_ms": c.built_at_ms,
            }),
            None => {
                let (tracks, entries, bytes, built) = peek_file(&file).unwrap_or((0, 0, 0, None));
                json!({ "state": state, "tracks": tracks, "entries": entries, "bytes": bytes, "built_at_ms": built })
            }
        }
    }

    fn progress(&self, phase: &str, pct: u32) {
        self.ctx
            .bus
            .latest_throttled("index.progress", json!({ "phase": phase, "pct": pct }));
    }

    /// Returns an index for the current `library_rev`: the loaded one, the file on disk, or a
    /// fresh build. `force` skips both caches and answers `E_BUSY` while another build runs;
    /// every other caller waits for that build, so that the warm-up after compile / import /
    /// restore never makes `listen.start` fail (02 §7.4).
    pub fn ensure(&self, force: bool) -> Result<Arc<LoadedIndex>> {
        let _gate = if force {
            self.gate.try_lock().ok_or_else(|| {
                ApiError::new(ErrorCode::Busy, "an index build is already running")
            })?
        } else {
            self.gate.lock()
        };
        self.building.store(true, Ordering::SeqCst);
        let _guard = BuildingGuard(&self.building);

        for attempt in 0..3 {
            let rev = self.ctx.db.read(library_rev)?;
            if !force && attempt == 0 {
                if let Some(c) = self.current().filter(|c| c.rev == rev) {
                    return Ok(c);
                }
            }
            let path = self.ctx.paths.index.join(index_file_name(rev as u64));
            if !(force && attempt == 0) && path.exists() {
                self.progress("loading", 0);
                if let Ok(file) = self.open(&path) {
                    if file.header().library_rev == rev as u64
                        && file.header().algo_version == ALGO_VERSION
                    {
                        let loaded = self.finish_load(file, rev, &path)?;
                        self.progress("loading", 100);
                        return Ok(loaded);
                    }
                    let _ = std::fs::remove_file(&path);
                }
            }
            match self.build(rev) {
                Ok(Some(loaded)) => return Ok(loaded),
                Ok(None) => continue, // unusable blobs were demoted and the revision moved: retry
                Err(e) => return Err(e),
            }
        }
        Err(ApiError::new(
            ErrorCode::IndexCorrupt,
            "the index could not be built",
        ))
    }

    fn eligible(&self) -> Result<Vec<BuildTrack>> {
        self.ctx.db.read(|c| {
            let mut st = c.prepare(&format!(
                "SELECT id, dup_group FROM tracks WHERE {} ORDER BY id",
                indexable_sql()
            ))?;
            let rows = st.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))
            })?;
            let mut v = Vec::new();
            for r in rows {
                let (id, group) = r?;
                v.push(BuildTrack {
                    track_id: id,
                    group_id: group.unwrap_or(0),
                    blob_path: self.ctx.paths.blob(id),
                });
            }
            Ok(v)
        })
    }

    /// `Ok(None)` = some blobs were unusable and have been demoted (`library_rev` moved on).
    fn build(&self, rev: i64) -> Result<Option<Arc<LoadedIndex>>> {
        let tracks = self.eligible()?;
        if tracks.is_empty() {
            return Err(ApiError::new(
                ErrorCode::IndexEmpty,
                "no compiled tracks to index",
            ));
        }
        self.progress("building", 0);
        let result = build_index(
            tracks,
            rev as u64,
            &self.ctx.paths.index,
            &self.ctx.paths.tmp,
            &mut |pct| self.progress("building", pct),
        )?;
        if !result.bad_track_ids.is_empty() {
            self.demote(&result.bad_track_ids)?;
            let _ = std::fs::remove_file(&result.path);
            return Ok(None);
        }
        let file = self.open(&result.path)?;
        let loaded = self.finish_load(file, rev, &result.path)?;
        cleanup_old_indexes(&self.ctx.paths.index, &result.path);
        self.progress("building", 100);
        Ok(Some(loaded))
    }

    /// Unusable blobs → `failed(E_INDEX_CORRUPT)`, no longer indexable; one `library_rev` bump.
    fn demote(&self, ids: &[i64]) -> Result<()> {
        self.ctx.db.tx(|tx| {
            for id in ids {
                tx.execute(
                    "UPDATE tracks SET status = 'failed', error_code = ?1, error_message = 'fingerprint file is damaged', \
                     fp_count = NULL, fp_bytes = NULL, fp_crc32 = NULL, algo_version = NULL, queue_pos = NULL WHERE id = ?2",
                    params![ErrorCode::IndexCorrupt.as_str(), id],
                )?;
            }
            bump_library_rev(tx)?;
            Ok(())
        })?;
        let rev = self.ctx.db.read(library_rev)?;
        self.ctx.bus.library_changed(rev, "compile", ids);
        Ok(())
    }

    /// Opens an index file: read into RAM when it fits `listen.index_ram_mb`, memory-mapped otherwise.
    fn open(
        &self,
        path: &std::path::Path,
    ) -> Result<crate::index::format::IndexFile<crate::index::mmap::MappedFile>> {
        let limit_mb = self.ctx.settings.index_ram_limit_mb();
        let in_ram = std::fs::metadata(path).is_ok_and(|m| fits_in_ram(m.len(), limit_mb));
        open_index_with(path, in_ram)
    }

    fn finish_load(
        &self,
        file: crate::index::format::IndexFile<crate::index::mmap::MappedFile>,
        rev: i64,
        path: &std::path::Path,
    ) -> Result<Arc<LoadedIndex>> {
        let hdr = *file.header();
        let names: HashMap<i64, String> = self.ctx.db.read(|c| {
            let mut st = c.prepare("SELECT id, display_name FROM tracks")?;
            let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            Ok(rows.collect::<std::result::Result<HashMap<_, _>, _>>()?)
        })?;
        let meta = std::fs::metadata(path)?;
        let built_at = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or_else(now_ms);
        let loaded = Arc::new(LoadedIndex {
            source: Arc::new(file),
            names: Arc::new(names),
            rev,
            tracks: hdr.track_count,
            entries: hdr.entry_count,
            bytes: meta.len(),
            built_at_ms: built_at,
        });
        *self.current.lock() = Some(loaded.clone());
        Ok(loaded)
    }

    /// Forgets the loaded index (restore / shutdown).
    pub fn drop_current(&self) {
        *self.current.lock() = None;
    }
}

/// Whether an index file of `len` bytes may be read into RAM under a limit of `limit_mb`.
fn fits_in_ram(len: u64, limit_mb: u64) -> bool {
    len <= limit_mb.saturating_mul(1 << 20)
}

/// `(tracks, entries, bytes, mtime)` from the file header without mapping the whole file.
fn peek_file(path: &std::path::Path) -> Option<(u32, u64, u64, Option<i64>)> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = [0u8; 80];
    f.read_exact(&mut h).ok()?;
    if &h[0..4] != b"AIIX" {
        return None;
    }
    let tracks = u32::from_le_bytes([h[16], h[17], h[18], h[19]]);
    let mut e = [0u8; 8];
    e.copy_from_slice(&h[24..32]);
    let meta = f.metadata().ok()?;
    let built = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64);
    Some((tracks, u64::from_le_bytes(e), meta.len(), built))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::engine::test_support::{TestEngine, TestFile};
    use crate::error::ErrorCode;

    #[test]
    fn a_running_build_is_waited_for_but_a_forced_rebuild_is_refused() {
        let e = TestEngine::new();
        let ids = e.import_files(&[("a.mp3", TestFile::Music(1))]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();

        let index = &e.engine.index;
        let held = index.gate.lock(); // stands for a build running on another thread
        assert_eq!(index.ensure(true).err().unwrap().code, ErrorCode::Busy);
        std::thread::scope(|s| {
            let waiter = s.spawn(|| index.ensure(false).map(|i| i.tracks));
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(!waiter.is_finished());
            drop(held);
            assert_eq!(waiter.join().unwrap().unwrap(), 1);
        });
    }

    #[test]
    fn the_listening_index_is_read_into_ram_while_it_fits_the_limit() {
        assert!(super::fits_in_ram(10 << 20, 256));
        assert!(
            super::fits_in_ram(256 << 20, 256),
            "exactly the limit still fits"
        );
        assert!(!super::fits_in_ram((256 << 20) + 1, 256));
        assert!(!super::fits_in_ram(1, 0));

        let e = TestEngine::new();
        let ids = e.import_files(&[("a.mp3", TestFile::Music(1))]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        let index = &e.engine.index;
        index.ensure(false).unwrap();
        let path = std::fs::read_dir(&index.ctx.paths.index)
            .unwrap()
            .filter_map(|x| x.ok())
            .map(|x| x.path())
            .find(|p| p.extension().is_some_and(|x| x == "aiix"))
            .expect("an index file");
        let file = index.open(&path).unwrap();
        assert!(
            file.container().is_in_ram(),
            "automatic limit holds a tiny index"
        );
    }
}
