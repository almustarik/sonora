//! The music library: finding files, reading tags, keeping artwork. Music files are only read.

pub mod artwork;
pub mod metadata;
mod moves;
mod remembered;
pub mod scanner;
pub mod text;
pub mod volumes;

pub use scanner::{ScanOutcome, ScanPhase, ScanProgress, ScanReport, Scanner};
