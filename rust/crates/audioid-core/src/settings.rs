//! Settings registry (00 §7.4): key → type, default, range. `set` clamps and returns what was
//! actually stored; the live listen settings are swapped atomically (02 §9.0).

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::{json, Map, Value};

use crate::db::Db;
use crate::engine::listen::ListenSettings;
use crate::error::{ApiError, ErrorCode, Result};
use crate::memory;
use crate::params::Sensitivity;
use crate::params::{Custom, Preset, EVAL_MS_MAX, EVAL_MS_MIN};
use crate::util::Shared;

#[derive(Clone, Copy)]
enum Kind {
    Int {
        def: i64,
        min: i64,
        max: i64,
    },
    Bool(bool),
    Enum {
        def: &'static str,
        values: &'static [&'static str],
    },
}

const DEFS: &[(&str, Kind)] = &[
    (
        "listen.window_s",
        Kind::Int {
            def: 10,
            min: 8,
            max: 60,
        },
    ),
    (
        "listen.pause_s",
        Kind::Int {
            def: 5,
            min: 0,
            max: 600,
        },
    ),
    (
        "listen.sensitivity",
        Kind::Enum {
            def: "balanced",
            values: &["strict", "balanced", "sensitive", "custom"],
        },
    ),
    (
        "listen.custom.eval_ms",
        Kind::Int {
            def: 500,
            min: EVAL_MS_MIN as i64,
            max: EVAL_MS_MAX as i64,
        },
    ),
    (
        "listen.custom.min_votes",
        Kind::Int {
            def: 14,
            min: 4,
            max: 80,
        },
    ),
    (
        "listen.custom.ratio_x10",
        Kind::Int {
            def: 25,
            min: 10,
            max: 60,
        },
    ),
    (
        "listen.custom.min_span_ms",
        Kind::Int {
            def: 3000,
            min: 500,
            max: 8000,
        },
    ),
    (
        "listen.custom.min_buckets",
        Kind::Int {
            def: 3,
            min: 1,
            max: 8,
        },
    ),
    (
        "listen.custom.confirmations",
        Kind::Int {
            def: 2,
            min: 1,
            max: 5,
        },
    ),
    (
        INDEX_RAM_KEY,
        Kind::Int {
            def: 0,
            min: 0,
            max: 65_536,
        },
    ),
    (
        THREADS_KEY,
        Kind::Int {
            def: 1,
            min: 1,
            max: 4,
        },
    ),
    ("listen.repeat_guard", Kind::Bool(true)),
    (
        "listen.repeat_min_gap_s",
        Kind::Int {
            def: 15,
            min: 5,
            max: 120,
        },
    ),
    ("listen.energy_gate", Kind::Bool(true)),
    ("listen.robust", Kind::Bool(false)),
    // Temporary, test/mic-compare only: the app tries VOICE_RECOGNITION before UNPROCESSED.
    ("listen.mic_voice", Kind::Bool(false)),
    (
        "listen.auto_stop_min",
        Kind::Int {
            def: 0,
            min: 0,
            max: 1440,
        },
    ),
    (
        "compile.concurrency",
        Kind::Int {
            def: 1,
            min: 1,
            max: 4,
        },
    ),
    (
        MEMORY_KEY,
        Kind::Int {
            def: 0,
            min: 0,
            max: 65_536,
        },
    ),
    ("compile.only_charging", Kind::Bool(false)),
    ("compile.auto_dup_scan", Kind::Bool(true)),
    ("notify.on_recognition", Kind::Bool(true)),
    ("notify.on_compile_done", Kind::Bool(false)),
    (
        "history.max_rows",
        Kind::Int {
            def: 5000,
            min: 100,
            max: 100_000,
        },
    ),
    (
        "ui.theme",
        Kind::Enum {
            def: "system",
            values: &["system", "dark", "light"],
        },
    ),
];

/// Memory limit for compilation in MB; 0 = automatic. Its range depends on the device (memory.rs).
pub const MEMORY_KEY: &str = "memory.limit_mb";
/// Voting threads while listening; the range is 1 to 4 and never above the CPU count (1 on low-RAM devices).
pub const THREADS_KEY: &str = "listen.threads";
/// Largest index (MB) kept in RAM while listening; 0 = automatic. A bigger index stays memory-mapped.
pub const INDEX_RAM_KEY: &str = "listen.index_ram_mb";

