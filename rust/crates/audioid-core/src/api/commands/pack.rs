use serde::Deserialize;
use serde_json::Value;

use super::file_from_fd;
use crate::api::parse;
use crate::db::tracks::Selection;
use crate::engine::Engine;
use crate::error::Result;

pub fn export_to_fd(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        fd: i32,
        collection_id: Option<i64>,
        selection: Option<Selection>,
    }
    let a: A = parse(args)?;
    crate::pack::export(e, file_from_fd(a.fd)?, a.collection_id, a.selection)
}

pub fn import_from_fd(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        fd: i32,
        collection_id: Option<i64>,
        fallback_name: Option<String>,
    }
    let a: A = parse(args)?;
    crate::pack::import(
        e,
        file_from_fd(a.fd)?,
        a.collection_id,
        a.fallback_name.as_deref(),
    )
}
