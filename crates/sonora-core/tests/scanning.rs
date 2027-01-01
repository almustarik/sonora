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
