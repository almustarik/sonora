mod commands;
mod faults;
mod media;
mod scans;
mod session;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use sonora_core::{
    audio::{Engine, PlayerEvent, TrackSource, output::DeviceOutput},
    db::{
        Db,
        safety::{self, BackUp, Recovery},
    },
    library::artwork::ArtworkStore,
};
use tauri::{Emitter, Manager, RunEvent, http};
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

pub struct AppState {
    pub db: Db,
    pub engine: Arc<Engine>,
    pub scans: scans::Scans,
    /// Told to the interface once.
    pub recovery: Mutex<Option<Recovery>>,
    pub logs: PathBuf,
    saver: Arc<session::Saver>,
}

/// `SONORA_DATA_DIR` lets tests and benchmarks run against a throwaway library.
fn data_dir(app: &tauri::App) -> tauri::Result<PathBuf> {
    match std::env::var_os("SONORA_DATA_DIR") {
        Some(dir) => Ok(dir.into()),
        None => app.path().app_local_data_dir(),
    }
}

fn start_logging(dir: &std::path::Path) -> tracing_appender::non_blocking::WorkerGuard {
    let file = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("sonora")
        .filename_suffix("log")
        .max_log_files(7)
        .build(dir)
        .expect("log folder is writable");
    let (writer, guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_from_env("SONORA_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,symphonia=warn,lofty=error"));
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_ansi(false).with_writer(writer))
        .try_init();
    guard
}

struct LibraryFiles {
    db: Db,
    runtime: tauri::async_runtime::RuntimeHandle,
}

impl TrackSource for LibraryFiles {
    fn locate(&self, track_id: i64) -> Result<PathBuf, String> {
        let path = self.runtime.block_on(self.db.track_path(track_id));
        path.map(PathBuf::from).map_err(|e| e.to_string())
    }
}

/// Says why the library cannot be opened, then ends. The interface cannot work without it.
fn cannot_open(library: &Path, error: &sonora_core::Error) -> ! {
    tracing::error!(%error, "the library could not be opened");
    let text = format!(
        "Sonora could not open your library, and has not changed it.\n\nCheck that the disk is not \
         full and that no other program is using the file, then start Sonora again.\n\n{}\n{error}",
        library.display()
    );
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                wide(&text).as_ptr(),
                wide("Sonora").as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
    std::process::exit(1)
}

/// Copies the library once a day, out of the way of start-up.
async fn keep_copies(db: Db, backups: PathBuf, app: tauri::AppHandle) {
    tokio::time::sleep(Duration::from_secs(30)).await;
    loop {
        match db.back_up(&backups, safety::BACK_UP_EVERY).await {
            Ok(BackUp::Made) => tracing::info!("library copied"),
            Ok(BackUp::NotDue) => {}
            Ok(BackUp::Damaged) => {
                tracing::error!("the library file is damaged");
                let message =
                    "Part of your library file is damaged. Restart Sonora and it will go \
                               back to the last good copy, if there is one."
                        .into();
                let _ = app.emit("player", PlayerEvent::Notice { message });
                return;
            }
            Err(error) => tracing::warn!(%error, "the library could not be copied"),
        }
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
    }
}

struct ArtworkDir(PathBuf);

/// Serves `http://artwork.localhost/<hash>/<s|l>` from the thumbnail cache.
fn serve_artwork(dir: Option<PathBuf>, path: String) -> http::Response<Vec<u8>> {
    let bytes = (|| {
        let (hash, size) = path.trim_start_matches('/').split_once('/')?;
        std::fs::read(ArtworkStore::file(&dir?, hash, size == "l")?).ok()
    })();
    let response = http::Response::builder();
    match bytes {
        Some(bytes) => response
            .header("Content-Type", "image/jpeg")
            .header("Cache-Control", "public, max-age=31536000, immutable")
            .body(bytes),
        None => response.status(404).body(Vec::new()),
    }
    .expect("the headers are valid")
}

