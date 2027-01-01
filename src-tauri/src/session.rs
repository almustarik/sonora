//! Remembers the player between runs: volume, modes, output, queue and position.

use std::{sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use sonora_core::{
    Result,
    audio::{Engine, EngineOptions, Repeat, Sound},
    db::Db,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Modes {
    volume: f32,
    shuffle: bool,
    repeat: Repeat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Place {
    index: usize,
    position_ms: u64,
}

const SAVE_EVERY: Duration = Duration::from_secs(5);

pub async fn options(db: &Db) -> EngineOptions {
    let mut options = EngineOptions {
        device: db.setting("output").await.ok().flatten().flatten(),
        ..Default::default()
    };
    if let Ok(Some(modes)) = db.setting::<Modes>("player.modes").await {
        options.volume = modes.volume;
        options.shuffle = modes.shuffle;
        options.repeat = modes.repeat;
    }
    if let Ok(Some(sound)) = db.setting("player.sound").await {
        options.sound = sound;
    }
    options
}

pub async fn restore(db: &Db, engine: &Engine) {
    let queue = db
        .setting::<Vec<i64>>("player.queue")
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let place = db.setting::<Place>("player.place").await.ok().flatten();
    if let (false, Some(place)) = (queue.is_empty(), place) {
        engine.restore(queue, place.index, place.position_ms);
    }
}

#[derive(Default)]
struct Saved {
    modes: Option<Modes>,
    queue: Option<u32>,
    place: Option<Place>,
    sound: Option<Sound>,
}

/// Saves what changed since last time.
pub struct Saver {
    db: Db,
    engine: Arc<Engine>,
    saved: tokio::sync::Mutex<Saved>,
}

impl Saver {
    pub fn new(db: Db, engine: Arc<Engine>) -> Self {
        Self {
            db,
            engine,
            saved: tokio::sync::Mutex::default(),
        }
    }

    pub async fn save(&self) -> Result<()> {
        let mut saved = self.saved.lock().await;
        let state = self.engine.state();
        let modes = Modes {
            volume: state.volume,
            shuffle: state.shuffle,
            repeat: state.repeat,
        };
        if saved.modes.as_ref() != Some(&modes) {
            self.db.set_setting("player.modes", &modes).await?;
            saved.modes = Some(modes);
        }
        if saved.queue != Some(state.queue_revision) {
            let ids: Vec<i64> = self.engine.queue().iter().map(|i| i.track_id).collect();
            self.db.set_setting("player.queue", &ids).await?;
            saved.queue = Some(state.queue_revision);
        }
        let place = Place {
            index: state.queue_index.unwrap_or(0),
            position_ms: state.position_ms,
        };
        if saved.place.as_ref() != Some(&place) {
            self.db.set_setting("player.place", &place).await?;
            saved.place = Some(place);
        }
        let sound = self.engine.sound();
        if saved.sound != Some(sound) {
            self.db.set_setting("player.sound", &sound).await?;
            saved.sound = Some(sound);
        }
        Ok(())
    }

    pub async fn run(self: Arc<Self>) {
        let mut every = tokio::time::interval(SAVE_EVERY);
        loop {
            every.tick().await;
            if let Err(error) = self.save().await {
                tracing::warn!(%error, "could not save the session");
            }
        }
    }
}
