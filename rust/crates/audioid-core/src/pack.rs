//! `.aipack` (zip): fingerprints without MP3, history or settings. Import is a MERGE and is
//! idempotent (02 §15.1). Entry names are whitelisted (`manifest.json`, `fp/<digits>.aifp`), so a
//! hostile archive cannot write outside the data directory (zip-slip) and nothing in it is executed.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::db::collections::{self, MAX_COLLECTIONS};
use crate::db::tracks::{resolve_selection, Selection};
use crate::db::{bump_library_rev, library_rev};
use crate::engine::Engine;
use crate::error::{ApiError, ErrorCode, Result};
use crate::events::now_ms;
use crate::fp::blob;
use crate::names::{name_norm, name_sort};
use crate::params::{ALGO_VERSION, MAX_SLOTS};
use crate::util::{atomic_write, hex};

pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_BLOB_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 70_000;
const CHUNK: usize = 50;
const SPARE_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub name: String,
    pub size: i64,
    #[serde(default)]
    pub duration_ms: Option<i64>,
    pub content_hash: String,
    #[serde(default)]
    pub compiled_at_ms: Option<i64>,
    pub fp_file: String,
    pub fp_count: u32,
    pub fp_crc32: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub kind: String,
    pub algo_version: u32,
    #[serde(default)]
    pub created_ms: i64,
    pub track_count: u32,
    #[serde(default)]
    pub collection_name: Option<String>,
    pub tracks: Vec<Record>,
}

fn corrupt(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::PackCorrupt, msg)
}

