//! Library: import, duplicate suspicion, source lifecycle, removal and acoustic-duplicate scan
//! (02 §11, 00 §9.2). Every multi-row change is one transaction; files are deleted after commit.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::ctx::Ctx;
use crate::db::collections;
use crate::db::tracks::flags;
use crate::db::{bump_library_rev, for_chunks, library_rev, placeholders};
use crate::error::{ApiError, ErrorCode, Result};
use crate::events::now_ms;
use crate::fasthash::{split_vote_key, vote_key, FastMap};
use crate::fp::blob::{self, entry_frame, entry_hash};
use crate::host::UriKind;
use crate::index::mmap::MappedFile;
use crate::index::PostingSource;
use crate::names::{name_norm, name_sort};

pub const MAX_IMPORT_BATCH: usize = 100;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportItem {
    pub uri: String,
    pub kind: String,
    pub name: String,
    pub size: i64,
    #[serde(default)]
    pub mtime: Option<i64>,
    #[serde(default)]
    pub mime: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportArgs {
    pub items: Vec<ImportItem>,
    #[serde(default)]
    pub collection_id: Option<i64>,
}

fn looks_like_mp3(item: &ImportItem) -> bool {
    let ext_ok = item
        .name
        .rsplit_once('.')
        .is_some_and(|(_, e)| e.eq_ignore_ascii_case("mp3"));
    let mime_ok = item.mime.as_deref().is_some_and(|m| {
        m.eq_ignore_ascii_case("audio/mpeg") || m.eq_ignore_ascii_case("audio/mp3")
    });
    (ext_ok || mime_ok) && item.size > 0
}

/// Name + size lookups for one import batch: a single query up front replaces two table scans per
/// file. It mirrors the stored rows with the batch's names and follows the batch's own changes, so an
/// orphan is re-bound once and a file added earlier in the batch counts as a live twin.
struct NameSizeIndex {
    /// Tracks whose source is gone (`source_ok = 0`), smallest id first, per (name_norm, size).
    orphans: HashMap<(String, i64), VecDeque<i64>>,
    /// (name_norm, size) pairs that have a track with a live source.
    live: HashSet<(String, i64)>,
}

impl NameSizeIndex {
    fn load(tx: &Transaction, norms: &[&str]) -> Result<Self> {
        let mut idx = NameSizeIndex {
            orphans: HashMap::new(),
            live: HashSet::new(),
        };
        let unique: Vec<&str> = norms
            .iter()
            .copied()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        for chunk in unique.chunks(500) {
            let mut st = tx.prepare(&format!(
                "SELECT id, name_norm, size_bytes, source_ok FROM tracks WHERE name_norm IN ({}) ORDER BY id",
                placeholders(chunk.len())
            ))?;
            let rows = st.query_map(params_from_iter(chunk.iter()), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            })?;
            for row in rows {
                let (id, norm, size, source_ok) = row?;
                if source_ok {
                    idx.live.insert((norm, size));
                } else {
                    idx.orphans.entry((norm, size)).or_default().push_back(id);
                }
            }
        }
        Ok(idx)
    }

    /// The smallest id of a track without a source and this name and size; it becomes live.
    fn rebind_orphan(&mut self, norm: &str, size: i64) -> Option<i64> {
        let key = (norm.to_owned(), size);
        let id = self.orphans.get_mut(&key)?.pop_front()?;
        self.live.insert(key);
        Some(id)
    }

    fn has_live(&self, norm: &str, size: i64) -> bool {
        self.live.contains(&(norm.to_owned(), size))
    }

    fn add_live(&mut self, norm: &str, size: i64) {
        self.live.insert((norm.to_owned(), size));
    }
}

