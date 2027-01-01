//! SQLite access: one writer connection, several readers, WAL mode.

pub mod catalog;
pub mod folders;
pub mod personal;
pub mod safety;
pub mod settings;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

use crate::Result;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[derive(Clone)]
pub struct Db {
    path: PathBuf,
    pub(crate) read: SqlitePool,
    pub(crate) write: SqlitePool,
}

impl Db {
    /// Opens the library at `path`, creating and migrating it when needed.
    pub async fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            .pragma("temp_store", "memory")
            .pragma("cache_size", "-16000");

        let write = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options.clone())
            .await?;
        MIGRATOR.run(&write).await?;
        let read = SqlitePoolOptions::new()
            .min_connections(1)
            .max_connections(4)
            .connect_with(options.read_only(true).create_if_missing(false))
            .await?;
        Ok(Self {
            path: path.to_owned(),
            read,
            write,
        })
    }

    pub async fn sqlite_version(&self) -> Result<String> {
        Ok(sqlx::query_scalar("SELECT sqlite_version()")
            .fetch_one(&self.read)
            .await?)
    }

    /// Returns `true` when SQLite reports the file as structurally sound.
    pub async fn is_intact(&self) -> Result<bool> {
        let report: String = sqlx::query_scalar("PRAGMA quick_check(1)")
            .fetch_one(&self.read)
            .await?;
        Ok(report == "ok")
    }

    pub async fn close(&self) {
        self.read.close().await;
        self.write.close().await;
    }
}