pub struct SettingsStore {
    values: Mutex<BTreeMap<String, Value>>,
    low_ram: bool,
    ram_mb: u64,
    cpus: u32,
    listen: Arc<Shared<ListenSettings>>,
}

fn def_of(key: &str) -> Option<Kind> {
    DEFS.iter().find(|(k, _)| *k == key).map(|(_, kind)| *kind)
}

impl SettingsStore {
    fn effective(&self, kind: Kind) -> Kind {
        match kind {
            Kind::Int { def, min, max } if self.low_ram && def == 1 && min == 1 && max == 4 => {
                Kind::Int { def, min, max: 1 }
            }
            k => k,
        }
    }

    /// Validates and clamps one value; `Err(BadRequest)` for a wrong type or unknown enum value.
    fn normalize(&self, key: &str, v: &Value) -> Result<Value> {
        let bad =
            |what: &str| ApiError::new(ErrorCode::BadRequest, format!("setting {key}: {what}"));
        let kind = def_of(key).ok_or_else(|| bad("unknown key"))?;
        if key == MEMORY_KEY || key == INDEX_RAM_KEY {
            let n = v
                .as_i64()
                .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
                .ok_or_else(|| bad("expected an integer"))?;
            let stored = if n <= 0 {
                0
            } else {
                memory::effective_mb(n, self.ram_mb) as i64
            };
            return Ok(json!(stored));
        }
        if key == THREADS_KEY {
            let n = v
                .as_i64()
                .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
                .ok_or_else(|| bad("expected an integer"))?;
            return Ok(json!(n.clamp(1, self.threads_max())));
        }
        match self.effective(kind) {
            Kind::Int { min, max, .. } => {
                let n = v
                    .as_i64()
                    .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
                    .ok_or_else(|| bad("expected an integer"))?;
                Ok(json!(n.clamp(min, max)))
            }
            Kind::Bool(_) => v
                .as_bool()
                .map(Value::Bool)
                .ok_or_else(|| bad("expected a boolean")),
            Kind::Enum { values, .. } => match v.as_str() {
                Some(s) if values.contains(&s) => Ok(json!(s)),
                _ => Err(bad("unexpected value")),
            },
        }
    }

    fn default_value(&self, kind: Kind) -> Value {
        match self.effective(kind) {
            Kind::Int { def, .. } => json!(def),
            Kind::Bool(b) => json!(b),
            Kind::Enum { def, .. } => json!(def),
        }
    }

    /// Loads stored values; unknown keys and invalid values fall back to defaults (never an error).
    #[cfg(test)]
    pub fn load(db: &Db, low_ram: bool) -> Result<Self> {
        Self::load_for(db, low_ram, 0)
    }

    /// Like `load`, with the device RAM in MB (0 = unknown) that bounds the memory limit.
    pub fn load_for(db: &Db, low_ram: bool, ram_mb: u64) -> Result<Self> {
        let stored: Vec<(String, String)> = db.read(|c| {
            let mut st = c.prepare("SELECT key, value FROM settings")?;
            let rows =
                st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            Ok(v)
        })?;
        let store = Self {
            values: Mutex::new(BTreeMap::new()),
            low_ram,
            ram_mb,
            cpus: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
            listen: Arc::new(Shared::new(ListenSettings::default())),
        };
        let mut map = BTreeMap::new();
        for (key, kind) in DEFS {
            let stored_v = stored
                .iter()
                .find(|(k, _)| k.as_str() == *key)
                .and_then(|(_, raw)| serde_json::from_str::<Value>(raw).ok())
                .and_then(|v| store.normalize(key, &v).ok());
            map.insert(
                key.to_string(),
                stored_v.unwrap_or_else(|| store.default_value(*kind)),
            );
        }
        *store.values.lock() = map;
        store.publish_listen();
        Ok(store)
    }

    /// Re-reads everything from the database (after a restore).
    pub fn reload(&self, db: &Db) -> Result<()> {
        let fresh = Self::load_for(db, self.low_ram, self.ram_mb)?;
        *self.values.lock() = fresh.values.lock().clone();
        self.publish_listen();
        Ok(())
    }

