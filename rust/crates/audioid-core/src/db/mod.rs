//! SQLite layer (02 §12): two connections (writer / reader), WAL, transactional migrations via
//! `PRAGMA user_version`, `quick_check` at start with quarantine of a corrupt database.
//! All values are bound parameters; sort columns come from allow-lists (see `tracks.rs`).

pub mod collections;
pub mod history;
pub mod tracks;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, Transaction};

use crate::error::{ApiError, ErrorCode, Result};

pub const DB_SCHEMA_VERSION: i64 = 1;
const INIT_SQL: &str = include_str!("migrations/001_init.sql");
pub const DB_FILE: &str = "audioid.db";

pub struct Db {
    writer: Mutex<Connection>,
    reader: Mutex<Connection>,
    /// `library_rev` as of the last committed write; `cached_rev` reads it without touching SQLite.
    rev: AtomicI64,
}

pub struct OpenedDb {
    pub db: Db,
    /// The previous database failed `quick_check` and was moved aside; the caller raises `E_DB`.
    pub recovered_from_corruption: bool,
}

fn configure(conn: &Connection) -> Result<()> {
    conn.busy_timeout(Duration::from_millis(5000))?;
    // journal_mode returns a row, so it cannot go through execute().
    let _mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
    Ok(())
}

fn migrate(conn: &mut Connection, now_ms: i64) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > DB_SCHEMA_VERSION {
        return Err(ApiError::new(
            ErrorCode::Db,
            format!("database schema {version} is newer than this app ({DB_SCHEMA_VERSION})"),
        ));
    }
    if version < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(INIT_SQL)?;
        for (k, v) in [
            ("library_rev", "0".to_string()),
            ("queue_desired", "idle".to_string()),
            ("listen_desired", "0".to_string()),
            ("created_at_ms", now_ms.to_string()),
        ] {
            tx.execute(
                "INSERT OR IGNORE INTO meta(key, value) VALUES (?1, ?2)",
                rusqlite::params![k, v],
            )?;
        }
        tx.pragma_update(None, "user_version", 1)?;
        tx.commit()?;
    }
    Ok(())
}

fn quick_check_ok(conn: &Connection) -> bool {
    conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))
        .map(|s| s == "ok")
        .unwrap_or(false)
}

fn open_writer(path: &Path, now_ms: i64) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    configure(&conn)?;
    if !quick_check_ok(&conn) {
        return Err(ApiError::new(ErrorCode::Db, "quick_check failed"));
    }
    migrate(&mut conn, now_ms)?;
    Ok(conn)
}

