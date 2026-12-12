use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::api::{no_args, parse};
use crate::engine::Engine;
use crate::error::Result;

pub fn get(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    Ok(e.ctx.settings.get_payload())
}

pub fn set(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        patch: Map<String, Value>,
    }
    let a: A = parse(args)?;
    let values = e.ctx.settings.set(&e.ctx.db, &a.patch)?;
    // The read-ahead sizes itself from the concurrency and memory settings.
    e.compile.wake_read_ahead();
    e.ctx
        .bus
        .reliable("settings.changed", json!({ "values": values }));
    Ok(json!({ "values": values }))
}
