//! Contract conformance (00 §14 L2): answers of the real engine against the shared fixtures in
//! `docs/contract-fixtures` — the same files the Kotlin `ContractFixturesTest` and `FakeCoreApi` use.
//! Comparison rules: `docs/contract-fixtures/README.md` (keys equal, `key?` optional, `null` = any type,
//! arrays compare the first element, `by_status` is a free map).
//!
//! Only the Rust part of a reply is compared: the fixture keys that Kotlin adds (`app.snapshot.perms/system`) are dropped.

use std::path::PathBuf;

use serde_json::Value;

use crate::engine::test_support::{TestEngine, TestFile};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contract-fixtures")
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

    // a small but non-empty library: two compiled tracks and one collection, so rows are compared too
    let e = TestEngine::new();
    let ids = e.import_files(&[("a.mp3", TestFile::Music(1)), ("b.mp3", TestFile::Music(2))]);
    e.call("queue.add", serde_json::json!({"selection": {"ids": ids}}))
        .unwrap();
    e.call("queue.start", serde_json::json!({})).unwrap();
    e.wait_queue_idle();
    e.call("collection.create", serde_json::json!({"name": "seed"}))
        .unwrap();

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
