//! `.aidb` (zip): a full copy of the database and all fingerprints. Export streams into a file
//! descriptor; import REPLACES the current data atomically (old files are kept until the swap
//! succeeded, any error rolls everything back).

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::db::{bump_library_rev, library_rev, meta_set, DB_SCHEMA_VERSION};
use crate::engine::listen::Phase;
use crate::engine::Engine;
use crate::error::{ApiError, ErrorCode, Result};
use crate::events::now_ms;
use crate::fp::blob;
use crate::index::build::cleanup_old_indexes;
use crate::pack::Release;

const MAX_DB_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_BLOB_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 200_000;
const SPARE_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: u32,
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    algo_version: u32,
    schema_version: i64,
    #[serde(default)]
    created_ms: i64,
    #[serde(default)]
    track_count: i64,
    #[serde(default)]
    library_rev: i64,
}

fn corrupt(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::PackCorrupt, msg)
}

fn entry_ok(name: &str) -> bool {
    name == "manifest.json"
        || name == "db.sqlite"
        || name
            .strip_prefix("fp/")
            .and_then(|r| r.strip_suffix(".aifp"))
            .is_some_and(|d| {
                !d.is_empty() && d.len() <= 20 && d.bytes().all(|b| b.is_ascii_digit())
            })
}

fn deflate1() -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(1))
}

/// `backup.export_to_fd`.
pub fn export(engine: &Engine, out: File) -> Result<Value> {
    let ctx = &engine.ctx;
    if engine.backup_busy.swap(true, Ordering::SeqCst) {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "another backup operation is running",
        ));
    }
    let _release = Release(&engine.backup_busy);

    let stamp = now_ms();
    let snapshot = ctx.paths.tmp.join(format!("backup-{stamp}.sqlite"));
    ctx.db.snapshot_to(&snapshot)?;
    let result = (|| -> Result<Value> {
        let (tracks, rev, with_fp): (i64, i64, Vec<i64>) = ctx.db.read(|c| {
            let tracks = c.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))?;
            let mut st =
                c.prepare("SELECT id FROM tracks WHERE fp_bytes IS NOT NULL ORDER BY id")?;
            let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
            Ok((
                tracks,
                library_rev(c)?,
                rows.collect::<std::result::Result<Vec<_>, _>>()?,
            ))
        })?;
        let mut zip = ZipWriter::new(out);
        let manifest = Manifest {
            format: 1,
            app_version: ctx.cfg.app_version.clone(),
            algo_version: crate::params::ALGO_VERSION as u32,
            schema_version: DB_SCHEMA_VERSION,
            created_ms: stamp,
            track_count: tracks,
            library_rev: rev,
        };
        zip.start_file("manifest.json", deflate1())
            .map_err(zip_io)?;
        zip.write_all(&serde_json::to_vec(&manifest)?)?;
        zip.start_file("db.sqlite", deflate1()).map_err(zip_io)?;
        std::io::copy(&mut File::open(&snapshot)?, &mut zip)?;
        let total = with_fp.len();
        for (n, id) in with_fp.iter().enumerate() {
            let Ok(mut f) = File::open(ctx.paths.blob(*id)) else {
                continue;
            };
            zip.start_file(format!("fp/{id}.aifp"), deflate1())
                .map_err(zip_io)?;
            std::io::copy(&mut f, &mut zip)?;
            ctx.bus.latest_throttled(
                "pack.progress",
                json!({ "phase": "export", "done": n + 1, "total": total }),
            );
        }
        let file = zip.finish().map_err(zip_io)?;
        file.sync_all()?;
        Ok(json!({ "bytes": file.metadata()?.len(), "tracks": tracks }))
    })();
    let _ = std::fs::remove_file(&snapshot);
    result
}

fn zip_io(e: zip::result::ZipError) -> ApiError {
    match e {
        zip::result::ZipError::Io(io) => io.into(),
        other => ApiError::new(ErrorCode::Io, other.to_string()),
    }
}

/// Everything unpacked and verified, not yet swapped in.
struct Restored {
    dir: PathBuf,
    db: PathBuf,
    fp: PathBuf,
}

