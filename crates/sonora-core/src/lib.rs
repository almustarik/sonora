//! Sonora's core: playback, library and storage, with no dependency on the desktop shell.

pub mod audio;
pub mod db;
pub mod error;
pub mod library;

pub use error::{Error, Result};

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