    pub fn values(&self) -> Value {
        Value::Object(
            self.values
                .lock()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        )
    }

    pub fn defaults(&self) -> Value {
        Value::Object(
            DEFS.iter()
                .map(|(k, kind)| (k.to_string(), self.default_value(*kind)))
                .collect(),
        )
    }

    /// `{min, max}` for the integer settings only (00 §8.3, `docs/contract-fixtures/settings.get.json`): the UI reads nothing else.
    pub fn ranges(&self) -> Value {
        let mut m = Map::new();
        for (k, kind) in DEFS {
            if *k == THREADS_KEY {
                m.insert(
                    k.to_string(),
                    json!({ "min": 1, "max": self.threads_max() }),
                );
            } else if *k == MEMORY_KEY || *k == INDEX_RAM_KEY {
                m.insert(
                    k.to_string(),
                    json!({ "min": 0, "max": memory::ceiling_mb(self.ram_mb) }),
                );
            } else if let Kind::Int { min, max, .. } = self.effective(*kind) {
                m.insert(k.to_string(), json!({ "min": min, "max": max }));
            }
        }
        Value::Object(m)
    }

    /// Overrides the detected CPU count (tests, or a count reported by the platform).
    #[cfg(test)]
    pub fn with_cpus(mut self, cpus: u32) -> Self {
        self.cpus = cpus.max(1);
        self
    }

    fn threads_max(&self) -> i64 {
        if self.low_ram {
            1
        } else {
            (self.cpus as i64).clamp(1, 4)
        }
    }

    /// Largest index, in MB, that is read into RAM for listening (0 in the setting = automatic).
    pub fn index_ram_limit_mb(&self) -> u64 {
        memory::effective_mb(self.int(INDEX_RAM_KEY), self.ram_mb)
    }

    /// Compilation memory limit in MB, already clamped to this device (0 in the setting = automatic).
    pub fn memory_limit_mb(&self) -> u64 {
        memory::effective_mb(self.int(MEMORY_KEY), self.ram_mb)
    }

    /// `settings.get` payload.
    pub fn get_payload(&self) -> Value {
        json!({ "values": self.values(), "defaults": self.defaults(), "ranges": self.ranges() })
    }

    /// `settings.set`: all keys are validated first; nothing is stored if any is invalid.
    /// One transaction; then the live snapshot is swapped. Returns the full stored values.
    pub fn set(&self, db: &Db, patch: &Map<String, Value>) -> Result<Value> {
        let mut clamped = Vec::with_capacity(patch.len());
        for (k, v) in patch {
            clamped.push((k.clone(), self.normalize(k, v)?));
        }
        db.tx(|tx| {
            for (k, v) in &clamped {
                tx.execute(
                    "INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    [k.as_str(), v.to_string().as_str()],
                )?;
            }
            Ok(())
        })?;
        {
            let mut g = self.values.lock();
            for (k, v) in clamped {
                g.insert(k, v);
            }
        }
        self.publish_listen();
        Ok(self.values())
    }

    fn get(&self, key: &str) -> Value {
        self.values.lock().get(key).cloned().unwrap_or(Value::Null)
    }

    pub fn int(&self, key: &str) -> i64 {
        self.get(key).as_i64().unwrap_or(0)
    }

    pub fn bool(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or(false)
    }

    pub fn listen_shared(&self) -> Arc<Shared<ListenSettings>> {
        self.listen.clone()
    }

