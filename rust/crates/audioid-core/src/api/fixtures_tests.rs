//! Contract conformance (00 §14 L2): answers of the real engine against the shared fixtures in
//! `docs/contract-fixtures` — the same files the Kotlin `ContractFixturesTest` and `FakeCoreApi` use.
//! Comparison rules: `docs/contract-fixtures/README.md` (keys equal, `key?` optional, `null` = any type,
//! arrays compare the first element, `by_status` is a free map).
//!
//! Only the Rust part of a reply is compared: the fixture keys that Kotlin adds (`app.snapshot.perms/system`) are dropped.

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::engine::test_support::{TestEngine, TestFile};
use crate::error::ErrorCode;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contract-fixtures")
}

/// `(code, retryable)` of the `err` block of the fixture case `case` of command `cmd`, so that a test
/// that reproduces the scenario of that case can compare the engine's error with the shared contract.
pub(crate) fn fixture_error(cmd: &str, case: &str) -> (String, bool) {
    let text = std::fs::read_to_string(fixtures_dir().join(format!("{cmd}.json")))
        .unwrap_or_else(|e| panic!("{cmd}: {e}"));
    let fixture: Value = serde_json::from_str(&text).unwrap();
    let c = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == case)
        .unwrap_or_else(|| panic!("{cmd}: no case {case}"));
    (
        c["err"]["code"].as_str().unwrap().to_owned(),
        c["err"]["retryable"].as_bool().unwrap(),
    )
}

/// A small but non-empty library: two compiled tracks and one collection, so rows are compared too.
fn seeded_engine() -> TestEngine {
    let e = TestEngine::new();
    let ids = e.import_files(&[("a.mp3", TestFile::Music(1)), ("b.mp3", TestFile::Music(2))]);
    e.call("queue.add", json!({"selection": {"ids": ids}}))
        .unwrap();
    e.call("queue.start", json!({})).unwrap();
    e.wait_queue_idle();
    e.call("collection.create", json!({"name": "seed"}))
        .unwrap();
    e
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn diff(path: &str, want: &Value, got: &Value, out: &mut Vec<String>) {
    if want.is_null() || got.is_null() {
        return; // nullable field
    }
    match (want, got) {
        (Value::Object(w), Value::Object(g)) => {
            if path.ends_with(".by_status") {
                return; // free map
            }
            for (k, wv) in w {
                let (key, optional) = match k.strip_suffix('?') {
                    Some(s) => (s, true),
                    None => (k.as_str(), false),
                };
                match g.get(key) {
                    Some(gv) => diff(&format!("{path}.{key}"), wv, gv, out),
                    None if !optional => out.push(format!(
                        "{path}.{key}: in the fixture, missing in the reply"
                    )),
                    None => {}
                }
            }
            for k in g.keys() {
                if !w.contains_key(k) && !w.contains_key(&format!("{k}?")) {
                    out.push(format!("{path}.{k}: in the reply, not in the fixture"));
                }
            }
        }
        (Value::Array(w), Value::Array(g)) => {
            if let (Some(w0), Some(g0)) = (w.first(), g.first()) {
                diff(&format!("{path}[0]"), w0, g0, out);
            }
        }
        (Value::String(_), Value::String(_))
        | (Value::Number(_), Value::Number(_))
        | (Value::Bool(_), Value::Bool(_)) => {}
        _ => out.push(format!(
            "{path}: {} in the fixture, {} in the reply",
            kind(want),
            kind(got)
        )),
    }
}

/// Commands whose Rust part is checked, and the keys Kotlin adds to the reply (dropped from the fixture).
const CHECKED: &[(&str, &[&str])] = &[
    ("app.snapshot", &["perms", "system"]),
    ("settings.get", &[]),
    ("settings.set", &[]),
    ("library.stats", &[]),
    ("library.list", &[]),
    ("library.get", &[]),
    ("collection.list", &[]),
    ("collection.create", &[]),
    ("queue.state", &[]),
    ("listen.state", &[]),
    ("history.list", &[]),
    ("history.delete", &[]),
    ("history.clear", &[]),
    ("collection.rename", &[]),
    ("collection.add_tracks", &[]),
    ("collection.remove_tracks", &[]),
    ("queue.add", &[]),
    ("queue.pause", &[]),
    ("queue.cancel", &[]),
    ("queue.remove", &[]),
    ("queue.retry_failed", &[]),
    ("index.rebuild", &[]),
    ("library.scan_duplicates", &[]),
    ("collection.delete", &[]),
    ("library.remove", &[]),
];

#[test]
fn engine_replies_have_the_shape_of_the_shared_fixtures() {
    let dir = fixtures_dir();
    assert!(dir.is_dir(), "fixtures not found at {}", dir.display());

    let e = seeded_engine();

    let mut problems: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut compared = 0;
    for (cmd, kotlin_keys) in CHECKED {
        let text = std::fs::read_to_string(dir.join(format!("{cmd}.json")))
            .unwrap_or_else(|e| panic!("{cmd}: {e}"));
        let fixture: Value = serde_json::from_str(&text).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap_or("?");
            if case.get("ok").is_none() || case.get("scenario").is_some() {
                continue; // error cases and cases that need a prepared scenario
            }
            let args = case["args"].clone();
            let mut want = case["ok"].clone();
            if let Some(o) = want.as_object_mut() {
                for k in *kotlin_keys {
                    o.remove(*k);
                }
            }
            if *cmd == "settings.set" {
                // the fixture shows only the changed keys, the engine returns all stored values (a superset the UI merges)
                want["values"] = Value::Null;
            }
            match e.call(cmd, args) {
                Ok(mut got) => {
                    if matches!(*cmd, "collection.delete" | "library.remove") {
                        // acted on and stripped by the Kotlin shell before the UI sees the reply (CommandRouter, 00 §8.3)
                        if let Some(o) = got.as_object_mut() {
                            o.remove("released_uris");
                            o.remove("staged_paths");
                        }
                    }
                    compared += 1;
                    let mut d = Vec::new();
                    diff("$", &want, &got, &mut d);
                    problems.extend(d.into_iter().map(|m| format!("{cmd} [{name}] {m}")));
                }
                Err(err) => notes.push(format!(
                    "{cmd} [{name}]: not reproducible with the seed library ({:?})",
                    err.code
                )),
            }
        }
    }
    println!("compared {compared} replies; not reproducible: {notes:#?}");
    assert!(compared >= 8, "too few cases compared ({compared})");
    assert!(
        problems.is_empty(),
        "reply shape differs from the shared fixtures:\n{}",
        problems.join("\n")
    );
}