/// `^fp/\d{5,}\.aifp$` or `manifest.json`.
pub fn entry_name_ok(name: &str) -> bool {
    if name == "manifest.json" {
        return true;
    }
    name.strip_prefix("fp/")
        .and_then(|r| r.strip_suffix(".aifp"))
        .is_some_and(|digits| digits.len() >= 5 && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn unhex16(s: &str) -> Option<Vec<u8>> {
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    (0..16)
        .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

/// Opens the archive, checks every entry name and reads the manifest (`E_PACK_CORRUPT` on any problem).
pub fn read_manifest(file: File) -> Result<(ZipArchive<File>, Manifest)> {
    let mut ar = ZipArchive::new(file).map_err(|e| corrupt(format!("not a zip archive: {e}")))?;
    if ar.len() > MAX_ENTRIES {
        return Err(corrupt("too many entries"));
    }
    if ar.file_names().any(|n| !n.is_ok_and(|n| entry_name_ok(&n))) {
        return Err(corrupt("unexpected entry name"));
    }
    let manifest: Manifest = {
        let entry = ar
            .by_name("manifest.json")
            .map_err(|_| corrupt("manifest.json is missing"))?;
        if entry.size() > MAX_MANIFEST_BYTES {
            return Err(corrupt("manifest is too large"));
        }
        let mut text = String::new();
        entry
            .take(MAX_MANIFEST_BYTES)
            .read_to_string(&mut text)
            .map_err(|e| corrupt(format!("manifest: {e}")))?;
        serde_json::from_str(&text).map_err(|e| corrupt(format!("manifest: {e}")))?
    };
    if manifest.format != 1 || manifest.kind != "pack" {
        return Err(corrupt("not a fingerprint pack"));
    }
    Ok((ar, manifest))
}

/// `pack-info`: manifest plus a full CRC check of every blob. Does not touch any database.
pub fn inspect(file: File) -> Result<Value> {
    let (mut ar, m) = read_manifest(file)?;
    let mut bad = Vec::new();
    for r in &m.tracks {
        if read_blob(&mut ar, r).is_err() {
            bad.push(r.name.clone());
        }
    }
    Ok(json!({
        "format": m.format, "kind": m.kind, "algo_version": m.algo_version,
        "compatible": m.algo_version == ALGO_VERSION as u32,
        "created_ms": m.created_ms, "track_count": m.track_count,
        "collection_name": m.collection_name, "tracks": m.tracks.len(), "damaged": bad,
    }))
}

/// Reads and fully validates one blob of the archive against its manifest record.
fn read_blob(ar: &mut ZipArchive<File>, r: &Record) -> Result<Vec<u8>> {
    if !entry_name_ok(&r.fp_file) || r.fp_file == "manifest.json" {
        return Err(corrupt("bad blob name"));
    }
    let entry = ar
        .by_name(&r.fp_file)
        .map_err(|_| corrupt("blob is missing"))?;
    if entry.size() > MAX_BLOB_BYTES {
        return Err(corrupt("blob is too large"));
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry
        .take(MAX_BLOB_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| corrupt(format!("blob: {e}")))?;
    let h = blob::validate_bytes(&bytes).map_err(|e| corrupt(e.message))?;
    if h.algo_version != ALGO_VERSION
        || h.entry_count != r.fp_count
        || blob::payload_crc(&bytes) != r.fp_crc32
    {
        return Err(corrupt("blob does not match its manifest record"));
    }
    Ok(bytes)
}

fn stored() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
}

/// `pack.export_to_fd`. `collection_id` and `selection` are mutually exclusive.
pub fn export(
    engine: &Engine,
    out: File,
    collection_id: Option<i64>,
    selection: Option<Selection>,
) -> Result<Value> {
    if collection_id.is_some() && selection.is_some() {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "collection_id and selection are mutually exclusive",
        ));
    }
    let ctx = &engine.ctx;
    let (ids, collection_name): (Vec<i64>, Option<String>) = ctx.db.read(|c| {
        if let Some(cid) = collection_id {
            let name: String = c
                .query_row("SELECT name FROM collections WHERE id = ?1", [cid], |r| {
                    r.get(0)
                })
                .optional()?
                .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "collection not found"))?;
            let mut st = c.prepare(
                "SELECT track_id FROM collection_tracks WHERE collection_id = ?1 ORDER BY track_id",
            )?;
            let rows = st.query_map([cid], |r| r.get::<_, i64>(0))?;
            Ok((
                rows.collect::<std::result::Result<Vec<_>, _>>()?,
                Some(name),
            ))
        } else if let Some(sel) = &selection {
            Ok((resolve_selection(c, sel)?, None))
        } else {
            let mut st = c.prepare("SELECT id FROM tracks ORDER BY id")?;
            let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
            Ok((rows.collect::<std::result::Result<Vec<_>, _>>()?, None))
        }
    })?;

    engine
        .pack_busy
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let _release = Release(&engine.pack_busy);
    if engine.backup_busy.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "a backup operation is running",
        ));
    }

    let mut zip = ZipWriter::new(out);
    let mut records = Vec::new();
    let mut skipped = 0usize;
    let total = ids.len();
    for (n, id) in ids.iter().enumerate() {
        ctx.bus.latest_throttled(
            "pack.progress",
            json!({ "phase": "export", "done": n, "total": total }),
        );
        type Row = (
            String,
            i64,
            Option<i64>,
            Option<Vec<u8>>,
            Option<i64>,
            String,
            Option<i64>,
            Option<i64>,
            Option<i64>,
        );
        let row: Option<Row> = ctx.db.read(|c| {
            Ok(c.query_row(
                "SELECT display_name, size_bytes, duration_ms, content_hash, compiled_at_ms, status, algo_version, dup_of, fp_crc32 FROM tracks WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)),
            )
            .optional()?)
        })?;
        let Some((name, size, dur, hash, compiled_at, status, algo, dup_of, crc)) = row else {
            skipped += 1;
            continue;
        };
        let eligible = status == "compiled"
            && algo == Some(ALGO_VERSION as i64)
            && dup_of.is_none()
            && hash.as_ref().is_some_and(|h| h.len() == 16);
        let bytes = if eligible {
            std::fs::read(ctx.paths.blob(*id)).ok()
        } else {
            None
        };
        let valid = bytes.as_ref().is_some_and(|b| {
            blob::validate_bytes(b).is_ok() && Some(blob::payload_crc(b) as i64) == crc
        });
        let (Some(bytes), true, Some(hash)) = (bytes, valid, hash) else {
            skipped += 1;
            continue;
        };
        let fp_file = format!("fp/{:05}.aifp", records.len() + 1);
        zip.start_file(fp_file.clone(), stored()).map_err(zip_io)?;
        zip.write_all(&bytes)?;
        let entry_count = blob::parse_header(&bytes)?.entry_count;
        records.push(Record {
            name,
            size,
            duration_ms: dur,
            content_hash: hex(&hash),
            compiled_at_ms: compiled_at,
            fp_file,
            fp_count: entry_count,
            fp_crc32: blob::payload_crc(&bytes),
        });
    }
    let manifest = Manifest {
        format: 1,
        kind: "pack".into(),
        algo_version: ALGO_VERSION as u32,
        created_ms: now_ms(),
        track_count: records.len() as u32,
        collection_name,
        tracks: records,
    };
    let count = manifest.tracks.len();
    zip.start_file(
        "manifest.json",
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(1)),
    )
    .map_err(zip_io)?;
    zip.write_all(&serde_json::to_vec(&manifest)?)?;
    let file = zip.finish().map_err(zip_io)?;
    file.sync_all()?;
    ctx.bus.latest(
        "pack.progress",
        json!({ "phase": "export", "done": total, "total": total }),
    );
    Ok(json!({ "bytes": file.metadata()?.len(), "tracks": count, "skipped_not_compiled": skipped }))
}

