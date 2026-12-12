//! Compile queue (02 §10, 00 §9.1).
//!
//! Workers are plain threads. Each track is compiled in a short-lived child thread so that a hung
//! provider read (no progress for 60 s) or a panic can be detected without taking the worker down;
//! a failed item never stops the queue, except `E_STORAGE_FULL`, which pauses it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

use crate::ctx::Ctx;
use crate::db::tracks::{flags, restore_previous_status};
use crate::db::{bump_library_rev, library_rev, meta_set};
use crate::decode::{compile_mp3, hash_reader, CompileOutcome, CompileResult};
use crate::engine::index_mgr::IndexManager;
use crate::error::{warn, ApiError, ErrorCode, Result};
use crate::events::now_ms;
use crate::fp::blob::write_blob;
use crate::host::UriKind;
use crate::library;
use crate::memory;
use crate::params::ALGO_VERSION;

const WATCHDOG: Duration = Duration::from_secs(60);
/// How often the read-ahead thread re-checks the queue while it waits for room.
/// How long a full read-ahead sleeps at most: everything that frees room wakes it at once, this only
/// covers what no wake-up announces (a changed limit is announced too; this is the safety net).
const READ_AHEAD_WAIT: Duration = Duration::from_millis(200);

/// What a decoder reads: the host's file, or the bytes of a track read ahead of time.
pub trait Source: Read + Seek + Send + Sync {}

impl<T: Read + Seek + Send + Sync> Source for T {}

/// The audio → fingerprint step; production uses the MP3 decoder, tests and tools may inject others.
pub trait Decoder: Send + Sync {
    /// Cheap duration estimate for a freshly imported file; `E_NOT_MP3` rejects foreign data.
    fn probe_duration(&self, file: &mut File, size: u64) -> Result<u64>;

    fn compile(
        &self,
        input: Box<dyn Source>,
        byte_len: u64,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<CompileResult>;
}

pub struct Mp3Decoder;

impl Decoder for Mp3Decoder {
    fn probe_duration(&self, file: &mut File, size: u64) -> Result<u64> {
        crate::decode::probe_duration_ms(file, size)
    }

    fn compile(
        &self,
        input: Box<dyn Source>,
        byte_len: u64,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<CompileResult> {
        compile_mp3(input, Some(byte_len), cancelled, progress)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QState {
    Idle,
    Running,
    Pausing,
    Paused,
    Cancelling,
}

impl QState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Pausing => "pausing",
            Self::Paused => "paused",
            Self::Cancelling => "cancelling",
        }
    }
}

#[derive(Default)]
struct Counters {
    total: u32,
    done: u32,
    failed: u32,
    skipped: u32,
}

struct Q {
    state: QState,
    c: Counters,
    started: Option<Instant>,
    started_at_ms: Option<i64>,
    /// Tracks being compiled right now: id → (name, pct).
    current: HashMap<i64, (String, u8)>,
    workers: u32,
}

enum Outcome {
    Compiled,
    Duplicate,
    Failed(ErrorCode),
    Cancelled,
    StorageFull,
}

/// The "4 + 4" queue: tracks whose bytes are read ahead while the workers compile the others.
/// Byte counts are part of the memory limit (`memory::read_ahead_budget`).
#[derive(Default)]
struct ReadAhead {
    /// Read-ahead tracks in queue order, with their bytes.
    ready: VecDeque<(i64, Arc<[u8]>)>,
    /// Tracks being read ahead, or handed to a worker, until that worker is done with them.
    busy: HashSet<i64>,
    /// Bytes in `ready` plus bytes a worker still holds.
    bytes: u64,
    /// The read-ahead thread is running (set under this lock, so it is spawned once).
    running: bool,
    /// Tracks a worker took from `ready` (tests check that the read-ahead was used).
    #[cfg(test)]
    taken: u64,
    /// Counts every event that may have made room (or stopped the queue); a pass that saw an older
    /// number than the current one must not sleep, because the wake-up it would wait for already came.
    wake_gen: u64,
    /// Passes `read_ahead_step` made (tests check that a full read-ahead sleeps instead of polling).
    #[cfg(test)]
    passes: u64,
}

/// Result of one read-ahead pass: keep going, nothing left to read, or the queue is no longer running.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Continue,
    Idle,
    Stopped,
}

/// A track handed to a worker: id, name, and the bytes it was read ahead with (if any).
type Claimed = (i64, String, Option<Arc<[u8]>>);

/// A track the read-ahead may read next: id, uri, uri kind, and the size the database has.
struct NextRead {
    id: i64,
    uri: String,
    kind: String,
    size: u64,
}

pub struct CompileEngine {
    ctx: Arc<Ctx>,
    index: Arc<IndexManager>,
    q: Mutex<Q>,
    cancel_all: AtomicBool,
    item_cancel: Mutex<HashSet<i64>>,
    shutdown: AtomicBool,
    ahead: Mutex<ReadAhead>,
    /// Signalled with `ahead` when room appears or the queue stops (`wake_read_ahead`).
    ahead_cv: Condvar,
}

