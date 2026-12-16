//! `Engine` (02 §13): owns the database, settings, compile queue, index and the listen session.
//! The shell talks to it through exactly four entry points: `call`, `push_audio`, `tick`, `shutdown`.

pub mod compile;
pub mod index_mgr;
pub mod listen;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use rusqlite::params;
use serde_json::{json, Value};

use crate::ctx::{Ctx, EngineConfig, Paths};
use crate::db::{history, meta_set, Db};
use crate::engine::compile::{recover_on_start, CompileEngine, Decoder, Mp3Decoder};
use crate::engine::index_mgr::IndexManager;
use crate::engine::listen::{ListenEngine, ListenMsg, ListenSnapshot, Phase};
use crate::error::{ApiError, ErrorCode, Result};
use crate::events::{now_ms, EventBus};
use crate::host::Host;
use crate::index::PostingSource;
use crate::settings::SettingsStore;

/// Minimum time between hot index updates while listening (00 §9.5).
const HOT_UPDATE_INTERVAL_MS: i64 = 30_000;

struct ListenSession {
    engine: Mutex<ListenEngine>,
    since_ms: i64,
}

/// The search index source and the track names it was built for.
pub type IndexSnapshot = (Arc<dyn PostingSource>, Arc<HashMap<i64, String>>);

pub struct Engine {
    pub(crate) ctx: Arc<Ctx>,
    pub(crate) index: Arc<IndexManager>,
    pub(crate) compile: Arc<CompileEngine>,
    session: Mutex<Option<Arc<ListenSession>>>,
    starting: AtomicBool,
    last_hot_attempt_ms: AtomicI64,
    stale_reported: AtomicBool,
    pub(crate) pack_busy: AtomicBool,
    pub(crate) backup_busy: AtomicBool,
}

impl Engine {
    pub fn new(cfg: EngineConfig, host: Arc<dyn Host>) -> Result<Self> {
        Self::with_decoder(cfg, host, Arc::new(Mp3Decoder))
    }

    /// Like [`Engine::new`] with an injected audio decoder (tests and tools).
    pub fn with_decoder(
        cfg: EngineConfig,
        host: Arc<dyn Host>,
        decoder: Arc<dyn Decoder>,
    ) -> Result<Self> {
        let paths = Paths::new(cfg.data_dir.clone());
        paths.create_all()?;
        crate::logging::init(&paths.logs, &cfg.log_level, cfg.debug);

        let now = now_ms();
        let opened = Db::open(&paths.root, now)?;
        let settings = SettingsStore::load_for(&opened.db, cfg.low_ram, cfg.total_ram_mb)?;
        let bus = EventBus::new(host.clone());
        let ctx = Arc::new(Ctx {
            cfg,
            paths,
            host,
            db: opened.db,
            settings,
            bus,
            decoder,
        });
        if opened.recovered_from_corruption {
            ctx.bus.warning(
                "E_DB",
                true,
                Some("the database was damaged and has been reset"),
            );
        }
        recover_on_start(&ctx)?;

        let index = Arc::new(IndexManager::new(ctx.clone()));
        let compile = CompileEngine::new(ctx.clone(), index.clone());
        log::info!("engine started: data_dir={}", ctx.paths.root.display());
        Ok(Self {
            ctx,
            index,
            compile,
            session: Mutex::new(None),
            starting: AtomicBool::new(false),
            last_hot_attempt_ms: AtomicI64::new(i64::MIN / 2),
            stale_reported: AtomicBool::new(false),
            pack_busy: AtomicBool::new(false),
            backup_busy: AtomicBool::new(false),
        })
    }

    /// The current search index and the track names (builds it if needed). For tools and tests.
    pub fn index_snapshot(&self) -> Result<IndexSnapshot> {
        let loaded = self.index.ensure(false)?;
        Ok((loaded.source.clone(), loaded.names.clone()))
    }

    /// One request envelope in, one response envelope out. Never panics, always valid JSON.
    pub fn call(&self, request_json: &str) -> String {
        let out = crate::api::handle(self, request_json);
        self.ctx.bus.flush();
        out
    }

    /// 44.1 kHz mono PCM from the microphone. Returns the directive (0 none, 1 mic off, 2 mic on, 3 stop).
    pub fn push_audio(&self, pcm: &[i16], now_ms: i64) -> i32 {
        let Some(s) = self.session.lock().clone() else {
            return 0;
        };
        let d = s.engine.lock().push(pcm, now_ms);
        d.as_i32()
    }

