//! AudioID core (02_RUST_CORE.md). Everything here builds and tests on a desktop host.
//!
//! Layers (02): `dsp`/`fp`/`decode` (fingerprints) → `index`/`matcher` → `engine::listen`;
//! `db`/`settings`/`library`/`engine::compile` (storage and queue); `pack`/`backup`;
//! `api` (JSON command dispatcher, the only surface the JNI layer talks to).

// `forbid(unsafe_code)` cannot be relaxed per module, so we use `deny` and allow it
// explicitly (with a justification) only in `index::mmap` (see docs/DECISIONS_LOG.md R-02).
#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

#[cfg(target_endian = "big")]
compile_error!("AudioID file formats are little-endian; big-endian targets are not supported");

pub mod api;
pub mod backup;
pub mod ctx;
pub mod db;
pub mod decode;
pub mod dsp;
pub mod engine;
pub mod error;
pub mod events;
pub(crate) mod fasthash;
pub mod fp;
pub mod host;
pub mod index;
pub mod library;
pub mod logging;
pub mod matcher;
pub mod memory;
pub mod names;
pub mod pack;
pub mod params;
pub mod settings;
pub mod synth;
pub mod util;

#[cfg(test)]
pub(crate) mod testutil;

pub use error::{ApiError, ErrorCode, Result};
