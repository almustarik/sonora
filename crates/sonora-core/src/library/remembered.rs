//! Keeps favourites, plays and playlist places when a folder is removed, and gives them back if
//! the same music is added again, even from another drive.

use std::collections::{HashMap, HashSet};

use sqlx::{Row, Sqlite, Transaction};

use super::moves::{FileMark, pair};
use crate::{Result, db::Db, now_ms};

const LAST_ID: &str = "tracks.last_id";

/// Run before a folder's tracks are deleted, in the same transaction.
pub(super) async fn remember(tx: &mut Transaction<'_, Sqlite>, folder_id: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO remembered(path, file_size, modified_ms, favourite_at, removed_at)
         SELECT t.path, t.file_size, t.modified_ms, f.added_at, ?
         FROM tracks t LEFT JOIN favourites f ON f.track_id = t.id
         WHERE t.folder_id = ? AND (f.track_id IS NOT NULL
             OR EXISTS (SELECT 1 FROM playback_history h WHERE h.track_id = t.id)
             OR EXISTS (SELECT 1 FROM playlist_tracks p WHERE p.track_id = t.id))
         ON CONFLICT(path) DO UPDATE SET file_size = excluded.file_size,
             modified_ms = excluded.modified_ms, removed_at = excluded.removed_at,
             favourite_at = COALESCE(excluded.favourite_at, favourite_at)",
    )
    .bind(now_ms())
    .bind(folder_id)
    .execute(&mut **tx)
    .await?;
    for statement in [
        "INSERT INTO remembered_plays(remembered_id, played_at)
         SELECT r.id, h.played_at FROM tracks t JOIN remembered r ON r.path = t.path
         JOIN playback_history h ON h.track_id = t.id WHERE t.folder_id = ? ORDER BY h.id",
        "INSERT INTO remembered_entries(remembered_id, playlist_id, position)
         SELECT r.id, p.playlist_id, p.position FROM tracks t JOIN remembered r ON r.path = t.path
         JOIN playlist_tracks p ON p.track_id = t.id WHERE t.folder_id = ? ORDER BY p.id",
    ] {
        sqlx::query(statement)
            .bind(folder_id)
            .execute(&mut **tx)
            .await?;
    }
    // A saved queue may still name these tracks, so their numbers must never be used again.
    sqlx::query(
        "INSERT INTO user_settings(key, value)
         SELECT ?, MAX(id) FROM tracks HAVING MAX(id) IS NOT NULL
         ON CONFLICT(key) DO UPDATE SET
             value = MAX(CAST(value AS INTEGER), CAST(excluded.value AS INTEGER))",
    )
    .bind(LAST_ID)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The first number never given to a track.
pub(super) async fn next_track_id(db: &Db) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT 1 + MAX(COALESCE((SELECT MAX(id) FROM tracks), 0),
             COALESCE((SELECT CAST(value AS INTEGER) FROM user_settings WHERE key = ?), 0))",
    )
    .bind(LAST_ID)
    .fetch_one(&db.write)
    .await?)
}

/// Gives newly added tracks in a folder back what was remembered about them.
pub(super) async fn give_back(db: &Db, folder_id: i64) -> Result<usize> {
    let kept: Vec<(i64, FileMark)> =
        sqlx::query("SELECT id, NULL, file_size, modified_ms, path FROM remembered")
            .fetch_all(&db.read)
            .await?
            .into_iter()
            .map(|r| (r.get(0), mark(&r)))
            .collect();
    if kept.is_empty() {
        return Ok(0);
    }
    let tracks: Vec<(i64, FileMark)> = sqlx::query(
        "SELECT id, NULL, file_size, modified_ms, path FROM tracks
         WHERE folder_id = ? AND added_at >= (SELECT MIN(removed_at) FROM remembered)",
    )
    .bind(folder_id)
    .fetch_all(&db.read)
    .await?
    .into_iter()
    .map(|r| (r.get(0), mark(&r)))
    .collect();

    let by_path: HashMap<&str, i64> = kept.iter().map(|(id, m)| (m.key.as_str(), *id)).collect();
    let (mut pairs, mut others) = (Vec::new(), Vec::new());
    for (track, mark) in tracks {
        match by_path.get(mark.key.as_str()) {
            Some(&id) => pairs.push((id, track)),
            None => others.push((track, mark)),
        }
    }
    // The rest may be the same files in a new place.
    let back: HashSet<i64> = pairs.iter().map(|(id, _)| *id).collect();
    let left: Vec<&(i64, FileMark)> = kept.iter().filter(|(id, _)| !back.contains(id)).collect();
    let marks: Vec<FileMark> = left.iter().map(|(_, m)| m.clone()).collect();
    let found: Vec<FileMark> = others.iter().map(|(_, m)| m.clone()).collect();
    for (n, m) in pair(&found, &marks).into_iter().enumerate() {
        if let Some(g) = m {
            pairs.push((left[g].0, others[n].0));
        }
    }
    if pairs.is_empty() {
        return Ok(0);
    }

    let map = serde_json::to_string(&pairs)?;
    let mut tx = db.write.begin().await?;
    for statement in [
        "INSERT OR IGNORE INTO favourites(track_id, added_at)
         SELECT j.value ->> 1, r.favourite_at FROM json_each(?) j
         JOIN remembered r ON r.id = j.value ->> 0 WHERE r.favourite_at IS NOT NULL",
        "INSERT INTO playback_history(track_id, played_at)
         SELECT j.value ->> 1, p.played_at FROM json_each(?) j
         JOIN remembered_plays p ON p.remembered_id = j.value ->> 0 ORDER BY p.played_at",
        "INSERT INTO playlist_tracks(playlist_id, track_id, position)
         SELECT e.playlist_id, j.value ->> 1, e.position FROM json_each(?) j
         JOIN remembered_entries e ON e.remembered_id = j.value ->> 0
         ORDER BY e.playlist_id, e.position",
        "DELETE FROM remembered WHERE id IN (SELECT j.value ->> 0 FROM json_each(?) j)",
    ] {
        sqlx::query(statement).bind(&map).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(pairs.len())
}

fn mark(row: &sqlx::sqlite::SqliteRow) -> FileMark {
    FileMark {
        key: row.get::<String, _>(4).to_lowercase(),
        size: row.get(2),
        modified: row.get(3),
    }
}
