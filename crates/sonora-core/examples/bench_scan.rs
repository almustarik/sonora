//! Times scanning real, individually tagged files, then a rescan with nothing changed.
//! Run: cargo run --release -p sonora-core --example bench_scan [-- <files>]

use std::{path::Path, sync::Arc, time::Instant};

use lofty::{
    config::WriteOptions,
    file::TaggedFileExt,
    tag::{Accessor, TagExt},
};
use sonora_core::{db::Db, library::Scanner};

#[tokio::main]
async fn main() {
    let files: usize = std::env::args()
        .nth(1)
        .map_or(10_000, |n| n.parse().expect("a number"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/generated");
    let source = std::fs::read(root.join("tone.mp3")).expect("run scripts/make-fixtures.sh first");
    let temp = tempfile::tempdir().unwrap();
    let music = temp.path().join("music");
    for n in 0..files {
        let (artist, album) = (n / 110, n / 11);
        let dir = music.join(format!("Artist {artist}/Album {album}"));
        if n % 11 == 0 {
            std::fs::create_dir_all(&dir).unwrap();
        }
        let path = dir.join(format!("{:02}.mp3", n % 11 + 1));
        std::fs::write(&path, &source).unwrap();
        let mut tagged = lofty::read_from_path(&path).unwrap();
        let tag = tagged.primary_tag_mut().unwrap();
        tag.set_title(format!("Track {n}"));
        tag.set_artist(format!("Artist {artist}"));
        tag.set_album(format!("Album {album}"));
        tag.save_to_path(&path, WriteOptions::default()).unwrap();
    }
    println!("{files} files of about {} KB", source.len() / 1024);

    let db = Db::open(&temp.path().join("library.db")).await.unwrap();
    let folder = db.add_folder(&music).await.unwrap();
    let scanner = Scanner::new(db.clone(), temp.path().join("artwork"));
    for pass in ["first scan", "nothing changed"] {
        let start = Instant::now();
        let report = scanner.scan(folder, Arc::default(), |_| {}).await.unwrap();
        let took = start.elapsed().as_secs_f64();
        println!(
            "{pass:<16} {took:>6.2} s  {:>7.0} files/s  added {} updated {} failed {}",
            files as f64 / took,
            report.added,
            report.updated,
            report.failed
        );
    }
    db.close().await;
}
