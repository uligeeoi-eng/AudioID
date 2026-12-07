//! `app.snapshot` (Rust part; Kotlin adds `perms` and `system`).

use serde_json::{json, Value};

use crate::api::no_args;
use crate::db::{collections, meta_get};
use crate::engine::Engine;
use crate::error::Result;

pub fn snapshot(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    let stats = super::library::stats_with_index(e, None)?;
    let (collections, queue_desired, listen_desired) = e.ctx.db.read(|c| {
        Ok((
            collections::list(c)?["collections"].clone(),
            meta_get(c, "queue_desired")?.unwrap_or_default(),
            meta_get(c, "listen_desired")?.unwrap_or_default(),
        ))
    })?;
    let queue = e.compile.state_json();
    let listen = e.listen_state_json();
    let outdated = stats["outdated_count"].clone();
    Ok(json!({
        "settings": e.ctx.settings.get_payload(), // {values, defaults, ranges}: the UI reads ranges/defaults only from here (I-13)
        "library": { "stats": stats },
        "collections": collections,
        "queue": queue,
        "listen": listen,
        "flags": {
            "interrupted_queue": queue_desired == "running" && queue["state"] == "idle",
            "interrupted_listen": listen_desired == "1" && listen["state"] == "idle",
            "outdated_count": outdated,
        },
    }))
}
