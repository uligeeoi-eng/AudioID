//! Shared engine context: configuration, file layout, host, database, settings, event bus.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;

use crate::db::Db;
use crate::engine::compile::Decoder;
use crate::events::EventBus;
use crate::host::Host;
use crate::settings::SettingsStore;

/// `nInit` configuration (02 §14).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineConfig {
    pub data_dir: PathBuf,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub abi: String,
    #[serde(default)]
    pub api_level: i32,
    #[serde(default)]
    pub low_ram: bool,
    /// Device RAM in MB (0 = unknown); bounds the user's memory limit (00 §7.4).
    #[serde(default)]
    pub total_ram_mb: u64,
    #[serde(default)]
    pub log_level: String,
    #[serde(default)]
    pub debug: bool,
}

impl EngineConfig {
    pub fn for_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: dir.into(),
            app_version: "dev".into(),
            abi: std::env::consts::ARCH.into(),
            api_level: 0,
            low_ram: false,
            total_ram_mb: 0,
            log_level: "info".into(),
            debug: false,
        }
    }
}

/// The `filesDir` layout (00 §7.1).
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    pub fp: PathBuf,
    pub index: PathBuf,
    pub staging: PathBuf,
    pub logs: PathBuf,
    pub tmp: PathBuf,
}

impl Paths {
    pub fn new(root: PathBuf) -> Self {
        Self {
            fp: root.join("fp"),
            index: root.join("index"),
            staging: root.join("staging"),
            logs: root.join("logs"),
            tmp: root.join("tmp"),
            root,
        }
    }

    pub fn blob(&self, track_id: i64) -> PathBuf {
        self.fp.join(format!("{track_id}.aifp"))
    }

    pub fn create_all(&self) -> std::io::Result<()> {
        for d in [
            &self.root,
            &self.fp,
            &self.index,
            &self.staging,
            &self.logs,
            &self.tmp,
        ] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }
}

pub struct Ctx {
    pub cfg: EngineConfig,
    pub paths: Paths,
    pub host: Arc<dyn Host>,
    pub db: Db,
    pub settings: SettingsStore,
    pub bus: EventBus,
    /// audio → fingerprint / duration probe (MP3 in the app, injectable for tests and tools).
    pub decoder: Arc<dyn Decoder>,
}
