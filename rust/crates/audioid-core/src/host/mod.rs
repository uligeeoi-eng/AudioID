//! The platform boundary (02 §13): everything the core needs from the OS goes through `Host`.
//! The Rust core never calls Android APIs.

pub mod fd;
pub mod fs;

use std::fs::File;

use crate::error::{ApiError, ErrorCode};

/// How a track's source is addressed (`tracks.uri_kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UriKind {
    SafDoc,
    SafTree,
    Staged,
    /// Imported from a pack: there is no source file.
    None,
}

impl UriKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SafDoc => "saf_doc",
            Self::SafTree => "saf_tree",
            Self::Staged => "staged",
            Self::None => "none",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "saf_doc" => Some(Self::SafDoc),
            "saf_tree" => Some(Self::SafTree),
            "staged" => Some(Self::Staged),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum HostError {
    NotFound,
    PermissionDenied,
    Io(String),
}

impl From<HostError> for ApiError {
    fn from(e: HostError) -> Self {
        match e {
            HostError::NotFound => ApiError::new(ErrorCode::SourceMissing, "source file not found"),
            HostError::PermissionDenied => {
                ApiError::new(ErrorCode::SourceDenied, "no access to the source file")
            }
            HostError::Io(m) => ApiError::new(ErrorCode::Io, m),
        }
    }
}

pub trait Host: Send + Sync {
    /// Android: JNI `openFd`; desktop: the file at `uri`. Ownership of the descriptor passes to the `File`.
    fn open_fd(&self, uri: &str, kind: UriKind) -> Result<File, HostError>;
    /// Delivers one event envelope (JSON) to the shell.
    fn emit(&self, json: &str);
    fn log(&self, level: log::Level, msg: &str);
}