/// `library.import` (internal). Returns the response `data`.
pub fn import(ctx: &Arc<Ctx>, args: ImportArgs) -> Result<Value> {
    if args.items.len() > MAX_IMPORT_BATCH {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "too many items in one import call",
        ));
    }
    let now = now_ms();
    let mut kinds = Vec::with_capacity(args.items.len());
    for it in &args.items {
        kinds.push(
            UriKind::parse(&it.kind)
                .filter(|k| *k != UriKind::None)
                .ok_or_else(|| {
                    ApiError::new(ErrorCode::BadRequest, format!("bad uri kind '{}'", it.kind))
                })?,
        );
    }

    struct Out {
        added: Vec<i64>,
        fresh: Vec<i64>,
        duplicate_uri: u32,
        suspected_dup: u32,
        linked_existing: u32,
        rejected: Vec<Value>,
        membership_changed: bool,
        rev: i64,
    }

    let out = ctx.db.tx(|tx| {
        if let Some(cid) = args.collection_id {
            collections::require(tx, cid)?;
        }
        let mut o = Out {
            added: Vec::new(),
            fresh: Vec::new(),
            duplicate_uri: 0,
            suspected_dup: 0,
            linked_existing: 0,
            rejected: Vec::new(),
            membership_changed: false,
            rev: 0,
        };
        let link = |tx: &Transaction, id: i64, o: &mut Out| -> Result<bool> {
            if let Some(cid) = args.collection_id {
                let n = collections::add_members(tx, cid, &[id], now)?;
                if n > 0 {
                    o.membership_changed = true;
                }
                return Ok(n > 0);
            }
            Ok(false)
        };

        let norms: Vec<String> = args.items.iter().map(|i| name_norm(&i.name)).collect();
        let wanted: Vec<&str> = args
            .items
            .iter()
            .zip(&norms)
            .filter(|(item, _)| looks_like_mp3(item))
            .map(|(_, n)| n.as_str())
            .collect();
        let mut names = NameSizeIndex::load(tx, &wanted)?;

        for ((item, kind), norm) in args.items.iter().zip(&kinds).zip(&norms) {
            if !looks_like_mp3(item) {
                o.rejected.push(json!({ "name": item.name, "code": ErrorCode::NotMp3.as_str() }));
                continue;
            }
            // 1. same uri
            let existing: Option<i64> = tx
                .prepare_cached("SELECT id FROM tracks WHERE uri = ?1")?
                .query_row([&item.uri], |r| r.get(0))
                .optional()?;
            if let Some(id) = existing {
                o.duplicate_uri += 1;
                if link(tx, id, &mut o)? {
                    o.linked_existing += 1;
                }
                continue;
            }
            // 2. re-bind a track whose source is gone (also: imported from a pack)
            if let Some(id) = names.rebind_orphan(norm, item.size) {
                tx.prepare_cached(
                    "UPDATE tracks SET uri = ?1, uri_kind = ?2, source_ok = 1, src_mtime_ms = ?3 WHERE id = ?4",
                )?
                .execute(params![item.uri, kind.as_str(), item.mtime, id])?;
                o.added.push(id);
                link(tx, id, &mut o)?;
                continue;
            }
            // 3. new row (suspected duplicate when a live track has the same name and size)
            let suspect = names.has_live(norm, item.size);
            let warn = if suspect { flags::DUP_SUSPECT } else { 0 };
            if suspect {
                o.suspected_dup += 1;
            }
            tx.prepare_cached(
                "INSERT INTO tracks(uri, uri_kind, display_name, name_norm, name_sort, size_bytes, src_mtime_ms, status, warn_flags, added_at_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'new', ?8, ?9)",
            )?
            .execute(params![item.uri, kind.as_str(), item.name, norm, name_sort(&item.name), item.size, item.mtime, warn, now])?;
            names.add_live(norm, item.size);
            let id = tx.last_insert_rowid();
            o.added.push(id);
            o.fresh.push(id);
            link(tx, id, &mut o)?;
        }
        o.rev = library_rev(tx)?;
        Ok(o)
    })?;

    if !out.added.is_empty() {
        ctx.bus.library_changed(out.rev, "import", &out.added);
    }
    if out.membership_changed {
        ctx.bus.collection_changed();
    }
    if !out.fresh.is_empty() {
        spawn_probe(ctx.clone(), out.fresh.clone());
    }
    Ok(json!({
        "added": out.added,
        "duplicate_uri": out.duplicate_uri,
        "suspected_dup": out.suspected_dup,
        "rejected": out.rejected,
        "linked_existing": out.linked_existing,
    }))
}

/// Background duration probe for new rows (`duration_exact = 0`); a file that is not MP3 becomes
/// `failed(E_NOT_MP3)`.
pub fn spawn_probe(ctx: Arc<Ctx>, ids: Vec<i64>) {
    let _ = std::thread::Builder::new()
        .name("audioid-probe".into())
        .spawn(move || {
            let total = ids.len();
            for (i, id) in ids.iter().enumerate() {
                let _ = probe_one(&ctx, *id);
                ctx.bus.latest_throttled(
                    "import.progress",
                    json!({ "phase": "probing", "done": i + 1, "total": total }),
                );
            }
            let rev = ctx.db.read(library_rev).unwrap_or(0);
            ctx.bus.library_changed(rev, "import", &ids);
            ctx.bus.flush_all();
        });
}

fn probe_one(ctx: &Ctx, id: i64) -> Result<()> {
    let row: Option<(String, String, i64)> = ctx.db.read(|c| {
        Ok(c.query_row(
            "SELECT uri, uri_kind, size_bytes FROM tracks WHERE id = ?1 AND status = 'new'",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
    })?;
    let Some((uri, kind, size)) = row else {
        return Ok(());
    };
    let kind = UriKind::parse(&kind).unwrap_or(UriKind::SafDoc);
    // A source that cannot be opened is left alone here: the source scan decides `source_ok`.
    let Ok(mut file) = ctx.host.open_fd(&uri, kind) else {
        return Ok(());
    };
    match ctx.decoder.probe_duration(&mut file, size as u64) {
        Ok(ms) => ctx.db.write(|c| {
            c.execute("UPDATE tracks SET duration_ms = ?1, duration_exact = 0 WHERE id = ?2 AND status = 'new'", params![ms as i64, id])?;
            Ok(())
        }),
        Err(e) if e.code == ErrorCode::NotMp3 => ctx.db.write(|c| {
            c.execute(
                "UPDATE tracks SET status = 'failed', error_code = ?1, error_message = ?2 WHERE id = ?3 AND status = 'new'",
                params![ErrorCode::NotMp3.as_str(), e.message, id],
            )?;
            Ok(())
        }),
        Err(_) => Ok(()),
    }
}

/// `library.list_sources`: pages of `{id, uri, kind, size_bytes, mtime_ms}` for Kotlin's scan.
/// Pack-only tracks (`uri_kind = 'none'`) are not returned.
pub fn list_sources(conn: &Connection, after_id: i64, limit: i64) -> Result<Value> {
    let mut st = conn.prepare(
        "SELECT id, uri, uri_kind, size_bytes, src_mtime_ms FROM tracks WHERE id > ?1 AND uri_kind <> 'none' ORDER BY id LIMIT ?2",
    )?;
    let rows = st.query_map(params![after_id, limit], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            json!({
                "id": r.get::<_, i64>(0)?,
                "uri": r.get::<_, String>(1)?,
                "kind": r.get::<_, String>(2)?,
                "size_bytes": r.get::<_, i64>(3)?,
                "mtime_ms": r.get::<_, Option<i64>>(4)?,
            }),
        ))
    })?;
    let mut items = Vec::new();
    let mut last = None;
    for r in rows {
        let (id, v) = r?;
        last = Some(id);
        items.push(v);
    }
    let next = if items.len() as i64 == limit {
        last
    } else {
        None
    };
    Ok(json!({ "items": items, "next_after_id": next }))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanItem {
    pub id: i64,
    pub exists: bool,
    #[serde(default)]
    pub size: Option<i64>,
    #[serde(default)]
    pub mtime: Option<i64>,
}

