mod common;
use std::{fs, sync::Arc};

use common::fixture;
use sonora_core::{
    db::{
        Db,
        catalog::{AlbumSort, TrackQuery, TrackScope, TrackSort},
    },
    library::Scanner,
};

fn all(scope: TrackScope) -> TrackQuery {
    TrackQuery {
        scope,
        sort: TrackSort::Natural,
        descending: false,
    }
}

async fn library() -> (tempfile::TempDir, Db, Scanner, i64) {
    let dir = tempfile::tempdir().unwrap();
    let music = dir.path().join("music");
    fs::create_dir_all(&music).unwrap();
    for name in [
        "tone.mp3",
        "tone.flac",
        "untagged.mp3",
        "夜に駆ける – Björk.flac",
    ] {
        fs::copy(fixture(name), music.join(name)).unwrap();
    }
    let db = Db::open(&dir.path().join("library.db")).await.unwrap();
    let scanner = Scanner::new(db.clone(), dir.path().join("art"));
    let folder = db.add_folder(&music).await.unwrap();
    scanner.scan(folder, Arc::default(), |_| {}).await.unwrap();
    (dir, db, scanner, folder)
}

#[tokio::test(flavor = "multi_thread")]
async fn browsing_and_search() {
    let (_dir, db, _, _) = library().await;
    let query = all(TrackScope::All);
    assert_eq!(db.summary(&query).await.unwrap().count, 4);
    let counts = db.counts().await.unwrap();
    assert_eq!((counts.tracks, counts.albums, counts.artists), (4, 2, 3));

    for sort in [
        TrackSort::Title,
        TrackSort::Artist,
        TrackSort::Album,
        TrackSort::Duration,
        TrackSort::Added,
    ] {
        let up = db.track_ids(&TrackQuery { sort, ..query }).await.unwrap();
        let mut down = db
            .track_ids(&TrackQuery {
                sort,
                descending: true,
                ..query
            })
            .await
            .unwrap();
        down.reverse();
        assert_eq!(up, down, "{sort:?}");
        let page = db
            .tracks(&TrackQuery { sort, ..query }, 1, 2)
            .await
            .unwrap();
        assert_eq!(page.iter().map(|t| t.id).collect::<Vec<_>>(), up[1..3]);
    }

    let albums = db.albums(AlbumSort::Title, false, 0, 10).await.unwrap();
    assert_eq!(albums[0].title, "Fixture Album");
    assert_eq!(
        (albums[0].artist.as_deref(), albums[0].track_count),
        (Some("Fixture Band"), 2)
    );
    assert!(albums[0].artwork.is_some());
    // The band only appears as an album artist, but its page still lists the music.
    let band = all(TrackScope::Artist {
        id: albums[0].artist_id.unwrap(),
    });
    assert_eq!(db.summary(&band).await.unwrap().count, 2);
    let genre = &db.genres().await.unwrap()[0];
    assert_eq!((genre.name.as_str(), genre.track_count), ("Electronic", 2));
    assert_eq!(
        db.tracks(&all(TrackScope::Genre { id: genre.id }), 0, 9)
            .await
            .unwrap()
            .len(),
        2
    );

    let found = db.search("bjork").await.unwrap();
    assert_eq!((found.tracks.len(), found.artists.len()), (1, 1));
    assert_eq!(db.search("fix alb").await.unwrap().tracks.len(), 2);
    assert_eq!(db.search("夜に").await.unwrap().tracks.len(), 1);
    assert_eq!(db.search("100%_\" OR").await.unwrap().tracks.len(), 0);
    assert_eq!(db.search("  ").await.unwrap().tracks.len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn playlists_favourites_and_history_survive_missing_files() {
    let (dir, db, scanner, folder) = library().await;
    let ids = db.track_ids(&all(TrackScope::All)).await.unwrap();

    assert!(db.create_playlist("  ", &[]).await.is_err());
    let list = db
        .create_playlist(" Evening ", &[ids[0], ids[1]])
        .await
        .unwrap();
    db.add_to_playlist(list, &[ids[0], ids[2], 999_999])
        .await
        .unwrap();
    let query = all(TrackScope::Playlist { id: list });
    let order = async || db.track_ids(&query).await.unwrap();
    assert_eq!(order().await, [ids[0], ids[1], ids[0], ids[2]]);

    let rows = db.tracks(&query, 0, 10).await.unwrap();
    db.move_in_playlist(list, rows[3].entry_id.unwrap(), 0)
        .await
        .unwrap();
    assert_eq!(order().await, [ids[2], ids[0], ids[1], ids[0]]);
    db.remove_from_playlist(list, &[rows[0].entry_id.unwrap()])
        .await
        .unwrap();
    assert_eq!(order().await, [ids[2], ids[1], ids[0]]);
    db.rename_playlist(list, "Night").await.unwrap();
    let saved = &db.playlists().await.unwrap()[0];
    assert_eq!((saved.name.as_str(), saved.track_count), ("Night", 3));

    db.set_favourite(ids[1], true).await.unwrap();
    db.set_favourite(ids[1], true).await.unwrap();
    for id in [ids[0], ids[1], ids[0], 999_999] {
        db.record_play(id).await.unwrap();
    }
    assert_eq!(
        db.track_ids(&all(TrackScope::History)).await.unwrap(),
        [ids[0], ids[1]]
    );

    // Take the favourite's file away.
    let path = db.track_path(ids[1]).await.unwrap();
    fs::rename(&path, dir.path().join("elsewhere")).unwrap();
    scanner.scan(folder, Arc::default(), |_| {}).await.unwrap();
    let favourite = &db.tracks(&all(TrackScope::Favourites), 0, 9).await.unwrap()[0];
    assert_eq!((favourite.id, favourite.status), (ids[1], 1));
    assert_eq!(order().await, [ids[2], ids[1], ids[0]]);

    assert_eq!(
        db.playable_ids(&query, Some(2)).await.unwrap(),
        (vec![ids[2], ids[0]], Some(1))
    );
    assert_eq!(
        db.playable_ids(&query, Some(1)).await.unwrap(),
        (vec![ids[2], ids[1], ids[0]], Some(1)),
        "a missing track that was asked for stays, so the listener is told"
    );

    db.clear_history().await.unwrap();
    assert!(
        db.track_ids(&all(TrackScope::History))
            .await
            .unwrap()
            .is_empty()
    );
    db.delete_playlist(list).await.unwrap();
    assert!(db.playlists().await.unwrap().is_empty());
}
