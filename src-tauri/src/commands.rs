//! Everything the interface can ask for. Each command is a thin wrapper over the core.

use std::path::Path;

use serde::{Deserialize, Serialize, Serializer};
use sonora_core::{
    audio::{
        PlayerState, QueueItem, Repeat, Sound,
        output::{self, OutputDevice},
    },
    db::{
        catalog::{
            Album, AlbumSort, Artist, Genre, LibraryCounts, ListSummary, SearchResults, Track,
            TrackQuery,
        },
        folders::Folder,
        personal::Playlist,
        safety::Recovery,
    },
};
use tauri::{AppHandle, Emitter, State};
use ts_rs::TS;

use crate::{AppState, faults, scans::library_changed};

/// A failure shown to the person using the app; details go to the log.
#[derive(Debug)]
pub struct CommandError(String);

impl<E: std::error::Error> From<E> for CommandError {
    fn from(error: E) -> Self {
        tracing::warn!(%error, "command failed");
        Self(error.to_string())
    }
}

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

type Reply<T = ()> = Result<T, CommandError>;
type App<'a> = State<'a, AppState>;

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppInfo {
    version: String,
    sqlite_version: String,
}

#[tauri::command]
pub async fn app_info(state: App<'_>) -> Reply<AppInfo> {
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        sqlite_version: state.db.sqlite_version().await?,
    })
}

/// What happened to the library at start-up, if anything. Answers once.
#[tauri::command]
pub fn take_recovery(state: App<'_>) -> Option<Recovery> {
    state.recovery.lock().unwrap().take()
}

/// True if Sonora ran into a problem in an earlier run. Answers once.
#[tauri::command]
pub fn take_faults(state: App<'_>) -> bool {
    faults::take_new(&state.logs)
}

/// Keeps a report of something that went wrong in the interface.
#[tauri::command]
pub fn report_fault(state: App<'_>, message: String) {
    let message: String = message.chars().take(8_000).collect();
    tracing::error!(%message, "the interface failed");
    faults::keep(&state.logs, &format!("interface: {message}"));
}

/// Opens the folder holding the logs and reports.
#[tauri::command]
pub fn show_logs(state: App<'_>) -> Reply {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(&state.logs)
        .spawn()?;
    Ok(())
}

// ---- Player

#[derive(Debug, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum PlayerAction {
    Toggle,
    Pause,
    Next,
    Previous,
    Seek { position_ms: u64 },
    Volume { volume: f32 },
    Shuffle { on: bool },
    Repeat { repeat: Repeat },
    JumpTo { uid: u64 },
    Remove { uid: u64 },
    Move { uid: u64, to: usize },
    ClearOthers,
}

#[derive(Debug, Clone, Copy, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum QueuePlace {
    Next,
    End,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QueueEntry {
    item: QueueItem,
    /// Absent when the track has since left the library.
    track: Option<Track>,
}

#[tauri::command]
pub fn player_state(state: App<'_>) -> PlayerState {
    state.engine.state()
}

#[tauri::command]
pub fn player_action(state: App<'_>, action: PlayerAction) {
    let engine = &state.engine;
    match action {
        PlayerAction::Toggle => engine.toggle(),
        PlayerAction::Pause => engine.pause(),
        PlayerAction::Next => engine.next(),
        PlayerAction::Previous => engine.previous(),
        PlayerAction::Seek { position_ms } => engine.seek(position_ms),
        PlayerAction::Volume { volume } => engine.set_volume(volume),
        PlayerAction::Shuffle { on } => engine.set_shuffle(on),
        PlayerAction::Repeat { repeat } => engine.set_repeat(repeat),
        PlayerAction::JumpTo { uid } => engine.jump_to(uid),
        PlayerAction::Remove { uid } => engine.remove(uid),
        PlayerAction::Move { uid, to } => engine.reorder(uid, to),
        PlayerAction::ClearOthers => engine.clear_others(),
    }
}

