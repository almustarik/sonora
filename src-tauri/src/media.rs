//! Keyboard media keys, and the player Windows shows in its volume and lock screens.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

use sonora_core::{
    audio::{Engine, PlayerEvent, PlayerState, Status},
    db::Db,
    library::artwork::ArtworkStore,
};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};

/// How often Windows is told the position. It moves its own clock in between.
const POSITION_EVERY: Duration = Duration::from_secs(5);
const STEP_MS: u64 = 10_000;

/// Shown for music without a cover. Windows would otherwise keep the previous one.
const NO_COVER: &[u8] = include_bytes!("../icons/128x128@2x.png");

/// Passes player events on to [`start`]. They wait here until it runs.
pub fn channel_for_events() -> (Sender<PlayerEvent>, Receiver<PlayerEvent>) {
    channel()
}

pub struct Media {
    pub events: Receiver<PlayerEvent>,
    pub engine: Arc<Engine>,
    pub db: Db,
    pub data_dir: PathBuf,
}

/// `window` is the native handle of the main window.
pub fn start(media: Media, window: isize) {
    let spawned = std::thread::Builder::new()
        .name("sonora-media".into())
        .spawn(move || {
            // Playback works without this, so a failure is only noted.
            if let Err(error) = run(media, window) {
                tracing::warn!(%error, "media keys are not available");
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "media keys are not available");
    }
}

fn run(media: Media, window: isize) -> Result<(), souvlaki::Error> {
    let mut controls = MediaControls::new(PlatformConfig {
        display_name: "Sonora",
        dbus_name: "sonora",
        hwnd: Some(window as *mut std::ffi::c_void),
    })?;
    let engine = media.engine.clone();
    controls.attach(move |event| obey(&engine, event))?;

    let no_cover = media.data_dir.join("no-cover.png");
    if let Err(error) = std::fs::write(&no_cover, NO_COVER) {
        tracing::warn!(%error, "the stand-in cover was not written");
    }
    let mut shown = None;
    let mut told = Instant::now();
    show(
        &media,
        &mut controls,
        &no_cover,
        &mut shown,
        &media.engine.state(),
    );
    while let Ok(event) = media.events.recv() {
        match event {
            PlayerEvent::State { state } => {
                show(&media, &mut controls, &no_cover, &mut shown, &state);
                told = Instant::now();
            }
            PlayerEvent::Position { .. } if told.elapsed() >= POSITION_EVERY => {
                let state = media.engine.state();
                note(controls.set_playback(playback(&state)));
                told = Instant::now();
            }
            _ => {}
        }
    }
    Ok(())
}

fn obey(engine: &Engine, event: MediaControlEvent) {
    match event {
        MediaControlEvent::Play => engine.resume(),
        MediaControlEvent::Pause | MediaControlEvent::Stop => engine.pause(),
        MediaControlEvent::Toggle => engine.toggle(),
        MediaControlEvent::Next => engine.next(),
        MediaControlEvent::Previous => engine.previous(),
        MediaControlEvent::SetPosition(MediaPosition(to)) => engine.seek(to.as_millis() as u64),
        MediaControlEvent::Seek(direction) => {
            let at = engine.state().position_ms;
            engine.seek(match direction {
                SeekDirection::Forward => at + STEP_MS,
                SeekDirection::Backward => at.saturating_sub(STEP_MS),
            });
        }
        _ => {}
    }
}

/// Describes the track if it changed, then says whether it is playing.
fn show(
    media: &Media,
    controls: &mut MediaControls,
    no_cover: &std::path::Path,
    shown: &mut Option<(i64, u64)>,
    state: &PlayerState,
) {
    let wanted = state.current.map(|item| (item.track_id, state.duration_ms));
    if let Some((id, duration_ms)) = wanted
        && *shown != wanted
    {
        let tracks = tauri::async_runtime::block_on(media.db.tracks_by_id(&[id]));
        if let Some(track) = tracks.ok().and_then(|t| t.into_iter().next()) {
            let cover = track
                .artwork
                .and_then(|hash| ArtworkStore::file(&media.data_dir.join("artwork"), &hash, true))
                .filter(|path| path.exists())
                .unwrap_or_else(|| no_cover.to_owned());
            let cover = format!("file://{}", cover.display());
            let length = match duration_ms {
                0 => track.duration_ms.max(0) as u64,
                ms => ms,
            };
            let mut details = MediaMetadata {
                title: Some(&track.title),
                artist: Some(&track.artist),
                album: Some(&track.album),
                cover_url: Some(&cover),
                duration: Some(Duration::from_millis(length)),
            };
            if controls.set_metadata(details.clone()).is_err() {
                // The words still matter if the picture cannot be used.
                details.cover_url = None;
                note(controls.set_metadata(details));
            }
        }
    }
    *shown = wanted;
    note(controls.set_playback(playback(state)));
}

fn playback(state: &PlayerState) -> MediaPlayback {
    let progress = Some(MediaPosition(Duration::from_millis(state.position_ms)));
    match state.status {
        Status::Playing => MediaPlayback::Playing { progress },
        Status::Paused => MediaPlayback::Paused { progress },
        Status::Stopped => MediaPlayback::Stopped,
    }
}

fn note(result: Result<(), souvlaki::Error>) {
    if let Err(error) = result {
        tracing::debug!(%error, "Windows did not take the player's state");
    }
}
