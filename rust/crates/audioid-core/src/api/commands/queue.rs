use serde::Deserialize;
use serde_json::Value;

use crate::api::{no_args, parse};
use crate::db::tracks::{resolve_selection, Selection};
use crate::engine::Engine;
use crate::error::Result;

pub fn add(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        selection: Selection,
        #[serde(default)]
        force: bool,
    }
    let a: A = parse(args)?;
    let ids = e.ctx.db.read(|c| resolve_selection(c, &a.selection))?;
    e.compile.add(&ids, a.force)
}

pub fn start(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    e.compile.start()
}

pub fn pause(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    e.compile.pause()
}

pub fn resume(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    e.compile.resume()
}

pub fn cancel(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    e.compile.cancel()
}

pub fn remove(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        selection: Selection,
    }
    let a: A = parse(args)?;
    let ids = e.ctx.db.read(|c| resolve_selection(c, &a.selection))?;
    e.compile.remove(&ids)
}

pub fn retry_failed(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    e.compile.retry_failed()
}

pub fn state(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    Ok(e.compile.state_json())
}
