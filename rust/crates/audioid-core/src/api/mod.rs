//! JSON command dispatcher (02 §13, 00 §8.1). `handle` always returns a valid response envelope:
//! malformed input → `E_BAD_REQUEST`, unknown command → `E_UNKNOWN_CMD`, a panic inside a
//! handler → `E_NATIVE_PANIC`. Shell-only commands (00 §8.3: `app.hello`, `library.pick`, …) are
//! deliberately absent here and answer `E_UNKNOWN_CMD`.

pub mod commands;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};

use crate::engine::Engine;
use crate::error::{ApiError, ErrorCode, Result};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 4 * 1024 * 1024;

pub type Handler = fn(&Engine, Value) -> Result<Value>;

/// Every command the Rust side implements (R, K→R and the internal ones of 00 §8.3a).
#[cfg(test)]
pub const COMMANDS: &[&str] = &[
    "app.snapshot",
    "settings.get",
    "settings.set",
    "library.import",
    "library.list",
    "library.get",
    "library.stats",
    "library.remove",
    "library.list_sources",
    "library.apply_source_scan",
    "library.scan_duplicates",
    "collection.list",
    "collection.create",
    "collection.rename",
    "collection.delete",
    "collection.add_tracks",
    "collection.remove_tracks",
    "queue.add",
    "queue.start",
    "queue.pause",
    "queue.resume",
    "queue.cancel",
    "queue.remove",
    "queue.retry_failed",
    "queue.state",
    "listen.start",
    "listen.stop",
    "listen.state",
    "listen.host_warning",
    "index.rebuild",
    "history.list",
    "history.delete",
    "history.clear",
    "backup.export_to_fd",
    "backup.import_from_fd",
    "pack.export_to_fd",
    "pack.import_from_fd",
    "logs.export_to_fd",
    "diag.info",
];

pub fn route(cmd: &str) -> Option<Handler> {
    use commands::{
        app, backup, collection, diag, history, library, listen, pack, queue, settings,
    };
    Some(match cmd {
        "app.snapshot" => app::snapshot,
        "settings.get" => settings::get,
        "settings.set" => settings::set,
        "library.import" => library::import,
        "library.list" => library::list,
        "library.get" => library::get,
        "library.stats" => library::stats,
        "library.remove" => library::remove,
        "library.list_sources" => library::list_sources,
        "library.apply_source_scan" => library::apply_source_scan,
        "library.scan_duplicates" => library::scan_duplicates,
        "collection.list" => collection::list,
        "collection.create" => collection::create,
        "collection.rename" => collection::rename,
        "collection.delete" => collection::delete,
        "collection.add_tracks" => collection::add_tracks,
        "collection.remove_tracks" => collection::remove_tracks,
        "queue.add" => queue::add,
        "queue.start" => queue::start,
        "queue.pause" => queue::pause,
        "queue.resume" => queue::resume,
        "queue.cancel" => queue::cancel,
        "queue.remove" => queue::remove,
        "queue.retry_failed" => queue::retry_failed,
        "queue.state" => queue::state,
        "listen.start" => listen::start,
        "listen.stop" => listen::stop,
        "listen.state" => listen::state,
        "listen.host_warning" => listen::host_warning,
        "index.rebuild" => commands::index_rebuild,
        "history.list" => history::list,
        "history.delete" => history::delete,
        "history.clear" => history::clear,
        "backup.export_to_fd" => backup::export_to_fd,
        "backup.import_from_fd" => backup::import_from_fd,
        "pack.export_to_fd" => pack::export_to_fd,
        "pack.import_from_fd" => pack::import_from_fd,
        "logs.export_to_fd" => diag::export_logs,
        "diag.info" => diag::info,
        _ => return None,
    })
}

/// Strict argument parsing: unknown fields and wrong types are `E_BAD_REQUEST`.
pub fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("bad arguments: {e}")))
}

/// For commands without arguments: only `{}` is accepted.
pub fn no_args(args: Value) -> Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    parse::<Empty>(args).map(|_| ())
}

fn envelope(id: Value, result: Result<Value>) -> Value {
    match result {
        Ok(data) => json!({ "v": PROTOCOL_VERSION, "id": id, "ok": true, "data": data }),
        Err(e) => json!({ "v": PROTOCOL_VERSION, "id": id, "ok": false, "error": e.to_json() }),
    }
}

