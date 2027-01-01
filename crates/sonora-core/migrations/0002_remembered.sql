-- What the listener added to tracks whose folder was removed, kept in case the music comes back.
CREATE TABLE remembered (
    id           INTEGER PRIMARY KEY,
    path         TEXT NOT NULL UNIQUE COLLATE NOCASE,
    file_size    INTEGER NOT NULL,
    modified_ms  INTEGER NOT NULL,
    favourite_at INTEGER,
    removed_at   INTEGER NOT NULL
);

CREATE TABLE remembered_plays (
    remembered_id INTEGER NOT NULL REFERENCES remembered(id) ON DELETE CASCADE,
    played_at     INTEGER NOT NULL
);
CREATE INDEX remembered_plays_of ON remembered_plays(remembered_id);

CREATE TABLE remembered_entries (
    remembered_id INTEGER NOT NULL REFERENCES remembered(id) ON DELETE CASCADE,
    playlist_id   INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL
);
CREATE INDEX remembered_entries_of ON remembered_entries(remembered_id);
CREATE INDEX remembered_entries_in ON remembered_entries(playlist_id);
