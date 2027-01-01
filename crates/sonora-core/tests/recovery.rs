use std::{fs, path::Path, time::Duration};

use sonora_core::db::{
    Db,
    safety::{self, BackUp, Recovery},
};
use sqlx::{Connection, SqliteConnection};

const NOW: Duration = Duration::ZERO;

fn copies(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut all: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().path())
        .collect();
    all.sort();
    all
}

/// Ruins one index, as a failing disk might. The library still opens, so nothing looks wrong.
async fn damage(path: &Path) {
    let mut c = SqliteConnection::connect(&format!("sqlite:{}", path.display()))
        .await
        .unwrap();
    let sql = "SELECT rootpage FROM sqlite_master WHERE name = 'playback_history_track'";
    let page: i64 = sqlx::query_scalar(sql).fetch_one(&mut c).await.unwrap();
    let size: i64 = sqlx::query_scalar("PRAGMA page_size")
        .fetch_one(&mut c)
        .await
        .unwrap();
    c.close().await.unwrap();
    let mut bytes = fs::read(path).unwrap();
    let from = ((page - 1) * size) as usize;
    bytes[from..from + size as usize].fill(0xA5);
    fs::write(path, bytes).unwrap();
}

async fn names(db: &Db) -> Vec<String> {
    let lists = db.playlists().await.unwrap();
    lists.into_iter().map(|p| p.name).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_are_made_when_due_and_old_ones_go() {
    let dir = tempfile::tempdir().unwrap();
    let (path, backups) = (dir.path().join("library.db"), dir.path().join("backups"));
    let (db, recovery) = safety::open(&path, &backups).await.unwrap();
    assert_eq!(recovery, None);
    assert!(copies(&backups).is_empty(), "a new library needs no copy");

    let day = safety::BACK_UP_EVERY;
    assert_eq!(db.back_up(&backups, day).await.unwrap(), BackUp::Made);
    assert_eq!(db.back_up(&backups, day).await.unwrap(), BackUp::NotDue);
    let first = copies(&backups);
    for _ in 0..4 {
        tokio::time::sleep(Duration::from_millis(3)).await;
        assert_eq!(db.back_up(&backups, NOW).await.unwrap(), BackUp::Made);
    }
    let left = copies(&backups);
    assert_eq!(left.len(), 3);
    assert!(!left.contains(&first[0]));
    db.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ruined_library_goes_back_to_its_last_good_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (path, backups) = (dir.path().join("library.db"), dir.path().join("backups"));
    let db = Db::open(&path).await.unwrap();
    db.create_playlist("Saved", &[]).await.unwrap();
    db.back_up(&backups, NOW).await.unwrap();
    db.create_playlist("Too late", &[]).await.unwrap();
    db.close().await;
    // The newest copy is ruined as well, so the one before it has to do.
    fs::write(backups.join("library-9999999999999.db"), "nonsense").unwrap();
    fs::write(&path, "this is not a database, it is a ruined file").unwrap();

    let (db, recovery) = safety::open(&path, &backups).await.unwrap();
    let Some(Recovery::Restored { at, kept }) = recovery else {
        panic!("{recovery:?}")
    };
    assert!(at > 0 && at < 9_999_999_999_999);
    assert_eq!(names(&db).await, ["Saved"]);
    assert!(
        fs::read_to_string(Path::new(&kept).join("library.db"))
            .unwrap()
            .starts_with("this is not"),
        "the damaged file is kept"
    );
    db.close().await;
    let (db, recovery) = safety::open(&path, &backups).await.unwrap();
    assert_eq!(recovery, None, "it is only mentioned once");
    db.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn damage_found_while_running_is_dealt_with_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let (path, backups) = (dir.path().join("library.db"), dir.path().join("backups"));
    let db = Db::open(&path).await.unwrap();
    db.create_playlist("Saved", &[]).await.unwrap();
    db.back_up(&backups, NOW).await.unwrap();
    db.close().await;
    let good = copies(&backups);
    damage(&path).await;

    let db = Db::open(&path).await.unwrap();
    assert_eq!(db.back_up(&backups, NOW).await.unwrap(), BackUp::Damaged);
    assert_eq!(copies(&backups), good, "good copies are never pushed out");
    db.close().await;
    let (db, recovery) = safety::open(&path, &backups).await.unwrap();
    assert!(matches!(recovery, Some(Recovery::Restored { .. })));
    assert_eq!(names(&db).await, ["Saved"]);
    db.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_copy_the_library_starts_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    fs::write(&path, "ruined, and never backed up before that").unwrap();
    let (db, recovery) = safety::open(&path, &dir.path().join("backups"))
        .await
        .unwrap();
    let Some(Recovery::StartedOver { kept }) = recovery else {
        panic!("{recovery:?}")
    };
    assert!(Path::new(&kept).join("library.db").exists());
    assert!(names(&db).await.is_empty());
    db.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn other_problems_never_replace_the_library() {
    let dir = tempfile::tempdir().unwrap();
    // A folder in the library's place cannot be opened, but it is not damage.
    let path = dir.path().join("library.db");
    fs::create_dir(&path).unwrap();
    assert!(
        safety::open(&path, &dir.path().join("backups"))
            .await
            .is_err()
    );
    assert!(path.is_dir());
}

#[tokio::test(flavor = "multi_thread")]
async fn upgrading_keeps_everything_and_makes_a_copy_first() {
    let dir = tempfile::tempdir().unwrap();
    let (path, backups) = (dir.path().join("library.db"), dir.path().join("backups"));
    // A library as the first release left it.
    let old = dir.path().join("old");
    fs::create_dir(&old).unwrap();
    let first = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations/0001_initial.sql");
    fs::copy(first, old.join("0001_initial.sql")).unwrap();
    let url = format!("sqlite:{}?mode=rwc", path.display());
    let mut c = SqliteConnection::connect(&url).await.unwrap();
    let migrator = sqlx::migrate::Migrator::new(old.as_path()).await.unwrap();
    migrator.run(&mut c).await.unwrap();
    sqlx::query("INSERT INTO playlists(name, created_at, updated_at) VALUES ('Old', 0, 0)")
        .execute(&mut c)
        .await
        .unwrap();
    c.close().await.unwrap();

    let (db, recovery) = safety::open(&path, &backups).await.unwrap();
    assert_eq!((recovery, copies(&backups).len()), (None, 1));
    assert_eq!(names(&db).await, ["Old"]);
    db.close().await;
    let (db, _) = safety::open(&path, &backups).await.unwrap();
    assert_eq!(copies(&backups).len(), 1, "only when there is an upgrade");
    db.close().await;
}
