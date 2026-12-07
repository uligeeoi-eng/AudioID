//! Event bus (02 §13, 00 §8.4). Reliable events carry a monotonic `seq`; latest-wins events have
//! `seq: 0` and may be coalesced. `library.changed` / `collection.changed` / progress events are
//! limited to 4 Hz. Everything leaves through `Host::emit`.
//!
//! Coalesced events are flushed by `flush()` (called after every API call, from the compile
//! workers and from `Engine::tick`), so the last state is never lost for long.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde_json::{json, Value};

use crate::host::Host;

const MIN_INTERVAL: Duration = Duration::from_millis(250);
const MAX_LIBRARY_IDS: usize = 1000;

#[derive(Default)]
struct State {
    last_emit: HashMap<&'static str, Instant>,
    /// Latest-wins events waiting for their interval.
    pending: HashMap<&'static str, Value>,
    library: Option<(i64, String, Vec<i64>)>,
    collection: bool,
}

pub struct EventBus {
    host: Arc<dyn Host>,
    seq: AtomicU64,
    state: Mutex<State>,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl EventBus {
    pub fn new(host: Arc<dyn Host>) -> Self {
        Self {
            host,
            seq: AtomicU64::new(0),
            state: Mutex::new(State::default()),
        }
    }

    fn send(&self, event: &str, seq: u64, data: &Value) {
        let env = json!({ "v": 1, "event": event, "seq": seq, "ts": now_ms(), "data": data });
        self.host.emit(&env.to_string());
    }

    /// Reliable: `seq > 0`, in order, never merged.
    pub fn reliable(&self, event: &str, data: Value) {
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.send(event, seq, &data);
    }

    /// Latest-wins state event, sent immediately (`queue.state`, `listen.state`).
    pub fn latest(&self, event: &'static str, data: Value) {
        self.state.lock().pending.remove(event);
        self.send(event, 0, &data);
    }

    /// Latest-wins event limited to 4 Hz; a suppressed value is kept and sent by `flush()`.
    pub fn latest_throttled(&self, event: &'static str, data: Value) {
        let mut st = self.state.lock();
        let due = st
            .last_emit
            .get(event)
            .is_none_or(|t| t.elapsed() >= MIN_INTERVAL);
        if due {
            st.last_emit.insert(event, Instant::now());
            st.pending.remove(event);
            drop(st);
            self.send(event, 0, &data);
        } else {
            st.pending.insert(event, data);
        }
    }

    /// `library.changed`, coalesced to 4 Hz (reasons/ids of suppressed calls are merged).
    pub fn library_changed(&self, rev: i64, reason: &str, ids: &[i64]) {
        let mut st = self.state.lock();
        let merged = match st.library.take() {
            Some((_, _, mut old)) => {
                old.extend_from_slice(ids);
                old.sort_unstable();
                old.dedup();
                old.truncate(MAX_LIBRARY_IDS);
                old
            }
            None => ids.to_vec(),
        };
        st.library = Some((rev, reason.to_string(), merged));
        let due = st
            .last_emit
            .get("library.changed")
            .is_none_or(|t| t.elapsed() >= MIN_INTERVAL);
        if due {
            self.flush_locked(st);
        }
    }

    /// `collection.changed`, coalesced to 4 Hz.
    pub fn collection_changed(&self) {
        let mut st = self.state.lock();
        st.collection = true;
        let due = st
            .last_emit
            .get("collection.changed")
            .is_none_or(|t| t.elapsed() >= MIN_INTERVAL);
        if due {
            self.flush_locked(st);
        }
    }

    pub fn warning(&self, code: &str, active: bool, message: Option<&str>) {
        let mut data = json!({ "code": code, "active": active });
        if let Some(m) = message {
            data["message"] = json!(m);
        }
        self.reliable("system.warning", data);
    }

    /// Sends coalesced events whose interval has elapsed.
    pub fn flush(&self) {
        let st = self.state.lock();
        self.flush_locked_if(st, false);
    }

    /// Sends everything that is pending regardless of the interval (end of a run, shutdown).
    pub fn flush_all(&self) {
        let st = self.state.lock();
        self.flush_locked_if(st, true);
    }

    fn flush_locked(&self, st: parking_lot::MutexGuard<'_, State>) {
        self.flush_locked_if(st, false);
    }

    fn flush_locked_if(&self, mut st: parking_lot::MutexGuard<'_, State>, force: bool) {
        let ready = |st: &State, key: &str| {
            force
                || st
                    .last_emit
                    .get(key)
                    .is_none_or(|t| t.elapsed() >= MIN_INTERVAL)
        };
        let mut out: Vec<(&'static str, u64, Value)> = Vec::new();

        if st.library.is_some() && ready(&st, "library.changed") {
            if let Some((rev, reason, ids)) = st.library.take() {
                st.last_emit.insert("library.changed", Instant::now());
                let mut data = json!({ "rev": rev, "reason": reason });
                if !ids.is_empty() {
                    data["ids"] = json!(ids);
                }
                out.push((
                    "library.changed",
                    self.seq.fetch_add(1, Ordering::SeqCst) + 1,
                    data,
                ));
            }
        }
        if st.collection && ready(&st, "collection.changed") {
            st.collection = false;
            st.last_emit.insert("collection.changed", Instant::now());
            out.push((
                "collection.changed",
                self.seq.fetch_add(1, Ordering::SeqCst) + 1,
                json!({}),
            ));
        }
        let keys: Vec<&'static str> = st.pending.keys().copied().collect();
        for key in keys {
            if ready(&st, key) {
                if let Some(v) = st.pending.remove(key) {
                    st.last_emit.insert(key, Instant::now());
                    out.push((key, 0, v));
                }
            }
        }
        drop(st);
        for (event, seq, data) in out {
            self.send(event, seq, &data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fs::FsHost;

    fn bus() -> (Arc<FsHost>, EventBus) {
        let host = Arc::new(FsHost::new(true));
        (host.clone(), EventBus::new(host))
    }

    #[test]
    fn reliable_events_get_increasing_seq_and_latest_wins_get_zero() {
        let (h, b) = bus();
        b.reliable("history.changed", json!({}));
        b.latest("queue.state", json!({"state": "idle"}));
        b.reliable("settings.changed", json!({"values": {}}));
        let ev = h.take_events();
        assert_eq!(
            ev.iter()
                .map(|e| e["seq"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            vec![1, 0, 2]
        );
        assert_eq!(ev[0]["v"], 1);
        assert!(ev[0]["ts"].as_i64().unwrap() > 0);
        assert_eq!(ev[1]["event"], "queue.state");
    }

    #[test]
    fn library_changed_is_coalesced_and_merged() {
        let (h, b) = bus();
        b.library_changed(1, "import", &[1, 2]); // leading edge: sent
        b.library_changed(2, "compile", &[2, 3]); // suppressed
        b.library_changed(3, "compile", &[4]); // suppressed
        assert_eq!(h.take_events().len(), 1);
        std::thread::sleep(MIN_INTERVAL + Duration::from_millis(30));
        b.flush();
        let ev = h.take_events();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0]["data"]["rev"], 3);
        assert_eq!(ev[0]["data"]["ids"], json!([2, 3, 4]));
        assert!(ev[0]["seq"].as_u64().unwrap() > 0);
    }

    #[test]
    fn throttled_latest_event_is_not_lost() {
        let (h, b) = bus();
        b.latest_throttled("queue.progress", json!({"pct": 10}));
        b.latest_throttled("queue.progress", json!({"pct": 20}));
        b.latest_throttled("queue.progress", json!({"pct": 30}));
        assert_eq!(h.take_events().len(), 1);
        b.flush_all();
        let ev = h.take_events();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0]["data"]["pct"], 30);
        assert_eq!(ev[0]["seq"], 0);
    }

    #[test]
    fn collection_changed_and_warning() {
        let (h, b) = bus();
        b.collection_changed();
        b.collection_changed();
        b.warning("W_STORAGE_LOW", true, Some("low"));
        let ev = h.take_events();
        assert_eq!(
            ev.iter()
                .filter(|e| e["event"] == "collection.changed")
                .count(),
            1
        );
        let w = ev.iter().find(|e| e["event"] == "system.warning").unwrap();
        assert_eq!(w["data"]["code"], "W_STORAGE_LOW");
        assert_eq!(w["data"]["active"], true);
    }
}