fn extract(engine: &Engine, input: File, stamp: i64) -> Result<Restored> {
    let ctx = &engine.ctx;
    let mut ar =
        ZipArchive::new(input).map_err(|e| corrupt(format!("not a backup archive: {e}")))?;
    if ar.len() > MAX_ENTRIES || ar.file_names().any(|n| !n.is_ok_and(|n| entry_ok(&n))) {
        return Err(corrupt("unexpected archive content"));
    }
    let manifest: Manifest = {
        let entry = ar
            .by_name("manifest.json")
            .map_err(|_| corrupt("manifest.json is missing"))?;
        if entry.size() > 1024 * 1024 {
            return Err(corrupt("manifest is too large"));
        }
        let mut text = String::new();
        entry
            .take(1024 * 1024)
            .read_to_string(&mut text)
            .map_err(|e| corrupt(e.to_string()))?;
        serde_json::from_str(&text).map_err(|e| corrupt(format!("manifest: {e}")))?
    };
    if manifest.format != 1
        || manifest.schema_version > DB_SCHEMA_VERSION
        || manifest.schema_version < 1
    {
        return Err(ApiError::new(
            ErrorCode::PackIncompatible,
            "backup was made by an incompatible version",
        ));
    }

    let mut need = 0u64;
    for i in 0..ar.len() {
        need += ar.by_index(i).map(|e| e.size()).unwrap_or(0);
    }
    if let Some(free) = crate::host::fd::free_space(&ctx.paths.root) {
        if need.saturating_mul(2) > free.saturating_sub(SPARE_BYTES) {
            return Err(ApiError::new(
                ErrorCode::StorageFull,
                "not enough free space to restore",
            ));
        }
    }

    let dir = ctx.paths.tmp.join(format!("restore-{stamp}"));
    let fp = dir.join("fp");
    std::fs::create_dir_all(&fp)?;
    let result = (|| -> Result<Restored> {
        for i in 0..ar.len() {
            let mut entry = ar.by_index(i).map_err(|e| corrupt(e.to_string()))?;
            let name = entry
                .name()
                .map_err(|e| corrupt(e.to_string()))?
                .into_owned();
            let (dest, limit) = match name.as_str() {
                "manifest.json" => continue,
                "db.sqlite" => (dir.join("db.sqlite"), MAX_DB_BYTES),
                n => (dir.join(n), MAX_BLOB_BYTES),
            };
            if entry.size() > limit {
                return Err(corrupt("entry is too large"));
            }
            let mut out = File::create(&dest)?;
            std::io::copy(&mut (&mut entry).take(limit + 1), &mut out)?;
            out.sync_all()?;
        }
        let db = dir.join("db.sqlite");
        if !db.exists() {
            return Err(corrupt("db.sqlite is missing"));
        }
        Ok(Restored {
            dir: dir.clone(),
            db,
            fp,
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result
}

/// Checks the restored database and every blob it claims, then normalises it for use.
fn verify_and_prepare(r: &Restored) -> Result<i64> {
    let conn = Connection::open(&r.db).map_err(|e| corrupt(format!("database: {e}")))?;
    let ok: String = conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|e| corrupt(format!("database: {e}")))?;
    if ok != "ok" {
        return Err(corrupt("the backup database is damaged"));
    }
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if !(1..=DB_SCHEMA_VERSION).contains(&version) {
        return Err(ApiError::new(
            ErrorCode::PackIncompatible,
            "unsupported database schema",
        ));
    }

    let claimed: Vec<(i64, i64, i64)> = {
        let mut st = conn.prepare(
            "SELECT id, fp_bytes, COALESCE(fp_crc32, -1) FROM tracks WHERE fp_bytes IS NOT NULL",
        )?;
        let rows = st.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    for (id, bytes, crc) in claimed {
        let path = r.fp.join(format!("{id}.aifp"));
        let data =
            std::fs::read(&path).map_err(|_| corrupt(format!("blob of track {id} is missing")))?;
        let hdr = blob::validate_bytes(&data).map_err(|e| corrupt(e.message))?;
        if data.len() as i64 != bytes || (crc >= 0 && hdr.payload_crc as i64 != crc) {
            return Err(corrupt(format!(
                "blob of track {id} does not match the database"
            )));
        }
    }

    // Interrupted work does not survive a restore; the library revision moves on.
    conn.execute(
        "UPDATE tracks SET queue_pos = NULL, status = CASE WHEN outdated_reason IS NOT NULL THEN 'outdated' \
         WHEN error_code IS NOT NULL THEN 'failed' WHEN fp_bytes IS NOT NULL THEN 'compiled' ELSE 'new' END \
         WHERE status IN ('queued','compiling')",
        [],
    )?;
    meta_set(&conn, "queue_desired", "idle")?;
    meta_set(&conn, "listen_desired", "0")?;
    bump_library_rev(&conn)?;
    let tracks: i64 = conn.query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))?;
    // Leave a self-contained main file (no WAL sidecars) for the swap.
    let _: String = conn.query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))?;
    drop(conn);
    for s in ["-wal", "-shm"] {
        let mut n = r.db.as_os_str().to_os_string();
        n.push(s);
        let _ = std::fs::remove_file(PathBuf::from(n));
    }
    Ok(tracks)
}

fn rename_dir(from: &Path, to: &Path) -> Result<()> {
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::rename(from, to)?;
    Ok(())
}

