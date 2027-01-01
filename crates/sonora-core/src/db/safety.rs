//! Keeps the library recoverable: verified daily copies, and a way back when the file is damaged.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Serialize;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use ts_rs::TS;

use super::{Db, MIGRATOR};
use crate::{Error, Result, now_ms};

const KEEP: usize = 3;
pub const BACK_UP_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// What had to be done to open the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum Recovery {
    /// Went back to a copy made at `at`. The damaged file was kept at `kept`.
    Restored { at: i64, kept: String },
    /// There was no usable copy, so the library starts again empty.
    StartedOver { kept: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackUp {
    Made,
    NotDue,
    /// The library itself is damaged, so it was not copied. The next start goes back to a good copy.
    Damaged,
}

/// Opens the library, going back to the newest sound copy if the file is damaged.
/// Any other problem, such as a full disk or a locked file, is returned and nothing is replaced.
pub async fn open(path: &Path, backups: &Path) -> Result<(Db, Option<Recovery>)> {
    let marker = marker(path);
    if marker.exists() && sound_copies(backups).await.is_empty() {
        // Nothing better to go back to: a damaged library still beats an empty one.
        tracing::error!("the library is damaged and there is no copy to restore");
        let _ = std::fs::remove_file(&marker);
    }
    if !marker.exists() {
        if let Err(error) = before_upgrade(path, backups).await {
            tracing::warn!(%error, "no copy was made before upgrading the library");
        }
        match Db::open(path).await {
            Ok(db) => return Ok((db, None)),
            Err(error) if is_damage(&error) => {
                tracing::error!(%error, "the library file is damaged");
            }
            Err(error) => return Err(error),
        }
    }

    let mut kept = None;
    for (at, copy) in sound_copies(backups).await {
        // The replacement is complete on disk before the damaged file is moved, so a full disk
        // here leaves everything as it was.
        let ready = path.with_extension("restoring");
        std::fs::copy(&copy, &ready)?;
        if kept.is_none() {
            kept = Some(set_aside(path).await?);
        }
        std::fs::rename(&ready, path)?;
        match Db::open(path).await {
            Ok(db) => {
                tracing::warn!(copy = %copy.display(), "library restored");
                let _ = std::fs::remove_file(&marker);
                let kept = kept.unwrap_or_default();
                return Ok((db, Some(Recovery::Restored { at, kept })));
            }
            Err(error) => {
                tracing::error!(%error, copy = %copy.display(), "copy could not be used");
                remove_library(path).await?;
            }
        }
    }
    let kept = match kept {
        Some(kept) => kept,
        None => set_aside(path).await?,
    };
    let db = Db::open(path).await?;
    let _ = std::fs::remove_file(&marker);
    Ok((db, Some(Recovery::StartedOver { kept })))
}

impl Db {
    /// Copies the library if the newest copy is older than `every`, keeping the last few.
    pub async fn back_up(&self, backups: &Path, every: Duration) -> Result<BackUp> {
        let newest = copies(backups).first().map_or(0, |(at, _)| *at);
        let age = now_ms() - newest;
        // A copy from the future means the clock changed, which must not stop backups.
        if (0..every.as_millis() as i64).contains(&age) {
            return Ok(BackUp::NotDue);
        }
        let sound = match self.is_intact().await {
            Ok(sound) => sound,
            Err(error) if is_damage(&error) => false,
            Err(error) => return Err(error),
        };
        if !sound {
            std::fs::write(marker(&self.path), b"")?;
            return Ok(BackUp::Damaged);
        }
        copy_into(&self.path, backups).await?;
        for (_, old) in copies(backups).into_iter().skip(KEEP) {
            let _ = std::fs::remove_file(old);
        }
        Ok(BackUp::Made)
    }
}

/// Present when the library was found damaged while it was in use.
fn marker(path: &Path) -> PathBuf {
    path.with_extension("damaged")
}

/// True only for SQLite's own "corrupt" and "not a database" answers.
fn is_damage(error: &Error) -> bool {
    let mut next: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(e) = next {
        if let Some(sqlx::Error::Database(db)) = e.downcast_ref::<sqlx::Error>() {
            let code = db.code().and_then(|c| c.parse::<i32>().ok()).unwrap_or(0);
            return matches!(code & 0xff, 11 | 26);
        }
        next = e.source();
    }
    false
}

async fn connect(path: &Path) -> sqlx::Result<SqliteConnection> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .busy_timeout(Duration::from_secs(5));
    SqliteConnection::connect_with(&options).await
}

