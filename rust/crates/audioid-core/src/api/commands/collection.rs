use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{no_args, parse};
use crate::db::collections;
use crate::db::tracks::{resolve_selection, Selection};
use crate::engine::Engine;
use crate::error::{ApiError, ErrorCode, Result};
use crate::events::now_ms;
use crate::library;

pub fn list(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    e.ctx.db.read(collections::list)
}

pub fn create(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        name: String,
    }
    let a: A = parse(args)?;
    let row = e.ctx.db.tx(|tx| {
        let id = collections::create(tx, &a.name, now_ms())?;
        collections::get(tx, id)
    })?;
    e.ctx.bus.collection_changed();
    Ok(json!({ "collection": row }))
}

pub fn rename(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        id: i64,
        name: String,
    }
    let a: A = parse(args)?;
    let row = e.ctx.db.tx(|tx| {
        collections::rename(tx, a.id, &a.name)?;
        collections::get(tx, a.id)
    })?;
    e.ctx.bus.collection_changed();
    Ok(json!({ "collection": row }))
}

/// `collection.delete`: with `with_tracks` the songs that belong only to this collection are
/// removed too; the shell gets `released_uris` / `staged_paths` for them and strips both fields.
pub fn delete(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        id: i64,
        mode: String,
    }
    let a: A = parse(args)?;
    let with_tracks = match a.mode.as_str() {
        "collection_only" => false,
        "with_tracks" => true,
        _ => {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "mode must be collection_only or with_tracks",
            ))
        }
    };
    let (exclusive, members) = e.ctx.db.read(|c| {
        collections::require(c, a.id)?;
        Ok((
            if with_tracks {
                collections::exclusive_track_ids(c, a.id)?
            } else {
                Vec::new()
            },
            collections::member_count(c, a.id)?,
        ))
    })?;
    if with_tracks {
        e.compile.cancel_items(&exclusive);
    }
    let removed = e.ctx.db.tx(|tx| {
        let removed = library::remove_in_tx(tx, &exclusive)?;
        tx.execute("DELETE FROM collections WHERE id = ?1", [a.id])?;
        Ok(removed)
    })?;
    library::delete_blobs(&e.ctx, &removed.blob_ids);
    e.ctx.bus.collection_changed();
    if removed.removed > 0 {
        let rev = e.ctx.db.read(crate::db::library_rev)?;
        e.ctx.bus.library_changed(rev, "remove", &exclusive);
    }
    Ok(json!({
        "deleted_tracks": removed.removed,
        "kept_tracks": members - removed.removed as i64,
        "released_uris": removed.released_uris,
        "staged_paths": removed.staged_paths,
    }))
}

pub fn add_tracks(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        id: i64,
        selection: Selection,
    }
    let a: A = parse(args)?;
    let (added, existing) = e.ctx.db.tx(|tx| {
        collections::require(tx, a.id)?;
        let ids = resolve_selection(tx, &a.selection)?;
        let existing = library::count_existing(tx, &ids)?;
        Ok((
            collections::add_members(tx, a.id, &ids, now_ms())?,
            existing,
        ))
    })?;
    if added > 0 {
        e.ctx.bus.collection_changed();
    }
    Ok(json!({ "added": added, "already_members": existing.saturating_sub(added) }))
}

pub fn remove_tracks(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        id: i64,
        selection: Selection,
    }
    let a: A = parse(args)?;
    let removed = e.ctx.db.tx(|tx| {
        collections::require(tx, a.id)?;
        let ids = resolve_selection(tx, &a.selection)?;
        collections::remove_members(tx, a.id, &ids)
    })?;
    if removed > 0 {
        e.ctx.bus.collection_changed();
    }
    Ok(json!({ "removed": removed }))
}