/// `library.apply_source_scan` (00 §9.2): missing → `source_ok = 0`; changed and `compiled` →
/// `outdated(file_changed)` (the old fingerprint stays in the index); reappeared → `source_ok = 1`.
pub fn apply_source_scan(ctx: &Ctx, items: &[ScanItem]) -> Result<Value> {
    let (mut checked, mut missing, mut changed) = (0, 0, 0);
    let rev = ctx.db.tx(|tx| {
        for it in items {
            let row: Option<(i64, Option<i64>, String, bool)> = tx
                .prepare_cached("SELECT size_bytes, src_mtime_ms, status, source_ok FROM tracks WHERE id = ?1")?
                .query_row([it.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()?;
            let Some((size, mtime, status, source_ok)) = row else { continue };
            checked += 1;
            if !it.exists {
                missing += 1;
                if source_ok {
                    tx.prepare_cached("UPDATE tracks SET source_ok = 0 WHERE id = ?1")?.execute([it.id])?;
                }
                continue;
            }
            if !source_ok {
                tx.prepare_cached("UPDATE tracks SET source_ok = 1 WHERE id = ?1")?.execute([it.id])?;
            }
            let size_differs = it.size.is_some_and(|s| s != size);
            let mtime_differs = matches!((it.mtime, mtime), (Some(a), Some(b)) if a != b);
            if (size_differs || mtime_differs) && status == "compiled" {
                changed += 1;
                tx.prepare_cached(
                    "UPDATE tracks SET status = 'outdated', outdated_reason = 'file_changed', size_bytes = COALESCE(?2, size_bytes), \
                     src_mtime_ms = COALESCE(?3, src_mtime_ms) WHERE id = ?1",
                )?
                .execute(params![it.id, it.size, it.mtime])?;
            }
        }
        library_rev(tx)
    })?;
    if changed > 0 || missing > 0 {
        ctx.bus.library_changed(rev, "scan", &[]);
    }
    Ok(json!({ "checked": checked, "missing": missing, "changed": changed }))
}

#[derive(Debug, Default)]
pub struct Removed {
    pub removed: usize,
    pub released_uris: Vec<String>,
    pub staged_paths: Vec<String>,
    /// Blob files to delete after the commit.
    pub blob_ids: Vec<i64>,
}

/// The folder grant inside the URI of a track picked through a folder:
/// `content://<authority>/tree/<id>/document/<doc>` → `content://<authority>/tree/<id>`.
fn tree_grant_of(uri: &str) -> Option<&str> {
    let tree_at = uri.find("/tree/")? + "/tree/".len();
    let doc_at = tree_at + uri[tree_at..].find("/document/")?;
    Some(&uri[..doc_at])
}

/// Whether any track still lives under the folder grant `tree`. `uri` has a UNIQUE index, so the
/// prefix test is a range scan: `'0'` is the character right after `'/'`, which makes
/// `<tree>/document0` the first string above everything that starts with `<tree>/document/`.
fn tree_has_tracks(tx: &Transaction, tree: &str) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM tracks WHERE uri >= ?1 AND uri < ?2)",
        [format!("{tree}/document/"), format!("{tree}/document0")],
        |r| r.get(0),
    )?)
}

/// Deletes tracks inside the caller's transaction. `library_rev` grows only if a removed track had
/// a fingerprint. Memberships cascade; history keeps its name snapshot.
///
/// `released_uris` lists the grants the shell may now give back: the document URI of each removed
/// single-file track, and the folder grant of a folder whose last track is gone (B-009).
pub fn remove_in_tx(tx: &Transaction, ids: &[i64]) -> Result<Removed> {
    let mut out = Removed::default();
    let mut had_fp = false;
    let mut released: HashSet<String> = HashSet::new();
    let mut trees: Vec<String> = Vec::new();
    for chunk in ids.chunks(500) {
        let mut st = tx.prepare(&format!(
            "SELECT id, uri, uri_kind, fp_bytes IS NOT NULL FROM tracks WHERE id IN ({})",
            placeholders(chunk.len())
        ))?;
        let rows = st.query_map(params_from_iter(chunk.iter()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })?;
        for r in rows {
            let (id, uri, kind, fp) = r?;
            had_fp |= fp;
            out.blob_ids.push(id);
            match kind.as_str() {
                "saf_doc" => {
                    if released.insert(uri.clone()) {
                        out.released_uris.push(uri);
                    }
                }
                "saf_tree" => {
                    if let Some(tree) = tree_grant_of(&uri) {
                        if released.insert(tree.to_owned()) {
                            trees.push(tree.to_owned());
                        }
                    }
                }
                "staged" => out.staged_paths.push(uri),
                _ => {}
            }
        }
        drop(st);
        out.removed += tx.execute(
            &format!(
                "DELETE FROM tracks WHERE id IN ({})",
                placeholders(chunk.len())
            ),
            params_from_iter(chunk.iter()),
        )?;
    }
    // Only after every chunk is deleted: a later chunk may hold the last track of a folder.
    for tree in trees {
        if !tree_has_tracks(tx, &tree)? {
            out.released_uris.push(tree);
        }
    }
    if had_fp {
        bump_library_rev(tx)?;
    }
    Ok(out)
}

