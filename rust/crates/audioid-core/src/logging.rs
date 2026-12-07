//! Logging (02 §16): `log` facade → rotating file `logs/core.log` (1 MiB × 3, written by a
//! background thread through a bounded channel, so logging never blocks) and an optional forward
//! target (the JNI crate installs `android_logger` there). Levels: `info` in release, `trace`
//! only with `debug = true`. File names appear in logs at `debug` level only (callers' duty).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crossbeam_channel::{bounded, Sender};
use log::{LevelFilter, Log, Metadata, Record};

use crate::host::Host;

const MAX_FILE: u64 = 1024 * 1024;
const KEEP: usize = 3;
static INIT: OnceLock<()> = OnceLock::new();
static FORWARD: OnceLock<Box<dyn Log>> = OnceLock::new();

/// Installs a second logger that receives every record (call before `Engine::new`).
pub fn set_forward(logger: Box<dyn Log>) {
    let _ = FORWARD.set(logger);
}

struct CoreLogger {
    level: LevelFilter,
    tx: Sender<String>,
}

impl Log for CoreLogger {
    fn enabled(&self, m: &Metadata) -> bool {
        m.level() <= self.level
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        if let Some(f) = FORWARD.get() {
            f.log(r);
        }
        let ms = crate::events::now_ms();
        let _ = self.tx.try_send(format!(
            "{ms} {:<5} {}: {}\n",
            r.level(),
            r.target(),
            r.args()
        ));
    }

    fn flush(&self) {}
}

pub fn log_path(dir: &Path) -> PathBuf {
    dir.join("core.log")
}

fn rotate(dir: &Path) {
    let name = |i: usize| dir.join(format!("core.log.{i}"));
    let _ = std::fs::remove_file(name(KEEP));
    for i in (1..KEEP).rev() {
        let _ = std::fs::rename(name(i), name(i + 1));
    }
    let _ = std::fs::rename(log_path(dir), name(1));
}

fn writer(dir: PathBuf, rx: crossbeam_channel::Receiver<String>) {
    let open = |d: &Path| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path(d))
            .ok()
    };
    let mut file: Option<File> = open(&dir);
    let mut size = file
        .as_ref()
        .and_then(|f| f.metadata().ok())
        .map_or(0, |m| m.len());
    for line in rx.iter() {
        if size + line.len() as u64 > MAX_FILE {
            drop(file.take());
            rotate(&dir);
            file = open(&dir);
            size = 0;
        }
        if let Some(f) = file.as_mut() {
            if f.write_all(line.as_bytes()).is_ok() {
                size += line.len() as u64;
            }
        }
    }
}

/// Idempotent: the first call wins (tests create many engines in one process).
pub fn init(dir: &Path, level: &str, debug: bool, _host: Arc<dyn Host>) {
    INIT.get_or_init(|| {
        let mut lvl = match level {
            "error" => LevelFilter::Error,
            "warn" => LevelFilter::Warn,
            "debug" => LevelFilter::Debug,
            "trace" => LevelFilter::Trace,
            _ => LevelFilter::Info,
        };
        if !debug && lvl > LevelFilter::Info {
            lvl = LevelFilter::Info;
        }
        let (tx, rx) = bounded::<String>(2048);
        let dir = dir.to_path_buf();
        let spawned = std::thread::Builder::new()
            .name("audioid-log".into())
            .spawn(move || writer(dir, rx));
        if spawned.is_ok() && log::set_boxed_logger(Box::new(CoreLogger { level: lvl, tx })).is_ok()
        {
            log::set_max_level(lvl);
        }
    });
}

/// Concatenates the rotated log files (oldest first) into `out`. Returns the byte count.
pub fn export(dir: &Path, out: &mut impl Write) -> std::io::Result<u64> {
    let mut total = 0;
    let mut files: Vec<PathBuf> = (1..=KEEP)
        .rev()
        .map(|i| dir.join(format!("core.log.{i}")))
        .collect();
    files.push(log_path(dir));
    for f in files {
        if let Ok(mut src) = File::open(&f) {
            total += std::io::copy(&mut src, out)?;
        }
    }
    out.flush()?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_keeps_three_old_files() {
        let d = tempfile::tempdir().unwrap();
        for round in 0..5 {
            std::fs::write(log_path(d.path()), format!("round {round}")).unwrap();
            rotate(d.path());
        }
        let names: Vec<String> = (1..=4)
            .map(|i| d.path().join(format!("core.log.{i}")).exists().to_string())
            .collect();
        assert_eq!(names, vec!["true", "true", "true", "false"]);
        assert_eq!(
            std::fs::read_to_string(d.path().join("core.log.1")).unwrap(),
            "round 4"
        );
        assert_eq!(
            std::fs::read_to_string(d.path().join("core.log.3")).unwrap(),
            "round 2"
        );
    }

    #[test]
    fn export_concatenates_oldest_first() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("core.log.2"), "a").unwrap();
        std::fs::write(d.path().join("core.log.1"), "b").unwrap();
        std::fs::write(log_path(d.path()), "c").unwrap();
        let mut out = Vec::new();
        assert_eq!(export(d.path(), &mut out).unwrap(), 3);
        assert_eq!(out, b"abc");
    }
}
