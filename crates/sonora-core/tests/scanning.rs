mod common;
use std::{
    fs,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, SystemTime},
};

use common::{fixture, hash};
use sonora_core::{
    db::Db,
    library::{ScanOutcome, ScanReport, Scanner, artwork::ArtworkStore},
};
use sqlx::{Connection, Row, SqliteConnection};
use tempfile::TempDir;

struct Rig {
    dir: TempDir,
    db: Db,
    scanner: Scanner,
}

impl Rig {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("music")).unwrap();
        let db = Db::open(&dir.path().join("library.db")).await.unwrap();
        let scanner = Scanner::new(db.clone(), dir.path().join("art"));
        Self { dir, db, scanner }
    }

    fn put(&self, name: &str, to: &str) -> std::path::PathBuf {
        let to = self.dir.path().join("music").join(to);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(fixture(name), &to).unwrap();
        to
    }

    async fn scan(&self, id: i64) -> ScanReport {
        self.scanner.scan(id, Arc::default(), |_| {}).await.unwrap()
    }

    async fn rows(&self, sql: &'static str) -> Vec<Vec<String>> {
        let url = format!("sqlite:{}", self.dir.path().join("library.db").display());
        let mut c = SqliteConnection::connect(&url).await.unwrap();
        let rows = sqlx::query(sql).fetch_all(&mut c).await.unwrap();
        rows.iter()
            .map(|r| {
                (0..r.len())
                    .map(|i| r.try_get_unchecked::<String, _>(i).unwrap_or_default())
                    .collect()
            })
            .collect()
    }
}

fn counts(r: &ScanReport) -> (usize, usize, usize, usize) {
    (r.seen, r.added, r.updated, r.missing)
}