/// Writes a complete, checked copy. A half-written one never gets a backup's name.
async fn copy_into(path: &Path, backups: &Path) -> Result<()> {
    std::fs::create_dir_all(backups)?;
    let (partial, done) = (
        backups.join("library.partial"),
        backups.join(format!("library-{}.db", now_ms())),
    );
    let _ = std::fs::remove_file(&partial);
    let mut source = connect(path).await?;
    let copied = sqlx::query("VACUUM INTO ?")
        .bind(partial.to_string_lossy().into_owned())
        .execute(&mut source)
        .await;
    source.close().await?;
    copied?;
    if !is_sound(&partial).await {
        let _ = std::fs::remove_file(&partial);
        return Err(Error::Invalid("The library copy was not complete.".into()));
    }
    std::fs::rename(partial, done)?;
    Ok(())
}

async fn is_sound(path: &Path) -> bool {
    let Ok(mut c) = connect(path).await else {
        return false;
    };
    let report = sqlx::query_scalar::<_, String>("PRAGMA quick_check(1)")
        .fetch_one(&mut c)
        .await;
    let ours = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(&mut c)
        .await;
    let _ = c.close().await;
    report.is_ok_and(|r| r == "ok") && ours.is_ok_and(|n| n > 0)
}

/// Copies made so far, newest first.
fn copies(backups: &Path) -> Vec<(i64, PathBuf)> {
    let mut found: Vec<(i64, PathBuf)> = std::fs::read_dir(backups)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let at = name
                .to_str()?
                .strip_prefix("library-")?
                .strip_suffix(".db")?;
            Some((at.parse().ok()?, entry.path()))
        })
        .collect();
    found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    found
}

async fn sound_copies(backups: &Path) -> Vec<(i64, PathBuf)> {
    let mut sound = Vec::new();
    for (at, copy) in copies(backups) {
        if is_sound(&copy).await {
            sound.push((at, copy));
        }
    }
    sound
}

/// Copies the library before a new version of Sonora changes its layout.
async fn before_upgrade(path: &Path, backups: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let mut c = connect(path).await?;
    let current = sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(&mut c)
        .await;
    c.close().await?;
    let latest = MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0);
    if current? < latest {
        copy_into(path, backups).await?;
    }
    Ok(())
}

fn files_of(path: &Path) -> [PathBuf; 3] {
    ["", "-wal", "-shm"].map(|end| {
        let mut name = path.as_os_str().to_owned();
        name.push(end);
        name.into()
    })
}

/// Moves the damaged library out of the way. It is kept, in case more can be saved from it.
async fn set_aside(path: &Path) -> Result<String> {
    let dir = path
        .parent()
        .unwrap_or(Path::new("."))
        .join(format!("damaged-{}", now_ms()));
    std::fs::create_dir_all(&dir)?;
    for file in files_of(path).iter().filter(|f| f.exists()) {
        let to = dir.join(file.file_name().unwrap_or_default());
        released(|| std::fs::rename(file, &to)).await?;
    }
    Ok(dir.to_string_lossy().into_owned())
}

async fn remove_library(path: &Path) -> Result<()> {
    for file in files_of(path).iter().filter(|f| f.exists()) {
        released(|| std::fs::remove_file(file)).await?;
    }
    Ok(())
}

/// SQLite may take a moment to let go of a file it failed to open.
async fn released(action: impl Fn() -> std::io::Result<()>) -> Result<()> {
    for _ in 0..40 {
        if action().is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(action()?)
}