/// Best-effort deletion of blob files (after the database commit).
pub fn delete_blobs(ctx: &Ctx, ids: &[i64]) {
    for id in ids {
        let _ = std::fs::remove_file(ctx.paths.blob(*id));
    }
}

/// `library.get` payload.
pub fn get(conn: &Connection, id: i64) -> Result<Value> {
    let track = conn
        .query_row(
            &format!(
                "SELECT {} FROM tracks WHERE id = ?1",
                crate::db::tracks::TRACK_COLS
            ),
            [id],
            crate::db::tracks::track_json,
        )
        .optional()?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("track {id} not found")))?;
    #[allow(clippy::type_complexity)] // one row of a single query
    let (hash, fp_count, algo, err_msg, uri_kind, dup_of, dup_group): (Option<Vec<u8>>, Option<i64>, Option<i64>, Option<String>, String, Option<i64>, Option<i64>) =
        conn.query_row(
            "SELECT content_hash, fp_count, algo_version, error_message, uri_kind, dup_of, dup_group FROM tracks WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )?;
    let name_of = |tid: i64| -> Result<Option<Value>> {
        Ok(conn
            .query_row(
                "SELECT display_name FROM tracks WHERE id = ?1",
                [tid],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|n| json!({ "id": tid, "name": n })))
    };
    let dup_of_v = match dup_of {
        Some(d) => name_of(d)?.unwrap_or(Value::Null),
        None => Value::Null,
    };
    let mut members = Vec::new();
    if let Some(g) = dup_group {
        let mut st = conn.prepare(
            "SELECT id, display_name FROM tracks WHERE dup_group = ?1 AND id <> ?2 ORDER BY id",
        )?;
        let rows = st.query_map(params![g, id], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)? }))
        })?;
        for r in rows {
            members.push(r?);
        }
    }
    let mut cols = Vec::new();
    {
        let mut st = conn.prepare(
            "SELECT c.id, c.name FROM collections c JOIN collection_tracks ct ON ct.collection_id = c.id WHERE ct.track_id = ?1 ORDER BY c.name_norm",
        )?;
        let rows = st.query_map([id], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)? }))
        })?;
        for r in rows {
            cols.push(r?);
        }
    }
    Ok(json!({
        "track": track,
        "details": {
            "content_hash_hex": hash.map(|h| crate::util::hex(&h)),
            "fp_count": fp_count,
            "algo_version": algo,
            "error_message": err_msg,
            "uri_kind": uri_kind,
            "dup_of": dup_of_v,
            "group_members": members,
            "collections": cols,
        }
    }))
}

fn find(parent: &mut HashMap<i64, i64>, x: i64) -> i64 {
    let p = *parent.entry(x).or_insert(x);
    if p == x {
        return x;
    }
    let root = find(parent, p);
    parent.insert(x, root);
    root
}