#[tauri::command]
pub async fn queue_page(state: App<'_>, offset: usize, limit: usize) -> Reply<Vec<QueueEntry>> {
    let queue = state.engine.queue();
    let items: Vec<QueueItem> = queue
        .iter()
        .skip(offset)
        .take(limit.min(500))
        .copied()
        .collect();
    let ids: Vec<i64> = items.iter().map(|i| i.track_id).collect();
    let tracks = state.db.tracks_by_id(&ids).await?;
    Ok(items
        .into_iter()
        .map(|item| QueueEntry {
            item,
            track: tracks.iter().find(|t| t.id == item.track_id).cloned(),
        })
        .collect())
}

/// Plays a whole list, from `start` or wherever shuffle likes.
#[tauri::command]
pub async fn play_list(state: App<'_>, query: TrackQuery, start: Option<usize>) -> Reply {
    let (ids, start) = state.db.playable_ids(&query, start).await?;
    state.engine.play_tracks(ids, start);
    Ok(())
}

#[tauri::command]
pub fn play_tracks(state: App<'_>, ids: Vec<i64>, start: Option<usize>) {
    state.engine.play_tracks(ids, start);
}

#[tauri::command]
pub fn sound(state: App<'_>) -> Sound {
    state.engine.sound()
}

#[tauri::command]
pub fn set_sound(state: App<'_>, sound: Sound) {
    state.engine.set_sound(sound);
}

fn enqueue(state: &AppState, ids: Vec<i64>, place: QueuePlace) {
    match place {
        QueuePlace::Next => state.engine.play_next(ids),
        QueuePlace::End => state.engine.append(ids),
    }
}

#[tauri::command]
pub async fn queue_list(state: App<'_>, query: TrackQuery, place: QueuePlace) -> Reply {
    let (ids, _) = state.db.playable_ids(&query, None).await?;
    enqueue(&state, ids, place);
    Ok(())
}

