//! What the listener adds: playlists, favourites and history.

use serde::Serialize;
use sqlx::{FromRow, Sqlite, Transaction};
use ts_rs::TS;

use super::Db;
use crate::{Error, Result, now_ms};

#[derive(Debug, Clone, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub track_count: i64,
    pub duration_ms: i64,
}

const MAX_NAME: usize = 200;

fn playlist_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("Give the playlist a name.".into()));
    }
    Ok(name.chars().take(MAX_NAME).collect())
}

impl Db {
    pub async fn playlists(&self) -> Result<Vec<Playlist>> {
        Ok(sqlx::query_as(
            "SELECT p.id, p.name, COUNT(t.id) AS track_count,
                 COALESCE(SUM(t.duration_ms), 0) AS duration_ms
             FROM playlists p LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
             LEFT JOIN tracks t ON t.id = pt.track_id
             GROUP BY p.id ORDER BY p.name COLLATE NOCASE, p.id",
        )
        .fetch_all(&self.read)
        .await?)
    }

    pub async fn create_playlist(&self, name: &str, track_ids: &[i64]) -> Result<i64> {
        let name = playlist_name(name)?;
        let mut tx = self.write.begin().await?;
        let id =
            sqlx::query("INSERT INTO playlists(name, created_at, updated_at) VALUES (?1, ?2, ?2)")
                .bind(name)
                .bind(now_ms())
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
        append(&mut tx, id, track_ids).await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        sqlx::query("UPDATE playlists SET name = ?, updated_at = ? WHERE id = ?")
            .bind(playlist_name(name)?)
            .bind(now_ms())
            .bind(id)
            .execute(&self.write)
            .await?;
        Ok(())
    }

    pub async fn delete_playlist(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM playlists WHERE id = ?")
            .bind(id)
            .execute(&self.write)
            .await?;
        Ok(())
    }

    pub async fn add_to_playlist(&self, id: i64, track_ids: &[i64]) -> Result<()> {
        let mut tx = self.write.begin().await?;
        append(&mut tx, id, track_ids).await?;
        Ok(tx.commit().await?)
    }

    pub async fn remove_from_playlist(&self, id: i64, entry_ids: &[i64]) -> Result<()> {
        sqlx::query(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?
             AND id IN (SELECT value FROM json_each(?))",
        )
        .bind(id)
        .bind(serde_json::to_string(entry_ids)?)
        .execute(&self.write)
        .await?;
        Ok(())
    }

    /// Moves one entry to `to`, counted from zero.
    pub async fn move_in_playlist(&self, id: i64, entry_id: i64, to: usize) -> Result<()> {
        let mut tx = self.write.begin().await?;
        let mut order: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM playlist_tracks WHERE playlist_id = ? ORDER BY position, id",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let Some(from) = order.iter().position(|&e| e == entry_id) else {
            return Ok(());
        };
        order.remove(from);
        order.insert(to.min(order.len()), entry_id);
        sqlx::query(
            "UPDATE playlist_tracks SET position = j.key FROM json_each(?) j
             WHERE playlist_tracks.id = j.value AND position <> j.key",
        )
        .bind(serde_json::to_string(&order)?)
        .execute(&mut *tx)
        .await?;
        Ok(tx.commit().await?)
    }

    pub async fn set_favourite(&self, track_id: i64, favourite: bool) -> Result<()> {
        let query = if favourite {
            sqlx::query("INSERT OR IGNORE INTO favourites(track_id, added_at) VALUES (?, ?)")
                .bind(track_id)
                .bind(now_ms())
        } else {
            sqlx::query("DELETE FROM favourites WHERE track_id = ?").bind(track_id)
        };
        query.execute(&self.write).await?;
        Ok(())
    }

    pub async fn record_play(&self, track_id: i64) -> Result<()> {
        // The track may have left the library while it was playing.
        sqlx::query(
            "INSERT INTO playback_history(track_id, played_at)
             SELECT id, ? FROM tracks WHERE id = ?",
        )
        .bind(now_ms())
        .bind(track_id)
        .execute(&self.write)
        .await?;
        Ok(())
    }

    pub async fn clear_history(&self) -> Result<()> {
        let mut tx = self.write.begin().await?;
        // Including plays kept for folders that were removed.
        for statement in [
            "DELETE FROM playback_history",
            "DELETE FROM remembered_plays",
        ] {
            sqlx::query(statement).execute(&mut *tx).await?;
        }
        Ok(tx.commit().await?)
    }
}

async fn append(tx: &mut Transaction<'_, Sqlite>, id: i64, track_ids: &[i64]) -> Result<()> {
    sqlx::query(
        "INSERT INTO playlist_tracks(playlist_id, track_id, position)
         SELECT ?1, t.id, j.key + (SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_tracks
                                   WHERE playlist_id = ?1)
         FROM json_each(?2) j JOIN tracks t ON t.id = j.value ORDER BY j.key",
    )
    .bind(id)
    .bind(serde_json::to_string(track_ids)?)
    .execute(&mut **tx)
    .await?;
    sqlx::query("UPDATE playlists SET updated_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