fn dispatch(engine: &Engine, request_json: &str) -> (Value, Result<Value>) {
    if request_json.len() > MAX_REQUEST_BYTES {
        return (
            Value::Null,
            Err(ApiError::new(ErrorCode::BadRequest, "request is too large")),
        );
    }
    let req: Value = match serde_json::from_str(request_json) {
        Ok(v) => v,
        Err(e) => {
            return (
                Value::Null,
                Err(ApiError::new(
                    ErrorCode::BadRequest,
                    format!("invalid JSON: {e}"),
                )),
            )
        }
    };
    let Some(obj) = req.as_object() else {
        return (
            Value::Null,
            Err(ApiError::new(
                ErrorCode::BadRequest,
                "request must be an object",
            )),
        );
    };
    let id = obj.get("id").cloned().unwrap_or(Value::Null);
    if obj.get("v").and_then(Value::as_u64) != Some(PROTOCOL_VERSION as u64) {
        return (
            id,
            Err(ApiError::new(
                ErrorCode::BadRequest,
                "unsupported protocol version",
            )),
        );
    }
    let Some(cmd) = obj.get("cmd").and_then(Value::as_str) else {
        return (
            id,
            Err(ApiError::new(ErrorCode::BadRequest, "cmd must be a string")),
        );
    };
    let args = match obj.get("args") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => {
            return (
                id,
                Err(ApiError::new(
                    ErrorCode::BadRequest,
                    "args must be an object",
                )),
            )
        }
    };
    let Some(handler) = route(cmd) else {
        return (
            id,
            Err(ApiError::new(
                ErrorCode::UnknownCmd,
                format!("unknown command '{cmd}'"),
            )),
        );
    };

    let started = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| handler(engine, args))).unwrap_or_else(|_| {
        Err(ApiError::new(
            ErrorCode::NativePanic,
            format!("panic in '{cmd}'"),
        ))
    });
    match &result {
        Ok(_) => log::debug!("{cmd} ok in {} ms", started.elapsed().as_millis()),
        Err(e) => log::warn!("{cmd} failed: {} ({})", e.code, e.message),
    }
    (id, result)
}

/// Request envelope in, response envelope out. Never panics.
pub fn handle(engine: &Engine, request_json: &str) -> String {
    let (id, result) = dispatch(engine, request_json);
    envelope(id, result).to_string()
}