    /// Called at least every 500 ms while listening (also during cooldown).
    pub fn tick(&self, now_ms: i64) -> i32 {
        self.ctx.bus.flush();
        let Some(s) = self.session.lock().clone() else {
            return 0;
        };
        let d = s.engine.lock().tick(now_ms);
        self.maybe_hot_update(&s, now_ms);
        d.as_i32()
    }

    pub fn shutdown(&self) {
        self.compile.shutdown();
        let _ = self.listen_stop();
        self.ctx.bus.flush_all();
        let _ = self.ctx.db.write(|c| {
            // Fold the WAL back so the main file is self-contained after a clean exit.
            let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok::<(i64, i64, i64), rusqlite::Error>((r.get(0)?, r.get(1)?, r.get(2)?))
            });
            Ok(())
        });
        self.index.drop_current();
        log::info!("engine stopped");
    }

    // ------------------------------------------------------------------ listen

    pub(crate) fn listen_phase(&self) -> Phase {
        let s = self.session.lock().clone();
        s.map_or(Phase::Idle, |s| s.engine.lock().phase())
    }

    pub(crate) fn listen_state_json(&self) -> Value {
        let s = self.session.lock().clone();
        match s {
            Some(s) => {
                let snap = s.engine.lock().snapshot();
                listen_state_json(&snap, s.since_ms)
            }
            None => idle_listen_state(&self.ctx),
        }
    }

    /// `listen.start`: builds / loads the index (progress events), then starts the session.
    pub(crate) fn listen_start(&self) -> Result<Value> {
        if self.starting.swap(true, Ordering::SeqCst) {
            return Err(ApiError::new(
                ErrorCode::Busy,
                "listening is already starting",
            ));
        }
        let result = self.listen_start_inner();
        self.starting.store(false, Ordering::SeqCst);
        result
    }

    fn listen_start_inner(&self) -> Result<Value> {
        if self.session.lock().is_some() {
            return Err(
                ApiError::new(ErrorCode::State, "listening is already active")
                    .with_details(json!({"state": self.listen_phase().as_str()})),
            );
        }
        let loaded = self.index.ensure(false)?;
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut engine = ListenEngine::new(
            loaded.source.clone(),
            loaded.names.clone(),
            self.ctx.settings.listen_shared(),
            tx,
        )?;
        engine.start()?;
        let since_ms = now_ms();
        let session = Arc::new(ListenSession {
            engine: Mutex::new(engine),
            since_ms,
        });
        *self.session.lock() = Some(session);
        self.stale_reported.store(false, Ordering::SeqCst);
        self.last_hot_attempt_ms
            .store(i64::MIN / 2, Ordering::SeqCst);
        let _ = self.ctx.db.write(|c| meta_set(c, "listen_desired", "1"));

        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("audioid-listen-events".into())
            .spawn(move || {
                for msg in rx.iter() {
                    handle_listen_msg(&ctx, since_ms, msg);
                }
            })
            .map_err(|e| ApiError::internal(format!("cannot start the event thread: {e}")))?;
        Ok(self.listen_state_json())
    }

    /// `listen.stop`: idempotent.
    pub(crate) fn listen_stop(&self) -> Value {
        let taken = self.session.lock().take();
        if let Some(s) = taken {
            s.engine.lock().stop(); // emits the final `idle` state, then the channel closes
        }
        let _ = self.ctx.db.write(|c| meta_set(c, "listen_desired", "0"));
        if self.stale_reported.swap(false, Ordering::SeqCst) {
            self.ctx
                .bus
                .warning(crate::error::warn::INDEX_STALE, false, None);
        }
        idle_listen_state(&self.ctx)
    }

    pub(crate) fn listen_host_warning(&self, code: &str, active: bool) {
        let s = self.session.lock().clone();
        let Some(s) = s else { return };
        {
            let mut e = s.engine.lock();
            match code {
                crate::error::warn::MIC_SILENCED => e.set_host_silenced(active),
                crate::error::warn::THERMAL => e.set_thermal(active),
                _ => return,
            }
        }
        self.ctx.bus.warning(code, active, None);
    }

    /// 00 §9.5: while listening, rebuild a stale index in the background (≥ 30 s apart, never
    /// while the compile queue runs) and hand it to the listen engine at its next safe point.
    fn maybe_hot_update(&self, session: &Arc<ListenSession>, now_ms: i64) {
        if self.index.is_current() {
            if self.stale_reported.swap(false, Ordering::SeqCst) {
                self.ctx
                    .bus
                    .warning(crate::error::warn::INDEX_STALE, false, None);
            }
            return;
        }
        if !self.stale_reported.swap(true, Ordering::SeqCst) {
            self.ctx
                .bus
                .warning(crate::error::warn::INDEX_STALE, true, None);
        }
        if !self.compile.is_idle() || self.index.is_building() {
            return;
        }
        let last = self.last_hot_attempt_ms.load(Ordering::SeqCst);
        if now_ms.saturating_sub(last) < HOT_UPDATE_INTERVAL_MS {
            return;
        }
        self.last_hot_attempt_ms.store(now_ms, Ordering::SeqCst);

        let (index, session) = (self.index.clone(), session.clone());
        let _ = std::thread::Builder::new()
            .name("audioid-hot-index".into())
            .spawn(move || {
                if let Ok(loaded) = index.ensure(false) {
                    session
                        .engine
                        .lock()
                        .swap_index(loaded.source.clone(), loaded.names.clone());
                }
            });
    }

    /// After a bulk change (pack import, restore): warm the index and, if enabled, look for
    /// acoustic duplicates — off the caller's thread.
    pub(crate) fn spawn_maintenance(&self) {
        let (ctx, index) = (self.ctx.clone(), self.index.clone());
        let _ = std::thread::Builder::new()
            .name("audioid-maintenance".into())
            .spawn(move || {
                let Ok(idx) = index.ensure(false) else { return };
                if ctx.settings.bool("compile.auto_dup_scan") {
                    let before = ctx.db.read(crate::db::library_rev).unwrap_or(0);
                    if crate::library::scan_duplicates(&ctx, &*idx.source).is_ok()
                        && ctx.db.read(crate::db::library_rev).unwrap_or(0) != before
                    {
                        let _ = index.ensure(false);
                    }
                }
            });
    }
}

