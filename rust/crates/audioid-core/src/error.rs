//! Error codes and the API error type (00 §8.5). 00 is the single source of truth.

use std::fmt;

use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    BadRequest,
    UnknownCmd,
    NotFound,
    NameExists,
    Busy,
    State,
    Permission,
    SourceMissing,
    SourceDenied,
    Io,
    IoTimeout,
    NotMp3,
    Corrupt,
    TooShort,
    TooLong,
    NoFeatures,
    StorageFull,
    Db,
    IndexCorrupt,
    IndexEmpty,
    PackIncompatible,
    PackCorrupt,
    MicUnavailable,
    NativePanic,
    Internal,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 25] = [
        Self::BadRequest,
        Self::UnknownCmd,
        Self::NotFound,
        Self::NameExists,
        Self::Busy,
        Self::State,
        Self::Permission,
        Self::SourceMissing,
        Self::SourceDenied,
        Self::Io,
        Self::IoTimeout,
        Self::NotMp3,
        Self::Corrupt,
        Self::TooShort,
        Self::TooLong,
        Self::NoFeatures,
        Self::StorageFull,
        Self::Db,
        Self::IndexCorrupt,
        Self::IndexEmpty,
        Self::PackIncompatible,
        Self::PackCorrupt,
        Self::MicUnavailable,
        Self::NativePanic,
        Self::Internal,
    ];

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadRequest => "E_BAD_REQUEST",
            Self::UnknownCmd => "E_UNKNOWN_CMD",
            Self::NotFound => "E_NOT_FOUND",
            Self::NameExists => "E_NAME_EXISTS",
            Self::Busy => "E_BUSY",
            Self::State => "E_STATE",
            Self::Permission => "E_PERMISSION",
            Self::SourceMissing => "E_SOURCE_MISSING",
            Self::SourceDenied => "E_SOURCE_DENIED",
            Self::Io => "E_IO",
            Self::IoTimeout => "E_IO_TIMEOUT",
            Self::NotMp3 => "E_NOT_MP3",
            Self::Corrupt => "E_CORRUPT",
            Self::TooShort => "E_TOO_SHORT",
            Self::TooLong => "E_TOO_LONG",
            Self::NoFeatures => "E_NO_FEATURES",
            Self::StorageFull => "E_STORAGE_FULL",
            Self::Db => "E_DB",
            Self::IndexCorrupt => "E_INDEX_CORRUPT",
            Self::IndexEmpty => "E_INDEX_EMPTY",
            Self::PackIncompatible => "E_PACK_INCOMPATIBLE",
            Self::PackCorrupt => "E_PACK_CORRUPT",
            Self::MicUnavailable => "E_MIC_UNAVAILABLE",
            Self::NativePanic => "E_NATIVE_PANIC",
            Self::Internal => "E_INTERNAL",
        }
    }

    /// `retryable` column of the table in 00 §8.5.
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::Busy
                | Self::Io
                | Self::IoTimeout
                | Self::StorageFull
                | Self::Db
                | Self::IndexCorrupt
                | Self::MicUnavailable
                | Self::NativePanic
                | Self::Internal
        )
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Warning codes (`system.warning`, `ListenState.degraded`).
pub mod warn {
    pub const MIC_SILENCED: &str = "W_MIC_SILENCED";
    pub const MIC_CLIPPING: &str = "W_MIC_CLIPPING";
    pub const THERMAL: &str = "W_THERMAL";
    pub const STORAGE_LOW: &str = "W_STORAGE_LOW";
    pub const NOTIF_DENIED: &str = "W_NOTIF_DENIED";
    pub const INDEX_STALE: &str = "W_INDEX_STALE";
    pub const BATTERY_OPT: &str = "W_BATTERY_OPT";
}

#[derive(Clone, Debug)]
pub struct ApiError {
    pub code: ErrorCode,
    /// English, for logs only. The UI shows text by `code`.
    pub message: String,
    pub retryable: bool,
    pub details: Value,
}

pub type Result<T> = std::result::Result<T, ApiError>;

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: code.retryable(),
            details: json!({}),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    /// The `error` object of the response envelope (00 §8.1).
    pub fn to_json(&self) -> Value {
        json!({
            "code": self.code.as_str(),
            "message": self.message,
            "retryable": self.retryable,
            "details": self.details,
        })
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

impl From<std::io::Error> for ApiError {
    /// Generic mapping for *writes and internal files*. Source-file opening
    /// (`E_SOURCE_MISSING` / `E_SOURCE_DENIED`) is mapped by the caller, who knows the context.
    fn from(e: std::io::Error) -> Self {
        const ENOSPC: i32 = 28;
        let code = if e.raw_os_error() == Some(ENOSPC) {
            ErrorCode::StorageFull
        } else if e.kind() == std::io::ErrorKind::TimedOut {
            ErrorCode::IoTimeout
        } else {
            ErrorCode::Io
        };
        Self::new(code, e.to_string())
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        let full = matches!(
            &e,
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DiskFull
        );
        let code = if full {
            ErrorCode::StorageFull
        } else {
            ErrorCode::Db
        };
        Self::new(code, e.to_string())
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        Self::new(ErrorCode::BadRequest, e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_match_contract() {
        assert_eq!(ErrorCode::StorageFull.as_str(), "E_STORAGE_FULL");
        assert!(ErrorCode::StorageFull.retryable());
        assert!(!ErrorCode::NotMp3.retryable());
        assert!(!ErrorCode::PackIncompatible.retryable());
    }

    #[test]
    fn every_code_roundtrips_through_its_string() {
        for c in ErrorCode::ALL {
            assert_eq!(ErrorCode::parse(c.as_str()), Some(c));
        }
        assert_eq!(ErrorCode::parse("E_NOPE"), None);
    }

    #[test]
    fn json_envelope_shape() {
        let v = ApiError::new(ErrorCode::State, "x")
            .with_details(json!({"reason": "slot_limit"}))
            .to_json();
        assert_eq!(v["code"], "E_STATE");
        assert_eq!(v["retryable"], false);
        assert_eq!(v["details"]["reason"], "slot_limit");
    }

    #[test]
    fn enospc_maps_to_storage_full() {
        let e: ApiError = std::io::Error::from_raw_os_error(28).into();
        assert_eq!(e.code, ErrorCode::StorageFull);
    }
}
