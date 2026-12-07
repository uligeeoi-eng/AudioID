use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{no_args, parse};
use crate::db::tracks::{self, Filter, Selection};
use crate::engine::Engine;
use crate::error::{ApiError, ErrorCode, Result};
use crate::library::{self, ImportArgs, ScanItem};

/// `library.stats` payload including the `index` part.
pub(crate) fn stats_with_index(e: &Engine, collection_id: Option<i64>) -> Result<Value> {
    let mut m = e.ctx.db.read(|c| tracks::stats(c, collection_id))?;
    m.insert("index".into(), e.index.status());
    Ok(Value::Object(m))
}

pub fn import(e: &Engine, args: Value) -> Result<Value> {
    let a: ImportArgs = parse(args)?;
    library::import(&e.ctx, a)
}

pub fn list(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Sort {
        key: String,
        dir: String,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        q: Option<String>,
        statuses: Option<Vec<String>>,
        dup_only: Option<bool>,
        collection_id: Option<i64>,
        sort: Option<Sort>,
        #[serde(default)]
        offset: i64,
        limit: i64,
    }
    let a: A = parse(args)?;
    if !(1..=200).contains(&a.limit) || a.offset < 0 {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "limit must be 1..=200 and offset >= 0",
        ));
    }
    let (key, desc) = match &a.sort {
        Some(s) if s.dir == "asc" || s.dir == "desc" => (s.key.as_str(), s.dir == "desc"),
        Some(_) => {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "sort.dir must be asc or desc",
            ))
        }
        None => ("name", false),
    };
    let filter = Filter {
        q: a.q.clone(),
        statuses: a.statuses.clone(),
        dup_only: a.dup_only,
        collection_id: a.collection_id,
    };
    let (total, rows) = e
        .ctx
        .db
        .read(|c| tracks::list(c, &filter, key, desc, a.offset, a.limit))?;
    Ok(json!({ "total": total, "rows": rows }))
}

pub fn get(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        id: i64,
    }
    let a: A = parse(args)?;
    e.ctx.db.read(|c| library::get(c, a.id))
}

pub fn stats(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        collection_id: Option<i64>,
    }
    let a: A = parse(args)?;
    if let Some(cid) = a.collection_id {
        e.ctx.db.read(|c| crate::db::collections::require(c, cid))?;
    }
    stats_with_index(e, a.collection_id)
}

/// `library.remove`: returns `released_uris` / `staged_paths` for the shell, which strips them
/// before the response reaches the UI (00 §8.3).
pub fn remove(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        selection: Selection,
    }
    let a: A = parse(args)?;
    let ids = e
        .ctx
        .db
        .read(|c| tracks::resolve_selection(c, &a.selection))?;
    e.compile.cancel_items(&ids);
    let removed = e.ctx.db.tx(|tx| library::remove_in_tx(tx, &ids))?;
    library::delete_blobs(&e.ctx, &removed.blob_ids);
    if removed.removed > 0 {
        let rev = e.ctx.db.read(crate::db::library_rev)?;
        e.ctx.bus.library_changed(rev, "remove", &ids);
        e.ctx.bus.collection_changed();
    }
    Ok(
        json!({ "removed": removed.removed, "released_uris": removed.released_uris, "staged_paths": removed.staged_paths }),
    )
}

pub fn list_sources(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        #[serde(default)]
        after_id: i64,
        limit: i64,
    }
    let a: A = parse(args)?;
    if !(1..=500).contains(&a.limit) || a.after_id < 0 {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "limit must be 1..=500",
        ));
    }
    e.ctx
        .db
        .read(|c| library::list_sources(c, a.after_id, a.limit))
}

pub fn apply_source_scan(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        items: Vec<ScanItem>,
    }
    let a: A = parse(args)?;
    if a.items.len() > 5000 {
        return Err(ApiError::new(ErrorCode::BadRequest, "too many items"));
    }
    library::apply_source_scan(&e.ctx, &a.items)
}

pub fn scan_duplicates(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    match e.index.ensure(false) {
        Ok(idx) => library::scan_duplicates(&e.ctx, &*idx.source),
        Err(err) if err.code == ErrorCode::IndexEmpty => Ok(json!({ "groups": 0, "members": 0 })),
        Err(err) => Err(err),
    }
}