impl Db {
    /// Opens `<dir>/audioid.db`, creating or migrating it. A database that fails `quick_check`
    /// (or cannot be opened at all) is renamed to `audioid.db.corrupt-<ts>` and replaced.
    pub fn open(dir: &Path, now_ms: i64) -> Result<OpenedDb> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(DB_FILE);
        let (writer, recovered) = match open_writer(&path, now_ms) {
            Ok(c) => (c, false),
            Err(e)
                if e.code == ErrorCode::Db
                    && path.exists()
                    && !e.message.contains("newer than this app") =>
            {
                quarantine(&path, now_ms);
                (open_writer(&path, now_ms)?, true)
            }
            Err(e) => return Err(e),
        };
        let reader = Connection::open(&path)?;
        configure(&reader)?;
        let rev = library_rev(&writer).unwrap_or(0);
        Ok(OpenedDb {
            db: Db {
                writer: Mutex::new(writer),
                reader: Mutex::new(reader),
                rev: AtomicI64::new(rev),
            },
            recovered_from_corruption: recovered,
        })
    }

    /// `library_rev` without a query: the value after the last committed `write`, `tx` or `replace_with`.
    pub fn cached_rev(&self) -> i64 {
        self.rev.load(Ordering::Acquire)
    }

    /// Re-reads the revision from the writer connection (call while its lock is held). Keeps the old
    /// value if it cannot be read.
    fn refresh_rev(&self, writer: &Connection) {
        if let Ok(rev) = library_rev(writer) {
            self.rev.store(rev, Ordering::Release);
        }
    }

    pub fn write<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut g = self.writer.lock();
        // Refreshed on error too: `f` may have committed statements before it failed.
        let out = f(&mut g);
        self.refresh_rev(&g);
        out
    }

    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        f(&self.reader.lock())
    }

    /// One writer transaction: committed if `f` returns `Ok`, rolled back otherwise.
    pub fn tx<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut g = self.writer.lock();
        let tx = g.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        self.refresh_rev(&g);
        Ok(out)
    }

    /// Swaps the database file for `restored` (a complete SQLite file) in `dir`, keeping the old
    /// files in `old_dir`. Both connections are replaced; on any failure the old files are put back.
    pub fn replace_with(
        &self,
        dir: &Path,
        restored: &Path,
        old_dir: &Path,
        now_ms: i64,
    ) -> Result<()> {
        let mut w = self.writer.lock();
        let mut r = self.reader.lock();
        // Release the files: swap the live connections for throw-away in-memory ones.
        let old_w = std::mem::replace(&mut *w, Connection::open_in_memory()?);
        let old_r = std::mem::replace(&mut *r, Connection::open_in_memory()?);
        drop(old_w);
        drop(old_r);

        let live = dir.join(DB_FILE);
        let sidecars = ["", "-wal", "-shm"];
        let sidecar = |base: &Path, s: &str| -> PathBuf {
            let mut n = base.as_os_str().to_os_string();
            n.push(s);
            PathBuf::from(n)
        };
        let result = (|| -> Result<()> {
            std::fs::create_dir_all(old_dir)?;
            for s in sidecars {
                let from = sidecar(&live, s);
                if from.exists() {
                    std::fs::rename(&from, old_dir.join(from.file_name().unwrap_or_default()))?;
                }
            }
            std::fs::rename(restored, &live)?;
            let mut conn = open_writer(&live, now_ms)?;
            // `open_writer` migrated and checked it; a second connection serves reads.
            let reader = Connection::open(&live)?;
            configure(&reader)?;
            std::mem::swap(&mut *w, &mut conn);
            *r = reader;
            Ok(())
        })();
        if result.is_err() {
            // Put the old database back and reopen it.
            let _ = std::fs::remove_file(&live);
            for s in sidecars {
                let name = sidecar(&live, s);
                let saved = old_dir.join(name.file_name().unwrap_or_default());
                if saved.exists() {
                    let _ = std::fs::rename(&saved, &name);
                }
            }
            if let (Ok(c), Ok(rd)) = (open_writer(&live, now_ms), Connection::open(&live)) {
                let _ = configure(&rd);
                *w = c;
                *r = rd;
            }
        }
        self.refresh_rev(&w);
        result
    }

    /// Consistent snapshot of the whole database into `dest` (`VACUUM INTO`, SQLite >= 3.27).
    pub fn snapshot_to(&self, dest: &Path) -> Result<()> {
        let _ = std::fs::remove_file(dest);
        let path = dest.to_string_lossy().into_owned();
        self.write(|c| {
            c.execute("VACUUM INTO ?1", [path])?;
            Ok(())
        })
    }
}

fn quarantine(path: &Path, now_ms: i64) {
    let target = |suffix: &str| -> PathBuf {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        PathBuf::from(name)
    };
    let _ = std::fs::rename(path, target(&format!(".corrupt-{now_ms}")));
    let _ = std::fs::remove_file(target("-wal"));
    let _ = std::fs::remove_file(target("-shm"));
}

pub fn meta_get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

pub fn library_rev(conn: &Connection) -> Result<i64> {
    Ok(meta_get(conn, "library_rev")?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0))
}

/// `library_rev += 1` — only inside transactions that change the set or quality of fingerprints.
pub fn bump_library_rev(conn: &Connection) -> Result<i64> {
    let next = library_rev(conn)? + 1;
    meta_set(conn, "library_rev", &next.to_string())?;
    Ok(next)
}

/// Runs `f` over `ids` in chunks of 500 (SQLite variable limit friendly `IN (…)` lists).
pub fn for_chunks<T>(ids: &[i64], mut f: impl FnMut(&[i64]) -> Result<T>) -> Result<Vec<T>> {
    ids.chunks(500).map(&mut f).collect()
}

/// `?,?,?` for `n` parameters.
pub fn placeholders(n: usize) -> String {
    let mut s = String::with_capacity(n * 2);
    for i in 0..n {
        if i > 0 {
            s.push(',');
        }
        s.push('?');
    }
    s
}