fn touch(path: &Path) {
    let file = fs::File::options().append(true).open(path).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(5))
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_every_format_and_leaves_files_alone() {
    let rig = Rig::new().await;
    let names = [
        "tone.mp3",
        "tone.flac",
        "tone24.flac",
        "tone.wav",
        "tone.aiff",
        "tone.m4a",
        "alac.m4a",
        "tone.ogg",
        "tone.opus",
        "untagged.mp3",
        "corrupt.mp3",
        "夜に駆ける – Björk.flac",
    ];
    let files: Vec<_> = names
        .iter()
        .map(|n| (rig.put(n, n), hash(&fixture(n))))
        .collect();
    fs::write(rig.dir.path().join("music/notes.txt"), "not music").unwrap();

    let id = rig
        .db
        .add_folder(&rig.dir.path().join("music"))
        .await
        .unwrap();
    let report = rig.scan(id).await;
    assert_eq!(counts(&report), (12, 12, 0, 0));
    for (path, before) in &files {
        assert_eq!(*before, hash(path), "{} was modified", path.display());
    }

    let tagged = rig
        .rows("SELECT format, artist_name, album_title, CAST(track_no AS TEXT), CAST(disc_no AS TEXT),
               CAST(year AS TEXT), CAST(duration_ms AS TEXT) FROM tracks WHERE title = 'Test Tone'")
        .await;
    assert_eq!(tagged.len(), 9, "{tagged:#?}");
    for row in &tagged {
        assert_eq!(&row[1..3], ["Fixture Artist", "Fixture Album"], "{row:?}");
        // RIFF INFO tags in WAV have no disc number.
        if row[0] != "WAV" {
            assert_eq!(&row[3..6], ["3", "1", "2021"], "{row:?}");
        }
        assert!(
            row[6].parse::<i64>().unwrap().abs_diff(4_000) < 120,
            "{row:?}"
        );
    }
    let names = rig
        .rows("SELECT title FROM tracks WHERE artist_name = '' ORDER BY title")
        .await;
    assert_eq!(names, [["corrupt"], ["untagged"]]);
    let found = rig
        .rows(
            "SELECT t.title FROM tracks_fts f JOIN tracks t ON t.id = f.rowid
               WHERE tracks_fts MATCH 'bjork'",
        )
        .await;
    assert_eq!(found, [["夜に駆ける"]]);

    let art = rig
        .rows("SELECT DISTINCT artwork_hash FROM tracks WHERE artwork_hash IS NOT NULL")
        .await;
    assert_eq!(art.len(), 1, "the same cover is stored once");
    for large in [false, true] {
        let file = ArtworkStore::file(&rig.dir.path().join("art"), &art[0][0], large).unwrap();
        assert!(file.exists());
    }
    assert!(ArtworkStore::file(Path::new("x"), "../../../../secret/file/path/xx", true).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn rescans_only_touch_what_changed() {
    let rig = Rig::new().await;
    let a = rig.put("tone.mp3", "a.mp3");
    let b = rig.put("tone.flac", "sub/b.flac");
    let music = rig.dir.path().join("music");
    let id = rig.db.add_folder(&music).await.unwrap();
    assert_eq!(counts(&rig.scan(id).await), (2, 2, 0, 0));
    assert_eq!(counts(&rig.scan(id).await), (2, 0, 0, 0));

    touch(&a);
    let before = rig
        .rows("SELECT CAST(id AS TEXT) FROM tracks ORDER BY id")
        .await;
    assert_eq!(counts(&rig.scan(id).await), (2, 0, 1, 0));

    // Gone, then back: same row throughout.
    fs::rename(&b, rig.dir.path().join("b.flac")).unwrap();
    assert_eq!(counts(&rig.scan(id).await), (1, 0, 0, 1));
    assert_eq!(rig.db.folders().await.unwrap()[0].missing_count, 1);
    assert_eq!(counts(&rig.scan(id).await), (1, 0, 0, 0));
    fs::rename(rig.dir.path().join("b.flac"), &b).unwrap();
    assert_eq!(counts(&rig.scan(id).await), (2, 0, 0, 0));
    assert_eq!(rig.db.folders().await.unwrap()[0].missing_count, 0);
    assert_eq!(
        rig.rows("SELECT CAST(id AS TEXT) FROM tracks ORDER BY id")
            .await,
        before
    );

    // The whole folder unavailable, as with an unplugged drive.
    let away = rig.dir.path().join("away");
    fs::rename(&music, &away).unwrap();
    assert_eq!(rig.scan(id).await.outcome, ScanOutcome::Offline);
    let status = "SELECT DISTINCT CAST(status AS TEXT) FROM tracks";
    assert_eq!(rig.rows(status).await, [["2"]]);
    assert!(!rig.db.folders().await.unwrap()[0].online);
    fs::rename(&away, &music).unwrap();
    assert_eq!(rig.scan(id).await.outcome, ScanOutcome::Complete);
    assert_eq!(rig.rows(status).await, [["0"]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn moved_and_renamed_files_keep_their_place() {
    let rig = Rig::new().await;
    let a = rig.put("tone.mp3", "in/a.mp3");
    let b = rig.put("tone.flac", "in/b.flac");
    let c = rig.put("tone.ogg", "in/c.ogg");
    let root = rig.dir.path().join("music");
    let inbox = rig.db.add_folder(&root.join("in")).await.unwrap();
    rig.scan(inbox).await;
    let ids = "SELECT CAST(id AS TEXT) FROM tracks ORDER BY id";
    let before = rig.rows(ids).await;
    let id_of = async |like: &'static str| -> i64 { rig.rows(like).await[0][0].parse().unwrap() };
    let a_id = id_of("SELECT CAST(id AS TEXT) FROM tracks WHERE path LIKE '%a.mp3'").await;
    let b_id = id_of("SELECT CAST(id AS TEXT) FROM tracks WHERE path LIKE '%b.flac'").await;
    rig.db.set_favourite(a_id, true).await.unwrap();
    rig.db.create_playlist("Mix", &[b_id, a_id]).await.unwrap();

    // Renamed, and moved into a subfolder.
    fs::create_dir_all(root.join("in/new")).unwrap();
    fs::rename(&a, root.join("in/01 Intro.mp3")).unwrap();
    fs::rename(&b, root.join("in/new/b.flac")).unwrap();
    let report = rig.scan(inbox).await;
    assert_eq!((report.moved, counts(&report)), (2, (3, 0, 0, 0)));
    assert_eq!(rig.rows(ids).await, before);

    // Moved to a folder added later, before the old one is looked at again.
    fs::create_dir_all(root.join("sorted")).unwrap();
    fs::rename(root.join("in/01 Intro.mp3"), root.join("sorted/a.mp3")).unwrap();
    let sorted = rig.db.add_folder(&root.join("sorted")).await.unwrap();
    let report = rig.scan(sorted).await;
    assert_eq!((report.moved, counts(&report)), (1, (1, 0, 0, 0)));
    assert_eq!(counts(&rig.scan(inbox).await), (2, 0, 0, 0));
    assert_eq!(rig.rows(ids).await, before);
    let kept = rig
        .rows(
            "SELECT t.path FROM favourites f JOIN tracks t ON t.id = f.track_id
             JOIN playlist_tracks p ON p.track_id = t.id",
        )
        .await;
    assert_eq!(kept.len(), 1);
    assert!(kept[0][0].ends_with("sorted\\a.mp3"), "{kept:?}");

    // A copy is a new track, because the original is still there.
    fs::copy(&c, root.join("in/copy.ogg")).unwrap();
    let report = rig.scan(inbox).await;
    assert_eq!((report.moved, report.added), (0, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn files_that_swap_names_stay_themselves() {
    let rig = Rig::new().await;
    let one = rig.put("tone.mp3", "1.mp3");
    let two = rig.put("untagged.mp3", "2.mp3");
    touch(&two);
    let music = rig.dir.path().join("music");
    let id = rig.db.add_folder(&music).await.unwrap();
    rig.scan(id).await;
    let tagged = "SELECT CAST(id AS TEXT) FROM tracks WHERE title = 'Test Tone'";
    let before = rig.rows(tagged).await;
    let spare = music.join("x.tmp");
    fs::rename(&one, &spare).unwrap();
    fs::rename(&two, &one).unwrap();
    fs::rename(&spare, &two).unwrap();
    let report = rig.scan(id).await;
    assert_eq!((report.moved, counts(&report)), (2, (2, 0, 0, 0)));
    assert_eq!(rig.rows(tagged).await, before);

    // One file put over another is an edit of the one that was there.
    fs::rename(&two, &one).unwrap();
    let report = rig.scan(id).await;
    assert_eq!((report.moved, counts(&report)), (0, (1, 0, 1, 1)));
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_do_not_overlap_and_can_be_removed() {
    let rig = Rig::new().await;
    rig.put("tone.mp3", "rock/a.mp3");
    rig.put("tone.flac", "jazz/b.flac");
    let music = rig.dir.path().join("music");
    let rock = rig.db.add_folder(&music.join("rock")).await.unwrap();
    rig.scan(rock).await;
    let all = rig.db.add_folder(&music).await.unwrap();
    assert_eq!(rig.db.folders().await.unwrap().len(), 1);
    assert_eq!(
        counts(&rig.scan(all).await),
        (2, 1, 0, 0),
        "the first track is kept, not re-read"
    );
    assert!(rig.db.add_folder(&music.join("jazz")).await.is_err());

    rig.scanner.forget_folder(all).await.unwrap();
    for table in [
        "SELECT path FROM tracks",
        "SELECT title FROM albums",
        "SELECT name FROM artists",
    ] {
        assert!(rig.rows(table).await.is_empty());
    }
    assert!(music.join("rock/a.mp3").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_folder_gets_everything_back_when_it_returns() {
    let rig = Rig::new().await;
    rig.put("tone.mp3", "a.mp3");
    rig.put("tone.flac", "b.flac");
    rig.put("tone.ogg", "c.ogg");
    let music = rig.dir.path().join("music");
    let id = rig.db.add_folder(&music).await.unwrap();
    rig.scan(id).await;
    let list = "SELECT CAST(id AS TEXT) FROM tracks ORDER BY path";
    let ids = async || -> Vec<i64> {
        let rows = rig.rows(list).await;
        rows.iter().map(|r| r[0].parse().unwrap()).collect()
    };
    let first = ids().await;
    rig.db.set_favourite(first[0], true).await.unwrap();
    rig.db.record_play(first[1]).await.unwrap();
    rig.db.record_play(first[1]).await.unwrap();
    let order = [first[2], first[0], first[1], first[0]];
    rig.db.create_playlist("Mix", &order).await.unwrap();
    let state = async || {
        (
            rig.rows("SELECT REPLACE(t.path, RTRIM(t.path, REPLACE(t.path, '\\', '')), '')
                FROM playlist_tracks p JOIN tracks t ON t.id = p.track_id ORDER BY p.position, p.id")
                .await,
            rig.rows("SELECT CAST(f.added_at AS TEXT) FROM favourites f").await,
            rig.rows("SELECT CAST(played_at AS TEXT) FROM playback_history ORDER BY id").await,
        )
    };
    let before = state().await;
    assert_eq!((before.0.len(), before.1.len(), before.2.len()), (4, 1, 2));

    // Removed and added again.
    rig.scanner.forget_folder(id).await.unwrap();
    assert_eq!(state().await, (vec![], vec![], vec![]));
    let id = rig.db.add_folder(&music).await.unwrap();
    rig.scan(id).await;
    assert_eq!(state().await, before);
    let second = ids().await;
    assert!(
        second.iter().all(|id| !first.contains(id)),
        "numbers are not reused: {first:?} {second:?}"
    );
    assert!(rig.rows("SELECT path FROM remembered").await.is_empty());

    // Removed, then added from somewhere else, as when a collection changes drive.
    rig.scanner.forget_folder(id).await.unwrap();
    let elsewhere = rig.dir.path().join("new drive");
    fs::rename(&music, &elsewhere).unwrap();
    let id = rig.db.add_folder(&elsewhere).await.unwrap();
    rig.scan(id).await;
    assert_eq!(state().await, before);

    // Clearing history also clears what was kept for removed folders.
    rig.scanner.forget_folder(id).await.unwrap();
    rig.db.clear_history().await.unwrap();
    let id = rig.db.add_folder(&elsewhere).await.unwrap();
    rig.scan(id).await;
    assert_eq!(state().await, (before.0, before.1, vec![]));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_keeps_what_was_known() {
    let rig = Rig::new().await;
    rig.put("tone.mp3", "a.mp3");
    let id = rig
        .db
        .add_folder(&rig.dir.path().join("music"))
        .await
        .unwrap();
    rig.scan(id).await;
    let report = rig
        .scanner
        .scan(id, Arc::new(AtomicBool::new(true)), |_| {})
        .await
        .unwrap();
    assert_eq!(report.outcome, ScanOutcome::Cancelled);
    assert_eq!(rig.db.folders().await.unwrap()[0].missing_count, 0);
}