impl CompileEngine {
    pub fn new(ctx: Arc<Ctx>, index: Arc<IndexManager>) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            index,
            q: Mutex::new(Q {
                state: QState::Idle,
                c: Counters::default(),
                started: None,
                started_at_ms: None,
                current: HashMap::new(),
                workers: 0,
            }),
            cancel_all: AtomicBool::new(false),
            item_cancel: Mutex::new(HashSet::new()),
            shutdown: AtomicBool::new(false),
            ahead: Mutex::new(ReadAhead::default()),
            ahead_cv: Condvar::new(),
        })
    }

    // ---------------------------------------------------------------- state

    pub fn is_idle(&self) -> bool {
        self.q.lock().state == QState::Idle
    }

    fn remaining(&self) -> i64 {
        self.ctx
            .db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM tracks WHERE status IN ('queued','compiling')",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap_or(0)
    }

    /// `QueueState` (00 §8.2).
    pub fn state_json(&self) -> Value {
        let remaining = self.remaining();
        let q = self.q.lock();
        let current = q
            .current
            .iter()
            .min_by_key(|(id, _)| **id)
            .map(|(id, (name, pct))| json!({"id": id, "name": name, "pct": pct}));
        let elapsed = q.started.map(|s| s.elapsed().as_millis() as i64);
        let eta = match (elapsed, q.c.done + q.c.failed + q.c.skipped) {
            (Some(e), n) if n > 0 && remaining > 0 => Some(e / n as i64 * remaining),
            _ => None,
        };
        json!({
            "state": q.state.as_str(),
            "total": q.c.total, "done": q.c.done, "failed": q.c.failed, "skipped": q.c.skipped,
            "remaining": remaining,
            "current": current,
            "started_at_ms": q.started_at_ms,
            "eta_ms": eta,
        })
    }

    fn emit_state(&self) {
        self.ctx.bus.latest("queue.state", self.state_json());
    }

    fn set_desired(&self, value: &str) {
        let _ = self.ctx.db.write(|c| meta_set(c, "queue_desired", value));
    }

    // ------------------------------------------------------------- commands

    /// `queue.add`: `{queued, skipped}`; does not start the queue and does not clear `error_*`.
    pub fn add(&self, ids: &[i64], force: bool) -> Result<Value> {
        let (queued, skipped) = self.ctx.db.tx(|tx| {
            let mut next_pos: i64 =
                tx.query_row("SELECT COALESCE(MAX(queue_pos), 0) FROM tracks", [], |r| {
                    r.get(0)
                })?;
            let (mut queued, mut skipped) = (0u32, 0u32);
            for id in ids {
                let row: Option<(String, String)> = tx
                    .query_row(
                        "SELECT status, uri_kind FROM tracks WHERE id = ?1",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let Some((status, kind)) = row else {
                    skipped += 1;
                    continue;
                };
                let blocked = matches!(status.as_str(), "compiling" | "queued" | "duplicate")
                    || kind == "none"
                    || (status == "compiled" && !force);
                if blocked {
                    skipped += 1;
                    continue;
                }
                next_pos += 1;
                tx.execute(
                    "UPDATE tracks SET status = 'queued', queue_pos = ?1 WHERE id = ?2",
                    params![next_pos, id],
                )?;
                queued += 1;
            }
            Ok((queued, skipped))
        })?;
        {
            let mut q = self.q.lock();
            if q.state != QState::Idle {
                q.c.total += queued;
            }
        }
        if queued > 0 {
            self.ctx
                .bus
                .library_changed(self.ctx.db.read(library_rev)?, "compile", ids);
            self.emit_state();
        }
        Ok(json!({ "queued": queued, "skipped": skipped }))
    }

    /// `queue.start`.
    pub fn start(self: &Arc<Self>) -> Result<Value> {
        // A paused queue is continued, not restarted (counters of the run are kept).
        if matches!(self.q.lock().state, QState::Paused | QState::Pausing) {
            return self.resume();
        }
        let remaining = self.remaining();
        {
            let mut q = self.q.lock();
            if q.state != QState::Idle || remaining == 0 {
                return Err(
                    ApiError::new(ErrorCode::State, "queue cannot be started now").with_details(
                        json!({
                            "state": q.state.as_str(), "remaining": remaining
                        }),
                    ),
                );
            }
            q.state = QState::Running;
            q.c = Counters {
                total: remaining as u32,
                ..Counters::default()
            };
            q.started = Some(Instant::now());
            q.started_at_ms = Some(now_ms());
        }
        self.cancel_all.store(false, Ordering::SeqCst);
        self.set_desired("running");
        self.spawn_workers(remaining as usize);
        self.emit_state();
        Ok(self.state_json())
    }

    /// `queue.resume`.
    pub fn resume(self: &Arc<Self>) -> Result<Value> {
        let remaining = self.remaining();
        {
            let mut q = self.q.lock();
            if !matches!(q.state, QState::Paused | QState::Pausing) || remaining == 0 {
                return Err(ApiError::new(ErrorCode::State, "queue is not paused"));
            }
            q.state = QState::Running;
        }
        self.set_desired("running");
        self.ctx.bus.warning(warn::STORAGE_LOW, false, None);
        self.spawn_workers(remaining as usize);
        self.emit_state();
        Ok(self.state_json())
    }

    /// `queue.pause`: the current files are finished, no new one is taken.
    pub fn pause(&self) -> Result<Value> {
        {
            let mut q = self.q.lock();
            match q.state {
                QState::Running => q.state = QState::Pausing,
                QState::Pausing | QState::Paused => {}
                _ => return Err(ApiError::new(ErrorCode::State, "queue is not running")),
            }
            if q.state == QState::Pausing && q.workers == 0 {
                q.state = QState::Paused;
            }
        }
        self.wake_read_ahead();
        self.set_desired("paused");
        self.emit_state();
        Ok(self.state_json())
    }

    /// `queue.cancel`: abort the current files, every `queued` row goes back to its derived status.
    pub fn cancel(&self) -> Result<Value> {
        self.cancel_all.store(true, Ordering::SeqCst);
        self.wake_read_ahead();
        let finalize_now = {
            let mut q = self.q.lock();
            if q.workers == 0 {
                true
            } else {
                q.state = QState::Cancelling;
                false
            }
        };
        if finalize_now {
            self.finalize_cancel();
        } else {
            self.emit_state();
        }
        Ok(self.state_json())
    }

    fn finalize_cancel(&self) {
        let ids: Vec<i64> = self
            .ctx
            .db
            .read(|c| {
                let mut st =
                    c.prepare("SELECT id FROM tracks WHERE status IN ('queued','compiling')")?;
                let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
                Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
            })
            .unwrap_or_default();
        let _ = self
            .ctx
            .db
            .tx(|tx| restore_previous_status(tx, &ids).map(|_| ()));
        {
            let mut q = self.q.lock();
            q.state = QState::Idle;
            q.c = Counters::default();
            q.started = None;
            q.started_at_ms = None;
            q.current.clear();
        }
        self.cancel_all.store(false, Ordering::SeqCst);
        self.item_cancel.lock().clear();
        self.set_desired("idle");
        if !ids.is_empty() {
            let rev = self.ctx.db.read(library_rev).unwrap_or(0);
            self.ctx.bus.library_changed(rev, "compile", &ids);
        }
        self.emit_state();
        self.ctx.bus.flush_all();
    }

    /// `queue.remove`: queued rows leave the queue, compiling ones are cancelled individually.
    pub fn remove(&self, ids: &[i64]) -> Result<Value> {
        let mut removed = 0usize;
        let mut compiling = Vec::new();
        self.ctx.db.tx(|tx| {
            for id in ids {
                let st: Option<String> = tx
                    .query_row("SELECT status FROM tracks WHERE id = ?1", [id], |r| {
                        r.get(0)
                    })
                    .optional()?;
                match st.as_deref() {
                    Some("queued") => {
                        restore_previous_status(tx, &[*id])?;
                        removed += 1;
                    }
                    Some("compiling") => compiling.push(*id),
                    _ => {}
                }
            }
            Ok(())
        })?;
        {
            let mut set = self.item_cancel.lock();
            for id in &compiling {
                set.insert(*id);
                removed += 1;
            }
        }
        if removed > 0 {
            self.emit_state();
        }
        Ok(json!({ "removed": removed }))
    }

    /// Cancels the given tracks if they are being compiled and waits (≤ 2 s) until they are not.
    pub fn cancel_items(&self, ids: &[i64]) {
        let active: Vec<i64> = {
            let q = self.q.lock();
            ids.iter()
                .copied()
                .filter(|id| q.current.contains_key(id))
                .collect()
        };
        if active.is_empty() {
            return;
        }
        self.item_cancel.lock().extend(active.iter().copied());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let still = {
                let q = self.q.lock();
                active.iter().any(|id| q.current.contains_key(id))
            };
            if !still {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// `queue.retry_failed`: every `failed` row is queued again (`attempts + 1`).
    pub fn retry_failed(&self) -> Result<Value> {
        let queued = self.ctx.db.tx(|tx| {
            let mut pos: i64 = tx.query_row("SELECT COALESCE(MAX(queue_pos), 0) FROM tracks", [], |r| r.get(0))?;
            let ids: Vec<i64> = {
                let mut st = tx.prepare("SELECT id FROM tracks WHERE status = 'failed' ORDER BY id")?;
                let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
                rows.collect::<std::result::Result<_, _>>()?
            };
            for id in &ids {
                pos += 1;
                tx.execute("UPDATE tracks SET status = 'queued', queue_pos = ?1, attempts = attempts + 1 WHERE id = ?2", params![pos, id])?;
            }
            Ok(ids.len())
        })?;
        if queued > 0 {
            let mut q = self.q.lock();
            if q.state != QState::Idle {
                q.c.total += queued as u32;
            }
            drop(q);
            self.emit_state();
        }
        Ok(json!({ "queued": queued }))
    }

    /// Stops everything and joins nothing: workers see the flag and exit on their own.
    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.cancel_all.store(true, Ordering::SeqCst);
        self.wake_read_ahead();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && self.q.lock().workers > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // -------------------------------------------------------------- workers

    fn spawn_workers(self: &Arc<Self>, wanted: usize) {
        let concurrency = self.ctx.settings.int("compile.concurrency").max(1) as usize;
        let by_memory =
            crate::memory::worker_slots(self.ctx.settings.memory_limit_mb(), concurrency);
        let n = by_memory.min(wanted.max(1));
        for i in 0..n {
            self.q.lock().workers += 1;
            let me = self.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("audioid-compile-{i}"))
                .spawn(move || me.worker_main());
            if spawned.is_err() {
                self.q.lock().workers -= 1;
            }
        }
        self.spawn_read_ahead();
    }

    // ------------------------------------------------------- read-ahead (4 + 4)

    /// How many tracks may wait read ahead (the concurrency setting), and the byte budget.
    fn read_ahead_limits(&self) -> (usize, u64) {
        let concurrency = self.ctx.settings.int("compile.concurrency").max(1) as usize;
        let limit = self.ctx.settings.memory_limit_mb();
        let workers = memory::worker_slots(limit, concurrency);
        (concurrency, memory::read_ahead_budget(limit, workers))
    }

    fn spawn_read_ahead(self: &Arc<Self>) {
        {
            let mut a = self.ahead.lock();
            if a.running {
                return;
            }
            a.running = true;
        }
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("audioid-read-ahead".into())
            .spawn(move || me.read_ahead_main());
        if spawned.is_err() {
            self.ahead.lock().running = false;
        }
    }

    fn read_ahead_wanted(&self) -> bool {
        !self.shutdown.load(Ordering::SeqCst)
            && !self.cancel_all.load(Ordering::SeqCst)
            && self.q.lock().state == QState::Running
    }

    /// Reads queued tracks into RAM while the queue runs: at most `concurrency` ahead, within the budget.
    /// A track larger than the whole budget is left to the workers, which read it themselves.
    fn read_ahead_main(self: Arc<Self>) {
        loop {
            let step = loop {
                match self.read_ahead_step() {
                    Step::Continue => continue,
                    other => break other,
                }
            };
            // Give the bytes back and leave; a stop caused by the queue state may be followed by a resume.
            {
                let mut a = self.ahead.lock();
                let ReadAhead {
                    ready,
                    busy,
                    bytes,
                    running,
                    ..
                } = &mut *a;
                for (id, data) in ready.drain(..) {
                    busy.remove(&id);
                    *bytes = bytes.saturating_sub(data.len() as u64);
                }
                *running = false;
            }
            if !matches!(step, Step::Stopped) || !self.read_ahead_wanted() {
                return;
            }
            // The queue was resumed while this thread was leaving: take the slot back, unless another thread did.
            let mut a = self.ahead.lock();
            if a.running {
                return;
            }
            a.running = true;
        }
    }

    /// One pass of the read-ahead: wait for room, read one track, or find that there is nothing to do.
    fn read_ahead_step(&self) -> Step {
        #[cfg(test)]
        {
            self.ahead.lock().passes += 1;
        }
        if !self.read_ahead_wanted() {
            return Step::Stopped;
        }
        let (ahead, budget) = self.read_ahead_limits();
        let (count, held, seen) = {
            let a = self.ahead.lock();
            (a.ready.len(), a.bytes, a.wake_gen)
        };
        if count >= ahead {
            self.wait_for_room(seen);
            return Step::Continue;
        }
        let Some(next) = self.reserve_next_read() else {
            return Step::Idle; // nothing queued that is not already read ahead or held
        };
        if next.size > budget {
            self.unreserve(next.id);
            return Step::Idle;
        }
        if held + next.size > budget {
            self.unreserve(next.id);
            self.wait_for_room(seen);
            return Step::Continue;
        }
        let data = self.read_whole(&next, budget - held);
        self.finish_read(next.id, data, budget);
        Step::Continue
    }

    /// Tells the read-ahead thread that room appeared or the queue stopped. Never call it while holding `q`.
    pub(crate) fn wake_read_ahead(&self) {
        self.ahead.lock().wake_gen += 1;
        self.ahead_cv.notify_all();
    }

    /// Sleeps until `wake_read_ahead` is called, at most `READ_AHEAD_WAIT`; returns at once if it was
    /// called since the pass that saw `seen` began.
    fn wait_for_room(&self, seen: u64) {
        let mut a = self.ahead.lock();
        if a.wake_gen == seen {
            self.ahead_cv.wait_for(&mut a, READ_AHEAD_WAIT);
        }
    }

    /// The first queued track (in queue order) that is neither read ahead nor held; marks it busy.
    fn reserve_next_read(&self) -> Option<NextRead> {
        let mut a = self.ahead.lock();
        let rows: Vec<(i64, String, String, i64)> = self
            .ctx
            .db
            .read(|c| {
                let mut st = c.prepare(
                    "SELECT id, uri, uri_kind, size_bytes FROM tracks WHERE status = 'queued' ORDER BY queue_pos, id LIMIT 16",
                )?;
                let rows = st
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .ok()?;
        let (id, uri, kind, size) = rows.into_iter().find(|r| !a.busy.contains(&r.0))?;
        a.busy.insert(id);
        Some(NextRead {
            id,
            uri,
            kind,
            size: size.max(0) as u64,
        })
    }

    fn unreserve(&self, id: i64) {
        self.ahead.lock().busy.remove(&id);
    }

    /// Whole file, or `None` when it cannot be read or is larger than `limit`; the worker reports errors itself.
    fn read_whole(&self, next: &NextRead, limit: u64) -> Option<Arc<[u8]>> {
        let kind = UriKind::parse(&next.kind).unwrap_or(UriKind::SafDoc);
        if kind == UriKind::None {
            return None;
        }
        let mut file = self.ctx.host.open_fd(&next.uri, kind).ok()?;
        let mut bytes = Vec::new();
        file.by_ref()
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .ok()?;
        ((bytes.len() as u64) <= limit).then(|| Arc::from(bytes))
    }

    /// Keeps the bytes if the track is still queued and they fit; otherwise frees the reservation.
    fn finish_read(&self, id: i64, data: Option<Arc<[u8]>>, budget: u64) {
        let still_queued = self
            .ctx
            .db
            .read(|c| {
                Ok(
                    c.query_row("SELECT status FROM tracks WHERE id = ?1", [id], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?,
                )
            })
            .ok()
            .flatten()
            .as_deref()
            == Some("queued");
        let mut a = self.ahead.lock();
        match data {
            Some(d) if still_queued && a.bytes + d.len() as u64 <= budget => {
                a.bytes += d.len() as u64;
                a.ready.push_back((id, d));
            }
            _ => {
                a.busy.remove(&id);
            }
        }
    }

    /// Frees a track's reservation and its bytes once the worker that held them is done.
    fn release_read_ahead(&self, id: i64, held: u64) {
        {
            let mut a = self.ahead.lock();
            a.busy.remove(&id);
            a.bytes = a.bytes.saturating_sub(held);
        }
        self.wake_read_ahead();
    }

    /// Drops a read-ahead copy of a track that a worker is about to read itself.
    fn drop_ready(&self, id: i64) {
        let dropped = {
            let mut a = self.ahead.lock();
            let ReadAhead {
                ready, busy, bytes, ..
            } = &mut *a;
            let pos = ready.iter().position(|(rid, _)| *rid == id);
            if let Some(pos) = pos {
                if let Some((_, data)) = ready.remove(pos) {
                    *bytes = bytes.saturating_sub(data.len() as u64);
                }
                busy.remove(&id);
            }
            pos.is_some()
        };
        if dropped {
            self.wake_read_ahead();
        }
    }

    fn note_taken(&self) {
        #[cfg(test)]
        {
            self.ahead.lock().taken += 1;
        }
    }

    fn worker_main(self: Arc<Self>) {
        loop {
            if self.shutdown.load(Ordering::SeqCst) || self.cancel_all.load(Ordering::SeqCst) {
                break;
            }
            if self.q.lock().state != QState::Running {
                break;
            }
            let (id, name, data) = match self.claim_next() {
                Ok(Some(c)) => c,
                _ => break,
            };
            let held = data.as_ref().map_or(0, |d| d.len() as u64);
            self.q.lock().current.insert(id, (name, 0));
            self.ctx
                .bus
                .reliable("queue.item", json!({ "id": id, "status": "compiling" }));
            self.emit_state();

            let outcome = catch_unwind(AssertUnwindSafe(|| self.compile_one(id, data)))
                .unwrap_or(Outcome::Failed(ErrorCode::NativePanic));
            let outcome = self.settle(id, outcome);
            self.release_read_ahead(id, held);

            {
                let mut q = self.q.lock();
                q.current.remove(&id);
                match &outcome {
                    Outcome::Compiled => q.c.done += 1,
                    Outcome::Duplicate => q.c.skipped += 1,
                    Outcome::Failed(_) => q.c.failed += 1,
                    Outcome::Cancelled | Outcome::StorageFull => {}
                }
            }
            self.item_cancel.lock().remove(&id);
            self.ctx.bus.flush();
            self.emit_state();

            if matches!(outcome, Outcome::StorageFull) {
                {
                    let mut q = self.q.lock();
                    if q.state == QState::Running {
                        q.state = QState::Pausing;
                    }
                }
                self.set_desired("paused");
                self.ctx
                    .bus
                    .warning(warn::STORAGE_LOW, true, Some("not enough free space"));
            }
        }
        self.worker_exit();
    }

    /// Next track for a worker: a read-ahead one first (its bytes are already in RAM), otherwise the
    /// queue head. Returns the id, its name and the bytes handed over (`None`: the worker reads the file).
    fn claim_next(&self) -> Result<Option<Claimed>> {
        loop {
            let next = self.ahead.lock().ready.pop_front();
            let Some((id, data)) = next else {
                break;
            };
            self.wake_read_ahead(); // a place in the queue is free; the bytes follow with the release
            let claimed: Option<String> = self
                .ctx
                .db
                .tx(|tx| {
                    let name: Option<String> = tx
                        .query_row(
                            "SELECT display_name FROM tracks WHERE id = ?1 AND status = 'queued'",
                            [id],
                            |r| r.get(0),
                        )
                        .optional()?;
                    if name.is_some() {
                        tx.execute("UPDATE tracks SET status = 'compiling' WHERE id = ?1", [id])?;
                    }
                    Ok(name)
                })
                .ok()
                .flatten();
            match claimed {
                Some(name) => {
                    self.note_taken();
                    return Ok(Some((id, name, Some(data))));
                }
                // No longer queued (removed, cancelled, or taken meanwhile): give the bytes back.
                None => self.release_read_ahead(id, data.len() as u64),
            }
        }
        let row: Option<(i64, String)> = self.ctx.db.tx(|tx| {
            let row: Option<(i64, String)> = tx
                .query_row("SELECT id, display_name FROM tracks WHERE status = 'queued' ORDER BY queue_pos, id LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            if let Some((id, _)) = &row {
                tx.execute("UPDATE tracks SET status = 'compiling' WHERE id = ?1", [id])?;
            }
            Ok(row)
        })?;
        Ok(row.map(|(id, name)| {
            self.drop_ready(id);
            (id, name, None)
        }))
    }

    fn worker_exit(self: &Arc<Self>) {
        enum Next {
            Nothing,
            FinalizeCancel,
            FinishRun,
        }
        let next = {
            let mut q = self.q.lock();
            q.workers = q.workers.saturating_sub(1);
            if q.workers > 0 {
                Next::Nothing
            } else if self.cancel_all.load(Ordering::SeqCst) && q.state != QState::Idle {
                Next::FinalizeCancel
            } else {
                match q.state {
                    QState::Pausing => {
                        q.state = QState::Paused;
                        Next::Nothing
                    }
                    QState::Running => Next::FinishRun,
                    _ => Next::Nothing,
                }
            }
        };
        match next {
            Next::Nothing => self.emit_state(),
            Next::FinalizeCancel => self.finalize_cancel(),
            Next::FinishRun => self.finish_run(),
        }
    }

    fn finish_run(self: &Arc<Self>) {
        let (done, failed, skipped, elapsed) = {
            let mut q = self.q.lock();
            let out = (
                q.c.done,
                q.c.failed,
                q.c.skipped,
                q.started
                    .map(|s| s.elapsed().as_millis() as i64)
                    .unwrap_or(0),
            );
            q.state = QState::Idle;
            q.c = Counters::default();
            q.started = None;
            q.started_at_ms = None;
            out
        };
        self.set_desired("idle");
        self.ctx.bus.reliable(
            "queue.finished",
            json!({ "done": done, "failed": failed, "skipped": skipped, "elapsed_ms": elapsed }),
        );
        self.emit_state();
        self.ctx.bus.flush_all();

        // Warm the index and (optionally) look for acoustic duplicates, off the worker thread.
        if done > 0 {
            let me = self.clone();
            let _ = std::thread::Builder::new()
                .name("audioid-warm".into())
                .spawn(move || {
                    let Ok(idx) = me.index.ensure(false) else {
                        return;
                    };
                    if me.ctx.settings.bool("compile.auto_dup_scan") {
                        let before = me.ctx.db.read(library_rev).unwrap_or(0);
                        if library::scan_duplicates(&me.ctx, &*idx.source).is_ok()
                            && me.ctx.db.read(library_rev).unwrap_or(0) != before
                        {
                            let _ = me.index.ensure(false);
                        }
                    }
                });
        }
    }

    // -------------------------------------------------------------- one track

    /// Records the final state of a failed/duplicate item in the database and emits `queue.item`.
    fn settle(&self, id: i64, outcome: Outcome) -> Outcome {
        match &outcome {
            Outcome::Compiled => {
                let dur: Option<i64> =
                    self.ctx
                        .db
                        .read(|c| {
                            Ok(c.query_row(
                                "SELECT duration_ms FROM tracks WHERE id = ?1",
                                [id],
                                |r| r.get::<_, Option<i64>>(0),
                            )
                            .optional()?
                            .flatten())
                        })
                        .ok()
                        .flatten();
                self.ctx.bus.reliable(
                    "queue.item",
                    json!({ "id": id, "status": "compiled", "duration_ms": dur }),
                );
            }
            Outcome::Duplicate => self
                .ctx
                .bus
                .reliable("queue.item", json!({ "id": id, "status": "duplicate" })),
            Outcome::Failed(code) => {
                self.ctx.bus.reliable(
                    "queue.item",
                    json!({ "id": id, "status": "failed", "error_code": code.as_str() }),
                );
            }
            Outcome::Cancelled => {
                let _ = self
                    .ctx
                    .db
                    .tx(|tx| restore_previous_status(tx, &[id]).map(|_| ()));
                let status: Option<String> = self
                    .ctx
                    .db
                    .read(|c| {
                        Ok(
                            c.query_row("SELECT status FROM tracks WHERE id = ?1", [id], |r| {
                                r.get::<_, String>(0)
                            })
                            .optional()?,
                        )
                    })
                    .ok()
                    .flatten();
                if let Some(s) = status {
                    self.ctx
                        .bus
                        .reliable("queue.item", json!({ "id": id, "status": s }));
                }
            }
            Outcome::StorageFull => {
                // The item goes back to the front of the queue; nothing is lost.
                let _ = self.ctx.db.write(|c| {
                    c.execute("UPDATE tracks SET status = 'queued' WHERE id = ?1 AND status = 'compiling'", [id])?;
                    Ok(())
                });
            }
        }
        outcome
    }

    fn fail(&self, id: i64, code: ErrorCode, message: &str, source_gone: bool) -> Outcome {
        if code == ErrorCode::StorageFull {
            // Not a failure of the track: `settle` puts it back to `queued` (only from `compiling`) and the queue pauses.
            return Outcome::StorageFull;
        }
        let _ = self.ctx.db.write(|c| {
            c.execute(
                "UPDATE tracks SET status = 'failed', error_code = ?1, error_message = ?2, queue_pos = NULL, \
                 source_ok = CASE WHEN ?3 THEN 0 ELSE source_ok END WHERE id = ?4",
                params![code.as_str(), message, source_gone, id],
            )?;
            Ok(())
        });
        match code {
            ErrorCode::StorageFull => Outcome::StorageFull,
            c => Outcome::Failed(c),
        }
    }

    fn compile_one(self: &Arc<Self>, id: i64, data: Option<Arc<[u8]>>) -> Outcome {
        let row: Option<(String, String, i64)> = self
            .ctx
            .db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT uri, uri_kind, size_bytes FROM tracks WHERE id = ?1",
                    [id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)?,
                        ))
                    },
                )
                .optional()?)
            })
            .ok()
            .flatten();
        let Some((uri, kind_s, db_size)) = row else {
            return Outcome::Cancelled; // removed meanwhile
        };
        let kind = UriKind::parse(&kind_s).unwrap_or(UriKind::SafDoc);
        if kind == UriKind::None {
            return self.fail(
                id,
                ErrorCode::SourceMissing,
                "track has no source file",
                true,
            );
        }
        let cancel_item = |me: &Self| {
            me.shutdown.load(Ordering::SeqCst)
                || me.cancel_all.load(Ordering::SeqCst)
                || me.item_cancel.lock().contains(&id)
        };

        // 1. open, or take the bytes that were read ahead
        let (size, mut source): (u64, Box<dyn Source>) = match data {
            Some(bytes) => (
                bytes.len() as u64,
                Box::new(Cursor::new(bytes)) as Box<dyn Source>,
            ),
            None => {
                let file = match self.ctx.host.open_fd(&uri, kind) {
                    Ok(f) => f,
                    Err(e) => {
                        let e: ApiError = e.into();
                        let gone =
                            matches!(e.code, ErrorCode::SourceMissing | ErrorCode::SourceDenied);
                        return self.fail(id, e.code, &e.message, gone);
                    }
                };
                let size = file.metadata().map(|m| m.len()).unwrap_or(db_size as u64);
                (size, Box::new(file) as Box<dyn Source>)
            }
        };
        if size as i64 != db_size {
            let _ = self.ctx.db.write(|c| {
                c.execute(
                    "UPDATE tracks SET size_bytes = ?1 WHERE id = ?2",
                    params![size as i64, id],
                )?;
                Ok(())
            });
        }
        if cancel_item(self) {
            return Outcome::Cancelled;
        }

        // 2. hash pass, then duplicate check
        let hash = match hash_reader(&mut source) {
            Ok((h, _)) => h,
            Err(e) => {
                let e: ApiError = e.into();
                return self.fail(id, e.code, &e.message, false);
            }
        };
        let dup: Option<i64> = self
            .ctx
            .db
            .read(|c| Ok(c.query_row("SELECT id FROM tracks WHERE content_hash = ?1 AND status = 'compiled' AND id <> ?2 LIMIT 1", params![hash.0.to_vec(), id], |r| r.get::<_, i64>(0)).optional()?))
            .ok()
            .flatten();
        if let Some(of) = dup {
            let ok = self.ctx.db.write(|c| {
                c.execute(
                    "UPDATE tracks SET status = 'duplicate', dup_of = ?1, content_hash = ?2, queue_pos = NULL, error_code = NULL, error_message = NULL WHERE id = ?3",
                    params![of, hash.0.to_vec(), id],
                )?;
                Ok(())
            });
            return if ok.is_ok() {
                Outcome::Duplicate
            } else {
                Outcome::Failed(ErrorCode::Db)
            };
        }
        // Rewind; a provider that cannot seek is reopened (a new stream) instead of hashing while decoding.
        if source.rewind().is_err() {
            source = match self.ctx.host.open_fd(&uri, kind) {
                Ok(f) => Box::new(f) as Box<dyn Source>,
                Err(e) => {
                    let e: ApiError = e.into();
                    return self.fail(id, e.code, &e.message, false);
                }
            };
        }

        // 3-5. decode + fingerprint in a child thread, watched for progress
        let progress_at = Arc::new(AtomicI64::new(now_ms()));
        let abort = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        {
            let me = self.clone();
            let (progress_at, abort) = (progress_at.clone(), abort.clone());
            let started = Instant::now();
            let spawned = std::thread::Builder::new().name("audioid-decode".into()).spawn(move || {
                let cancelled = || abort.load(Ordering::SeqCst) || me.shutdown.load(Ordering::SeqCst) || me.cancel_all.load(Ordering::SeqCst) || me.item_cancel.lock().contains(&id);
                let mut progress = |bytes: u64| {
                    progress_at.store(now_ms(), Ordering::SeqCst);
                    let pct = (bytes.min(size) * 100).checked_div(size).map_or(0, |p| p.min(99) as u8);
                    if let Some(cur) = me.q.lock().current.get_mut(&id) {
                        cur.1 = pct;
                    }
                    me.ctx.bus.latest_throttled("queue.progress", json!({ "id": id, "pct": pct, "elapsed_ms": started.elapsed().as_millis() as i64 }));
                };
                let r = me.ctx.decoder.compile(source, size, &cancelled, &mut progress);
                let _ = tx.send(r);
            });
            if spawned.is_err() {
                return self.fail(
                    id,
                    ErrorCode::Internal,
                    "cannot start decoder thread",
                    false,
                );
            }
        }
        let result = loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(r) => break r,
                Err(RecvTimeoutError::Timeout) => {
                    if now_ms() - progress_at.load(Ordering::SeqCst) > WATCHDOG.as_millis() as i64 {
                        abort.store(true, Ordering::SeqCst); // the child is abandoned; it ends when its read returns
                        return self.fail(id, ErrorCode::IoTimeout, "no progress for 60 s", false);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return self.fail(id, ErrorCode::NativePanic, "decoder thread panicked", false);
                }
            }
        };

        match result {
            Ok(CompileResult::Cancelled) => Outcome::Cancelled,
            Ok(CompileResult::Done(outcome)) => {
                self.commit(id, &kind_s, &uri, hash.0.to_vec(), outcome)
            }
            Err(e) => {
                let gone = matches!(e.code, ErrorCode::SourceMissing | ErrorCode::SourceDenied);
                self.fail(id, e.code, &e.message, gone)
            }
        }
    }

    /// Blob (tmp → fsync → rename) → one DB transaction; a failed transaction removes the blob.
    fn commit(&self, id: i64, kind: &str, uri: &str, hash: Vec<u8>, o: CompileOutcome) -> Outcome {
        let blob_path = self.ctx.paths.blob(id);
        let info = match write_blob(&self.ctx.paths.tmp, &blob_path, &o.entries, o.total_frames) {
            Ok(i) => i,
            Err(e) => return self.fail(id, e.code, &e.message, false),
        };
        let staged = kind == "staged";
        let committed = self.ctx.db.tx(|tx| {
            let n = tx.execute(
                "UPDATE tracks SET status = 'compiled', duration_ms = ?1, duration_exact = 1, content_hash = ?2, algo_version = ?3, \
                 fp_count = ?4, fp_bytes = ?5, fp_crc32 = ?6, compiled_at_ms = ?7, error_code = NULL, error_message = NULL, \
                 outdated_reason = NULL, queue_pos = NULL, source_ok = CASE WHEN ?8 THEN 0 ELSE 1 END, \
                 warn_flags = (warn_flags & ~?9) | ?10, dup_of = NULL WHERE id = ?11",
                params![
                    o.duration_ms as i64,
                    hash,
                    ALGO_VERSION as i64,
                    info.entry_count as i64,
                    info.bytes as i64,
                    info.crc32 as i64,
                    now_ms(),
                    staged,
                    flags::PARTIAL_DECODE,
                    if o.partial_decode() { flags::PARTIAL_DECODE } else { 0 },
                    id
                ],
            )?;
            if n == 0 {
                return Err(ApiError::new(ErrorCode::NotFound, "track vanished during compilation"));
            }
            bump_library_rev(tx)
        });
        match committed {
            Ok(rev) => {
                if staged {
                    let _ = std::fs::remove_file(uri);
                }
                self.ctx.bus.library_changed(rev, "compile", &[id]);
                Outcome::Compiled
            }
            Err(e) => {
                let _ = std::fs::remove_file(&blob_path);
                if e.code == ErrorCode::NotFound {
                    return Outcome::Cancelled;
                }
                self.fail(id, e.code, &e.message, false)
            }
        }
    }
}