#[cfg(test)]
pub(crate) fn test_db() -> (tempfile::TempDir, Db) {
    let dir = tempfile::tempdir().unwrap();
    let opened = Db::open(dir.path(), 1_000).unwrap();
    (dir, opened.db)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bundled SQLite must not carry modules the app never uses (`rust/.cargo/config.toml`).
    #[test]
    fn sqlite_is_built_without_unused_modules() {
        let (_d, db) = test_db();
        let opts: Vec<String> = db
            .read(|c| {
                let mut st = c.prepare("PRAGMA compile_options")?;
                let v = st
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                Ok(v)
            })
            .unwrap();
        for bad in [
            "ENABLE_FTS3",
            "ENABLE_FTS5",
            "ENABLE_RTREE",
            "ENABLE_DBSTAT_VTAB",
            "ENABLE_STAT4",
        ] {
            assert!(!opts.iter().any(|o| o == bad), "{bad} is still compiled in");
        }
    }

    #[test]
    fn fresh_database_has_schema_meta_and_version() {
        let (_d, db) = test_db();
        db.read(|c| {
            let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            assert_eq!(v, DB_SCHEMA_VERSION);
            assert_eq!(meta_get(c, "queue_desired")?.as_deref(), Some("idle"));
            assert_eq!(meta_get(c, "listen_desired")?.as_deref(), Some("0"));
            assert_eq!(library_rev(c)?, 0);
            let tables: i64 = c.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('meta','tracks','history','collections','collection_tracks','settings')",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(tables, 6);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn reopen_is_idempotent_and_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        {
            let db = Db::open(dir.path(), 1).unwrap().db;
            db.tx(|t| bump_library_rev(t).map(|_| ())).unwrap();
        }
        let opened = Db::open(dir.path(), 2).unwrap();
        assert!(!opened.recovered_from_corruption);
        assert_eq!(opened.db.read(library_rev).unwrap(), 1);
        assert_eq!(opened.db.cached_rev(), 1, "open reads the stored revision");
    }

    #[test]
    fn cached_rev_follows_commit_and_rollback() {
        let (_d, db) = test_db();
        assert_eq!(db.cached_rev(), 0);
        db.tx(|t| bump_library_rev(t).map(|_| ())).unwrap();
        assert_eq!(db.cached_rev(), 1);
        let failed: Result<()> = db.tx(|t| {
            bump_library_rev(t)?;
            Err(ApiError::internal("boom"))
        });
        assert!(failed.is_err());
        assert_eq!(db.cached_rev(), 1, "a rolled-back bump is not visible");
        db.write(|c| bump_library_rev(c).map(|_| ())).unwrap();
        assert_eq!(db.cached_rev(), 2);
        assert_eq!(db.read(library_rev).unwrap(), 2);
    }

    #[test]
    fn corrupt_database_is_quarantined_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(DB_FILE), vec![0x42u8; 8192]).unwrap();
        let opened = Db::open(dir.path(), 77).unwrap();
        assert!(opened.recovered_from_corruption);
        assert!(dir.path().join("audioid.db.corrupt-77").exists());
        assert_eq!(opened.db.read(library_rev).unwrap(), 0);
    }

    #[test]
    fn newer_schema_is_refused_not_quarantined() {
        let dir = tempfile::tempdir().unwrap();
        {
            let db = Db::open(dir.path(), 1).unwrap().db;
            db.write(|c| {
                c.pragma_update(None, "user_version", 99)?;
                Ok(())
            })
            .unwrap();
        }
        let e = Db::open(dir.path(), 2).err().unwrap();
        assert_eq!(e.code, ErrorCode::Db);
        assert!(dir.path().join(DB_FILE).exists());
    }

    #[test]
    fn transaction_rolls_back_on_error() {
        let (_d, db) = test_db();
        let r: Result<()> = db.tx(|t| {
            bump_library_rev(t)?;
            Err(ApiError::internal("boom"))
        });
        assert!(r.is_err());
        assert_eq!(db.read(library_rev).unwrap(), 0);
    }

    #[test]
    fn foreign_keys_and_check_constraints_are_enforced() {
        let (_d, db) = test_db();
        let bad_status = db.write(|c| {
            c.execute(
                "INSERT INTO tracks(uri,uri_kind,display_name,name_norm,name_sort,size_bytes,status,added_at_ms) VALUES('u','saf_doc','n','n','n',1,'bogus',0)",
                [],
            )?;
            Ok(())
        });
        assert!(bad_status.is_err());
        let bad_fk = db.write(|c| {
            c.execute(
                "INSERT INTO collection_tracks(collection_id,track_id,added_at_ms) VALUES(1,1,0)",
                [],
            )?;
            Ok(())
        });
        assert!(bad_fk.is_err());
    }

    #[test]
    fn snapshot_produces_an_openable_copy() {
        let (d, db) = test_db();
        db.tx(|t| bump_library_rev(t).map(|_| ())).unwrap();
        let dest = d.path().join("snap.sqlite");
        db.snapshot_to(&dest).unwrap();
        let c = Connection::open(&dest).unwrap();
        assert_eq!(library_rev(&c).unwrap(), 1);
    }

    #[test]
    fn placeholders_and_chunks() {
        assert_eq!(placeholders(3), "?,?,?");
        assert_eq!(placeholders(0), "");
        let ids: Vec<i64> = (0..1201).collect();
        let sizes = for_chunks(&ids, |c| Ok(c.len())).unwrap();
        assert_eq!(sizes, vec![500, 500, 201]);
    }
}
