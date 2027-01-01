//! Playback. One engine thread decodes ahead into a lock-free ring; the device callback only
//! drains that ring. Everything the callback touches is in [`output`].

pub mod decoder;
pub mod engine;
pub mod output;
mod padding;
pub mod queue;
pub mod sound;

pub use engine::{Engine, EngineOptions, PlayerEvent, PlayerState, Status, TrackSource};
pub use queue::{QueueItem, Repeat};
pub use sound::{EvenVolume, Sound};