/// Every error case of every fixture file (also the ones the shell owns) uses a code of the error
/// table of 00 §8.5 with the same `retryable` flag as the engine.
#[test]
fn error_cases_of_the_fixtures_follow_the_error_table() {
    let mut checked = 0;
    for entry in std::fs::read_dir(fixtures_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let fixture: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let Some(cases) = fixture["cases"].as_array() else {
            continue; // events.json, types.json
        };
        for case in cases.iter().filter(|c| c.get("err").is_some()) {
            let name = format!("{} [{}]", fixture["cmd"], case["name"]);
            let err = &case["err"];
            let code = err["code"].as_str().unwrap();
            let known =
                ErrorCode::parse(code).unwrap_or_else(|| panic!("{name}: unknown code {code}"));
            assert_eq!(
                err["retryable"].as_bool(),
                Some(known.retryable()),
                "{name}: retryable"
            );
            assert!(
                err["details"].is_object(),
                "{name}: details must be an object"
            );
            checked += 1;
        }
    }
    assert!(checked >= 10, "too few error cases found ({checked})");
}

/// Error cases that need no prepared scenario are replayed against the seeded engine: code and
/// `retryable` of the engine's error must equal the fixture's.
#[test]
fn engine_errors_match_the_error_cases_of_the_shared_fixtures() {
    let e = seeded_engine();
    let mut replayed = Vec::new();
    let mut notes = Vec::new();
    for (cmd, _) in CHECKED {
        let text = std::fs::read_to_string(fixtures_dir().join(format!("{cmd}.json"))).unwrap();
        let fixture: Value = serde_json::from_str(&text).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            if case.get("err").is_none() || case.get("scenario").is_some() {
                continue;
            }
            let name = format!("{cmd} [{}]", case["name"].as_str().unwrap_or("?"));
            let want = case["err"]["code"].as_str().unwrap();
            let retryable = case["err"]["retryable"].as_bool().unwrap();
            // "name already taken": the name of the request has to exist before it is replayed
            if matches!(*cmd, "collection.create" | "collection.rename") && want == "E_NAME_EXISTS"
            {
                let _ = e.call("collection.create", json!({"name": case["args"]["name"]}));
            }
            match e.call(cmd, case["args"].clone()) {
                Err(got) => {
                    assert_eq!(got.code.as_str(), want, "{name}: error code");
                    assert_eq!(got.code.retryable(), retryable, "{name}: retryable");
                    replayed.push(name);
                }
                Ok(_) => notes.push(format!("{name}: needs state the seed library lacks")),
            }
        }
    }
    println!("replayed {replayed:?}; not reproducible: {notes:#?}");
    assert!(
        replayed.len() >= 4,
        "too few error cases replayed: {replayed:?}"
    );
}

/// Scenario `{"tracks": 0}` of `listen.start` / `index_empty`: nothing to listen against.
#[test]
fn listen_start_on_an_empty_library_matches_the_fixture_scenario() {
    let (code, retryable) = fixture_error("listen.start", "index_empty");
    let err = TestEngine::new()
        .call("listen.start", json!({}))
        .unwrap_err();
    assert_eq!(
        (err.code.as_str(), err.code.retryable()),
        (code.as_str(), retryable)
    );
}
