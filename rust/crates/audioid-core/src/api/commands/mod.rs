//! Command handlers, grouped as in 02 §13: `{app,library,collection,queue,listen,history,
//! settings,backup,pack,diag}`. Each takes the engine and the already-normalised `args` object.

pub mod app;
pub mod backup;
pub mod collection;
pub mod diag;
pub mod history;
pub mod library;
pub mod listen;
pub mod pack;
pub mod queue;
pub mod settings;

use serde_json::{json, Value};

use crate::api::no_args;
use crate::engine::Engine;
use crate::error::Result;

/// `index.rebuild`: forced rebuild (diagnostics); `E_BUSY` if one is already running.
pub fn index_rebuild(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    e.index.ensure(true)?;
    Ok(json!({}))
}

/// `fd` of the `*_to_fd` / `*_from_fd` commands: duplicated, so the caller keeps its own descriptor.
pub(crate) fn file_from_fd(fd: i32) -> Result<std::fs::File> {
    Ok(crate::host::fd::file_from_borrowed_fd(fd)?)
}