/// Process-start recovery (02 §10.4). Returns the number of tracks demoted to `outdated(algo_updated)`.
pub fn recover_on_start(ctx: &Ctx) -> Result<usize> {
    // 1. interrupted items go back to the queue
    ctx.db.write(|c| {
        c.execute(
            "UPDATE tracks SET status = 'queued' WHERE status = 'compiling'",
            [],
        )?;
        Ok(())
    })?;

    // 2. tmp/ is garbage by definition
    if let Ok(rd) = std::fs::read_dir(&ctx.paths.tmp) {
        for e in rd.flatten() {
            let p = e.path();
            let _ = if p.is_dir() {
                std::fs::remove_dir_all(&p)
            } else {
                std::fs::remove_file(&p)
            };
        }
    }

    // 3. blobs without a row
    let known: HashSet<i64> = ctx.db.read(|c| {
        let mut st = c.prepare("SELECT id FROM tracks")?;
        let rows = st.query_map([], |r| r.get::<_, i64>(0))?;
        Ok(rows.collect::<std::result::Result<HashSet<_>, _>>()?)
    })?;
    if let Ok(rd) = std::fs::read_dir(&ctx.paths.fp) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let id = name
                .strip_suffix(".aifp")
                .and_then(|s| s.parse::<i64>().ok());
            if id.is_none_or(|i| !known.contains(&i)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    // 4. staging files nobody references
    let uris: HashSet<String> = ctx.db.read(|c| {
        let mut st = c.prepare("SELECT uri FROM tracks WHERE uri_kind = 'staged'")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<std::result::Result<HashSet<_>, _>>()?)
    })?;
    if let Ok(rd) = std::fs::read_dir(&ctx.paths.staging) {
        for e in rd.flatten() {
            if !uris.contains(&e.path().to_string_lossy().into_owned()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    // 5. rows that claim a fingerprint but have no valid file
    let claimed: Vec<(i64, i64)> = ctx.db.read(|c| {
        let mut st = c.prepare("SELECT id, fp_bytes FROM tracks WHERE fp_bytes IS NOT NULL")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    })?;
    let broken: Vec<i64> = claimed
        .into_iter()
        .filter(|(id, bytes)| {
            let p = ctx.paths.blob(*id);
            !(std::fs::metadata(&p).is_ok_and(|m| m.len() as i64 == *bytes)
                && crate::fp::blob::parse_header_file(&p).is_ok())
        })
        .map(|(id, _)| id)
        .collect();

    // 6. algorithm update
    let outdated = ctx.db.tx(|tx| {
        for id in &broken {
            tx.execute(
                "UPDATE tracks SET status = 'failed', error_code = ?1, error_message = 'fingerprint file is missing or damaged', \
                 fp_count = NULL, fp_bytes = NULL, fp_crc32 = NULL, algo_version = NULL, queue_pos = NULL WHERE id = ?2",
                params![ErrorCode::IndexCorrupt.as_str(), id],
            )?;
        }
        let n = tx.execute(
            "UPDATE tracks SET status = 'outdated', outdated_reason = 'algo_updated' WHERE status = 'compiled' AND algo_version < ?1",
            [ALGO_VERSION as i64],
        )?;
        if n > 0 || !broken.is_empty() {
            bump_library_rev(tx)?;
        }
        Ok(n)
    })?;
    // Blob CRCs are verified when the index is built (a bad blob is demoted there).
    Ok(outdated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::test_support::{TestEngine, TestFile};

    impl CompileEngine {
        /// Bytes the read-ahead queue holds (waiting tracks plus those a worker still has).
        fn read_ahead_bytes(&self) -> u64 {
            self.ahead.lock().bytes
        }

        /// Tracks a worker took from the read-ahead queue.
        fn read_ahead_taken(&self) -> u64 {
            self.ahead.lock().taken
        }

        /// Tracks that wait in the read-ahead queue for a worker.
        fn read_ahead_waiting(&self) -> usize {
            self.ahead.lock().ready.len()
        }

        /// Passes the read-ahead thread has made so far.
        fn read_ahead_passes(&self) -> u64 {
            self.ahead.lock().passes
        }
    }

    fn queue_state(e: &TestEngine) -> Value {
        e.call("queue.state", json!({})).unwrap()["state"].clone()
    }

    #[test]
    fn read_ahead_hands_tracks_to_the_workers_and_gives_the_bytes_back() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("a.mp3", TestFile::Music(1)),
            ("b.mp3", TestFile::Music(2)),
            ("c.mp3", TestFile::Music(3)),
            ("d.mp3", TestFile::Music(4)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        for id in &ids {
            let t = e.call("library.get", json!({"id": id})).unwrap();
            assert_eq!(t["track"]["status"], "compiled", "{t}");
        }
        assert!(
            e.engine.compile.read_ahead_taken() >= 1,
            "a worker used a track that was already in RAM"
        );
        e.wait_until(|| e.engine.compile.read_ahead_bytes() == 0);
    }

    #[test]
    fn four_workers_with_read_ahead_compile_each_track_once() {
        let e = TestEngine::new();
        e.call("settings.set", json!({"patch": {"compile.concurrency": 4}}))
            .unwrap();
        let ids = e.import_files(&[
            ("a.mp3", TestFile::Music(1)),
            ("b.mp3", TestFile::Music(2)),
            ("c.mp3", TestFile::Music(3)),
            ("d.mp3", TestFile::Music(4)),
            ("e.mp3", TestFile::Music(5)),
            ("f.mp3", TestFile::Music(6)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        let stats = e.call("library.stats", json!({})).unwrap();
        assert_eq!(stats["by_status"]["compiled"], 6, "{stats}");
        let fin = e
            .events()
            .into_iter()
            .filter(|x| x["event"] == "queue.finished")
            .count();
        assert_eq!(fin, 1, "the run finishes once");
        e.wait_until(|| e.engine.compile.read_ahead_bytes() == 0);
    }

    #[test]
    fn pause_gives_the_read_ahead_bytes_back() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("a.mp3", TestFile::Music(1)),
            ("b.mp3", TestFile::Music(2)),
            ("c.mp3", TestFile::Music(3)),
            ("d.mp3", TestFile::Music(4)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.call("queue.pause", json!({})).unwrap();
        e.wait_until(|| {
            let s = queue_state(&e);
            (s == "paused" || s == "idle") && e.engine.compile.read_ahead_bytes() == 0
        });
        if queue_state(&e) == "paused" {
            e.call("queue.resume", json!({})).unwrap();
        }
        e.wait_queue_idle();
        assert_eq!(
            e.call("library.stats", json!({})).unwrap()["by_status"]["compiled"],
            4
        );
        e.wait_until(|| e.engine.compile.read_ahead_bytes() == 0);
    }

    #[test]
    fn full_read_ahead_waits_instead_of_polling() {
        let e = TestEngine::new();
        // One worker, so one track may wait: the slow one compiles, the next one fills the read-ahead.
        e.call("settings.set", json!({"patch": {"compile.concurrency": 1}}))
            .unwrap();
        let ids = e.import_files(&[("slow.mp3", TestFile::Slow), ("b.mp3", TestFile::Music(2))]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_until(|| {
            e.call("queue.state", json!({})).unwrap()["current"]["id"] == json!(ids[0])
                && e.engine.compile.read_ahead_waiting() == 1
        });
        // Let the passes that were already under way finish.
        std::thread::sleep(Duration::from_millis(50));
        let before = e.engine.compile.read_ahead_passes();
        std::thread::sleep(Duration::from_millis(200));
        let made = e.engine.compile.read_ahead_passes() - before;
        assert!(
            made <= 2,
            "a full read-ahead must wait for a signal, not poll: {made} passes in 200 ms"
        );
        e.call("queue.cancel", json!({})).unwrap();
        e.wait_queue_idle();
        e.wait_until(|| e.engine.compile.read_ahead_bytes() == 0);
    }

    #[test]
    fn cancel_gives_the_read_ahead_bytes_back_and_restores_statuses() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("slow.mp3", TestFile::Slow),
            ("b.mp3", TestFile::Music(2)),
            ("c.mp3", TestFile::Music(3)),
            ("d.mp3", TestFile::Music(4)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_until(|| {
            e.call("queue.state", json!({})).unwrap()["current"]["id"] == json!(ids[0])
                && e.engine.compile.read_ahead_bytes() > 0
        });
        e.call("queue.cancel", json!({})).unwrap();
        e.wait_queue_idle();
        for id in &ids {
            assert_eq!(
                e.call("library.get", json!({"id": id})).unwrap()["track"]["status"],
                "new"
            );
        }
        e.wait_until(|| e.engine.compile.read_ahead_bytes() == 0);
    }

    fn queue_all(e: &TestEngine) -> Vec<i64> {
        let ids = e.import_files(&[
            ("a.mp3", TestFile::Music(1)),
            ("b.mp3", TestFile::Music(2)),
            ("c.mp3", TestFile::Music(3)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        ids
    }

    #[test]
    fn full_run_compiles_everything_and_reports() {
        let e = TestEngine::new();
        let ids = queue_all(&e);
        let st = e.call("queue.start", json!({})).unwrap();
        assert_eq!(st["state"], "running");
        e.wait_queue_idle();
        for id in &ids {
            let t = e.call("library.get", json!({"id": id})).unwrap();
            assert_eq!(t["track"]["status"], "compiled", "{t}");
            assert_eq!(t["track"]["duration_exact"], true);
            assert!(t["details"]["fp_count"].as_i64().unwrap() > 0);
            assert!(e.blob_path(*id).exists());
        }
        let ev = e.events();
        let fin = ev
            .iter()
            .find(|x| x["event"] == "queue.finished")
            .expect("queue.finished");
        assert_eq!(fin["data"]["done"], 3);
        assert_eq!(fin["data"]["failed"], 0);
        assert!(
            fin["seq"].as_u64().unwrap() > 0,
            "queue.finished is reliable"
        );
        let idle = e.call("queue.state", json!({})).unwrap();
        assert_eq!(
            (
                idle["state"].as_str(),
                idle["total"].as_i64(),
                idle["remaining"].as_i64()
            ),
            (Some("idle"), Some(0), Some(0))
        );
        assert_eq!(
            e.call("library.stats", json!({})).unwrap()["indexable_count"],
            3
        );
    }

    #[test]
    fn one_failure_does_not_stop_the_queue_and_retry_works() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("ok.mp3", TestFile::Music(1)),
            ("bad.mp3", TestFile::NotAudio),
            ("ok2.mp3", TestFile::Music(2)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        let status = |i: usize| {
            e.call("library.get", json!({"id": ids[i]})).unwrap()["track"]["status"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(
            (status(0).as_str(), status(1).as_str(), status(2).as_str()),
            ("compiled", "failed", "compiled")
        );
        let bad = e.call("library.get", json!({"id": ids[1]})).unwrap();
        assert_eq!(bad["track"]["error_code"], "E_NOT_MP3");
        let r = e.call("queue.retry_failed", json!({})).unwrap();
        assert_eq!(r["queued"], 1);
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        assert_eq!(status(1), "failed");
    }

    #[test]
    fn identical_content_becomes_a_duplicate() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("a.mp3", TestFile::Music(5)),
            ("copy of a.mp3", TestFile::Music(5)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        let second = e.call("library.get", json!({"id": ids[1]})).unwrap();
        assert_eq!(second["track"]["status"], "duplicate");
        assert_eq!(second["track"]["dup"]["kind"], "exact");
        assert_eq!(second["track"]["dup"]["of_id"], ids[0]);
        assert_eq!(
            e.call("library.stats", json!({})).unwrap()["indexable_count"],
            1
        );
    }

    #[test]
    fn panic_in_a_decoder_is_isolated() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("boom.mp3", TestFile::Panic),
            ("fine.mp3", TestFile::Music(9)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        let boom = e.call("library.get", json!({"id": ids[0]})).unwrap();
        assert_eq!(boom["track"]["status"], "failed");
        assert_eq!(boom["track"]["error_code"], "E_NATIVE_PANIC");
        assert_eq!(
            e.call("library.get", json!({"id": ids[1]})).unwrap()["track"]["status"],
            "compiled"
        );
    }

    #[test]
    fn cancel_in_the_middle_of_a_file_restores_previous_statuses() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("slow.mp3", TestFile::Slow),
            ("later.mp3", TestFile::Music(1)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_until(|| {
            e.call("queue.state", json!({})).unwrap()["current"]["id"] == json!(ids[0])
        });
        let st = e.call("queue.cancel", json!({})).unwrap();
        assert!(matches!(
            st["state"].as_str(),
            Some("cancelling") | Some("idle")
        ));
        e.wait_queue_idle();
        for id in &ids {
            assert_eq!(
                e.call("library.get", json!({"id": id})).unwrap()["track"]["status"],
                "new"
            );
        }
        assert_eq!(e.call("queue.state", json!({})).unwrap()["remaining"], 0);
        assert_eq!(e.desired("queue_desired"), "idle");
    }

    #[test]
    fn pause_finishes_the_current_file_and_resume_continues() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("a.mp3", TestFile::Music(1)),
            ("b.mp3", TestFile::Music(2)),
            ("c.mp3", TestFile::Music(3)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.call("queue.pause", json!({})).unwrap();
        e.wait_until(|| e.call("queue.state", json!({})).unwrap()["state"] == "paused");
        let remaining = e.call("queue.state", json!({})).unwrap()["remaining"]
            .as_i64()
            .unwrap();
        assert!(
            remaining >= 1
                || e.call("library.stats", json!({})).unwrap()["by_status"]["compiled"] == 3
        );
        if remaining > 0 {
            e.call("queue.resume", json!({})).unwrap();
            e.wait_queue_idle();
        }
        assert_eq!(
            e.call("library.stats", json!({})).unwrap()["by_status"]["compiled"],
            3
        );
    }

    #[test]
    fn storage_full_pauses_the_queue_instead_of_failing_every_file() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("full.mp3", TestFile::StorageFull),
            ("next.mp3", TestFile::Music(1)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_until(|| e.call("queue.state", json!({})).unwrap()["state"] == "paused");
        assert_eq!(
            e.call("library.get", json!({"id": ids[0]})).unwrap()["track"]["status"],
            "queued",
            "not failed"
        );
        assert_eq!(
            e.call("library.get", json!({"id": ids[1]})).unwrap()["track"]["status"],
            "queued"
        );
        let w = e
            .events()
            .into_iter()
            .find(|x| x["event"] == "system.warning" && x["data"]["code"] == "W_STORAGE_LOW");
        assert!(w.is_some_and(|w| w["data"]["active"] == true));
    }

    #[test]
    fn start_needs_queued_items_and_a_non_running_queue() {
        let e = TestEngine::new();
        assert_eq!(
            e.call("queue.start", json!({})).unwrap_err().code,
            ErrorCode::State
        );
        assert_eq!(
            e.call("queue.resume", json!({})).unwrap_err().code,
            ErrorCode::State
        );
        assert_eq!(
            e.call("queue.pause", json!({})).unwrap_err().code,
            ErrorCode::State
        );
    }

    #[test]
    fn add_skips_by_rule_and_does_not_clear_errors() {
        let e = TestEngine::new();
        let ids = e.import_files(&[
            ("bad.mp3", TestFile::NotAudio),
            ("ok.mp3", TestFile::Music(1)),
        ]);
        let pack = e.insert_pack_track("pack.mp3");
        e.call("queue.add", json!({"selection": {"ids": ids.clone()}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        // compiled → skipped without force; none-source → always skipped; failed keeps error_code while queued
        let r = e
            .call(
                "queue.add",
                json!({"selection": {"ids": [ids[1], pack, ids[0]]}}),
            )
            .unwrap();
        assert_eq!(
            (r["queued"].as_i64(), r["skipped"].as_i64()),
            (Some(1), Some(2))
        );
        let t = e.call("library.get", json!({"id": ids[0]})).unwrap();
        assert_eq!(t["track"]["status"], "queued");
        assert_eq!(
            t["track"]["error_code"], "E_NOT_MP3",
            "error_* survive queue.add (00 §9.1)"
        );
        let forced = e
            .call(
                "queue.add",
                json!({"selection": {"ids": [ids[1]]}, "force": true}),
            )
            .unwrap();
        assert_eq!(forced["queued"], 1);
    }

    #[test]
    fn remove_takes_queued_items_out_with_their_previous_status() {
        let e = TestEngine::new();
        let ids = e.import_files(&[("a.mp3", TestFile::Music(1)), ("b.mp3", TestFile::Music(2))]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        let r = e
            .call("queue.remove", json!({"selection": {"ids": [ids[0]]}}))
            .unwrap();
        assert_eq!(r["removed"], 1);
        assert_eq!(
            e.call("library.get", json!({"id": ids[0]})).unwrap()["track"]["status"],
            "new"
        );
        assert_eq!(e.call("queue.state", json!({})).unwrap()["remaining"], 1);
    }

    #[test]
    fn recovery_requeues_interrupted_items_and_cleans_garbage() {
        let e = TestEngine::new();
        let ids = e.import_files(&[("a.mp3", TestFile::Music(1)), ("b.mp3", TestFile::Music(2))]);
        e.call("queue.add", json!({"selection": {"ids": ids.clone()}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        // simulate a kill: one row stuck in 'compiling', garbage files around, a lost blob
        e.set_status(ids[0], "compiling");
        std::fs::write(e.root().join("tmp").join("half.tmp"), b"x").unwrap();
        std::fs::write(e.root().join("fp").join("9999.aifp"), b"orphan").unwrap();
        std::fs::remove_file(e.blob_path(ids[1])).unwrap();
        let e = e.restart();
        let a = e.call("library.get", json!({"id": ids[0]})).unwrap();
        assert_eq!(a["track"]["status"], "queued");
        let b = e.call("library.get", json!({"id": ids[1]})).unwrap();
        assert_eq!(b["track"]["status"], "failed");
        assert_eq!(b["track"]["error_code"], "E_INDEX_CORRUPT");
        assert!(!e.root().join("tmp").join("half.tmp").exists());
        assert!(!e.root().join("fp").join("9999.aifp").exists());
        // nothing starts by itself (00 §11.1) …
        assert_eq!(e.call("queue.state", json!({})).unwrap()["state"], "idle");
        // … but the snapshot tells the UI to offer "continue"
        e.set_desired("queue_desired", "running");
        let snap = e.call("app.snapshot", json!({})).unwrap();
        assert_eq!(snap["flags"]["interrupted_queue"], true);
    }

    #[test]
    fn algorithm_update_marks_old_tracks_outdated_and_drops_them_from_the_index() {
        let e = TestEngine::new();
        let ids = queue_all(&e);
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        e.exec("UPDATE tracks SET algo_version = 0 WHERE id = ?1", ids[0]);
        let e = e.restart();
        let t = e.call("library.get", json!({"id": ids[0]})).unwrap();
        assert_eq!(t["track"]["status"], "outdated");
        assert_eq!(t["track"]["outdated_reason"], "algo_updated");
        assert_eq!(
            e.call("library.stats", json!({})).unwrap()["indexable_count"],
            2
        );
    }
}