/// Acoustic duplicate scan (02 §11): a 30 s sample of hashes from the middle of every indexed
/// track is looked up in the index; another slot collecting `>= 40 %` of the sample's size as
/// votes on one offset makes a duplicate pair. Groups are union-find sets; `dup_group = min(id)`.
/// Only meaningful with an index that is current for the library.
pub fn scan_duplicates(ctx: &Ctx, index: &dyn PostingSource) -> Result<Value> {
    const SAMPLE_FRAMES: i64 = 1292; // 30 s
    let mut slot_of: HashMap<i64, u16> = HashMap::new();
    for s in 0..index.slot_count() as u16 {
        if let Some(info) = index.slot(s) {
            slot_of.insert(info.track_id, s);
        }
    }
    let mut parent: HashMap<i64, i64> = HashMap::new();
    let mut postings: Vec<(u16, u32)> = Vec::new();

    for (&id, &own) in &slot_of {
        let Ok(map) = MappedFile::open(&ctx.paths.blob(id)) else {
            continue;
        };
        let Ok(hdr) = blob::validate_bytes(map.as_slice()) else {
            continue;
        };
        let payload = blob::payload(map.as_slice());
        let mid = hdr.total_frames as i64 / 2;
        let (lo, hi) = (mid - SAMPLE_FRAMES / 2, mid + SAMPLE_FRAMES / 2);
        let sample: Vec<u64> = payload
            .iter()
            .copied()
            .filter(|e| (lo..hi).contains(&(entry_frame(*e) as i64)))
            .collect();
        if sample.len() < 50 {
            continue;
        }
        let mut votes: FastMap<u64, u32> = FastMap::default();
        for e in &sample {
            postings.clear();
            index.lookup(entry_hash(*e), &mut postings);
            for &(slot, frame) in &postings {
                if slot != own {
                    *votes
                        .entry(vote_key(slot, frame as i64 - entry_frame(*e) as i64))
                        .or_insert(0) += 1;
                }
            }
        }
        let mut best: FastMap<u16, u32> = FastMap::default();
        for (&key, &v) in &votes {
            let b = best.entry(split_vote_key(key).0).or_insert(0);
            *b = (*b).max(v);
        }
        for (slot, v) in best {
            if v as f64 >= 0.4 * sample.len() as f64 {
                if let Some(other) = index.slot(slot) {
                    let (a, b) = (find(&mut parent, id), find(&mut parent, other.track_id));
                    if a != b {
                        parent.insert(a.max(b), a.min(b));
                    }
                }
            }
        }
    }

    // Final groups: root = min id (the union always keeps the smaller id as the root).
    let ids: Vec<i64> = parent.keys().copied().collect();
    let mut groups: HashMap<i64, Vec<i64>> = HashMap::new();
    for id in ids {
        let root = find(&mut parent, id);
        groups.entry(root).or_default().push(id);
    }
    groups.retain(|_, m| m.len() > 1);

    let (n_groups, n_members) = (groups.len(), groups.values().map(Vec::len).sum::<usize>());
    let rev = ctx.db.tx(|tx| {
        let old: HashMap<i64, i64> = {
            let mut st = tx.prepare("SELECT id, dup_group FROM tracks WHERE dup_group IS NOT NULL")?;
            let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let mut new: HashMap<i64, i64> = HashMap::new();
        for (root, members) in &groups {
            for m in members {
                new.insert(*m, *root);
            }
        }
        if old != new {
            tx.execute("UPDATE tracks SET dup_group = NULL, warn_flags = warn_flags & ~?1 WHERE dup_group IS NOT NULL", [flags::ACOUSTIC_DUP])?;
            for (id, root) in &new {
                tx.execute(
                    "UPDATE tracks SET dup_group = ?1, warn_flags = warn_flags | ?2 WHERE id = ?3",
                    params![root, flags::ACOUSTIC_DUP, id],
                )?;
            }
            bump_library_rev(tx)?;
        }
        library_rev(tx)
    })?;
    ctx.bus.library_changed(rev, "scan", &[]);
    Ok(json!({ "groups": n_groups, "members": n_members }))
}

/// How many of `ids` exist (for `E_NOT_FOUND` checks in bulk commands).
pub fn count_existing(conn: &Connection, ids: &[i64]) -> Result<usize> {
    let n = for_chunks(ids, |chunk| {
        Ok(conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM tracks WHERE id IN ({})",
                placeholders(chunk.len())
            ),
            params_from_iter(chunk.iter()),
            |r| r.get::<_, i64>(0),
        )? as usize)
    })?;
    Ok(n.into_iter().sum())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::test_support::TestEngine;

    pub fn item(name: &str, uri: &str, size: i64) -> Value {
        json!({ "uri": uri, "kind": "saf_doc", "name": name, "size": size, "mtime": 111, "mime": "audio/mpeg" })
    }

    fn import_json(e: &TestEngine, items: Vec<Value>, cid: Option<i64>) -> Result<Value> {
        let mut args = json!({ "items": items });
        if let Some(c) = cid {
            args["collection_id"] = json!(c);
        }
        e.call("library.import", args)
    }

    #[test]
    fn import_validates_dedups_and_flags_suspects() {
        let e = TestEngine::new();
        let r = import_json(
            &e,
            vec![
                item("Привіт.mp3", "content://a", 1000),
                json!({"uri":"content://b","kind":"saf_doc","name":"notes.txt","size":10,"mime":"text/plain"}),
                json!({"uri":"content://c","kind":"saf_doc","name":"noext","size":5,"mime":"audio/mpeg"}),
                item("Привіт.mp3", "content://a", 1000),   // same uri
                item("ПРИВІТ.MP3", "content://d", 1000),   // same name_norm + size → suspect
                json!({"uri":"content://e","kind":"saf_doc","name":"empty.mp3","size":0}),
            ],
            None,
        )
        .unwrap();
        assert_eq!(r["added"].as_array().unwrap().len(), 3, "{r}");
        assert_eq!(r["duplicate_uri"], 1);
        assert_eq!(r["suspected_dup"], 1);
        let codes: Vec<&str> = r["rejected"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["code"].as_str().unwrap())
            .collect();
        assert_eq!(codes, vec!["E_NOT_MP3", "E_NOT_MP3"]);
        let ids: Vec<i64> = r["added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        let suspect = e.call("library.get", json!({"id": ids[2]})).unwrap();
        assert_eq!(suspect["track"]["dup"]["kind"], "suspect");
        assert_eq!(suspect["track"]["status"], "new");
    }

    #[test]
    fn import_rejects_bad_requests() {
        let e = TestEngine::new();
        assert_eq!(
            import_json(
                &e,
                vec![json!({"uri":"u","kind":"weird","name":"a.mp3","size":1})],
                None
            )
            .unwrap_err()
            .code,
            ErrorCode::BadRequest
        );
        assert_eq!(
            import_json(
                &e,
                vec![json!({"uri":"u","kind":"none","name":"a.mp3","size":1})],
                None
            )
            .unwrap_err()
            .code,
            ErrorCode::BadRequest
        );
        let many: Vec<Value> = (0..101)
            .map(|i| item(&format!("{i}.mp3"), &format!("u{i}"), 1))
            .collect();
        assert_eq!(
            import_json(&e, many, None).unwrap_err().code,
            ErrorCode::BadRequest
        );
        assert_eq!(
            import_json(&e, vec![item("a.mp3", "u", 1)], Some(99))
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
        assert!(
            e.call("library.import", json!({"items": [], "bogus": 1}))
                .is_err(),
            "unknown field"
        );
    }

    #[test]
    fn import_into_a_collection_links_new_and_existing() {
        let e = TestEngine::new();
        let c = e.call("collection.create", json!({"name": "Рок"})).unwrap()["collection"]["id"]
            .as_i64()
            .unwrap();
        let first = import_json(&e, vec![item("a.mp3", "content://a", 10)], None).unwrap();
        let second = import_json(
            &e,
            vec![
                item("a.mp3", "content://a", 10),
                item("b.mp3", "content://b", 20),
            ],
            Some(c),
        )
        .unwrap();
        assert_eq!(second["duplicate_uri"], 1);
        assert_eq!(second["linked_existing"], 1, "{second}");
        assert_eq!(second["added"].as_array().unwrap().len(), 1);
        let _ = first;
        let l = e.call("collection.list", json!({})).unwrap();
        assert_eq!(l["collections"][0]["track_count"], 2);
        // importing again links nothing new
        let third = import_json(&e, vec![item("a.mp3", "content://a", 10)], Some(c)).unwrap();
        assert_eq!(third["linked_existing"], 0);
    }

    #[test]
    fn source_scan_marks_missing_changed_and_restored() {
        let e = TestEngine::new();
        let r = import_json(
            &e,
            vec![
                item("a.mp3", "content://a", 10),
                item("b.mp3", "content://b", 20),
            ],
            None,
        )
        .unwrap();
        let ids: Vec<i64> = r["added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        e.set_status(ids[0], "compiled");
        e.set_status(ids[1], "compiled");
        let out = e
            .call(
                "library.apply_source_scan",
                json!({"items": [
                    {"id": ids[0], "exists": true, "size": 99, "mtime": 111},
                    {"id": ids[1], "exists": false},
                    {"id": 4242, "exists": true}
                ]}),
            )
            .unwrap();
        assert_eq!(
            (
                out["checked"].as_i64(),
                out["missing"].as_i64(),
                out["changed"].as_i64()
            ),
            (Some(2), Some(1), Some(1))
        );
        let a = e.call("library.get", json!({"id": ids[0]})).unwrap();
        assert_eq!(a["track"]["status"], "outdated");
        assert_eq!(a["track"]["outdated_reason"], "file_changed");
        assert_eq!(a["track"]["size"], 99);
        let b = e.call("library.get", json!({"id": ids[1]})).unwrap();
        assert_eq!(b["track"]["source_ok"], false);
        // the source comes back
        e.call(
            "library.apply_source_scan",
            json!({"items": [{"id": ids[1], "exists": true, "size": 20, "mtime": 111}]}),
        )
        .unwrap();
        assert_eq!(
            e.call("library.get", json!({"id": ids[1]})).unwrap()["track"]["source_ok"],
            true
        );
    }

    #[test]
    fn source_scan_does_not_rewrite_unchanged_rows() {
        let e = TestEngine::new();
        let r = import_json(
            &e,
            vec![
                item("a.mp3", "content://a", 10),
                item("b.mp3", "content://b", 20),
            ],
            None,
        )
        .unwrap();
        let ids: Vec<i64> = r["added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        // A temporary trigger on the writer connection logs every UPDATE of `tracks`.
        e.engine
            .ctx
            .db
            .write(|c| {
                c.execute_batch(
                    "CREATE TEMP TABLE upd_log(id INTEGER);
                     CREATE TEMP TRIGGER log_upd AFTER UPDATE ON tracks
                     BEGIN INSERT INTO upd_log VALUES (new.id); END;",
                )?;
                Ok(())
            })
            .unwrap();
        let updates = |e: &TestEngine| -> i64 {
            e.engine
                .ctx
                .db
                .write(|c| Ok(c.query_row("SELECT COUNT(*) FROM upd_log", [], |r| r.get(0))?))
                .unwrap()
        };
        let scan = |e: &TestEngine, a_exists: bool, b_exists: bool| {
            e.call(
                "library.apply_source_scan",
                json!({"items": [
                    {"id": ids[0], "exists": a_exists},
                    {"id": ids[1], "exists": b_exists}
                ]}),
            )
            .unwrap()
        };
        scan(&e, true, true);
        assert_eq!(
            updates(&e),
            0,
            "everything is as stored: nothing is written"
        );
        scan(&e, true, false);
        assert_eq!(updates(&e), 1, "only the track that went missing changes");
        scan(&e, true, false);
        assert_eq!(updates(&e), 1, "still missing: no second write");
        scan(&e, true, true);
        assert_eq!(updates(&e), 2, "only the track that came back changes");
    }

    #[test]
    fn scan_duplicates_groups_tracks_with_the_same_music() {
        use crate::engine::test_support::TestFile;
        let e = TestEngine::new();
        // b is a longer cut of a's music (different bytes, so not an exact duplicate); c is another song.
        let ids = e.import_files(&[
            ("a.mp3", TestFile::Music(7)),
            ("b.mp3", TestFile::MusicLong(7)),
            ("c.mp3", TestFile::Music(8)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids.clone()}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        let out = e.call("library.scan_duplicates", json!({})).unwrap();
        assert_eq!(
            (out["groups"].as_i64(), out["members"].as_i64()),
            (Some(1), Some(2)),
            "{out}"
        );
        let dup =
            |id: i64| e.call("library.get", json!({"id": id})).unwrap()["track"]["dup"].clone();
        assert_eq!(dup(ids[0])["kind"], "acoustic");
        assert_eq!(dup(ids[1])["kind"], "acoustic");
        assert_eq!(
            dup(ids[1])["of_id"],
            ids[0],
            "the group is named after its smallest id"
        );
        assert_ne!(dup(ids[2])["kind"], "acoustic");
    }

    #[test]
    fn list_sources_pages_and_skips_pack_tracks() {
        let e = TestEngine::new();
        let items: Vec<Value> = (0..5)
            .map(|i| item(&format!("t{i}.mp3"), &format!("content://{i}"), 10 + i))
            .collect();
        import_json(&e, items, None).unwrap();
        e.insert_pack_track("pack-only.mp3");
        let p1 = e
            .call("library.list_sources", json!({"after_id": 0, "limit": 3}))
            .unwrap();
        assert_eq!(p1["items"].as_array().unwrap().len(), 3);
        let next = p1["next_after_id"].as_i64().unwrap();
        let p2 = e
            .call(
                "library.list_sources",
                json!({"after_id": next, "limit": 3}),
            )
            .unwrap();
        assert_eq!(
            p2["items"].as_array().unwrap().len(),
            2,
            "the pack-only track must not be listed"
        );
        assert!(p2["next_after_id"].is_null());
        assert_eq!(p1["items"][0]["kind"], "saf_doc");
    }

    #[test]
    fn remove_returns_release_info_and_keeps_history() {
        let e = TestEngine::new();
        let r = import_json(
            &e,
            vec![
                item("a.mp3", "content://a", 10),
                json!({"uri":"/data/staging/1.mp3","kind":"staged","name":"b.mp3","size":20}),
            ],
            None,
        )
        .unwrap();
        let ids: Vec<i64> = r["added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        let out = e
            .call("library.remove", json!({"selection": {"ids": ids}}))
            .unwrap();
        assert_eq!(out["removed"], 2);
        assert_eq!(out["released_uris"], json!(["content://a"]));
        assert_eq!(out["staged_paths"], json!(["/data/staging/1.mp3"]));
        assert_eq!(e.call("library.stats", json!({})).unwrap()["total"], 0);
    }

    /// A track picked through a folder grant: its URI embeds the grant (`<tree>/document/<doc>`).
    fn tree_item(name: &str, tree: &str, doc: &str, size: i64) -> Value {
        json!({
            "uri": format!("{tree}/document/{doc}"), "kind": "saf_tree",
            "name": name, "size": size, "mtime": 111, "mime": "audio/mpeg",
        })
    }

    fn added_ids(r: &Value) -> Vec<i64> {
        r["added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect()
    }

    const TREE_A: &str = "content://com.android.externalstorage.documents/tree/primary%3AMusic";

    #[test]
    fn removing_the_last_track_of_a_folder_releases_the_folder_grant() {
        let e = TestEngine::new();
        let r = import_json(
            &e,
            vec![
                tree_item("a.mp3", TREE_A, "primary%3AMusic%2Fa.mp3", 100),
                tree_item("b.mp3", TREE_A, "primary%3AMusic%2Fb.mp3", 200),
            ],
            None,
        )
        .unwrap();
        let out = e
            .call(
                "library.remove",
                json!({"selection": {"ids": added_ids(&r)}}),
            )
            .unwrap();
        assert_eq!(out["removed"], 2);
        assert_eq!(
            out["released_uris"],
            json!([TREE_A]),
            "the folder grant once, no per-file URIs: {out}"
        );
    }

    #[test]
    fn folder_grant_stays_while_another_track_of_the_folder_remains() {
        let e = TestEngine::new();
        let r = import_json(
            &e,
            vec![
                tree_item("a.mp3", TREE_A, "primary%3AMusic%2Fa.mp3", 100),
                tree_item("b.mp3", TREE_A, "primary%3AMusic%2Fb.mp3", 200),
            ],
            None,
        )
        .unwrap();
        let ids = added_ids(&r);
        let first = e
            .call("library.remove", json!({"selection": {"ids": [ids[0]]}}))
            .unwrap();
        assert_eq!(first["released_uris"], json!([]), "{first}");
        let second = e
            .call("library.remove", json!({"selection": {"ids": [ids[1]]}}))
            .unwrap();
        assert_eq!(second["released_uris"], json!([TREE_A]), "{second}");
    }

    #[test]
    fn folders_with_a_common_name_prefix_do_not_hold_each_other() {
        let e = TestEngine::new();
        let other = format!("{TREE_A}2");
        let r = import_json(
            &e,
            vec![
                tree_item("a.mp3", TREE_A, "primary%3AMusic%2Fa.mp3", 100),
                tree_item("b.mp3", &other, "primary%3AMusic2%2Fb.mp3", 200),
            ],
            None,
        )
        .unwrap();
        let ids = added_ids(&r);
        let out = e
            .call("library.remove", json!({"selection": {"ids": [ids[0]]}}))
            .unwrap();
        assert_eq!(out["released_uris"], json!([TREE_A]), "{out}");
    }

    #[test]
    fn folder_grants_are_reported_once_each_next_to_file_grants() {
        let e = TestEngine::new();
        let tree_b = "content://com.android.providers.downloads.documents/tree/raw_%25_x";
        let r = import_json(
            &e,
            vec![
                item("file.mp3", "content://doc/1", 50),
                tree_item("a.mp3", TREE_A, "primary%3AMusic%2Fa.mp3", 100),
                tree_item("c.mp3", TREE_A, "primary%3AMusic%2Fc.mp3", 150),
                tree_item("b.mp3", tree_b, "raw_%25_x%2Fb.mp3", 200),
            ],
            None,
        )
        .unwrap();
        let out = e
            .call(
                "library.remove",
                json!({"selection": {"ids": added_ids(&r)}}),
            )
            .unwrap();
        let mut got: Vec<String> = out["released_uris"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        got.sort();
        let mut want = vec![
            "content://doc/1".to_owned(),
            TREE_A.to_owned(),
            tree_b.to_owned(),
        ];
        want.sort();
        assert_eq!(got, want, "{out}");
    }

    #[test]
    fn deleting_a_collection_with_its_tracks_releases_the_folder_grant() {
        let e = TestEngine::new();
        let c = e.call("collection.create", json!({"name": "Рок"})).unwrap()["collection"]["id"]
            .as_i64()
            .unwrap();
        import_json(
            &e,
            vec![tree_item("a.mp3", TREE_A, "primary%3AMusic%2Fa.mp3", 100)],
            Some(c),
        )
        .unwrap();
        let out = e
            .call("collection.delete", json!({"id": c, "mode": "with_tracks"}))
            .unwrap();
        assert_eq!(out["deleted_tracks"], 1);
        assert_eq!(out["released_uris"], json!([TREE_A]), "{out}");
    }

    #[test]
    fn rebinding_restores_a_track_whose_source_is_gone() {
        let e = TestEngine::new();
        let pack_id = e.insert_pack_track("Song.mp3");
        let r = import_json(&e, vec![item("song.MP3", "content://real", 777)], None).unwrap();
        assert_eq!(
            r["added"],
            json!([pack_id]),
            "re-bound, not duplicated: {r}"
        );
        let t = e.call("library.get", json!({"id": pack_id})).unwrap();
        assert_eq!(t["track"]["source_ok"], true);
        assert_eq!(t["details"]["uri_kind"], "saf_doc");
        assert_eq!(e.call("library.stats", json!({})).unwrap()["total"], 1);
    }

    #[test]
    fn equal_files_in_one_batch_flag_the_second() {
        let e = TestEngine::new();
        let r = import_json(
            &e,
            vec![
                item("x.mp3", "content://1", 500),
                item("X.MP3", "content://2", 500),
                item("x.mp3", "content://3", 501),
            ],
            None,
        )
        .unwrap();
        assert_eq!(r["suspected_dup"], 1, "{r}");
        let ids: Vec<i64> = r["added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        assert_eq!(ids.len(), 3);
        let kind = |id: i64| {
            e.call("library.get", json!({"id": id})).unwrap()["track"]["dup"]["kind"].clone()
        };
        assert_ne!(
            kind(ids[0]),
            "suspect",
            "the first of a pair is not flagged"
        );
        assert_eq!(kind(ids[1]), "suspect");
        assert_ne!(kind(ids[2]), "suspect", "another size is another file");
    }

    #[test]
    fn one_orphan_is_rebound_only_once() {
        let e = TestEngine::new();
        let first_orphan = e.insert_pack_track("Song.mp3");
        let second_orphan = e.insert_pack_track("song.mp3");
        let r = import_json(
            &e,
            vec![
                item("song.mp3", "content://1", 777),
                item("SONG.mp3", "content://2", 777),
                item("Song.mp3", "content://3", 777),
                item("song.mp3", "content://4", 777),
            ],
            None,
        )
        .unwrap();
        let ids: Vec<i64> = r["added"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        assert_eq!(
            &ids[..2],
            &[first_orphan, second_orphan],
            "smallest id first: {r}"
        );
        assert!(
            ids[2] > second_orphan && ids[3] > ids[2],
            "the rest are new rows: {r}"
        );
        assert_eq!(r["suspected_dup"], 2, "both new rows see a live twin: {r}");
        assert_eq!(e.call("library.stats", json!({})).unwrap()["total"], 4);
    }

    #[test]
    fn like_selection_all_matching() {
        let e = TestEngine::new();
        import_json(
            &e,
            vec![
                item("a.mp3", "u1", 1),
                item("b.mp3", "u2", 2),
                item("c.mp3", "u3", 3),
            ],
            None,
        )
        .unwrap();
        let out = e
            .call(
                "library.remove",
                json!({"selection": {"all_matching": {"q": "b"}, "except_ids": []}}),
            )
            .unwrap();
        assert_eq!(out["removed"], 1);
    }
}
