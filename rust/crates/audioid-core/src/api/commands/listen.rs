use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{no_args, parse};
use crate::engine::Engine;
use crate::error::{warn, ApiError, ErrorCode, Result};

pub fn start(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    e.listen_start()
}

pub fn stop(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    Ok(e.listen_stop())
}

pub fn state(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    Ok(e.listen_state_json())
}

/// Internal: the shell reports `isClientSilenced` / thermal state.
pub fn host_warning(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        code: String,
        active: bool,
    }
    let a: A = parse(args)?;
    if a.code != warn::MIC_SILENCED && a.code != warn::THERMAL {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "code must be W_MIC_SILENCED or W_THERMAL",
        ));
    }
    e.listen_host_warning(&a.code, a.active);
    Ok(json!({}))
}
