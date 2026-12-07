use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{no_args, parse};
use crate::db::history;
use crate::engine::Engine;
use crate::error::{ApiError, ErrorCode, Result};

pub fn list(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        q: Option<String>,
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
    let (total, rows) = e
        .ctx
        .db
        .read(|c| history::list(c, a.q.as_deref(), a.offset, a.limit))?;
    Ok(json!({ "total": total, "rows": rows }))
}

pub fn delete(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        ids: Vec<i64>,
    }
    let a: A = parse(args)?;
    let deleted = e.ctx.db.tx(|tx| history::delete(tx, &a.ids))?;
    if deleted > 0 {
        e.ctx.bus.reliable("history.changed", json!({}));
    }
    Ok(json!({ "deleted": deleted }))
}

pub fn clear(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    let deleted = e.ctx.db.tx(|t| history::clear(t))?;
    if deleted > 0 {
        e.ctx.bus.reliable("history.changed", json!({}));
    }
    Ok(json!({ "deleted": deleted }))
}
