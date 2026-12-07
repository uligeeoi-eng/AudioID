use serde::Deserialize;
use serde_json::Value;

use super::file_from_fd;
use crate::api::parse;
use crate::engine::Engine;
use crate::error::Result;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct A {
    fd: i32,
}

pub fn export_to_fd(e: &Engine, args: Value) -> Result<Value> {
    let a: A = parse(args)?;
    crate::backup::export(e, file_from_fd(a.fd)?)
}

pub fn import_from_fd(e: &Engine, args: Value) -> Result<Value> {
    let a: A = parse(args)?;
    let out = crate::backup::import(e, file_from_fd(a.fd)?)?;
    Ok(serde_json::json!({ "tracks": out["tracks"] }))
}
