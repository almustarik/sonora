//! Brings the database in line with a folder on disk.
//!
//! Three stages run at once: one walk, a few tag readers, and a single writer that commits in
//! batches. Files whose size and time are unchanged are not opened at all.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::*},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

use serde::Serialize;
use sqlx::{Row, Sqlite, Transaction};
use ts_rs::TS;

use super::{
    artwork::{Artwork, ArtworkStore},
    metadata::{self, Metadata},
    moves::{FileMark, pair},
    remembered,
    text::{match_key, sort_key},
    volumes::volume_of,
};
use crate::{Error, Result, db::Db, now_ms};

const BATCH: usize = 250;
const PROGRESS_EVERY: Duration = Duration::from_millis(150);
/// Enough to keep a disk busy without starving playback.
const MAX_READERS: usize = 4;
pub const VARIOUS_ARTISTS: &str = "Various Artists";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ScanPhase {
    Finding,
    Reading,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScanProgress {
    pub folder_id: i64,
    pub phase: ScanPhase,
    pub done: usize,
    /// Zero while still finding files.
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ScanOutcome {
    Complete,
    Cancelled,
    /// The folder could not be reached; its tracks are kept and marked offline.
    Offline,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScanReport {
    pub folder_id: i64,
    pub outcome: ScanOutcome,
    /// Music files found on disk.
    pub seen: usize,
    pub added: usize,
    pub updated: usize,
    /// Known files found under another name or in another place.
    pub moved: usize,
    pub missing: usize,
    /// Files whose tags could not be read. They are still in the library.
    pub failed: usize,
}

struct Known {
    id: i64,
    size: i64,
    modified: i64,
    status: i64,
}

struct Found {
    path: PathBuf,
    text: String,
    size: i64,
    modified: i64,
    /// Set when the file is already in the library but has changed.
    id: Option<i64>,
    moved: bool,
}

impl Found {
    fn mark(&self) -> FileMark {
        FileMark {
            key: path_key(&self.text),
            size: self.size,
            modified: self.modified,
        }
    }
}

struct Parsed {
    file: Found,
    meta: Metadata,
    artwork: Option<Artwork>,
}

#[derive(Default)]
struct Walk {
    files: Vec<Found>,
    /// Folders that could not be listed. Nothing below them is known to be gone.
    unreadable: Vec<String>,
}

pub struct Scanner {
    /// Held while scanning or removing, so a folder is never removed under a running scan.
    busy: tokio::sync::Mutex<()>,
    db: Db,
    artwork_dir: PathBuf,
}

/// Windows paths ignore case, and so does the database's path column for ASCII.
fn path_key(path: &str) -> String {
    path.to_lowercase()
}

impl Scanner {
    pub fn new(db: Db, artwork_dir: PathBuf) -> Self {
        Self {
            busy: tokio::sync::Mutex::default(),
            db,
            artwork_dir,
        }
    }

    pub async fn scan(
        &self,
        folder_id: i64,
        cancel: Arc<AtomicBool>,
        progress: impl Fn(ScanProgress) + Send + Sync + 'static,
    ) -> Result<ScanReport> {
        let _busy = self.busy.lock().await;
        let started = now_ms();
        let root: String = sqlx::query_scalar("SELECT path FROM folders WHERE id = ?")
            .bind(folder_id)
            .fetch_optional(&self.db.read)
            .await?
            .ok_or_else(|| Error::Invalid("That folder is no longer in the library.".into()))?;
        let job = sqlx::query("INSERT INTO scan_jobs(folder_id, started_at) VALUES (?, ?)")
            .bind(folder_id)
            .bind(started)
            .execute(&self.db.write)
            .await?
            .last_insert_rowid();

        let report = self
            .run(folder_id, PathBuf::from(root), cancel, Arc::new(progress))
            .await;
        let (outcome, counts) = match &report {
            Ok(r) => (format!("{:?}", r.outcome).to_lowercase(), Some(r)),
            Err(_) => ("failed".into(), None),
        };
        let count = |f: fn(&ScanReport) -> usize| counts.map_or(0, |r| f(r) as i64);
        sqlx::query(
            "UPDATE scan_jobs SET finished_at = ?, outcome = ?, seen = ?, added = ?, updated = ?,
             missing = ?, failed = ? WHERE id = ?",
        )
        .bind(now_ms())
        .bind(outcome)
        .bind(count(|r| r.seen))
        .bind(count(|r| r.added))
        .bind(count(|r| r.updated))
        .bind(count(|r| r.missing))
        .bind(count(|r| r.failed))
        .bind(job)
        .execute(&self.db.write)
        .await?;
        if let Ok(report) = &report {
            tracing::info!(?report, ms = now_ms() - started, "scan finished");
        }
        report
    }

    async fn run(
        &self,
        folder_id: i64,
        root: PathBuf,
        cancel: Arc<AtomicBool>,
        progress: Arc<dyn Fn(ScanProgress) + Send + Sync>,
    ) -> Result<ScanReport> {
        let mut report = ScanReport {
            folder_id,
            outcome: ScanOutcome::Complete,
            seen: 0,
            added: 0,
            updated: 0,
            moved: 0,
            missing: 0,
            failed: 0,
        };
        if !reachable(&root).await {
            self.mark_offline(folder_id).await?;
            report.outcome = ScanOutcome::Offline;
            return Ok(report);
        }
        self.note_volume(folder_id, &root).await?;

        let mut known = self.known(folder_id).await?;
        let walk = {
            let (root, cancel, progress) = (root.clone(), cancel.clone(), progress.clone());
            blocking(move || walk(&root, folder_id, &cancel, &*progress)).await?
        };
        if cancel.load(Relaxed) {
            report.outcome = ScanOutcome::Cancelled;
            return Ok(report);
        }
        report.seen = walk.files.len();

        let mut back = Vec::new();
        let mut changed = Vec::new();
        for file in walk.files {
            let key = path_key(&file.text);
            match known.get(&key) {
                Some(k) if k.size == file.size && k.modified == file.modified => {
                    if k.status != 0 {
                        back.push(k.id);
                    }
                    known.remove(&key);
                }
                _ => changed.push(file),
            }
        }
        self.set_status(&back, 0).await?;
        self.follow_moves(folder_id, &mut changed, &mut known, &walk.unreadable)
            .await?;
        for file in changed.iter_mut().filter(|f| !f.moved) {
            file.id = known.remove(&path_key(&file.text)).map(|k| k.id);
        }
        let wrote = !changed.is_empty();
        self.read_and_write(folder_id, changed, &cancel, &progress, &mut report)
            .await?;
        if wrote {
            remembered::give_back(&self.db, folder_id).await?;
            self.tidy().await?;
        }
        if cancel.load(Relaxed) {
            report.outcome = ScanOutcome::Cancelled;
            return Ok(report);
        }

        // If the drive was pulled during the scan, absent files prove nothing.
        if !reachable(&root).await {
            self.mark_offline(folder_id).await?;
            report.outcome = ScanOutcome::Offline;
            return Ok(report);
        }
        let gone: Vec<i64> = known
            .iter()
            .filter(|(path, k)| {
                k.status != 1
                    && !walk
                        .unreadable
                        .iter()
                        .any(|dir| path.starts_with(dir.as_str()))
            })
            .map(|(_, k)| k.id)
            .collect();
        self.set_status(&gone, 1).await?;
        report.missing = gone.len();
        sqlx::query("UPDATE folders SET online = 1, last_scanned_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(folder_id)
            .execute(&self.db.write)
            .await?;
        Ok(report)
    }

    /// Points tracks whose files were moved or renamed at where those files are now.
    async fn follow_moves(
        &self,
        folder_id: i64,
        files: &mut [Found],
        known: &mut HashMap<String, Known>,
        unreadable: &[String],
    ) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        let found: Vec<FileMark> = files.iter().map(Found::mark).collect();
        let mut gone: Vec<(i64, FileMark)> = known
            .iter()
            .filter(|(path, _)| !unreadable.iter().any(|dir| path.starts_with(dir.as_str())))
            .map(|(path, k)| {
                let mark = FileMark {
                    key: path.clone(),
                    size: k.size,
                    modified: k.modified,
                };
                (k.id, mark)
            })
            .collect();
        gone.extend(self.gone_elsewhere(folder_id, &found).await?);
        gone.sort_by_key(|(id, _)| *id);
        let marks: Vec<FileMark> = gone.iter().map(|(_, mark)| mark.clone()).collect();
        let mut matches = pair(&found, &marks);

        // A path still held by a track that is not itself moving is an edited file, not a move.
        loop {
            let leaving: HashSet<i64> = matches.iter().flatten().map(|&g| gone[g].0).collect();
            let mut settled = true;
            for (n, m) in matches.iter_mut().enumerate() {
                let held = known.get(&found[n].key);
                if m.is_some() && held.is_some_and(|k| !leaving.contains(&k.id)) {
                    *m = None;
                    settled = false;
                }
            }
            if settled {
                break;
            }
        }

        let moves: Vec<(usize, usize)> = matches
            .iter()
            .enumerate()
            .filter_map(|(n, m)| m.map(|g| (n, g)))
            .collect();
        if moves.is_empty() {
            return Ok(());
        }
        let mut tx = self.db.write.begin().await?;
        // Two files may have swapped names, so every path is let go before any is taken.
        for &(_, g) in &moves {
            sqlx::query("UPDATE tracks SET path = '?moving:' || id WHERE id = ?")
                .bind(gone[g].0)
                .execute(&mut *tx)
                .await?;
        }
        for &(n, g) in &moves {
            sqlx::query(
                "UPDATE tracks SET path = ?, folder_id = ?, modified_ms = ?, status = 0
                 WHERE id = ?",
            )
            .bind(&files[n].text)
            .bind(folder_id)
            .bind(files[n].modified)
            .bind(gone[g].0)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        for (n, g) in moves {
            files[n].id = Some(gone[g].0);
            files[n].moved = true;
            known.remove(&gone[g].1.key);
        }
        Ok(())
    }

    /// Tracks from other folders that could be these files and are no longer where they were.
    async fn gone_elsewhere(
        &self,
        folder_id: i64,
        found: &[FileMark],
    ) -> Result<Vec<(i64, FileMark)>> {
        let sizes: HashSet<i64> = found.iter().map(|f| f.size).collect();
        let sizes: Vec<i64> = sizes.into_iter().collect();
        let rows = sqlx::query(
            "SELECT t.id, t.path, t.file_size, t.modified_ms, f.path FROM tracks t
             JOIN folders f ON f.id = t.folder_id
             WHERE t.folder_id <> ? AND t.status <> 2
             AND t.file_size IN (SELECT value FROM json_each(?))",
        )
        .bind(folder_id)
        .bind(serde_json::to_string(&sizes)?)
        .fetch_all(&self.db.read)
        .await?;
        let rows: Vec<(i64, String, i64, i64, String)> = rows
            .into_iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
            .collect();
        blocking(move || {
            // On a drive that is away, an absent file proves nothing.
            let mut roots: HashMap<String, bool> = HashMap::new();
            rows.into_iter()
                .filter(|(_, path, _, _, root)| {
                    let absent = std::fs::metadata(path)
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
                    absent
                        && *roots
                            .entry(root.clone())
                            .or_insert_with(|| std::fs::read_dir(root).is_ok())
                })
                .map(|(id, path, size, modified, _)| {
                    let key = path_key(&path);
                    (
                        id,
                        FileMark {
                            key,
                            size,
                            modified,
                        },
                    )
                })
                .collect()
        })
        .await
    }

    async fn known(&self, folder_id: i64) -> Result<HashMap<String, Known>> {
        let rows = sqlx::query(
            "SELECT id, path, file_size, modified_ms, status FROM tracks WHERE folder_id = ?",
        )
        .bind(folder_id)
        .fetch_all(&self.db.read)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let path: String = r.get(1);
                let known = Known {
                    id: r.get(0),
                    size: r.get(2),
                    modified: r.get(3),
                    status: r.get(4),
                };
                (path_key(&path), known)
            })
            .collect())
    }

    async fn note_volume(&self, folder_id: i64, root: &Path) -> Result<()> {
        let root = root.to_owned();
        let Some(volume) = blocking(move || volume_of(&root)).await? else {
            return Ok(());
        };
        sqlx::query(
            "INSERT INTO storage_volumes(serial, label, last_root, last_seen) VALUES (?, ?, ?, ?)
             ON CONFLICT(serial) DO UPDATE SET label = excluded.label,
             last_root = excluded.last_root, last_seen = excluded.last_seen",
        )
        .bind(&volume.serial)
        .bind(&volume.label)
        .bind(&volume.root)
        .bind(now_ms())
        .execute(&self.db.write)
        .await?;
        sqlx::query(
            "UPDATE folders SET volume_id = (SELECT id FROM storage_volumes WHERE serial = ?)
             WHERE id = ?",
        )
        .bind(&volume.serial)
        .bind(folder_id)
        .execute(&self.db.write)
        .await?;
        Ok(())
    }

    async fn mark_offline(&self, folder_id: i64) -> Result<()> {
        let mut tx = self.db.write.begin().await?;
        sqlx::query("UPDATE folders SET online = 0 WHERE id = ?")
            .bind(folder_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE tracks SET status = 2 WHERE folder_id = ? AND status = 0")
            .bind(folder_id)
            .execute(&mut *tx)
            .await?;
        Ok(tx.commit().await?)
    }

    async fn set_status(&self, ids: &[i64], status: i64) -> Result<()> {
        for part in ids.chunks(2_000) {
            sqlx::query(
                "UPDATE tracks SET status = ? WHERE id IN (SELECT value FROM json_each(?))",
            )
            .bind(status)
            .bind(serde_json::to_string(part)?)
            .execute(&self.db.write)
            .await?;
        }
        Ok(())
    }

    async fn read_and_write(
        &self,
        folder_id: i64,
        files: Vec<Found>,
        cancel: &Arc<AtomicBool>,
        progress: &Arc<dyn Fn(ScanProgress) + Send + Sync>,
        report: &mut ScanReport,
    ) -> Result<()> {
        let total = files.len();
        if total == 0 {
            return Ok(());
        }
        let readers = std::thread::available_parallelism()
            .map_or(2, |n| n.get() / 2)
            .clamp(1, MAX_READERS);
        let (send, mut parsed) = tokio::sync::mpsc::channel::<Parsed>(BATCH);
        let files = Arc::new(Mutex::new(files.into_iter()));
        let artwork = Arc::new(ArtworkStore::new(self.artwork_dir.clone()));
        for _ in 0..readers {
            let (send, files, artwork, cancel) =
                (send.clone(), files.clone(), artwork.clone(), cancel.clone());
            tokio::task::spawn_blocking(move || {
                while !cancel.load(Relaxed) {
                    let Some(file) = files.lock().unwrap().next() else {
                        break;
                    };
                    let mut meta = metadata::read(&file.path);
                    let artwork = meta
                        .picture
                        .take()
                        .and_then(|data| artwork.store(&data))
                        .or_else(|| artwork.beside(&file.path));
                    if send
                        .blocking_send(Parsed {
                            file,
                            meta,
                            artwork,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        drop(send);

        let mut writer = Writer {
            folder_id,
            now: now_ms(),
            next_id: remembered::next_track_id(&self.db).await?,
            ..Default::default()
        };
        let mut batch = Vec::with_capacity(BATCH);
        let (mut done, mut told) = (0, Instant::now());
        let tell = |done| {
            progress(ScanProgress {
                folder_id,
                phase: ScanPhase::Reading,
                done,
                total,
            });
        };
        tell(0);
        while parsed.recv_many(&mut batch, BATCH).await > 0 {
            done += batch.len();
            let mut tx = self.db.write.begin().await?;
            for item in batch.drain(..) {
                report.failed += usize::from(item.meta.problem.is_some());
                if item.file.moved {
                    report.moved += 1
                } else if item.file.id.is_some() {
                    report.updated += 1
                } else {
                    report.added += 1
                }
                writer.save(&mut tx, item).await?;
            }
            tx.commit().await?;
            if told.elapsed() >= PROGRESS_EVERY {
                told = Instant::now();
                tell(done);
            }
        }
        tell(done);
        Ok(())
    }

    /// Settles albums once all their tracks are known, and drops names nothing uses.
    async fn tidy(&self) -> Result<()> {
        let mut tx = self.db.write.begin().await?;
        // Albums with no album artist tag and more than one performer are compilations.
        sqlx::query(
            "INSERT INTO artists(name, name_key, sort_key) SELECT ?1, ?2, ?3 WHERE EXISTS (
                 SELECT 1 FROM albums a WHERE a.group_key LIKE '%' || char(31) || 'dir:%' AND
                 (SELECT COUNT(DISTINCT artist_id) FROM tracks t WHERE t.album_id = a.id) > 1)
             ON CONFLICT(name_key) DO NOTHING",
        )
        .bind(VARIOUS_ARTISTS)
        .bind(match_key(VARIOUS_ARTISTS))
        .bind(sort_key(VARIOUS_ARTISTS))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE albums SET artist_id = CASE
                 WHEN (SELECT COUNT(DISTINCT artist_id) FROM tracks t WHERE t.album_id = albums.id) > 1
                 THEN (SELECT id FROM artists WHERE name_key = ?)
                 ELSE (SELECT artist_id FROM tracks t WHERE t.album_id = albums.id LIMIT 1) END
             WHERE group_key LIKE '%' || char(31) || 'dir:%'",
        )
        .bind(match_key(VARIOUS_ARTISTS))
        .execute(&mut *tx)
        .await?;
        for statement in [
            "UPDATE albums SET
                 year = (SELECT MAX(year) FROM tracks t WHERE t.album_id = albums.id),
                 artwork_hash = (SELECT artwork_hash FROM tracks t WHERE t.album_id = albums.id
                     AND artwork_hash IS NOT NULL ORDER BY disc_no, track_no LIMIT 1)",
            "DELETE FROM albums WHERE id NOT IN
                 (SELECT album_id FROM tracks WHERE album_id IS NOT NULL)",
            "DELETE FROM artists WHERE id NOT IN
                 (SELECT artist_id FROM tracks WHERE artist_id IS NOT NULL
                  UNION SELECT artist_id FROM albums WHERE artist_id IS NOT NULL)",
            "DELETE FROM genres WHERE id NOT IN (SELECT genre_id FROM track_genres)",
        ] {
            sqlx::query(statement).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        sqlx::query("PRAGMA optimize")
            .execute(&self.db.write)
            .await?;
        Ok(())
    }

    /// Removes a folder's tracks from the library. The files are not touched, and favourites,
    /// plays and playlist places return if the music is added again.
    pub async fn forget_folder(&self, folder_id: i64) -> Result<()> {
        let _busy = self.busy.lock().await;
        let mut tx = self.db.write.begin().await?;
        remembered::remember(&mut tx, folder_id).await?;
        sqlx::query("DELETE FROM folders WHERE id = ?")
            .bind(folder_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.tidy().await
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Error::Invalid(format!("The scan stopped unexpectedly: {e}")))
}

async fn reachable(root: &Path) -> bool {
    let root = root.to_owned();
    blocking(move || std::fs::read_dir(root).is_ok())
        .await
        .unwrap_or(false)
}

fn walk(
    root: &Path,
    folder_id: i64,
    cancel: &AtomicBool,
    progress: &(dyn Fn(ScanProgress) + Send + Sync),
) -> Walk {
    let mut result = Walk::default();
    let mut told = Instant::now();
    let found = AtomicUsize::new(0);
    for entry in walkdir::WalkDir::new(root).follow_links(false) {
        if cancel.load(Relaxed) {
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(%error, "part of the folder could not be read");
                if let Some(path) = error.path() {
                    result.unreadable.push(path_key(&path.to_string_lossy()));
                }
                continue;
            }
        };
        if !entry.file_type().is_file() || !metadata::is_music(entry.path()) {
            continue;
        }
        let Some(text) = entry.path().to_str().map(str::to_owned) else {
            tracing::warn!(path = ?entry.path(), "skipped a file whose name is not valid text");
            continue;
        };
        let Ok(info) = entry.metadata() else {
            result.unreadable.push(path_key(&text));
            continue;
        };
        let modified = info
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as i64);
        result.files.push(Found {
            path: entry.into_path(),
            text,
            size: info.len() as i64,
            modified,
            id: None,
            moved: false,
        });
        let count = found.fetch_add(1, Relaxed) + 1;
        if told.elapsed() >= PROGRESS_EVERY {
            told = Instant::now();
            progress(ScanProgress {
                folder_id,
                phase: ScanPhase::Finding,
                done: count,
                total: 0,
            });
        }
    }
    result
}

/// Saves tracks, remembering the ids of names it has already stored.
#[derive(Default)]
struct Writer {
    folder_id: i64,
    now: i64,
    next_id: i64,
    artists: HashMap<String, i64>,
    albums: HashMap<String, i64>,
    genres: HashMap<String, i64>,
    artwork: HashSet<String>,
}

impl Writer {
    async fn save(&mut self, tx: &mut Transaction<'_, Sqlite>, item: Parsed) -> Result<()> {
        let Parsed {
            file,
            meta,
            artwork,
        } = item;
        if let Some(art) = &artwork
            && self.artwork.insert(art.hash.clone())
        {
            sqlx::query("INSERT OR IGNORE INTO artwork(hash, width, height) VALUES (?, ?, ?)")
                .bind(&art.hash)
                .bind(art.width)
                .bind(art.height)
                .execute(&mut **tx)
                .await?;
        }
        let artist_id = self.artist(tx, &meta.artist).await?;
        let album_id = self.album(tx, &meta, &file.path).await?;

        let track_id: i64 = sqlx::query_scalar(
            "INSERT INTO tracks(id, folder_id, path, file_size, modified_ms, status, title, artist_name,
                 album_title, title_key, artist_key, album_key, artist_id, album_id, track_no,
                 disc_no, year, duration_ms, format, sample_rate, bit_depth, bitrate_kbps,
                 channels, artwork_hash, tag_error, added_at)
             VALUES (?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(path) DO UPDATE SET folder_id = excluded.folder_id,
                 path = excluded.path, file_size = excluded.file_size,
                 modified_ms = excluded.modified_ms, status = 0, title = excluded.title,
                 artist_name = excluded.artist_name, album_title = excluded.album_title,
                 title_key = excluded.title_key, artist_key = excluded.artist_key,
                 album_key = excluded.album_key, artist_id = excluded.artist_id,
                 album_id = excluded.album_id, track_no = excluded.track_no,
                 disc_no = excluded.disc_no, year = excluded.year,
                 duration_ms = excluded.duration_ms, format = excluded.format,
                 sample_rate = excluded.sample_rate, bit_depth = excluded.bit_depth,
                 bitrate_kbps = excluded.bitrate_kbps, channels = excluded.channels,
                 artwork_hash = excluded.artwork_hash, tag_error = excluded.tag_error
             RETURNING id",
        )
        .bind(self.next_id)
        .bind(self.folder_id)
        .bind(&file.text)
        .bind(file.size)
        .bind(file.modified)
        .bind(&meta.title)
        .bind(&meta.artist)
        .bind(&meta.album)
        .bind(sort_key(&meta.title))
        .bind(sort_key(&meta.artist))
        .bind(sort_key(&meta.album))
        .bind(artist_id)
        .bind(album_id)
        .bind(meta.track_no)
        .bind(meta.disc_no)
        .bind(meta.year)
        .bind(meta.duration_ms as i64)
        .bind(&meta.format)
        .bind(meta.sample_rate)
        .bind(meta.bit_depth)
        .bind(meta.bitrate_kbps)
        .bind(meta.channels)
        .bind(artwork.map(|a| a.hash))
        .bind(&meta.problem)
        .bind(self.now)
        .fetch_one(&mut **tx)
        .await?;

        self.next_id += 1;
        if file.id.is_some() {
            sqlx::query("DELETE FROM track_genres WHERE track_id = ?")
                .bind(track_id)
                .execute(&mut **tx)
                .await?;
        }
        for genre in &meta.genres {
            let genre_id = self.genre(tx, genre).await?;
            sqlx::query("INSERT OR IGNORE INTO track_genres(track_id, genre_id) VALUES (?, ?)")
                .bind(track_id)
                .bind(genre_id)
                .execute(&mut **tx)
                .await?;
        }
        Ok(())
    }

    async fn artist(
        &mut self,
        tx: &mut Transaction<'_, Sqlite>,
        name: &str,
    ) -> Result<Option<i64>> {
        let key = match_key(name);
        if key.is_empty() {
            return Ok(None);
        }
        if let Some(&id) = self.artists.get(&key) {
            return Ok(Some(id));
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO artists(name, name_key, sort_key) VALUES (?, ?, ?)
             ON CONFLICT(name_key) DO UPDATE SET name_key = name_key RETURNING id",
        )
        .bind(name)
        .bind(&key)
        .bind(sort_key(name))
        .fetch_one(&mut **tx)
        .await?;
        self.artists.insert(key, id);
        Ok(Some(id))
    }

    async fn genre(&mut self, tx: &mut Transaction<'_, Sqlite>, name: &str) -> Result<i64> {
        let key = match_key(name);
        if let Some(&id) = self.genres.get(&key) {
            return Ok(id);
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO genres(name, name_key) VALUES (?, ?)
             ON CONFLICT(name_key) DO UPDATE SET name_key = name_key RETURNING id",
        )
        .bind(name)
        .bind(&key)
        .fetch_one(&mut **tx)
        .await?;
        self.genres.insert(key, id);
        Ok(id)
    }

    async fn album(
        &mut self,
        tx: &mut Transaction<'_, Sqlite>,
        meta: &Metadata,
        path: &Path,
    ) -> Result<Option<i64>> {
        if meta.album.is_empty() {
            return Ok(None);
        }
        let album_artist = match (meta.album_artist.is_empty(), meta.compilation) {
            (false, _) => meta.album_artist.as_str(),
            (true, true) => VARIOUS_ARTISTS,
            (true, false) => "",
        };
        // Without an album artist, tracks sharing a folder and title are one album.
        let owner = if album_artist.is_empty() {
            format!("dir:{}", album_folder(path))
        } else {
            format!("by:{}", match_key(album_artist))
        };
        let group_key = format!("{}\u{1f}{owner}", match_key(&meta.album));
        if let Some(&id) = self.albums.get(&group_key) {
            return Ok(Some(id));
        }
        let artist_id = self.artist(tx, album_artist).await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO albums(title, title_key, artist_id, group_key, added_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(group_key) DO UPDATE SET group_key = group_key RETURNING id",
        )
        .bind(&meta.album)
        .bind(sort_key(&meta.album))
        .bind(artist_id)
        .bind(&group_key)
        .bind(self.now)
        .fetch_one(&mut **tx)
        .await?;
        self.albums.insert(group_key, id);
        Ok(Some(id))
    }
}

/// The folder that stands for an album, looking past `CD1` and `Disc 2` subfolders.
fn album_folder(path: &Path) -> String {
    let parent = path.parent().unwrap_or(path);
    let name = parent
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let is_disc = ["cd", "disc", "disk"].iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|rest| {
            let rest = rest.trim_start_matches([' ', '-', '_', '.']);
            !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
        })
    });
    let folder = if is_disc {
        parent.parent().unwrap_or(parent)
    } else {
        parent
    };
    path_key(&folder.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_folders_belong_to_one_album() {
        let folder = |p: &str| album_folder(Path::new(p));
        assert_eq!(
            folder("C:/M/Album/CD1/a.mp3"),
            folder("C:/M/Album/Disc 2/a.mp3")
        );
        assert_ne!(folder("C:/M/Cdrama/a.mp3"), folder("C:/M/a.mp3"));
    }
}
