//! Reading the library for display. Lists are fetched a window at a time.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, FromRow, Row};
use ts_rs::TS;

use super::Db;
use crate::{Result, library::text::sort_key};

/// Where a list of tracks comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum TrackScope {
    All,
    Album { id: i64 },
    Artist { id: i64 },
    Genre { id: i64 },
    Playlist { id: i64 },
    Favourites,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TrackSort {
    /// The order that suits the scope: album order, playlist order, most recent first.
    #[default]
    Natural,
    Title,
    Artist,
    Album,
    Duration,
    Added,
}

#[derive(Debug, Clone, Copy, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackQuery {
    pub scope: TrackScope,
    #[serde(default)]
    pub sort: TrackSort,
    #[serde(default)]
    pub descending: bool,
}

#[derive(Debug, Clone, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Track {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<i64>,
    pub album: String,
    pub album_id: Option<i64>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub year: Option<i64>,
    pub duration_ms: i64,
    pub format: String,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub artwork: Option<String>,
    pub favourite: bool,
    /// 0 available, 1 missing, 2 offline.
    pub status: i64,
    /// Identifies the row when a playlist holds the same track twice.
    #[sqlx(default)]
    pub entry_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ListSummary {
    pub count: i64,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Album {
    pub id: i64,
    pub title: String,
    pub artist: Option<String>,
    pub artist_id: Option<i64>,
    pub year: Option<i64>,
    pub artwork: Option<String>,
    pub track_count: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AlbumSort {
    #[default]
    Title,
    Artist,
    Year,
    Added,
}

#[derive(Debug, Clone, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Artist {
    pub id: i64,
    pub name: String,
    pub album_count: i64,
    pub track_count: i64,
    pub artwork: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Genre {
    pub id: i64,
    pub name: String,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, FromRow, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryCounts {
    pub tracks: i64,
    pub albums: i64,
    pub artists: i64,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchResults {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
}

const TRACK: &str = "SELECT t.id, t.title, t.artist_name AS artist, t.artist_id,
    t.album_title AS album, t.album_id, t.track_no, t.disc_no, t.year, t.duration_ms, t.format,
    t.sample_rate, t.bit_depth, t.artwork_hash AS artwork, t.status,
    EXISTS (SELECT 1 FROM favourites f WHERE f.track_id = t.id) AS favourite FROM tracks t";
const ALBUM: &str = "SELECT a.id, a.title, ar.name AS artist, a.artist_id, a.year,
    a.artwork_hash AS artwork, (SELECT COUNT(*) FROM tracks t WHERE t.album_id = a.id) AS track_count
    FROM albums a LEFT JOIN artists ar ON ar.id = a.artist_id";
const ARTIST: &str = "SELECT ar.id, ar.name,
    (SELECT COUNT(*) FROM albums a WHERE a.artist_id = ar.id) AS album_count,
    (SELECT COUNT(*) FROM tracks t WHERE t.artist_id = ar.id) AS track_count,
    COALESCE((SELECT a.artwork_hash FROM albums a WHERE a.artist_id = ar.id
                AND a.artwork_hash IS NOT NULL ORDER BY a.year DESC LIMIT 1),
             (SELECT t.artwork_hash FROM tracks t WHERE t.artist_id = ar.id
                AND t.artwork_hash IS NOT NULL LIMIT 1)) AS artwork
    FROM artists ar";
/// History shows each track once, at its latest play.
const HISTORY_LENGTH: i64 = 500;
pub const MAX_PAGE: i64 = 500;

impl TrackQuery {
    /// SQL for the ordered ids. Every fragment is a constant; values are bound.
    fn ids_sql(&self) -> String {
        let (from, entry, natural) = match self.scope {
            TrackScope::All => ("tracks t", "NULL", ""),
            TrackScope::Album { .. } => (
                "tracks t WHERE t.album_id = ?1",
                "NULL",
                "t.disc_no, t.track_no, t.title_key, t.id",
            ),
            TrackScope::Artist { .. } => (
                "tracks t WHERE (t.artist_id = ?1 OR t.album_id IN
                     (SELECT id FROM albums WHERE artist_id = ?1))",
                "NULL",
                "t.album_key, t.album_id, t.disc_no, t.track_no, t.id",
            ),
            TrackScope::Genre { .. } => (
                "track_genres g CROSS JOIN tracks t ON t.id = g.track_id WHERE g.genre_id = ?1",
                "NULL",
                "t.artist_key, t.album_key, t.disc_no, t.track_no, t.id",
            ),
            TrackScope::Playlist { .. } => (
                "playlist_tracks p CROSS JOIN tracks t ON t.id = p.track_id
                     WHERE p.playlist_id = ?1",
                "p.id",
                "p.position, p.id",
            ),
            TrackScope::Favourites => (
                "favourites v CROSS JOIN tracks t ON t.id = v.track_id",
                "NULL",
                "v.added_at DESC, v.track_id",
            ),
            TrackScope::History => (
                "(SELECT track_id, MAX(played_at) AS at, MAX(id) AS hid FROM playback_history
                      GROUP BY track_id ORDER BY at DESC, hid DESC LIMIT ?1) h
                     CROSS JOIN tracks t ON t.id = h.track_id",
                "NULL",
                "h.at DESC, h.hid DESC",
            ),
        };
        let columns: &[&str] = match self.sort {
            TrackSort::Natural if natural.is_empty() => &["t.title_key", "t.id"],
            TrackSort::Natural => &[],
            TrackSort::Title => &["t.title_key", "t.id"],
            TrackSort::Artist => &[
                "t.artist_key",
                "t.album_key",
                "t.disc_no",
                "t.track_no",
                "t.id",
            ],
            TrackSort::Album => &[
                "t.album_key",
                "t.album_id",
                "t.disc_no",
                "t.track_no",
                "t.id",
            ],
            TrackSort::Duration => &["t.duration_ms", "t.id"],
            TrackSort::Added => &["t.added_at", "t.id"],
        };
        let order = if columns.is_empty() {
            natural.to_owned()
        } else {
            let way = if self.descending { " DESC" } else { "" };
            columns
                .iter()
                .map(|c| format!("{c}{way}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!("SELECT t.id, {entry} FROM {from} ORDER BY {order}")
    }

    fn scope_value(&self) -> Option<i64> {
        match self.scope {
            TrackScope::Album { id }
            | TrackScope::Artist { id }
            | TrackScope::Genre { id }
            | TrackScope::Playlist { id } => Some(id),
            TrackScope::History => Some(HISTORY_LENGTH),
            TrackScope::All | TrackScope::Favourites => None,
        }
    }
}

impl Db {
    async fn ordered(
        &self,
        query: &TrackQuery,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<(i64, Option<i64>)>> {
        let sql = format!("{} LIMIT {limit} OFFSET {offset}", query.ids_sql());
        let mut q = sqlx::query_as(AssertSqlSafe(sql));
        if let Some(value) = query.scope_value() {
            q = q.bind(value);
        }
        Ok(q.fetch_all(&self.read).await?)
    }

    /// Every id in a list, in order.
    pub async fn track_ids(&self, query: &TrackQuery) -> Result<Vec<i64>> {
        Ok(self
            .ordered(query, 0, -1)
            .await?
            .into_iter()
            .map(|(id, _)| id)
            .collect())
    }

    /// Ids to queue when `start` is played from a list: unavailable tracks are left out, except
    /// the one asked for, so the listener hears why it cannot play.
    pub async fn playable_ids(
        &self,
        query: &TrackQuery,
        start: Option<usize>,
    ) -> Result<(Vec<i64>, Option<usize>)> {
        let ids = self.track_ids(query).await?;
        let absent: std::collections::HashSet<i64> =
            sqlx::query_scalar("SELECT id FROM tracks WHERE status <> 0")
                .fetch_all(&self.read)
                .await?
                .into_iter()
                .collect();
        let mut position = None;
        let mut kept = Vec::with_capacity(ids.len());
        for (index, id) in ids.into_iter().enumerate() {
            if Some(index) == start {
                position = Some(kept.len());
            } else if absent.contains(&id) {
                continue;
            }
            kept.push(id);
        }
        Ok((kept, position))
    }

    pub async fn tracks(&self, query: &TrackQuery, offset: i64, limit: i64) -> Result<Vec<Track>> {
        let page = self
            .ordered(query, offset.max(0), limit.clamp(0, MAX_PAGE))
            .await?;
        let ids: Vec<i64> = page.iter().map(|(id, _)| *id).collect();
        let mut rows: HashMap<i64, Track> = self
            .tracks_by_id(&ids)
            .await?
            .into_iter()
            .map(|t| (t.id, t))
            .collect();
        let repeated = rows.len() < page.len();
        Ok(page
            .into_iter()
            .filter_map(|(id, entry_id)| {
                let track = if repeated {
                    rows.get(&id).cloned()
                } else {
                    rows.remove(&id)
                }?;
                Some(Track { entry_id, ..track })
            })
            .collect())
    }

    /// Tracks by id, in the order asked for. Ids that no longer exist are left out.
    pub async fn tracks_by_id(&self, ids: &[i64]) -> Result<Vec<Track>> {
        let sql = format!("{TRACK} JOIN json_each(?) j ON t.id = j.value ORDER BY j.key");
        Ok(sqlx::query_as(AssertSqlSafe(sql))
            .bind(serde_json::to_string(ids)?)
            .fetch_all(&self.read)
            .await?)
    }

    pub async fn summary(&self, query: &TrackQuery) -> Result<ListSummary> {
        let sql = if query.scope == TrackScope::All {
            "SELECT COUNT(*) AS count, COALESCE(SUM(duration_ms), 0) AS duration_ms FROM tracks"
                .into()
        } else {
            format!(
                "SELECT COUNT(*) AS count, COALESCE(SUM(t.duration_ms), 0) AS duration_ms
                 FROM ({}) s JOIN tracks t ON t.id = s.id",
                query.ids_sql()
            )
        };
        let mut q = sqlx::query_as(AssertSqlSafe(sql));
        if let Some(value) = query.scope_value() {
            q = q.bind(value);
        }
        Ok(q.fetch_one(&self.read).await?)
    }

    pub async fn counts(&self) -> Result<LibraryCounts> {
        Ok(sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM tracks) AS tracks, (SELECT COUNT(*) FROM albums) AS albums,
                 (SELECT COUNT(*) FROM artists) AS artists",
        )
        .fetch_one(&self.read)
        .await?)
    }

    pub async fn albums(
        &self,
        sort: AlbumSort,
        descending: bool,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<Album>> {
        let way = if descending { "DESC" } else { "" };
        let order = match sort {
            AlbumSort::Title => format!("a.title_key {way}, a.id {way}"),
            AlbumSort::Artist => format!("ar.sort_key {way}, a.year, a.title_key, a.id"),
            AlbumSort::Year => format!("a.year {way}, a.title_key, a.id"),
            AlbumSort::Added => format!("a.added_at {way}, a.id {way}"),
        };
        let sql = format!("{ALBUM} ORDER BY {order} LIMIT ? OFFSET ?");
        Ok(sqlx::query_as(AssertSqlSafe(sql))
            .bind(limit.clamp(0, MAX_PAGE))
            .bind(offset.max(0))
            .fetch_all(&self.read)
            .await?)
    }

    pub async fn album(&self, id: i64) -> Result<Option<Album>> {
        Ok(
            sqlx::query_as(AssertSqlSafe(format!("{ALBUM} WHERE a.id = ?")))
                .bind(id)
                .fetch_optional(&self.read)
                .await?,
        )
    }

    /// An artist's own albums, then ones they appear on.
    pub async fn artist_albums(&self, artist_id: i64) -> Result<Vec<Album>> {
        let sql = format!(
            "{ALBUM} WHERE a.artist_id = ?1
                 OR a.id IN (SELECT album_id FROM tracks WHERE artist_id = ?1)
             ORDER BY a.artist_id <> ?1, a.year DESC, a.title_key"
        );
        Ok(sqlx::query_as(AssertSqlSafe(sql))
            .bind(artist_id)
            .fetch_all(&self.read)
            .await?)
    }

    pub async fn artists(&self, offset: i64, limit: i64) -> Result<Vec<Artist>> {
        let sql = format!("{ARTIST} ORDER BY ar.sort_key, ar.id LIMIT ? OFFSET ?");
        Ok(sqlx::query_as(AssertSqlSafe(sql))
            .bind(limit.clamp(0, MAX_PAGE))
            .bind(offset.max(0))
            .fetch_all(&self.read)
            .await?)
    }

    pub async fn artist(&self, id: i64) -> Result<Option<Artist>> {
        Ok(
            sqlx::query_as(AssertSqlSafe(format!("{ARTIST} WHERE ar.id = ?")))
                .bind(id)
                .fetch_optional(&self.read)
                .await?,
        )
    }

    pub async fn genres(&self) -> Result<Vec<Genre>> {
        Ok(sqlx::query_as(
            "SELECT g.id, g.name, COUNT(tg.track_id) AS track_count
             FROM genres g JOIN track_genres tg ON tg.genre_id = g.id
             GROUP BY g.id ORDER BY g.name_key",
        )
        .fetch_all(&self.read)
        .await?)
    }

    pub async fn search(&self, text: &str) -> Result<SearchResults> {
        let Some(expression) = fts_expression(text) else {
            return Ok(SearchResults {
                tracks: vec![],
                albums: vec![],
                artists: vec![],
            });
        };
        // Ranking means scoring every match, which is slow and pointless for one letter.
        let order = if text.trim().chars().count() > 1 {
            "ORDER BY rank"
        } else {
            ""
        };
        let sql =
            format!("SELECT rowid FROM tracks_fts WHERE tracks_fts MATCH ? {order} LIMIT 200");
        let tracks = async {
            let ids: Vec<i64> = sqlx::query(AssertSqlSafe(sql))
                .bind(expression)
                .fetch_all(&self.read)
                .await?
                .iter()
                .map(|r| r.get(0))
                .collect();
            self.tracks_by_id(&ids).await
        };
        let key = sort_key(text);
        let escaped = key
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let (starts, contains) = (format!("{escaped}%"), format!("%{escaped}%"));
        let albums = async {
            let sql = format!(
                "{ALBUM} WHERE a.title_key LIKE ?1 ESCAPE '\\'
                 ORDER BY a.title_key NOT LIKE ?2 ESCAPE '\\', a.title_key LIMIT 24"
            );
            let rows = sqlx::query_as(AssertSqlSafe(sql))
                .bind(&contains)
                .bind(&starts);
            Ok(rows.fetch_all(&self.read).await?)
        };
        let artists = async {
            let sql = format!(
                "{ARTIST} WHERE ar.sort_key LIKE ?1 ESCAPE '\\'
                 ORDER BY ar.sort_key NOT LIKE ?2 ESCAPE '\\', ar.sort_key LIMIT 24"
            );
            let rows = sqlx::query_as(AssertSqlSafe(sql))
                .bind(&contains)
                .bind(&starts);
            Ok::<_, crate::Error>(rows.fetch_all(&self.read).await?)
        };
        let (tracks, albums, artists) = tokio::try_join!(tracks, albums, artists)?;
        Ok(SearchResults {
            tracks,
            albums,
            artists,
        })
    }
}

/// Every word must appear, each as the start of a word. Quoting stops FTS syntax leaking in.
fn fts_expression(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_text_cannot_inject_syntax() {
        assert_eq!(
            fts_expression("don't  STOP*").unwrap(),
            "\"don\"* \"t\"* \"STOP\"*"
        );
        assert_eq!(fts_expression("\" ( - *"), None);
    }
}