pub(crate) fn idle_listen_state(ctx: &Ctx) -> Value {
    json!({
        "state": "idle", "since_ms": 0,
        "window_ms": ctx.settings.listen_shared().get().effective_window_s() * 1000,
        "listened_ms": 0, "pause_left_ms": null, "level_db": null, "confidence": 0.0,
        "now_playing": null, "degraded": [], "index": null, "error": null,
    })
}

/// `ListenState` (00 §8.2) from an engine snapshot.
pub(crate) fn listen_state_json(s: &ListenSnapshot, since_ms: i64) -> Value {
    json!({
        "state": s.phase.as_str(),
        "since_ms": since_ms,
        "window_ms": s.window_ms,
        "listened_ms": s.listened_ms,
        "pause_left_ms": s.pause_left_ms,
        "level_db": s.level_db,
        "confidence": s.confidence,
        "now_playing": s.now_playing.as_ref().map(|n| json!({"track_id": n.track_id, "name": n.name, "position_ms": n.position_ms})),
        "degraded": s.degraded,
        "index": json!({"tracks": s.index_tracks, "entries": s.index_entries}),
        "error": s.error_code.map(|c| json!({"code": c})),
    })
}

/// Runs on the listen event thread: persistence and events never happen on the audio thread.
fn handle_listen_msg(ctx: &Arc<Ctx>, since_ms: i64, msg: ListenMsg) {
    match msg {
        ListenMsg::State(snap) => {
            if matches!(snap.phase, Phase::Stopping | Phase::Error) {
                let _ = ctx.db.write(|c| meta_set(c, "listen_desired", "0"));
            }
            ctx.bus
                .latest("listen.state", listen_state_json(&snap, since_ms));
        }
        ListenMsg::Level(db) => ctx.bus.latest("listen.level", json!({ "db": db })),
        ListenMsg::Warning { code, active } => ctx.bus.warning(code, active, None),
        ListenMsg::Match(m) => {
            let notify = ctx.settings.bool("notify.on_recognition");
            let ts = now_ms();
            let max_rows = ctx.settings.int("history.max_rows");
            let name = if m.name.is_empty() {
                ctx.db
                    .read(|c| {
                        Ok(c.query_row(
                            "SELECT display_name FROM tracks WHERE id = ?1",
                            params![m.track_id],
                            |r| r.get::<_, String>(0),
                        )
                        .unwrap_or_default())
                    })
                    .unwrap_or_default()
            } else {
                m.name.clone()
            };
            let row = history::NewRow {
                ts_ms: ts,
                track_id: Some(m.track_id),
                name: &name,
                score: m.score as i64,
                position_ms: m.position_ms as i64,
                notified: notify,
            };
            let history_id = ctx
                .db
                .write(|c| history::insert(c, &row, max_rows))
                .unwrap_or(0);
            ctx.bus.reliable(
                "listen.match",
                json!({
                    "history_id": history_id, "track_id": m.track_id, "name": name, "score": m.score,
                    "position_ms": m.position_ms, "ts_ms": ts, "notify": notify,
                }),
            );
            ctx.bus.reliable("history.changed", json!({}));
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    //! Test harness: a real `Engine` on a temp directory with an `FsHost` and a decoder that
    //! reads raw f32 PCM instead of MP3 (there is no MP3 encoder in the build).

    use super::*;
    use crate::decode::{compile_pcm, CompileResult};
    use crate::engine::compile::Source;
    use crate::host::fs::FsHost;
    use crate::synth::synth_track;
    use std::fs::File;
    use std::io::Read;
    use std::path::PathBuf;
    use std::time::Duration;

    pub enum TestFile {
        /// 10 s of synthetic music (raw f32 LE @ 44.1 kHz).
        Music(u64),
        /// 25 s of the same kind of music (enough for end-to-end listening tests).
        MusicLong(u64),
        NotAudio,
        Panic,
        /// Compiles "forever" (up to 10 s), polling for cancellation.
        Slow,
        StorageFull,
    }

    pub struct PcmDecoder;

    impl Decoder for PcmDecoder {
        fn probe_duration(&self, _file: &mut File, size: u64) -> Result<u64> {
            Ok(size / 4 * 1000 / 44_100)
        }

        fn compile(
            &self,
            mut input: Box<dyn Source>,
            _len: u64,
            cancelled: &dyn Fn() -> bool,
            progress: &mut dyn FnMut(u64),
        ) -> Result<CompileResult> {
            let mut bytes = Vec::new();
            input.read_to_end(&mut bytes)?;
            if bytes.starts_with(b"PANIC") {
                panic!("test decoder panic");
            }
            if bytes.starts_with(b"FULL") {
                return Err(ApiError::new(ErrorCode::StorageFull, "disk full"));
            }
            if bytes.starts_with(b"NOTAUDIO") {
                return Err(ApiError::new(ErrorCode::NotMp3, "not audio"));
            }
            if bytes.starts_with(b"SLOW") {
                for _ in 0..500 {
                    if cancelled() {
                        return Ok(CompileResult::Cancelled);
                    }
                    progress(1);
                    std::thread::sleep(Duration::from_millis(20));
                }
                return Err(ApiError::new(ErrorCode::Io, "slow decoder gave up"));
            }
            progress(bytes.len() as u64);
            if cancelled() {
                return Ok(CompileResult::Cancelled);
            }
            let samples: Vec<f32> = bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            compile_pcm(&samples, 44_100).map(CompileResult::Done)
        }
    }

    pub struct TestEngine {
        pub engine: Engine,
        pub host: Arc<FsHost>,
        pub dir: tempfile::TempDir,
        seen: Mutex<Vec<Value>>,
    }

    impl TestEngine {
        pub fn new() -> Self {
            Self::at(tempfile::tempdir().unwrap())
        }

        fn at(dir: tempfile::TempDir) -> Self {
            let host = Arc::new(FsHost::new(true));
            let mut cfg = EngineConfig::for_dir(dir.path().join("data"));
            cfg.log_level = "warn".into();
            let engine = Engine::with_decoder(cfg, host.clone(), Arc::new(PcmDecoder)).unwrap();
            Self {
                engine,
                host,
                dir,
                seen: Mutex::new(Vec::new()),
            }
        }

        /// Shuts down and starts a new engine on the same directory (process restart).
        pub fn restart(self) -> Self {
            let TestEngine { engine, dir, .. } = self;
            engine.shutdown();
            drop(engine);
            Self::at(dir)
        }

        pub fn root(&self) -> PathBuf {
            self.dir.path().join("data")
        }

        pub fn blob_path(&self, id: i64) -> PathBuf {
            self.root().join("fp").join(format!("{id}.aifp"))
        }

        pub fn call(&self, cmd: &str, args: Value) -> Result<Value> {
            let req = json!({"v": 1, "id": 7, "cmd": cmd, "args": args}).to_string();
            let resp: Value =
                serde_json::from_str(&self.engine.call(&req)).expect("response must be valid JSON");
            assert_eq!(resp["v"], 1);
            assert_eq!(resp["id"], 7, "the response repeats the request id");
            if resp["ok"] == true {
                Ok(resp["data"].clone())
            } else {
                let e = &resp["error"];
                let code =
                    ErrorCode::parse(e["code"].as_str().unwrap_or("")).expect("known error code");
                let mut err = ApiError::new(code, e["message"].as_str().unwrap_or(""));
                err.details = e["details"].clone();
                assert_eq!(e["retryable"], code.retryable());
                Err(err)
            }
        }

        pub fn events(&self) -> Vec<Value> {
            let mut seen = self.seen.lock();
            seen.extend(self.host.take_events());
            seen.clone()
        }

        pub fn wait_until(&self, cond: impl Fn() -> bool) {
            let end = std::time::Instant::now() + Duration::from_secs(60);
            while !cond() {
                assert!(
                    std::time::Instant::now() < end,
                    "timed out waiting for a condition"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        pub fn wait_queue_idle(&self) {
            self.wait_until(|| self.engine.compile.is_idle());
            // finish_run() sets idle before the warm-up thread is done; give it a moment
            std::thread::sleep(Duration::from_millis(30));
        }

        /// `index.rebuild`, waiting out the warm-up build that pack import / restore start in the
        /// background (the command answers `E_BUSY` while that one runs).
        pub fn rebuild_index(&self) {
            self.wait_until(|| match self.call("index.rebuild", json!({})) {
                Ok(_) => true,
                Err(e) if e.code == crate::error::ErrorCode::Busy => false,
                Err(e) => panic!("index.rebuild: {e:?}"),
            });
        }

        /// Writes the files, imports them and returns the track ids in the given order.
        pub fn import_files(&self, files: &[(&str, TestFile)]) -> Vec<i64> {
            let src = self.dir.path().join("src");
            std::fs::create_dir_all(&src).unwrap();
            let mut items = Vec::new();
            for (name, kind) in files {
                let bytes: Vec<u8> = match kind {
                    TestFile::Music(seed) => synth_track(*seed, 10.0, 44_100)
                        .iter()
                        .flat_map(|v| v.to_le_bytes())
                        .collect(),
                    TestFile::MusicLong(seed) => synth_track(*seed, 25.0, 44_100)
                        .iter()
                        .flat_map(|v| v.to_le_bytes())
                        .collect(),
                    TestFile::NotAudio => b"NOTAUDIO".repeat(100),
                    TestFile::Panic => b"PANIC".repeat(100),
                    TestFile::Slow => b"SLOW".repeat(100),
                    TestFile::StorageFull => b"FULL".repeat(100),
                };
                let path = src.join(name);
                std::fs::write(&path, &bytes).unwrap();
                items.push(json!({"uri": path.to_string_lossy(), "kind": "saf_doc", "name": name, "size": bytes.len(), "mtime": 1, "mime": "audio/mpeg"}));
            }
            let r = self
                .call("library.import", json!({"items": items}))
                .unwrap();
            let ids: Vec<i64> = r["added"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_i64().unwrap())
                .collect();
            assert_eq!(ids.len(), files.len(), "{r}");
            ids
        }

        /// A track as imported from a pack: no source file, compiled, no real blob.
        pub fn insert_pack_track(&self, name: &str) -> i64 {
            self.engine
                .ctx
                .db
                .write(|c| {
                    c.execute(
                        "INSERT INTO tracks(uri, uri_kind, display_name, name_norm, name_sort, size_bytes, status, source_ok, added_at_ms) \
                         VALUES (?1, 'none', ?2, ?3, ?4, 777, 'compiled', 0, 0)",
                        params![format!("pack:{name}"), name, crate::names::name_norm(name), crate::names::name_sort(name)],
                    )?;
                    Ok(c.last_insert_rowid())
                })
                .unwrap()
        }

        pub fn set_status(&self, id: i64, status: &str) {
            self.engine
                .ctx
                .db
                .write(|c| {
                    c.execute(
                        "UPDATE tracks SET status = ?1 WHERE id = ?2",
                        params![status, id],
                    )?;
                    Ok(())
                })
                .unwrap();
        }

        pub fn exec(&self, sql: &str, id: i64) {
            self.engine
                .ctx
                .db
                .write(|c| {
                    c.execute(sql, [id])?;
                    Ok(())
                })
                .unwrap();
        }

        pub fn set_desired(&self, key: &str, value: &str) {
            self.engine
                .ctx
                .db
                .write(|c| meta_set(c, key, value))
                .unwrap();
        }

        pub fn desired(&self, key: &str) -> String {
            self.engine
                .ctx
                .db
                .read(|c| crate::db::meta_get(c, key))
                .unwrap()
                .unwrap_or_default()
        }
    }
}