    fn publish_listen(&self) {
        let sens = self.get("listen.sensitivity");
        self.listen.set(
            ListenSettings {
                window_s: self.int("listen.window_s") as u32,
                pause_s: self.int("listen.pause_s") as u32,
                sensitivity: sens
                    .as_str()
                    .and_then(Sensitivity::parse)
                    .unwrap_or(Sensitivity::Balanced),
                custom: Custom {
                    eval_ms: self.int("listen.custom.eval_ms") as u32,
                    preset: Preset {
                        min_votes: self.int("listen.custom.min_votes") as u32,
                        ratio: self.int("listen.custom.ratio_x10") as f32 / 10.0,
                        min_span_ms: self.int("listen.custom.min_span_ms") as u32,
                        min_buckets: self.int("listen.custom.min_buckets") as u32,
                        confirmations: self.int("listen.custom.confirmations") as u32,
                    },
                },
                threads: self.int(THREADS_KEY) as u32,
                repeat_guard: self.bool("listen.repeat_guard"),
                repeat_min_gap_s: self.int("listen.repeat_min_gap_s") as u32,
                energy_gate: self.bool("listen.energy_gate"),
                auto_stop_min: self.int("listen.auto_stop_min") as u32,
                robust: self.bool("listen.robust"),
            }
            .clamped(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_db;

    fn patch(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn defaults_match_the_contract() {
        let (_d, db) = test_db();
        let s = SettingsStore::load(&db, false).unwrap();
        let v = s.values();
        assert_eq!(v["listen.window_s"], 10);
        assert_eq!(v["listen.pause_s"], 5);
        assert_eq!(v["listen.sensitivity"], "balanced");
        assert_eq!(v["listen.repeat_min_gap_s"], 15);
        assert_eq!(v["history.max_rows"], 5000);
        assert_eq!(v["ui.theme"], "system");
        assert_eq!(v["compile.auto_dup_scan"], true);
        assert_eq!(v["listen.robust"], false);
        assert_eq!(v["listen.mic_voice"], false);
        assert_eq!(v.as_object().unwrap().len(), 25);
        assert_eq!(v["memory.limit_mb"], 0, "automatic by default");
    }

    #[test]
    fn robust_reaches_the_listen_engine_and_survives_a_reload() {
        let (_d, db) = test_db();
        let s = SettingsStore::load(&db, false).unwrap();
        s.set(&db, &patch(json!({ "listen.robust": true })))
            .unwrap();
        assert!(s.listen_shared().get().robust);
        let again = SettingsStore::load(&db, false).unwrap();
        assert!(again.listen_shared().get().robust);
    }

    #[test]
    fn set_clamps_persists_and_updates_the_live_snapshot() {
        let (_d, db) = test_db();
        let s = SettingsStore::load(&db, false).unwrap();
        let out = s
            .set(
                &db,
                &patch(json!({"listen.window_s": 999, "listen.pause_s": -5, "ui.theme": "dark"})),
            )
            .unwrap();
        assert_eq!(out["listen.window_s"], 60);
        assert_eq!(out["listen.pause_s"], 0);
        assert_eq!(out["ui.theme"], "dark");
        let live = s.listen_shared().get();
        assert_eq!((live.window_s, live.pause_s), (60, 0));
        // survives a reload
        let again = SettingsStore::load(&db, false).unwrap();
        assert_eq!(again.values()["listen.window_s"], 60);
    }

    #[test]
    fn invalid_patch_changes_nothing() {
        let (_d, db) = test_db();
        let s = SettingsStore::load(&db, false).unwrap();
        for bad in [
            json!({"nope": 1}),
            json!({"listen.window_s": "ten"}),
            json!({"listen.sensitivity": "paranoid"}),
            json!({"listen.repeat_guard": 1}),
        ] {
            assert_eq!(
                s.set(&db, &patch(bad)).unwrap_err().code,
                ErrorCode::BadRequest
            );
        }
        let mixed = s.set(&db, &patch(json!({"listen.window_s": 20, "nope": 1})));
        assert!(mixed.is_err());
        assert_eq!(
            s.values()["listen.window_s"],
            10,
            "a partly invalid patch must not be applied"
        );
    }

    #[test]
    fn low_ram_caps_concurrency_in_ranges_and_values() {
        let (_d, db) = test_db();
        let s = SettingsStore::load(&db, true).unwrap();
        assert_eq!(s.ranges()["compile.concurrency"]["max"], 1);
        let out = s
            .set(&db, &patch(json!({"compile.concurrency": 4})))
            .unwrap();
        assert_eq!(out["compile.concurrency"], 1);
        let normal = SettingsStore::load(&db, false).unwrap();
        assert_eq!(normal.ranges()["compile.concurrency"]["max"], 4);
    }

    #[test]
    fn garbage_in_the_table_falls_back_to_defaults() {
        let (_d, db) = test_db();
        db.write(|c| {
            c.execute("INSERT INTO settings(key,value) VALUES ('listen.window_s','not json'),('stale.key','1'),('listen.pause_s','9999')", [])?;
            Ok(())
        })
        .unwrap();
        let s = SettingsStore::load(&db, false).unwrap();
        assert_eq!(s.values()["listen.window_s"], 10);
        assert_eq!(s.values()["listen.pause_s"], 600);
        assert!(s.values().get("stale.key").is_none());
    }

    #[test]
    fn payload_has_values_defaults_ranges() {
        let (_d, db) = test_db();
        let p = SettingsStore::load(&db, false).unwrap().get_payload();
        for k in ["values", "defaults", "ranges"] {
            assert!(p.get(k).is_some());
        }
    }

    #[test]
    fn memory_limit_is_clamped_to_the_device_and_zero_means_automatic() {
        let (_d, db) = test_db();
        let s = SettingsStore::load_for(&db, false, 4096).unwrap();
        assert_eq!(s.ranges()[MEMORY_KEY]["max"], 2048);
        assert_eq!(s.memory_limit_mb(), memory::auto_mb(4096));
        let out = s.set(&db, &patch(json!({ MEMORY_KEY: 9999 }))).unwrap();
        assert_eq!(out[MEMORY_KEY], 2048);
        assert_eq!(s.memory_limit_mb(), 2048);
        let out = s.set(&db, &patch(json!({ MEMORY_KEY: 0 }))).unwrap();
        assert_eq!(out[MEMORY_KEY], 0);
        assert_eq!(s.memory_limit_mb(), memory::auto_mb(4096));
        let small = SettingsStore::load_for(&db, false, 1024).unwrap();
        assert_eq!(small.ranges()[MEMORY_KEY]["max"], 512);
    }

    #[test]
    fn threads_are_bounded_by_the_cpu_count_and_low_ram() {
        let (_d, db) = test_db();
        let s = SettingsStore::load(&db, false).unwrap().with_cpus(2);
        assert_eq!(s.ranges()[THREADS_KEY]["max"], 2);
        let out = s.set(&db, &patch(json!({ THREADS_KEY: 4 }))).unwrap();
        assert_eq!(out[THREADS_KEY], 2);
        let many = SettingsStore::load(&db, false).unwrap().with_cpus(16);
        assert_eq!(many.ranges()[THREADS_KEY]["max"], 4);
        let low = SettingsStore::load(&db, true).unwrap().with_cpus(8);
        assert_eq!(low.ranges()[THREADS_KEY]["max"], 1);
    }

    #[test]
    fn custom_settings_reach_the_listen_engine_with_their_limits() {
        let (_d, db) = test_db();
        let s = SettingsStore::load(&db, false).unwrap();
        s.set(
            &db,
            &patch(json!({
                "listen.sensitivity": "custom",
                "listen.custom.eval_ms": 5,
                "listen.custom.ratio_x10": 35,
                "listen.custom.confirmations": 1,
            })),
        )
        .unwrap();
        let l = s.listen_shared().get();
        assert_eq!(l.sensitivity, Sensitivity::Custom);
        let (p, ms) = l.tuning();
        assert_eq!((ms, p.confirmations), (crate::params::EVAL_MS_MIN, 1));
        assert!((p.ratio - 3.5).abs() < 1e-6);
    }

    #[test]
    fn index_ram_limit_follows_the_device_like_the_compile_limit() {
        let (_d, db) = test_db();
        let s = SettingsStore::load_for(&db, false, 4096).unwrap();
        assert_eq!(s.ranges()[INDEX_RAM_KEY]["max"], 2048);
        assert_eq!(s.index_ram_limit_mb(), memory::auto_mb(4096));
        s.set(&db, &patch(json!({ INDEX_RAM_KEY: 99_999 })))
            .unwrap();
        assert_eq!(s.index_ram_limit_mb(), 2048);
        s.set(&db, &patch(json!({ INDEX_RAM_KEY: 0 }))).unwrap();
        assert_eq!(s.index_ram_limit_mb(), memory::auto_mb(4096));
    }
}