#[tauri::command]
pub fn queue_tracks(state: App<'_>, ids: Vec<i64>, place: QueuePlace) {
    enqueue(&state, ids, place);
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OutputChoice {
    devices: Vec<OutputDevice>,
    /// Absent means whatever Windows uses.
    chosen: Option<String>,
}

#[tauri::command]
pub async fn output_devices(state: App<'_>) -> Reply<OutputChoice> {
    let devices = tauri::async_runtime::spawn_blocking(output::output_devices).await?;
    let chosen = state
        .db
        .setting::<Option<String>>("output")
        .await?
        .flatten();
    Ok(OutputChoice { devices, chosen })
}

#[tauri::command]
pub async fn set_output_device(state: App<'_>, id: Option<String>) -> Reply {
    state.db.set_setting("output", &id).await?;
    state.engine.set_device(id);
    Ok(())
}

// ---- Folders

#[tauri::command]
pub async fn folders(state: App<'_>) -> Reply<Vec<Folder>> {
    Ok(state.db.folders().await?)
}

#[tauri::command]
pub async fn add_folder(app: AppHandle, state: App<'_>, path: String) -> Reply {
    let id = state.db.add_folder(Path::new(&path)).await?;
    library_changed(&app);
    state.scans.request(id);
    Ok(())
}

#[tauri::command]
pub async fn remove_folder(app: AppHandle, state: App<'_>, id: i64) -> Reply {
    state.scans.cancel();
    state.scans.scanner.forget_folder(id).await?;
    library_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn rescan(state: App<'_>) -> Reply {
    for folder in state.db.folders().await? {
        state.scans.request(folder.id);
    }
    Ok(())
}

#[tauri::command]
pub fn cancel_scan(state: App<'_>) {
    state.scans.cancel();
}

// ---- Library

#[tauri::command]
pub async fn library_counts(state: App<'_>) -> Reply<LibraryCounts> {
    Ok(state.db.counts().await?)
}

#[tauri::command]
pub async fn tracks(
    state: App<'_>,
    query: TrackQuery,
    offset: i64,
    limit: i64,
) -> Reply<Vec<Track>> {
    Ok(state.db.tracks(&query, offset, limit).await?)
}

#[tauri::command]
pub async fn track_summary(state: App<'_>, query: TrackQuery) -> Reply<ListSummary> {
    Ok(state.db.summary(&query).await?)
}

#[tauri::command]
pub async fn tracks_by_id(state: App<'_>, ids: Vec<i64>) -> Reply<Vec<Track>> {
    Ok(state.db.tracks_by_id(&ids).await?)
}

#[tauri::command]
pub async fn albums(
    state: App<'_>,
    sort: AlbumSort,
    descending: bool,
    offset: i64,
    limit: i64,
) -> Reply<Vec<Album>> {
    Ok(state.db.albums(sort, descending, offset, limit).await?)
}

#[tauri::command]
pub async fn album(state: App<'_>, id: i64) -> Reply<Option<Album>> {
    Ok(state.db.album(id).await?)
}

#[tauri::command]
pub async fn artists(state: App<'_>, offset: i64, limit: i64) -> Reply<Vec<Artist>> {
    Ok(state.db.artists(offset, limit).await?)
}

#[tauri::command]
pub async fn artist(state: App<'_>, id: i64) -> Reply<Option<Artist>> {
    Ok(state.db.artist(id).await?)
}

#[tauri::command]
pub async fn artist_albums(state: App<'_>, id: i64) -> Reply<Vec<Album>> {
    Ok(state.db.artist_albums(id).await?)
}

#[tauri::command]
pub async fn genres(state: App<'_>) -> Reply<Vec<Genre>> {
    Ok(state.db.genres().await?)
}

#[tauri::command]
pub async fn search(state: App<'_>, text: String) -> Reply<SearchResults> {
    Ok(state.db.search(&text).await?)
}

// ---- Playlists, favourites, history

fn playlists_changed(app: &AppHandle) {
    let _ = app.emit("playlists-changed", ());
}

#[tauri::command]
pub async fn playlists(state: App<'_>) -> Reply<Vec<Playlist>> {
    Ok(state.db.playlists().await?)
}

#[tauri::command]
pub async fn create_playlist(
    app: AppHandle,
    state: App<'_>,
    name: String,
    track_ids: Vec<i64>,
) -> Reply<i64> {
    let id = state.db.create_playlist(&name, &track_ids).await?;
    playlists_changed(&app);
    Ok(id)
}

#[tauri::command]
pub async fn rename_playlist(app: AppHandle, state: App<'_>, id: i64, name: String) -> Reply {
    state.db.rename_playlist(id, &name).await?;
    playlists_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn delete_playlist(app: AppHandle, state: App<'_>, id: i64) -> Reply {
    state.db.delete_playlist(id).await?;
    playlists_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn add_to_playlist(
    app: AppHandle,
    state: App<'_>,
    id: i64,
    track_ids: Vec<i64>,
) -> Reply {
    state.db.add_to_playlist(id, &track_ids).await?;
    playlists_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn remove_from_playlist(
    app: AppHandle,
    state: App<'_>,
    id: i64,
    entry_ids: Vec<i64>,
) -> Reply {
    state.db.remove_from_playlist(id, &entry_ids).await?;
    playlists_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn move_in_playlist(
    app: AppHandle,
    state: App<'_>,
    id: i64,
    entry_id: i64,
    to: usize,
) -> Reply {
    state.db.move_in_playlist(id, entry_id, to).await?;
    playlists_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn set_favourite(app: AppHandle, state: App<'_>, id: i64, favourite: bool) -> Reply {
    state.db.set_favourite(id, favourite).await?;
    let _ = app.emit("favourite-changed", (id, favourite));
    Ok(())
}

#[tauri::command]
pub async fn clear_history(app: AppHandle, state: App<'_>) -> Reply {
    state.db.clear_history().await?;
    let _ = app.emit("history-changed", ());
    Ok(())
}
