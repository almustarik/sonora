//! Runs scans one at a time in the background and reports on them.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::*},
    },
    time::{Duration, Instant},
};

use serde::Serialize;
use sonora_core::{
    db::Db,
    library::{ScanProgress, ScanReport, Scanner},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use ts_rs::TS;

/// While a long scan runs, open lists are refreshed this often.
const REFRESH_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum ScanEvent {
    Progress { progress: ScanProgress },
    Finished { report: ScanReport },
    Failed { message: String },
}

pub struct Scans {
    queue: UnboundedSender<i64>,
    cancel: Arc<AtomicBool>,
    waiting: Arc<Mutex<Vec<i64>>>,
    pub scanner: Arc<Scanner>,
}

pub fn library_changed(app: &AppHandle) {
    let _ = app.emit("library-changed", ());
}

impl Scans {
    pub fn start(app: AppHandle, db: Db, artwork: PathBuf) -> Self {
        let scanner = Arc::new(Scanner::new(db, artwork));
        let cancel = Arc::new(AtomicBool::new(false));
        let waiting = Arc::new(Mutex::new(Vec::new()));
        let (queue, mut inbox) = unbounded_channel();
        let (worker, flag, pending) = (scanner.clone(), cancel.clone(), waiting.clone());
        tauri::async_runtime::spawn(async move {
            while let Some(folder) = inbox.recv().await {
                {
                    let mut pending = pending.lock().unwrap();
                    let before = pending.len();
                    pending.retain(|&id| id != folder);
                    if pending.len() == before {
                        continue; // Cancelled while it waited.
                    }
                    flag.store(false, Relaxed);
                }
                let (to, refreshed) = (app.clone(), Mutex::new(Instant::now()));
                let result = worker
                    .scan(folder, flag.clone(), move |progress| {
                        let _ = to.emit("scan", ScanEvent::Progress { progress });
                        let mut refreshed = refreshed.lock().unwrap();
                        if refreshed.elapsed() > REFRESH_EVERY {
                            *refreshed = Instant::now();
                            library_changed(&to);
                        }
                    })
                    .await;
                let event = match result {
                    Ok(report) => ScanEvent::Finished { report },
                    Err(error) => {
                        tracing::error!(%error, "scan failed");
                        ScanEvent::Failed {
                            message: error.to_string(),
                        }
                    }
                };
                let _ = app.emit("scan", event);
                library_changed(&app);
            }
        });
        Self {
            queue,
            cancel,
            waiting,
            scanner,
        }
    }

    pub fn request(&self, folder: i64) {
        let mut waiting = self.waiting.lock().unwrap();
        if !waiting.contains(&folder) {
            waiting.push(folder);
            let _ = self.queue.send(folder);
        }
    }

    pub fn cancel(&self) {
        let mut waiting = self.waiting.lock().unwrap();
        waiting.clear();
        self.cancel.store(true, Relaxed);
    }
}