pub fn run() {
    let mut builder = tauri::Builder::default();
    // A throwaway library runs beside the real one, and leaves its window position alone.
    if std::env::var_os("SONORA_DATA_DIR").is_none() {
        builder = builder
            .plugin(tauri_plugin_single_instance::init(|app, _, _| {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }))
            .plugin(tauri_plugin_window_state::Builder::default().build());
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("artwork", |context, request, responder| {
            let dir = context
                .app_handle()
                .try_state::<ArtworkDir>()
                .map(|d| d.0.clone());
            let path = request.uri().path().to_owned();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(serve_artwork(dir, path));
            });
        })
        .setup(|app| {
            let dir = data_dir(app)?;
            std::fs::create_dir_all(dir.join("logs"))?;
            let logs = dir.join("logs");
            app.manage(start_logging(&logs));
            faults::watch(logs.clone());
            app.manage(ArtworkDir(dir.join("artwork")));
            let handle = app.handle().clone();

            let (library, backups) = (dir.join("library.db"), dir.join("backups"));
            let (db, recovery) = tauri::async_runtime::block_on(safety::open(&library, &backups))
                .unwrap_or_else(|error| cannot_open(&library, &error));
            let options = tauri::async_runtime::block_on(session::options(&db));
            let (media_events, for_media) = media::channel_for_events();
            let (events_app, events_db) = (handle.clone(), db.clone());
            let engine = Arc::new(Engine::spawn(
                options,
                Box::new(DeviceOutput),
                Box::new(LibraryFiles {
                    db: db.clone(),
                    runtime: tauri::async_runtime::handle(),
                }),
                Box::new(move |event| {
                    if let PlayerEvent::Played { track_id } = event {
                        let (app, db) = (events_app.clone(), events_db.clone());
                        tauri::async_runtime::spawn(async move {
                            match db.record_play(track_id).await {
                                Ok(()) => drop(app.emit("history-changed", ())),
                                Err(error) => tracing::warn!(%error, "play not recorded"),
                            }
                        });
                    }
                    let _ = media_events.send(event.clone());
                    let _ = events_app.emit("player", event);
                }),
            ));
            tauri::async_runtime::spawn(keep_copies(db.clone(), backups, handle.clone()));
            let scans = scans::Scans::start(handle, db.clone(), dir.join("artwork"));
            let saver = Arc::new(session::Saver::new(db.clone(), engine.clone()));
            tauri::async_runtime::block_on(session::restore(&db, &engine));
            engine.warm_up();
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                let media = media::Media {
                    events: for_media,
                    engine: engine.clone(),
                    db: db.clone(),
                    data_dir: dir.clone(),
                };
                media::start(media, window.hwnd()?.0 as isize);
            }
            tauri::async_runtime::spawn(saver.clone().run());
            tracing::info!(version = env!("CARGO_PKG_VERSION"), "started");
            app.manage(AppState {
                db,
                engine,
                scans,
                recovery: Mutex::new(recovery),
                logs,
                saver,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::take_recovery,
            commands::take_faults,
            commands::report_fault,
            commands::show_logs,
            commands::player_state,
            commands::queue_page,
            commands::play_list,
            commands::play_tracks,
            commands::queue_list,
            commands::queue_tracks,
            commands::player_action,
            commands::sound,
            commands::set_sound,
            commands::output_devices,
            commands::set_output_device,
            commands::folders,
            commands::add_folder,
            commands::remove_folder,
            commands::rescan,
            commands::cancel_scan,
            commands::library_counts,
            commands::tracks,
            commands::track_summary,
            commands::tracks_by_id,
            commands::albums,
            commands::album,
            commands::artists,
            commands::artist,
            commands::artist_albums,
            commands::genres,
            commands::search,
            commands::playlists,
            commands::create_playlist,
            commands::rename_playlist,
            commands::delete_playlist,
            commands::add_to_playlist,
            commands::remove_from_playlist,
            commands::move_in_playlist,
            commands::set_favourite,
            commands::clear_history,
        ])
        .build(tauri::generate_context!())
        .expect("Sonora could not start")
        .run(|app, event| {
            if let RunEvent::Exit = event
                && let Some(state) = app.try_state::<AppState>()
            {
                state.engine.pause();
                tauri::async_runtime::block_on(async {
                    if let Err(error) = state.saver.save().await {
                        tracing::warn!(%error, "could not save the session");
                    }
                    state.db.close().await;
                });
            }
        });
}
