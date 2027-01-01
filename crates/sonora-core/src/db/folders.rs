use serde::Serialize;
use sqlx::FromRow;
use std::path::Path;
use ts_rs::TS;

use super::Db;
use crate::{Error, Result, now_ms};

#[derive(Debug, Clone, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub online: bool,
    pub track_count: i64,
    pub missing_count: i64,
    pub last_scanned_at: Option<i64>,
}

impl Db {
    pub async fn folders(&self) -> Result<Vec<Folder>> {
        Ok(sqlx::query_as(
            "SELECT f.id, f.path, f.online, f.last_scanned_at,
                 (SELECT COUNT(*) FROM tracks t WHERE t.folder_id = f.id) AS track_count,
                 (SELECT COUNT(*) FROM tracks t WHERE t.folder_id = f.id AND t.status = 1)
                     AS missing_count
             FROM folders f ORDER BY f.path",
        )
        .fetch_all(&self.read)
        .await?)
    }

    /// Adds a music folder. A folder that contains ones already added takes them over.
    pub async fn add_folder(&self, path: &Path) -> Result<i64> {
        if !path.is_absolute() || !path.is_dir() {
            return Err(Error::Invalid("That folder could not be opened.".into()));
        }
        let text = path
            .to_str()
            .ok_or_else(|| Error::Invalid("That folder's name cannot be read as text.".into()))?;
        let inside = |child: &str, parent: &str| {
            let (child, parent) = (child.to_lowercase(), parent.to_lowercase());
            child
                .strip_prefix(parent.trim_end_matches(['\\', '/']))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['\\', '/']))
        };
        let existing = self.folders().await?;
        if let Some(parent) = existing.iter().find(|f| inside(text, &f.path)) {
            return Err(Error::Invalid(format!(
                "{} already covers this folder.",
                parent.path
            )));
        }
        let mut tx = self.write.begin().await?;
        let id = sqlx::query("INSERT INTO folders(path, added_at) VALUES (?, ?)")
            .bind(text)
            .bind(now_ms())
            .execute(&mut *tx)
            .await?
            .last_insert_rowid();
        for child in existing.iter().filter(|f| inside(&f.path, text)) {
            sqlx::query("UPDATE tracks SET folder_id = ? WHERE folder_id = ?")
                .bind(id)
                .bind(child.id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM folders WHERE id = ?")
                .bind(child.id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    /// The file behind a track, or why it cannot be played.
    pub async fn track_path(&self, track_id: i64) -> Result<String> {
        sqlx::query_scalar("SELECT path FROM tracks WHERE id = ?")
            .bind(track_id)
            .fetch_optional(&self.read)
            .await?
            .ok_or_else(|| Error::Invalid("This track is no longer in the library.".into()))
    }
}