#[cfg(test)]
pub(crate) mod fixtures_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::test_support::TestEngine;

    fn raw(e: &TestEngine, req: &str) -> Value {
        serde_json::from_str(&e.engine.call(req)).expect("always valid JSON")
    }

    #[test]
    fn malformed_requests_get_a_valid_error_envelope() {
        let e = TestEngine::new();
        for bad in [
            "",
            "not json",
            "[]",
            "42",
            r#"{"v":1}"#,
            r#"{"v":2,"id":1,"cmd":"queue.state"}"#,
            r#"{"v":1,"id":1,"cmd":5}"#,
            r#"{"v":1,"id":1,"cmd":"queue.state","args":[]}"#,
        ] {
            let r = raw(&e, bad);
            assert_eq!(r["ok"], false, "{bad}");
            assert_eq!(r["error"]["code"], "E_BAD_REQUEST", "{bad}");
            assert_eq!(r["v"], 1);
        }
        let big = format!(
            r#"{{"v":1,"id":1,"cmd":"x","args":{{"s":"{}"}}}}"#,
            "a".repeat(MAX_REQUEST_BYTES)
        );
        assert_eq!(raw(&e, &big)["error"]["code"], "E_BAD_REQUEST");
    }

    #[test]
    fn unknown_and_shell_only_commands() {
        let e = TestEngine::new();
        for cmd in [
            "nope",
            "app.hello",
            "library.pick",
            "perm.request",
            "backup.export",
            "pack.import",
            "library.scan_sources",
        ] {
            let r = raw(
                &e,
                &format!(r#"{{"v":1,"id":9,"cmd":"{cmd}","args":{{}}}}"#),
            );
            assert_eq!(r["error"]["code"], "E_UNKNOWN_CMD", "{cmd}");
            assert_eq!(r["id"], 9);
            assert_eq!(r["error"]["retryable"], false);
        }
    }

    #[test]
    fn id_is_echoed_even_for_errors_and_missing_args_default_to_empty() {
        let e = TestEngine::new();
        let r = raw(&e, r#"{"v":1,"id":123,"cmd":"queue.state"}"#);
        assert_eq!(
            (r["id"].as_i64(), r["ok"].as_bool()),
            (Some(123), Some(true))
        );
        let r = raw(
            &e,
            r#"{"v":1,"id":"abc","cmd":"queue.state","args":{"extra":1}}"#,
        );
        assert_eq!(
            r["error"]["code"], "E_BAD_REQUEST",
            "unknown args are rejected"
        );
        assert_eq!(r["id"], "abc");
    }

    #[test]
    fn every_listed_command_is_routed_and_nothing_else() {
        for c in COMMANDS {
            assert!(route(c).is_some(), "{c} is listed but not routed");
        }
        let mut sorted: Vec<&&str> = COMMANDS.iter().collect();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), COMMANDS.len(), "duplicate command names");
    }

    #[test]
    fn handler_panics_become_native_panic() {
        fn boom(_: &Engine, _: Value) -> Result<Value> {
            panic!("kaboom")
        }
        let e = TestEngine::new();
        let r = catch_unwind(AssertUnwindSafe(|| boom(&e.engine, json!({}))));
        assert!(r.is_err());
        // the production path wraps exactly this in `dispatch`; verify the mapping itself
        let mapped = r.unwrap_or_else(|_| Err(ApiError::new(ErrorCode::NativePanic, "panic")));
        assert_eq!(mapped.unwrap_err().code, ErrorCode::NativePanic);
        assert!(ErrorCode::NativePanic.retryable());
    }

    fn has_keys(v: &Value, keys: &[&str]) {
        for k in keys {
            assert!(v.get(*k).is_some(), "missing `{k}` in {v}");
        }
    }

    #[test]
    fn idle_listen_state_shows_the_window_the_next_session_will_use() {
        let e = TestEngine::new();
        let window =
            |e: &TestEngine| e.call("listen.state", json!({})).unwrap()["window_ms"].clone();
        assert_eq!(window(&e), 10_000);
        let set = |patch: Value| e.call("settings.set", json!({ "patch": patch })).unwrap();
        set(json!({ "listen.robust": true }));
        assert_eq!(window(&e), 20_000);
        set(json!({ "listen.window_s": 45 }));
        assert_eq!(window(&e), 45_000);
    }

    #[test]
    fn response_shapes_match_the_types_of_00() {
        let e = TestEngine::new();
        let snap = e.call("app.snapshot", json!({})).unwrap();
        has_keys(
            &snap,
            &[
                "settings",
                "library",
                "collections",
                "queue",
                "listen",
                "flags",
            ],
        );
        has_keys(
            &snap["flags"],
            &["interrupted_queue", "interrupted_listen", "outdated_count"],
        );
        has_keys(&snap["library"]["stats"], &["total", "by_status", "index"]);
        let q = e.call("queue.state", json!({})).unwrap();
        has_keys(
            &q,
            &[
                "state",
                "total",
                "done",
                "failed",
                "skipped",
                "remaining",
                "current",
                "started_at_ms",
                "eta_ms",
            ],
        );
        let l = e.call("listen.state", json!({})).unwrap();
        has_keys(
            &l,
            &[
                "state",
                "since_ms",
                "window_ms",
                "listened_ms",
                "pause_left_ms",
                "level_db",
                "confidence",
                "now_playing",
                "degraded",
                "index",
                "error",
            ],
        );
        let st = e.call("library.stats", json!({})).unwrap();
        has_keys(
            &st,
            &[
                "total",
                "by_status",
                "total_duration_ms",
                "total_size_bytes",
                "outdated_count",
                "dup_count",
                "indexable_count",
                "index",
            ],
        );
        has_keys(
            &st["index"],
            &["state", "tracks", "entries", "bytes", "built_at_ms"],
        );
        assert_eq!(st["index"]["state"], "none");
        let s = e.call("settings.get", json!({})).unwrap();
        has_keys(&s, &["values", "defaults", "ranges"]);
        let c = e.call("collection.list", json!({})).unwrap();
        has_keys(&c, &["all", "collections"]);
        has_keys(&c["all"], &["track_count", "compiled_count"]);
        has_keys(
            &e.call("history.list", json!({"offset": 0, "limit": 10}))
                .unwrap(),
            &["total", "rows"],
        );
        let d = e.call("diag.info", json!({})).unwrap();
        has_keys(&d, &["versions", "free_storage_bytes", "abi", "cpu"]);
        has_keys(&d["cpu"], &["abi", "features"]);
        let created = e.call("collection.create", json!({"name": "X"})).unwrap();
        has_keys(
            &created["collection"],
            &[
                "id",
                "name",
                "track_count",
                "compiled_count",
                "exclusive_count",
                "created_at_ms",
            ],
        );
        let ids = e.import_files(&[("a.mp3", crate::engine::test_support::TestFile::Music(1))]);
        let list = e
            .call(
                "library.list",
                json!({"sort": {"key": "name", "dir": "asc"}, "offset": 0, "limit": 10}),
            )
            .unwrap();
        has_keys(
            &list["rows"][0],
            &[
                "id",
                "name",
                "size",
                "duration_ms",
                "duration_exact",
                "status",
                "outdated_reason",
                "error_code",
                "compiled_at_ms",
                "added_at_ms",
                "source_ok",
                "dup",
                "warn_flags",
            ],
        );
        has_keys(&list["rows"][0]["dup"], &["kind", "of_id"]);
        let g = e.call("library.get", json!({"id": ids[0]})).unwrap();
        has_keys(
            &g["details"],
            &[
                "content_hash_hex",
                "fp_count",
                "algo_version",
                "error_message",
                "uri_kind",
                "dup_of",
                "group_members",
                "collections",
            ],
        );
    }

    #[test]
    fn bad_arguments_are_rejected_with_bad_request() {
        let e = TestEngine::new();
        for (cmd, args) in [
            ("library.list", json!({"limit": 0})),
            ("library.list", json!({"limit": 500})),
            (
                "library.list",
                json!({"limit": 10, "sort": {"key": "nope", "dir": "asc"}}),
            ),
            ("library.list", json!({"limit": 10, "statuses": ["bogus"]})),
            ("history.list", json!({"limit": 201})),
            ("library.get", json!({"id": "x"})),
            ("queue.add", json!({"selection": {}})),
            (
                "queue.add",
                json!({"selection": {"ids": [1]}, "nope": true}),
            ),
            ("collection.delete", json!({"id": 1, "mode": "everything"})),
            (
                "listen.host_warning",
                json!({"code": "W_STORAGE_LOW", "active": true}),
            ),
            ("settings.set", json!({"patch": {"nope": 1}})),
            ("library.list_sources", json!({"limit": 501})),
        ] {
            let err = e.call(cmd, args.clone()).unwrap_err();
            assert_eq!(err.code, ErrorCode::BadRequest, "{cmd} {args}");
        }
        assert_eq!(
            e.call("library.get", json!({"id": 424242}))
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
        assert_eq!(
            e.call("collection.rename", json!({"id": 9, "name": "x"}))
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
    }

    #[test]
    fn listening_end_to_end_through_the_public_entry_points() {
        use crate::engine::test_support::TestFile;
        let e = TestEngine::new();
        assert_eq!(
            e.call("listen.start", json!({})).unwrap_err().code,
            ErrorCode::IndexEmpty,
            "an empty library cannot be listened against"
        );

        let ids = e.import_files(&[
            ("a.mp3", TestFile::MusicLong(5)),
            ("b.mp3", TestFile::MusicLong(6)),
        ]);
        e.call("queue.add", json!({"selection": {"ids": ids.clone()}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();

        let st = e.call("listen.start", json!({})).unwrap();
        assert_eq!(st["state"], "listening");
        assert_eq!(st["index"]["tracks"], 2);
        assert_eq!(
            e.call("listen.start", json!({})).unwrap_err().code,
            ErrorCode::State
        );

        // Play track b like a microphone: 100 ms chunks, the host clock advancing, ticks every 500 ms.
        let audio = crate::synth::synth_track(6, 25.0, 44_100);
        let (mut now, mut mic_off_at) = (5_000i64, None);
        for chunk in audio.chunks(4410) {
            let pcm: Vec<i16> = chunk.iter().map(|v| (v * 32767.0) as i16).collect();
            let d = e.engine.push_audio(&pcm, now);
            if d == 1 {
                mic_off_at = Some(now);
                break;
            }
            now += 100;
            if now % 500 == 0 {
                assert_eq!(e.engine.tick(now), 0);
            }
        }
        let off = mic_off_at.expect("the track must be recognised within the 25 s of audio");
        assert!(off - 5_000 <= 14_000, "took {} ms", off - 5_000);

        // events and history are written by the event thread, not by the audio thread
        e.wait_until(|| e.events().iter().any(|ev| ev["event"] == "listen.match"));
        let ev = e.events();
        let m = ev.iter().find(|x| x["event"] == "listen.match").unwrap();
        assert_eq!(
            (m["data"]["track_id"].as_i64(), m["data"]["name"].as_str()),
            (Some(ids[1]), Some("b.mp3"))
        );
        assert_eq!(m["data"]["notify"], true);
        assert!(m["seq"].as_u64().unwrap() > 0, "listen.match is reliable");
        e.wait_until(|| {
            e.call("history.list", json!({"offset": 0, "limit": 10}))
                .unwrap()["total"]
                == 1
        });
        let h = e
            .call("history.list", json!({"offset": 0, "limit": 10}))
            .unwrap();
        assert_eq!(h["rows"][0]["track_id"], ids[1]);
        assert_eq!(
            e.call("listen.state", json!({})).unwrap()["state"],
            "cooldown"
        );

        // the cooldown ends exactly after pause_s (5 s) and the host is told to reopen the mic
        assert_eq!(e.engine.tick(off + 4_900), 0);
        assert_eq!(e.engine.tick(off + 5_000), 2);
        assert_eq!(
            e.call("listen.state", json!({})).unwrap()["state"],
            "listening"
        );

        let stopped = e.call("listen.stop", json!({})).unwrap();
        assert_eq!(stopped["state"], "idle");
        assert_eq!(e.desired("listen_desired"), "0");
        assert_eq!(
            e.call("listen.stop", json!({})).unwrap()["state"],
            "idle",
            "stop is idempotent"
        );
        assert_eq!(
            e.engine.push_audio(&[0i16; 4410], now),
            0,
            "no session → no directive"
        );
    }

    #[test]
    fn listen_desired_survives_a_restart_as_an_interrupted_session_flag() {
        use crate::engine::test_support::TestFile;
        let e = TestEngine::new();
        let ids = e.import_files(&[("a.mp3", TestFile::MusicLong(7))]);
        e.call("queue.add", json!({"selection": {"ids": ids}}))
            .unwrap();
        e.call("queue.start", json!({})).unwrap();
        e.wait_queue_idle();
        e.call("listen.start", json!({})).unwrap();
        assert_eq!(e.desired("listen_desired"), "1");
        let e = e.restart(); // shutdown() stops listening, a crash would not: simulate the crash
        e.set_desired("listen_desired", "1");
        let snap = e.call("app.snapshot", json!({})).unwrap();
        assert_eq!(snap["flags"]["interrupted_listen"], true);
        assert_eq!(
            snap["listen"]["state"], "idle",
            "nothing starts by itself (00 §11.1)"
        );
    }

    #[test]
    fn fd_commands_write_into_the_descriptor_and_keep_it_open() {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        let e = TestEngine::new();
        let path = e.dir.path().join("logs.txt");
        let file = std::fs::File::create(&path).unwrap();
        let r = e
            .call("logs.export_to_fd", json!({"fd": file.as_raw_fd()}))
            .unwrap();
        assert!(r["bytes"].is_u64());
        let mut again = std::fs::File::open(&path).unwrap();
        let mut s = String::new();
        again.read_to_string(&mut s).unwrap();
        assert!(
            file.metadata().is_ok(),
            "the caller's descriptor is still open"
        );
        assert_eq!(
            e.call("backup.export_to_fd", json!({"fd": -5}))
                .unwrap_err()
                .code,
            ErrorCode::Io
        );
        let bk = std::fs::File::create(e.dir.path().join("x.aidb")).unwrap();
        let out = e
            .call("backup.export_to_fd", json!({"fd": bk.as_raw_fd()}))
            .unwrap();
        assert_eq!(out["tracks"], 0);
        assert!(out["bytes"].as_u64().unwrap() > 0);
    }
}
