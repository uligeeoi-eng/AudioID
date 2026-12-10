//! The tools drive the real `Engine` (database, queue, index) through its public API with an
//! `FsHost` (`uri` = file path) — the same code the app runs, minus Android.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Result};
use audioid_core::ctx::EngineConfig;
use audioid_core::decode::{compile_mp3, compile_pcm, probe_duration_ms, CompileResult};
use audioid_core::engine::compile::{Decoder, Source};
use audioid_core::engine::Engine;
use audioid_core::error::{ApiError, ErrorCode, Result as CoreResult};
use audioid_core::host::fs::FsHost;
use audioid_core::index::PostingSource;
use serde_json::{json, Value};

use crate::audio::wav_from_reader;

/// MP3 as in the app; WAV (synthetic corpus, CI) through the same fingerprint code.
pub struct CliDecoder;

fn is_wav<R: Read + Seek>(file: &mut R) -> bool {
    let mut magic = [0u8; 4];
    let ok = file.read_exact(&mut magic).is_ok() && &magic == b"RIFF";
    let _ = file.seek(SeekFrom::Start(0));
    ok
}

fn wav_err(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::NotMp3, format!("unreadable WAV: {e}"))
}

impl Decoder for CliDecoder {
    fn probe_duration(&self, file: &mut File, size: u64) -> CoreResult<u64> {
        if is_wav(file) {
            let r = hound::WavReader::new(BufReader::new(file.try_clone()?)).map_err(wav_err)?;
            let spec = r.spec();
            return Ok(r.duration() as u64 * 1000 / spec.sample_rate.max(1) as u64);
        }
        probe_duration_ms(file, size)
    }

    fn compile(
        &self,
        mut file: Box<dyn Source>,
        byte_len: u64,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(u64),
    ) -> CoreResult<CompileResult> {
        if is_wav(&mut file) {
            let audio =
                wav_from_reader(hound::WavReader::new(BufReader::new(file)).map_err(wav_err)?)
                    .map_err(wav_err)?;
            progress(byte_len);
            if cancelled() {
                return Ok(CompileResult::Cancelled);
            }
            return compile_pcm(&audio.samples, audio.rate).map(CompileResult::Done);
        }
        compile_mp3(file, Some(byte_len), cancelled, progress)
    }
}

pub struct TrackInfo {
    pub id: i64,
    #[allow(dead_code)]
    pub name: String,
    /// Source path (`uri`); `None` for tracks imported from a pack.
    pub src: Option<String>,
}

pub struct Lib {
    pub engine: Engine,
    #[allow(dead_code)]
    pub root: PathBuf,
}

impl Lib {
    pub fn open(root: &Path) -> Result<Self> {
        let mut cfg = EngineConfig::for_dir(root);
        cfg.log_level = "warn".into();
        let engine = Engine::with_decoder(cfg, Arc::new(FsHost::new(false)), Arc::new(CliDecoder))?;
        Ok(Self {
            engine,
            root: root.to_path_buf(),
        })
    }

    /// One command through the JSON protocol, like the shell would send it.
    pub fn call(&self, cmd: &str, args: Value) -> Result<Value> {
        let req = json!({ "v": 1, "id": 1, "cmd": cmd, "args": args }).to_string();
        let resp: Value = serde_json::from_str(&self.engine.call(&req))?;
        if resp["ok"] == true {
            Ok(resp["data"].clone())
        } else {
            bail!(
                "{cmd}: {} ({})",
                resp["error"]["code"].as_str().unwrap_or("?"),
                resp["error"]["message"].as_str().unwrap_or("")
            )
        }
    }

    #[allow(clippy::type_complexity)]
    pub fn index_snapshot(&self) -> Result<(Arc<dyn PostingSource>, Arc<HashMap<i64, String>>)> {
        Ok(self.engine.index_snapshot()?)
    }

    /// Every track with its source path.
    pub fn tracks(&self) -> Result<Vec<TrackInfo>> {
        let mut uris: HashMap<i64, String> = HashMap::new();
        let mut after = 0;
        loop {
            let page = self.call(
                "library.list_sources",
                json!({ "after_id": after, "limit": 500 }),
            )?;
            for it in page["items"].as_array().into_iter().flatten() {
                if let (Some(id), Some(uri)) = (it["id"].as_i64(), it["uri"].as_str()) {
                    uris.insert(id, uri.to_string());
                }
            }
            match page["next_after_id"].as_i64() {
                Some(n) => after = n,
                None => break,
            }
        }
        let mut out = Vec::new();
        let mut offset = 0;
        loop {
            let page = self.call("library.list", json!({ "sort": { "key": "added_at", "dir": "asc" }, "offset": offset, "limit": 200 }))?;
            let rows = page["rows"].as_array().cloned().unwrap_or_default();
            for r in &rows {
                if let (Some(id), Some(name)) = (r["id"].as_i64(), r["name"].as_str()) {
                    out.push(TrackInfo {
                        id,
                        name: name.to_string(),
                        src: uris.get(&id).cloned(),
                    });
                }
            }
            offset += rows.len() as i64;
            if rows.len() < 200 || offset >= page["total"].as_i64().unwrap_or(0) {
                break;
            }
        }
        out.sort_by_key(|t| t.id);
        Ok(out)
    }
}
