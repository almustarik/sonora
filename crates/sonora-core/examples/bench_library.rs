//! Times library queries on generated libraries of growing size.
//! Run: cargo run --release -p sonora-core --example bench_library [-- <tracks>...]
//! `--keep <dir>` leaves the last library there, for trying the app at scale.

use std::time::Instant;

use sonora_core::{
    audio::queue::Queue,
    db::{
        Db,
        catalog::{AlbumSort, TrackQuery, TrackScope, TrackSort},
    },
    library::text::{match_key, sort_key},
};
use sqlx::{Connection, SqliteConnection};

const WORDS: [&str; 40] = [
    "Amber", "River", "Ghost", "Electric", "Silent", "Golden", "Paper", "Winter", "Neon", "Ocean",
    "Broken", "Velvet", "Crystal", "Midnight", "Summer", "Shadow", "Thunder", "Lonely", "Distant",
    "Scarlet", "Hollow", "Wild", "Burning", "Frozen", "Secret", "Silver", "Falling", "Dancing",
    "Empty", "Rising", "Björk", "Émile", "Łódź", "夜", "Über", "Stone", "Garden", "Mirror", "Echo",
    "Harbour",
];

fn words(mut seed: usize, count: usize) -> String {
    let mut out = Vec::new();
    for _ in 0..count {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        out.push(WORDS[(seed >> 33) % WORDS.len()]);
    }
    out.join(" ")
}

async fn fill(path: &std::path::Path, tracks: usize) {
    let mut c = SqliteConnection::connect(&format!("sqlite:{}", path.display()))
        .await
        .unwrap();
    let mut tx = c.begin().await.unwrap();
    sqlx::query("INSERT INTO folders(id, path, added_at) VALUES (1, 'Z:\\Generated', 0)")
        .execute(&mut *tx)
        .await
        .unwrap();
    let (artists, albums) = ((tracks / 60).max(1), (tracks / 11).max(1));
    for n in 1..=artists {
        let name = format!("{} {n}", words(n, 2));
        sqlx::query("INSERT INTO artists(id, name, name_key, sort_key) VALUES (?, ?, ?, ?)")
            .bind(n as i64)
            .bind(&name)
            .bind(match_key(&name))
            .bind(sort_key(&name))
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    for n in 1..=albums {
        let title = words(n + 7_000_000, 3);
        sqlx::query(
            "INSERT INTO albums(id, title, title_key, artist_id, group_key, year, added_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(n as i64)
        .bind(&title)
        .bind(sort_key(&title))
        .bind((n % artists + 1) as i64)
        .bind(format!("g{n}"))
        .bind((1960 + n % 65) as i64)
        .bind(n as i64)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    for n in 0..tracks {
        let (album, title) = (n / 11 % albums + 1, words(n + 99, 3));
        let (artist, album_title) = (album % artists + 1, words(album + 7_000_000, 3));
        let name = format!("{} {artist}", words(artist, 2));
        sqlx::query(
            "INSERT INTO tracks(folder_id, path, file_size, modified_ms, title, artist_name,
                 album_title, title_key, artist_key, album_key, artist_id, album_id, track_no,
                 disc_no, duration_ms, format, sample_rate, added_at)
             VALUES (1, ?, 1, 1, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, 'FLAC', 44100, ?)",
        )
        .bind(format!("Z:\\Generated\\{n}.flac"))
        .bind(&title)
        .bind(&name)
        .bind(&album_title)
        .bind(sort_key(&title))
        .bind(sort_key(&name))
        .bind(sort_key(&album_title))
        .bind(artist as i64)
        .bind(album as i64)
        .bind((n % 11 + 1) as i64)
        .bind((120_000 + n * 7919 % 300_000) as i64)
        .bind(n as i64)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    sqlx::query("PRAGMA optimize")
        .execute(&mut c)
        .await
        .unwrap();
}

/// Median and worst of repeated runs, in milliseconds.
macro_rules! time {
    ($name:expr, $limit:expr, $work:expr) => {{
        let mut runs: Vec<f64> = Vec::new();
        for _ in 0..15 {
            let start = Instant::now();
            $work;
            runs.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        runs.sort_by(f64::total_cmp);
        let (median, worst) = (runs[7], runs[14]);
        let verdict = if worst <= $limit { "ok" } else { "OVER" };
        println!(
            "  {:<34} {median:>8.2} {worst:>8.2}   {verdict} (limit {})",
            $name, $limit
        );
    }};
}

#[tokio::main]
async fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let keep = args.iter().position(|a| a == "--keep").map(|i| {
        args.remove(i);
        args.remove(i)
    });
    let mut sizes: Vec<usize> = args.iter().map(|a| a.parse().expect("a number")).collect();
    if sizes.is_empty() {
        sizes = vec![1_000, 10_000, 50_000, 100_000];
    }
    for size in sizes {
        let temp = tempfile::tempdir().unwrap();
        let dir = keep.as_ref().map_or(temp.path().to_owned(), Into::into);
        let path = dir.join("library.db");
        let db = Db::open(&path).await.unwrap();
        fill(&path, size).await;
        let bytes = std::fs::metadata(&path).unwrap().len();
        println!(
            "\n{size} tracks, {} MB                 median    worst ms",
            bytes / 1_048_576
        );
        let all = TrackQuery {
            scope: TrackScope::All,
            sort: TrackSort::Title,
            descending: false,
        };
        time!(
            "first page by title",
            50.0,
            db.tracks(&all, 0, 100).await.unwrap()
        );
        for sort in [
            TrackSort::Title,
            TrackSort::Artist,
            TrackSort::Album,
            TrackSort::Duration,
        ] {
            let q = TrackQuery {
                sort,
                descending: true,
                ..all
            };
            let deep = size as i64 - 100;
            time!(
                format!("last page by {sort:?}, reversed"),
                50.0,
                db.tracks(&q, deep, 100).await.unwrap()
            );
        }
        time!("list summary", 50.0, db.summary(&all).await.unwrap());
        for text in ["a", "am", "amber", "amber riv", "bjork", "夜", "zzzz"] {
            time!(
                format!("search '{text}'"),
                100.0,
                db.search(text).await.unwrap()
            );
        }
        time!("albums by artist, last page", 50.0, {
            db.albums(AlbumSort::Artist, false, (size / 11) as i64 - 60, 60)
                .await
                .unwrap()
        });
        time!(
            "artists, last page",
            50.0,
            db.artists((size / 60) as i64 - 60, 60).await.unwrap()
        );
        time!("play everything (ids + queue)", 100.0, {
            let (ids, start) = db.playable_ids(&all, Some(size / 2)).await.unwrap();
            let mut queue = Queue::default();
            queue.set_shuffle(true);
            queue.replace(&ids, start);
        });
        db.close().await;
    }
}