/// `backup.import_from_fd`: only while the queue and the listening are idle.
pub fn import(engine: &Engine, input: File) -> Result<Value> {
    let ctx = &engine.ctx;
    if !engine.compile.is_idle() || engine.listen_phase() != Phase::Idle {
        return Err(ApiError::new(
            ErrorCode::State,
            "stop the queue and the listening before restoring",
        ));
    }
    if engine.pack_busy.load(Ordering::SeqCst) {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "a pack operation is running",
        ));
    }
    if engine.backup_busy.swap(true, Ordering::SeqCst) {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "another backup operation is running",
        ));
    }
    let _release = Release(&engine.backup_busy);

    let stamp = now_ms();
    let restored = extract(engine, input, stamp)?;
    let outcome = (|| -> Result<i64> {
        let tracks = verify_and_prepare(&restored)?;

        // Atomic swap with rollback: fp/ first, then the database file.
        let old = ctx.paths.tmp.join(format!("old-{stamp}"));
        std::fs::create_dir_all(&old)?;
        rename_dir(&ctx.paths.fp, &old.join("fp"))?;
        if let Err(e) = rename_dir(&restored.fp, &ctx.paths.fp) {
            let _ = rename_dir(&old.join("fp"), &ctx.paths.fp);
            return Err(e);
        }
        if let Err(e) = ctx
            .db
            .replace_with(&ctx.paths.root, &restored.db, &old.join("db"), stamp)
        {
            let _ = std::fs::remove_dir_all(&ctx.paths.fp);
            let _ = rename_dir(&old.join("fp"), &ctx.paths.fp);
            return Err(e);
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(tracks)
    })();
    let _ = std::fs::remove_dir_all(&restored.dir);
    let tracks = outcome?;

    // The new database is live: refresh everything derived from it.
    ctx.settings.reload(&ctx.db)?;
    engine.index.drop_current();
    cleanup_old_indexes(&ctx.paths.index, Path::new("/nonexistent"));
    let rev = ctx.db.read(library_rev)?;
    ctx.bus.library_changed(rev, "restore", &[]);
    ctx.bus.collection_changed();
    ctx.bus.flush_all(); // a restore is a one-off: do not leave `library.changed` waiting in the 4 Hz coalescer
    ctx.bus.reliable("history.changed", json!({}));
    ctx.bus.reliable(
        "settings.changed",
        json!({ "values": ctx.settings.values() }),
    );
    ctx.bus.latest("queue.state", engine.compile.state_json());
    engine.spawn_maintenance();
    Ok(json!({ "tracks": tracks }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::test_support::{TestEngine, TestFile};

    fn compiled(seeds: &[u64]) -> (TestEngine, Vec<i64>) {
        let e = TestEngine::new();
        let names: Vec<String> = seeds.iter().map(|s| format!("b{s}.mp3")).collect();
        let files: Vec<(&str, TestFile)> = names
            .iter()
            .zip(seeds)
            .map(|(n, s)| (n.as_str(), TestFile::Music(*s)))
            .collect();
        let ids = e.import_files(&files);
        e.call("queue.add", json!({"selection": {"ids": ids.clone()}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        (e, ids)
    }

    fn backup_file(e: &TestEngine) -> PathBuf {
        let p = e.dir.path().join("b.aidb");
        let out = export(&e.engine, File::create(&p).unwrap()).unwrap();
        assert_eq!(
            out["bytes"].as_u64().unwrap(),
            std::fs::metadata(&p).unwrap().len()
        );
        p
    }

    #[test]
    fn entry_names() {
        assert!(entry_ok("db.sqlite") && entry_ok("manifest.json") && entry_ok("fp/12.aifp"));
        assert!(
            !entry_ok("../db.sqlite")
                && !entry_ok("fp/x.aifp")
                && !entry_ok("fp/.aifp")
                && !entry_ok("other")
        );
    }

    #[test]
    fn restore_replaces_everything_and_recognition_data_survives() {
        let (a, ids) = compiled(&[91, 92]);
        a.call(
            "settings.set",
            json!({"patch": {"ui.theme": "dark", "listen.window_s": 20}}),
        )
        .unwrap();
        let c = a
            .call("collection.create", json!({"name": "Улюблені"}))
            .unwrap()["collection"]["id"]
            .as_i64()
            .unwrap();
        a.call(
            "collection.add_tracks",
            json!({"id": c, "selection": {"ids": [ids[0]]}}),
        )
        .unwrap();
        let file = backup_file(&a);

        let (b, _) = compiled(&[93]);
        b.call("settings.set", json!({"patch": {"ui.theme": "light"}}))
            .unwrap();
        let r = import(&b.engine, File::open(&file).unwrap()).unwrap();
        assert_eq!(r["tracks"], 2);
        assert_eq!(
            b.engine.ctx.db.cached_rev(),
            b.engine.ctx.db.read(library_rev).unwrap(),
            "the cached revision follows the restored database"
        );
        let stats = b.call("library.stats", json!({})).unwrap();
        assert_eq!(
            (stats["total"].as_i64(), stats["indexable_count"].as_i64()),
            (Some(2), Some(2))
        );
        assert_eq!(
            b.call("settings.get", json!({})).unwrap()["values"]["ui.theme"],
            "dark"
        );
        assert_eq!(
            b.call("settings.get", json!({})).unwrap()["values"]["listen.window_s"],
            20
        );
        assert_eq!(
            b.call("collection.list", json!({})).unwrap()["collections"][0]["name"],
            "Улюблені"
        );
        b.rebuild_index();
        assert_eq!(
            b.call("library.stats", json!({})).unwrap()["index"]["tracks"],
            2
        );
        // the old data is gone, the temp areas are clean
        assert!(std::fs::read_dir(b.root().join("tmp")).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("restore-")));
        let ev = b.events();
        assert!(ev
            .iter()
            .any(|e| e["event"] == "library.changed" && e["data"]["reason"] == "restore"));
        assert!(ev.iter().any(|e| e["event"] == "settings.changed"));
    }

    #[test]
    fn restore_is_refused_while_busy_and_damage_rolls_back() {
        let (a, ids) = compiled(&[101]);
        let good = backup_file(&a);
        let (b, bids) = compiled(&[102, 103]);

        // damaged blob inside the archive → refused, nothing changed
        let (mut ar, _) = (ZipArchive::new(File::open(&good).unwrap()).unwrap(), 0);
        let mut blob_bytes = Vec::new();
        ar.by_name(&format!("fp/{}.aifp", ids[0]))
            .unwrap()
            .read_to_end(&mut blob_bytes)
            .unwrap();
        let last = blob_bytes.len() - 1;
        blob_bytes[last] ^= 0xFF;
        let mut db_bytes = Vec::new();
        ar.by_name("db.sqlite")
            .unwrap()
            .read_to_end(&mut db_bytes)
            .unwrap();
        let mut man = Vec::new();
        ar.by_name("manifest.json")
            .unwrap()
            .read_to_end(&mut man)
            .unwrap();
        let bad = b.dir.path().join("bad.aidb");
        let mut z = ZipWriter::new(File::create(&bad).unwrap());
        z.start_file("manifest.json", deflate1()).unwrap();
        z.write_all(&man).unwrap();
        z.start_file("db.sqlite", deflate1()).unwrap();
        z.write_all(&db_bytes).unwrap();
        z.start_file(format!("fp/{}.aifp", ids[0]), deflate1())
            .unwrap();
        z.write_all(&blob_bytes).unwrap();
        z.finish().unwrap();
        let e = import(&b.engine, File::open(&bad).unwrap()).unwrap_err();
        assert_eq!(e.code, ErrorCode::PackCorrupt);
        assert_eq!(
            b.call("library.stats", json!({})).unwrap()["by_status"]["compiled"],
            2,
            "the library is untouched"
        );
        assert!(b.blob_path(bids[0]).exists());

        // not a zip at all
        let junk = b.dir.path().join("junk.aidb");
        std::fs::write(&junk, b"junk").unwrap();
        assert_eq!(
            import(&b.engine, File::open(&junk).unwrap())
                .unwrap_err()
                .code,
            ErrorCode::PackCorrupt
        );

        // busy queue
        let slow = b.import_files(&[("slow.mp3", TestFile::Slow)]);
        b.call("queue.add", json!({"selection": {"ids": slow.clone()}}))
            .unwrap();
        b.call("queue.start", json!({})).unwrap();
        b.wait_until(|| {
            b.call("queue.state", json!({})).unwrap()["current"]["id"] == json!(slow[0])
        });
        assert_eq!(
            import(&b.engine, File::open(&good).unwrap())
                .unwrap_err()
                .code,
            ErrorCode::State
        );
        b.call("queue.cancel", json!({})).unwrap();
        b.wait_queue_idle();
    }

    #[test]
    fn restore_resets_interrupted_work() {
        let (a, ids) = compiled(&[111]);
        let extra = a.import_files(&[("later.mp3", TestFile::Music(112))]);
        a.call("queue.add", json!({"selection": {"ids": extra.clone()}}))
            .unwrap(); // stays queued: queue not started
        let file = backup_file(&a);
        let (b, _) = compiled(&[113]);
        import(&b.engine, File::open(&file).unwrap()).unwrap();
        let t = b.call("library.get", json!({"id": extra[0]})).unwrap();
        assert_eq!(t["track"]["status"], "new", "queued → previous status");
        assert_eq!(b.call("queue.state", json!({})).unwrap()["remaining"], 0);
        assert_eq!(b.desired("queue_desired"), "idle");
        let _ = ids;
    }
}
