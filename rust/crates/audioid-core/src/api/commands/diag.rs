//! `diag.info` (Rust part) and `logs.export_to_fd`.

use serde::Deserialize;
use serde_json::{json, Value};

use super::file_from_fd;
use crate::api::{no_args, parse, PROTOCOL_VERSION};
use crate::db::DB_SCHEMA_VERSION;
use crate::engine::Engine;
use crate::error::Result;
use crate::params::{ALGO_VERSION, FP_BLOB_FORMAT, INDEX_FORMAT};

/// CPU features for diagnostics only; they never influence algorithm choice (D-35).
pub fn cpu_features() -> Vec<&'static str> {
    #[allow(unused_mut)]
    let mut f: Vec<&'static str> = Vec::new();
    #[cfg(target_arch = "aarch64")]
    {
        if std::arch::is_aarch64_feature_detected!("neon") {
            f.push("neon");
        }
        if std::arch::is_aarch64_feature_detected!("aes") {
            f.push("aes");
        }
        if std::arch::is_aarch64_feature_detected!("crc") {
            f.push("crc");
        }
        if std::arch::is_aarch64_feature_detected!("lse") {
            f.push("lse");
        }
    }
    #[cfg(target_arch = "arm")]
    {
        f.push("neon"); // static build setting (.cargo/config.toml)
    }
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("sse2") {
            f.push("sse2");
        }
        if std::arch::is_x86_feature_detected!("avx2") {
            f.push("avx2");
        }
    }
    f
}

pub fn info(e: &Engine, args: Value) -> Result<Value> {
    no_args(args)?;
    let (tracks, fp_entries): (i64, i64) = e.ctx.db.read(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(fp_count), 0) FROM tracks",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    })?;
    let abi = if e.ctx.cfg.abi.is_empty() {
        std::env::consts::ARCH.to_string()
    } else {
        e.ctx.cfg.abi.clone()
    };
    Ok(json!({
        "versions": {
            "core": env!("CARGO_PKG_VERSION"), "app": e.ctx.cfg.app_version, "protocol": PROTOCOL_VERSION,
            "algo": ALGO_VERSION, "schema": DB_SCHEMA_VERSION, "fp_blob_format": FP_BLOB_FORMAT, "index_format": INDEX_FORMAT,
        },
        "free_storage_bytes": crate::host::fd::free_space(&e.ctx.paths.root),
        "abi": abi,
        "tracks": tracks,
        "fp_entries": fp_entries,
        "index": e.index.status(),
        "cpu": { "abi": abi, "features": cpu_features() },
    }))
}

pub fn export_logs(e: &Engine, args: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct A {
        fd: i32,
    }
    let a: A = parse(args)?;
    let mut file = file_from_fd(a.fd)?;
    let bytes = crate::logging::export(&e.ctx.paths.logs, &mut file)?;
    Ok(json!({ "bytes": bytes }))
}
