CREATE TABLE storage_volumes (
    id          INTEGER PRIMARY KEY,
    serial      TEXT NOT NULL UNIQUE,
    label       TEXT NOT NULL DEFAULT '',
    last_root   TEXT NOT NULL,
    last_seen   INTEGER NOT NULL
);

CREATE TABLE folders (
    id              INTEGER PRIMARY KEY,
    path            TEXT NOT NULL UNIQUE COLLATE NOCASE,
    volume_id       INTEGER REFERENCES storage_volumes(id) ON DELETE SET NULL,
    online          INTEGER NOT NULL DEFAULT 1,
    added_at        INTEGER NOT NULL,
    last_scanned_at INTEGER
);

CREATE TABLE artists (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL,
    name_key  TEXT NOT NULL UNIQUE,
    sort_key  TEXT NOT NULL
);
CREATE INDEX artists_sort ON artists(sort_key, id);

CREATE TABLE artwork (
    hash       TEXT PRIMARY KEY,
    width      INTEGER NOT NULL,
    height     INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE albums (
    id           INTEGER PRIMARY KEY,
    title        TEXT NOT NULL,
    title_key    TEXT NOT NULL,
    artist_id    INTEGER REFERENCES artists(id),
    group_key    TEXT NOT NULL UNIQUE,
    year         INTEGER,
    artwork_hash TEXT REFERENCES artwork(hash) ON DELETE SET NULL,
    added_at     INTEGER NOT NULL
);
CREATE INDEX albums_title ON albums(title_key, id);
CREATE INDEX albums_added ON albums(added_at, id);
CREATE INDEX albums_artist ON albums(artist_id);

CREATE TABLE genres (
    id       INTEGER PRIMARY KEY,
    name     TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE
);

-- status: 0 available, 1 missing (file gone), 2 offline (folder or drive unavailable)
CREATE TABLE tracks (
    id            INTEGER PRIMARY KEY,
    folder_id     INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    path          TEXT NOT NULL UNIQUE COLLATE NOCASE,
    file_size     INTEGER NOT NULL,
    modified_ms   INTEGER NOT NULL,
    status        INTEGER NOT NULL DEFAULT 0 CHECK (status IN (0, 1, 2)),
    title         TEXT NOT NULL,
    artist_name   TEXT NOT NULL DEFAULT '',
    album_title   TEXT NOT NULL DEFAULT '',
    title_key     TEXT NOT NULL,
    artist_key    TEXT NOT NULL DEFAULT '',
    album_key     TEXT NOT NULL DEFAULT '',
    artist_id     INTEGER REFERENCES artists(id),
    album_id      INTEGER REFERENCES albums(id),
    track_no      INTEGER,
    disc_no       INTEGER,
    year          INTEGER,
    duration_ms   INTEGER NOT NULL DEFAULT 0,
    format        TEXT NOT NULL,
    sample_rate   INTEGER,
    bit_depth     INTEGER,
    bitrate_kbps  INTEGER,
    channels      INTEGER,
    artwork_hash  TEXT REFERENCES artwork(hash) ON DELETE SET NULL,
    tag_error     TEXT,
    added_at      INTEGER NOT NULL
);
CREATE INDEX tracks_by_title    ON tracks(title_key, id);
CREATE INDEX tracks_by_artist   ON tracks(artist_key, album_key, disc_no, track_no, id);
CREATE INDEX tracks_by_album    ON tracks(album_key, album_id, disc_no, track_no, id);
CREATE INDEX tracks_by_duration ON tracks(duration_ms, id);
CREATE INDEX tracks_by_added    ON tracks(added_at, id);
CREATE INDEX tracks_album_id    ON tracks(album_id, disc_no, track_no, title_key);
CREATE INDEX tracks_artist_id   ON tracks(artist_id);
CREATE INDEX tracks_folder_id   ON tracks(folder_id);

CREATE TABLE track_genres (
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    genre_id INTEGER NOT NULL REFERENCES genres(id) ON DELETE CASCADE,
    PRIMARY KEY (track_id, genre_id)
) WITHOUT ROWID;
CREATE INDEX track_genres_genre ON track_genres(genre_id, track_id);

CREATE TABLE playlists (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE playlist_tracks (
    id          INTEGER PRIMARY KEY,
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL
);
CREATE INDEX playlist_tracks_order ON playlist_tracks(playlist_id, position);
CREATE INDEX playlist_tracks_track ON playlist_tracks(track_id);

CREATE TABLE favourites (
    track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL
);
CREATE INDEX favourites_added ON favourites(added_at);

CREATE TABLE playback_history (
    id        INTEGER PRIMARY KEY,
    track_id  INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    played_at INTEGER NOT NULL
);
CREATE INDEX playback_history_time  ON playback_history(played_at);
CREATE INDEX playback_history_track ON playback_history(track_id, played_at);

CREATE TABLE user_settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE scan_jobs (
    id          INTEGER PRIMARY KEY,
    folder_id   INTEGER REFERENCES folders(id) ON DELETE CASCADE,
    started_at  INTEGER NOT NULL,
    finished_at INTEGER,
    outcome     TEXT NOT NULL DEFAULT 'running',
    seen        INTEGER NOT NULL DEFAULT 0,
    added       INTEGER NOT NULL DEFAULT 0,
    updated     INTEGER NOT NULL DEFAULT 0,
    missing     INTEGER NOT NULL DEFAULT 0,
    failed      INTEGER NOT NULL DEFAULT 0
);

CREATE VIRTUAL TABLE tracks_fts USING fts5(
    title, artist_name, album_title,
    content = 'tracks', content_rowid = 'id',
    tokenize = "unicode61 remove_diacritics 2",
    prefix = '1 2 3'
);
CREATE TRIGGER tracks_fts_insert AFTER INSERT ON tracks BEGIN
    INSERT INTO tracks_fts(rowid, title, artist_name, album_title)
    VALUES (new.id, new.title, new.artist_name, new.album_title);
END;
CREATE TRIGGER tracks_fts_delete AFTER DELETE ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist_name, album_title)
    VALUES ('delete', old.id, old.title, old.artist_name, old.album_title);
END;
CREATE TRIGGER tracks_fts_update AFTER UPDATE OF title, artist_name, album_title ON tracks BEGIN
    INSERT INTO tracks_fts(tracks_fts, rowid, title, artist_name, album_title)
    VALUES ('delete', old.id, old.title, old.artist_name, old.album_title);
    INSERT INTO tracks_fts(rowid, title, artist_name, album_title)
    VALUES (new.id, new.title, new.artist_name, new.album_title);
END;
