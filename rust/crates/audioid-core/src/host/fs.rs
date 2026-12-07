//! `FsHost`: `uri` is a file path. Used by the CLI and by tests; events can be captured.

use std::fs::File;
use std::io::ErrorKind;

use parking_lot::Mutex;

use super::{Host, HostError, UriKind};

#[derive(Default)]
pub struct FsHost {
    events: Mutex<Vec<String>>,
    capture: bool,
}

impl FsHost {
    /// `capture = true` keeps emitted events (tests); otherwise they are dropped.
    pub fn new(capture: bool) -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            capture,
        }
    }

    /// Drains the captured events as parsed JSON.
    pub fn take_events(&self) -> Vec<serde_json::Value> {
        std::mem::take(&mut *self.events.lock())
            .iter()
            .filter_map(|s| serde_json::from_str(s).ok())
            .collect()
    }
}

impl Host for FsHost {
    fn open_fd(&self, uri: &str, _kind: UriKind) -> Result<File, HostError> {
        File::open(uri).map_err(|e| match e.kind() {
            ErrorKind::NotFound => HostError::NotFound,
            ErrorKind::PermissionDenied => HostError::PermissionDenied,
            _ => HostError::Io(e.to_string()),
        })
    }

    fn emit(&self, json: &str) {
        if self.capture {
            let mut g = self.events.lock();
            if g.len() < 10_000 {
                g.push(json.to_string());
            }
        }
    }

    fn log(&self, level: log::Level, msg: &str) {
        log::log!(level, "{msg}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_maps_to_not_found() {
        let h = FsHost::new(false);
        assert!(matches!(
            h.open_fd("/definitely/not/here.mp3", UriKind::SafDoc),
            Err(HostError::NotFound)
        ));
    }

    #[test]
    fn events_are_captured_and_drained() {
        let h = FsHost::new(true);
        h.emit(r#"{"event":"x"}"#);
        h.emit("not json");
        let ev = h.take_events();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0]["event"], "x");
        assert!(h.take_events().is_empty());
    }

    #[test]
    fn borrowed_fd_is_duplicated_not_consumed() {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a");
        std::fs::write(&p, b"abc").unwrap();
        let original = File::open(&p).unwrap();
        let mut dup = super::super::fd::file_from_borrowed_fd(original.as_raw_fd()).unwrap();
        let mut s = String::new();
        dup.read_to_string(&mut s).unwrap();
        assert_eq!(s, "abc");
        drop(dup);
        assert!(
            original.metadata().is_ok(),
            "the original descriptor must stay open"
        );
        assert!(super::super::fd::file_from_borrowed_fd(-1).is_err());
    }
}