fn zip_io(e: zip::result::ZipError) -> ApiError {
    match e {
        zip::result::ZipError::Io(io) => io.into(),
        other => ApiError::new(ErrorCode::Io, other.to_string()),
    }
}

/// Clears a busy flag when dropped.
pub(crate) struct Release<'a>(pub &'a std::sync::atomic::AtomicBool);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// `pack.import_from_fd`: MERGE in the strict order of 02 §15.1.
pub fn import(
    engine: &Engine,
    file: File,
    collection_id: Option<i64>,
    fallback_name: Option<&str>,
) -> Result<Value> {
    let ctx = &engine.ctx;
    if engine.backup_busy.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "a backup operation is running",
        ));
    }
    if engine
        .pack_busy
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "another pack operation is running",
        ));
    }
    let _release = Release(&engine.pack_busy);

    // 1. manifest and every check that must happen before any change
    let (mut ar, manifest) = read_manifest(file)?;
    if manifest.algo_version != ALGO_VERSION as u32 {
        return Err(ApiError::new(
            ErrorCode::PackIncompatible,
            format!(
                "pack algorithm {} != {}",
                manifest.algo_version, ALGO_VERSION
            ),
        )
        .with_details(json!({ "pack_algo": manifest.algo_version, "app_algo": ALGO_VERSION })));
    }
    if manifest.track_count as usize != manifest.tracks.len() || manifest.tracks.len() > MAX_SLOTS {
        return Err(corrupt("track_count does not match the manifest"));
    }
    let existing: i64 = ctx
        .db
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))?))?;
    if existing as usize + manifest.tracks.len() > MAX_SLOTS {
        return Err(ApiError::new(ErrorCode::State, "too many tracks")
            .with_details(json!({ "reason": "slot_limit" })));
    }
    let needed: u64 = manifest
        .tracks
        .iter()
        .map(|r| 32 + 8 * r.fp_count as u64)
        .sum();
    if let Some(free) = crate::host::fd::free_space(&ctx.paths.root) {
        if needed > free.saturating_sub(SPARE_BYTES) {
            return Err(ApiError::new(
                ErrorCode::StorageFull,
                "not enough free space for the pack",
            ));
        }
    }
    let (existing_collection, base_name) = ctx.db.read(|c| {
        if let Some(cid) = collection_id {
            collections::require(c, cid)?;
            Ok((Some(cid), String::new()))
        } else {
            if collections::count(c)? >= MAX_COLLECTIONS {
                return Err(ApiError::new(ErrorCode::State, "collection limit reached")
                    .with_details(json!({ "reason": "collection_limit" })));
            }
            let base = manifest
                .collection_name
                .clone()
                .or_else(|| fallback_name.map(str::to_string))
                .unwrap_or_else(|| "Імпортована бібліотека".to_string());
            Ok((None, base))
        }
    })?;

    // 2-3. records, in transactions of ≤ 50 tracks
    let mut target: Option<i64> = existing_collection;
    let (mut added, mut already, mut rejected) = (0usize, 0usize, Vec::<Value>::new());
    let mut new_ids: Vec<i64> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let total = manifest.tracks.len();
    let mut done = 0usize;

    for chunk in manifest.tracks.chunks(CHUNK) {
        struct Prepared<'a> {
            rec: &'a Record,
            hash: Vec<u8>,
            bytes: Option<Vec<u8>>,
        }
        let mut prepared = Vec::new();
        for rec in chunk {
            let Some(hash) = unhex16(&rec.content_hash) else {
                rejected.push(json!({ "name": rec.name, "code": ErrorCode::PackCorrupt.as_str() }));
                continue;
            };
            if !seen.insert(rec.content_hash.clone()) {
                continue; // repeated inside the pack
            }
            // The blob is only needed for tracks we do not have yet.
            let known: bool = ctx.db.read(|c| {
                Ok(c.query_row(
                    "SELECT 1 FROM tracks WHERE content_hash = ?1 LIMIT 1",
                    [&hash],
                    |_| Ok(()),
                )
                .optional()?
                .is_some())
            })?;
            let bytes = if known {
                None
            } else {
                match read_blob(&mut ar, rec) {
                    Ok(b) => Some(b),
                    Err(_) => {
                        rejected.push(
                            json!({ "name": rec.name, "code": ErrorCode::PackCorrupt.as_str() }),
                        );
                        continue;
                    }
                }
            };
            prepared.push(Prepared { rec, hash, bytes });
        }

        let mut written: Vec<i64> = Vec::new();
        let outcome = ctx.db.tx(|tx| {
            let mut chunk_added = Vec::new();
            let mut chunk_already = 0usize;
            let mut chunk_rejected = Vec::new();
            for p in &prepared {
                let existing_id: Option<i64> = tx.query_row("SELECT id FROM tracks WHERE content_hash = ?1 LIMIT 1", [&p.hash], |r| r.get(0)).optional()?;
                // The target library is created lazily with the first add or link.
                let mut ensure_target = |tx: &rusqlite::Transaction| -> Result<i64> {
                    if let Some(t) = target {
                        return Ok(t);
                    }
                    let name = collections::unique_name(tx, &base_name)?;
                    let id = collections::create(tx, &name, now_ms())?;
                    target = Some(id);
                    Ok(id)
                };
                if let Some(id) = existing_id {
                    let t = ensure_target(tx)?;
                    collections::add_members(tx, t, &[id], now_ms())?;
                    chunk_already += 1;
                    continue;
                }
                let Some(bytes) = &p.bytes else { continue };
                let hash_hex = hex(&p.hash);
                tx.execute(
                    "INSERT INTO tracks(uri, uri_kind, display_name, name_norm, name_sort, size_bytes, duration_ms, duration_exact, content_hash, \
                     status, source_ok, algo_version, fp_count, fp_bytes, fp_crc32, compiled_at_ms, added_at_ms) \
                     VALUES (?1,'none',?2,?3,?4,?5,?6,1,?7,'compiled',0,?8,?9,?10,?11,?12,?13)",
                    params![
                        format!("pack:{hash_hex}"), p.rec.name, name_norm(&p.rec.name), name_sort(&p.rec.name), p.rec.size, p.rec.duration_ms,
                        p.hash, ALGO_VERSION as i64, p.rec.fp_count as i64, bytes.len() as i64, p.rec.fp_crc32 as i64, p.rec.compiled_at_ms, now_ms()
                    ],
                )?;
                let id = tx.last_insert_rowid();
                let dest = ctx.paths.blob(id);
                if let Err(e) = atomic_write(&ctx.paths.tmp, &dest, |w| w.write_all(bytes)) {
                    tx.execute("DELETE FROM tracks WHERE id = ?1", [id])?;
                    let _ = std::fs::remove_file(&dest);
                    let code = if e.raw_os_error() == Some(28) { ErrorCode::StorageFull } else { ErrorCode::Io };
                    chunk_rejected.push(json!({ "name": p.rec.name, "code": code.as_str() }));
                    continue;
                }
                written.push(id);
                let t = ensure_target(tx)?;
                collections::add_members(tx, t, &[id], now_ms())?;
                chunk_added.push(id);
            }
            if !chunk_added.is_empty() {
                bump_library_rev(tx)?;
            }
            Ok((chunk_added, chunk_already, chunk_rejected))
        });
        match outcome {
            Ok((a, al, rj)) => {
                added += a.len();
                already += al;
                new_ids.extend(a);
                rejected.extend(rj);
            }
            Err(e) => {
                for id in written {
                    let _ = std::fs::remove_file(ctx.paths.blob(id));
                }
                return Err(e);
            }
        }
        done += chunk.len();
        ctx.bus.latest_throttled(
            "pack.progress",
            json!({ "phase": "import", "done": done, "total": total }),
        );
    }

    // 4. finish
    ctx.bus.latest(
        "pack.progress",
        json!({ "phase": "import", "done": total, "total": total }),
    );
    let collection = match target {
        Some(id) if collection_id.is_none() || added + already > 0 => {
            let c = ctx.db.read(|c| collections::get(c, id))?;
            Some(json!({ "id": id, "name": c["name"] }))
        }
        _ => None,
    };
    if added > 0 {
        let rev = ctx.db.read(library_rev)?;
        ctx.bus.library_changed(rev, "pack", &new_ids);
    }
    if added + already > 0 {
        ctx.bus.collection_changed();
    }
    if added > 0 {
        engine.spawn_maintenance();
    }
    Ok(
        json!({ "collection": collection, "added": added, "already_present": already, "rejected": rejected }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::test_support::{TestEngine, TestFile};

    fn compiled_engine(seeds: &[u64]) -> (TestEngine, Vec<i64>) {
        let e = TestEngine::new();
        let files: Vec<(String, TestFile)> = seeds
            .iter()
            .map(|s| (format!("song{s}.mp3"), TestFile::Music(*s)))
            .collect();
        let refs: Vec<(&str, TestFile)> = files
            .iter()
            .map(|(n, f)| {
                (
                    n.as_str(),
                    match f {
                        TestFile::Music(s) => TestFile::Music(*s),
                        _ => TestFile::NotAudio,
                    },
                )
            })
            .collect();
        let ids = e.import_files(&refs);
        e.call("queue.add", json!({"selection": {"ids": ids.clone()}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        (e, ids)
    }

    fn export_to(e: &TestEngine, name: &str, args: Value) -> (std::path::PathBuf, Value) {
        let path = e.dir.path().join(name);
        let f = File::create(&path).unwrap();
        let data = export(
            &e.engine,
            f,
            args["collection_id"].as_i64(),
            args.get("selection")
                .map(|s| serde_json::from_value(s.clone()).unwrap()),
        )
        .unwrap();
        (path, data)
    }

    fn import_from(
        e: &TestEngine,
        path: &std::path::Path,
        collection_id: Option<i64>,
    ) -> Result<Value> {
        import(
            &e.engine,
            File::open(path).unwrap(),
            collection_id,
            Some("From file"),
        )
    }

    #[test]
    fn name_whitelist() {
        for ok in ["manifest.json", "fp/00001.aifp", "fp/123456.aifp"] {
            assert!(entry_name_ok(ok), "{ok}");
        }
        for bad in [
            "../evil",
            "fp/../../x.aifp",
            "/etc/passwd",
            "fp/1.aifp",
            "fp/00001.exe",
            "fp/0000a.aifp",
            "fp/00001.aifp/x",
            "manifest.json.bak",
            "FP/00001.aifp",
        ] {
            assert!(!entry_name_ok(bad), "{bad}");
        }
    }

    #[test]
    fn hex_decoding() {
        assert_eq!(
            unhex16("00ff00ff00ff00ff00ff00ff00ff00ff").unwrap().len(),
            16
        );
        assert!(unhex16("zz").is_none());
        assert!(unhex16(&"g".repeat(32)).is_none());
        assert!(unhex16("é".repeat(16).as_str()).is_none());
    }

    #[test]
    fn export_then_import_on_another_device_merges_and_recognition_data_is_usable() {
        let (a, ids) = compiled_engine(&[21, 22, 23]);
        let (pack, out) = export_to(&a, "lib.aipack", json!({}));
        assert_eq!(out["tracks"], 3);
        assert_eq!(out["skipped_not_compiled"], 0);
        assert_eq!(
            out["bytes"].as_u64().unwrap(),
            std::fs::metadata(&pack).unwrap().len()
        );
        let _ = ids;

        let b = TestEngine::new();
        let r = import_from(&b, &pack, None).unwrap();
        assert_eq!(
            (r["added"].as_i64(), r["already_present"].as_i64()),
            (Some(3), Some(0))
        );
        assert_eq!(r["collection"]["name"], "From file");
        let stats = b.call("library.stats", json!({})).unwrap();
        assert_eq!(stats["by_status"]["compiled"], 3);
        assert_eq!(
            stats["indexable_count"], 3,
            "imported tracks are index-eligible without MP3 sources"
        );
        let list = b
            .call(
                "library.list",
                json!({"sort": {"key": "name", "dir": "asc"}, "offset": 0, "limit": 10}),
            )
            .unwrap();
        assert_eq!(list["rows"][0]["source_ok"], false);
        let t = b
            .call("library.get", json!({"id": list["rows"][0]["id"]}))
            .unwrap();
        assert_eq!(t["details"]["uri_kind"], "none");
        // recognition works from imported data
        b.rebuild_index();
        assert_eq!(
            b.call("library.stats", json!({})).unwrap()["index"]["tracks"],
            3
        );

        // idempotent
        let again = import_from(&b, &pack, None).unwrap();
        assert_eq!(
            (again["added"].as_i64(), again["already_present"].as_i64()),
            (Some(0), Some(3))
        );
        assert_eq!(
            again["collection"]["name"], "From file (2)",
            "a new library again, per the contract"
        );
        assert_eq!(
            b.call("library.stats", json!({})).unwrap()["total"],
            3,
            "no duplicate tracks"
        );
    }

    #[test]
    fn collection_export_carries_its_name_and_only_its_tracks() {
        let (a, ids) = compiled_engine(&[31, 32, 33]);
        let c = a.call("collection.create", json!({"name": "Рок"})).unwrap()["collection"]["id"]
            .as_i64()
            .unwrap();
        a.call(
            "collection.add_tracks",
            json!({"id": c, "selection": {"ids": [ids[0], ids[2]]}}),
        )
        .unwrap();
        let (pack, out) = export_to(&a, "rock.aipack", json!({"collection_id": c}));
        assert_eq!(out["tracks"], 2);
        let b = TestEngine::new();
        let r = import_from(&b, &pack, None).unwrap();
        assert_eq!(r["collection"]["name"], "Рок");
        assert_eq!(r["added"], 2);
        // importing into an existing collection links without creating a new one
        let own = b.call("collection.create", json!({"name": "Мої"})).unwrap()["collection"]["id"]
            .as_i64()
            .unwrap();
        let r2 = import_from(&b, &pack, Some(own)).unwrap();
        assert_eq!(
            (r2["added"].as_i64(), r2["already_present"].as_i64()),
            (Some(0), Some(2))
        );
        assert_eq!(r2["collection"]["id"], own);
        assert_eq!(
            b.call("collection.list", json!({})).unwrap()["collections"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn export_arguments_are_exclusive_and_non_compiled_tracks_are_counted() {
        let (a, ids) = compiled_engine(&[41]);
        let extra = a.import_files(&[("raw.mp3", TestFile::Music(42))]);
        let f = File::create(a.dir.path().join("x.aipack")).unwrap();
        let sel: Selection = serde_json::from_value(json!({"ids": ids})).unwrap();
        assert_eq!(
            export(&a.engine, f, Some(1), Some(sel)).unwrap_err().code,
            ErrorCode::BadRequest
        );
        let f = File::create(a.dir.path().join("y.aipack")).unwrap();
        let sel: Selection = serde_json::from_value(json!({"ids": [ids[0], extra[0]]})).unwrap();
        let out = export(&a.engine, f, None, Some(sel)).unwrap();
        assert_eq!(
            (out["tracks"].as_i64(), out["skipped_not_compiled"].as_i64()),
            (Some(1), Some(1))
        );
    }

    fn rewrite_pack(
        src: &std::path::Path,
        dst: &std::path::Path,
        edit: impl Fn(&mut Manifest, &mut Vec<(String, Vec<u8>)>),
    ) {
        let (mut ar, mut m) = read_manifest(File::open(src).unwrap()).unwrap();
        let mut blobs = Vec::new();
        for r in &m.tracks {
            blobs.push((r.fp_file.clone(), read_blob(&mut ar, r).unwrap()));
        }
        edit(&mut m, &mut blobs);
        let mut z = ZipWriter::new(File::create(dst).unwrap());
        for (name, bytes) in &blobs {
            z.start_file(name.clone(), stored()).unwrap();
            z.write_all(bytes).unwrap();
        }
        z.start_file("manifest.json", stored()).unwrap();
        z.write_all(&serde_json::to_vec(&m).unwrap()).unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn incompatible_algorithm_is_refused_before_any_change() {
        let (a, _) = compiled_engine(&[51]);
        let (pack, _) = export_to(&a, "p.aipack", json!({}));
        let bad = a.dir.path().join("future.aipack");
        rewrite_pack(&pack, &bad, |m, _| m.algo_version = 99);
        let b = TestEngine::new();
        let e = import_from(&b, &bad, None).unwrap_err();
        assert_eq!(e.code, ErrorCode::PackIncompatible);
        // fixture pack.import / incompatible (scenario `pack_error`): the shell passes this error on unchanged
        let (code, retryable) =
            crate::api::fixtures_tests::fixture_error("pack.import", "incompatible");
        assert_eq!(
            (e.code.as_str(), e.code.retryable()),
            (code.as_str(), retryable)
        );
        assert_eq!(b.call("library.stats", json!({})).unwrap()["total"], 0);
        assert_eq!(
            b.call("collection.list", json!({})).unwrap()["collections"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn damaged_blob_is_rejected_per_track_and_does_not_create_an_empty_library() {
        let (a, _) = compiled_engine(&[61]);
        let (pack, _) = export_to(&a, "p.aipack", json!({}));
        let broken = a.dir.path().join("broken.aipack");
        rewrite_pack(&pack, &broken, |_, blobs| {
            let last = blobs[0].1.len() - 1;
            blobs[0].1[last] ^= 0xFF;
        });
        let b = TestEngine::new();
        let r = import_from(&b, &broken, None).unwrap();
        assert_eq!(r["added"], 0);
        assert_eq!(r["rejected"][0]["code"], "E_PACK_CORRUPT");
        assert!(
            r["collection"].is_null(),
            "nothing added → no library is created"
        );
        assert_eq!(
            b.call("collection.list", json!({})).unwrap()["collections"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn hostile_archives_are_refused() {
        let b = TestEngine::new();
        let dir = b.dir.path();
        let slip = dir.join("slip.zip");
        let mut z = ZipWriter::new(File::create(&slip).unwrap());
        z.start_file("../../evil.txt", stored()).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        assert_eq!(
            import_from(&b, &slip, None).unwrap_err().code,
            ErrorCode::PackCorrupt
        );

        let not_zip = dir.join("junk.aipack");
        std::fs::write(&not_zip, b"definitely not a zip").unwrap();
        assert_eq!(
            import_from(&b, &not_zip, None).unwrap_err().code,
            ErrorCode::PackCorrupt
        );

        let wrong_kind = dir.join("kind.zip");
        let mut z = ZipWriter::new(File::create(&wrong_kind).unwrap());
        z.start_file("manifest.json", stored()).unwrap();
        z.write_all(
            br#"{"format":1,"kind":"backup","algo_version":1,"track_count":0,"tracks":[]}"#,
        )
        .unwrap();
        z.finish().unwrap();
        assert_eq!(
            import_from(&b, &wrong_kind, None).unwrap_err().code,
            ErrorCode::PackCorrupt
        );
    }

    #[test]
    fn existing_destination_is_validated_before_changes() {
        let (a, _) = compiled_engine(&[71]);
        let (pack, _) = export_to(&a, "p.aipack", json!({}));
        let b = TestEngine::new();
        assert_eq!(
            import_from(&b, &pack, Some(999)).unwrap_err().code,
            ErrorCode::NotFound
        );
        assert_eq!(b.call("library.stats", json!({})).unwrap()["total"], 0);
    }

    #[test]
    fn inspect_reports_compatibility_and_damage() {
        let (a, _) = compiled_engine(&[81, 82]);
        let (pack, _) = export_to(&a, "p.aipack", json!({}));
        let info = inspect(File::open(&pack).unwrap()).unwrap();
        assert_eq!(
            (info["compatible"].as_bool(), info["tracks"].as_i64()),
            (Some(true), Some(2))
        );
        assert_eq!(info["damaged"].as_array().unwrap().len(), 0);
    }
}
