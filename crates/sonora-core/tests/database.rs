use sonora_core::db::Db;

#[tokio::test]
async fn opens_migrates_and_persists() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/library.db");

    let db = Db::open(&path).await.unwrap();
    assert!(db.is_intact().await.unwrap());
    assert_eq!(db.setting::<f32>("volume").await.unwrap(), None);
    db.set_setting("volume", &0.5_f32).await.unwrap();
    db.set_setting("volume", &0.7_f32).await.unwrap();
    db.close().await;

    let db = Db::open(&path).await.unwrap();
    assert_eq!(db.setting::<f32>("volume").await.unwrap(), Some(0.7));
    db.close().await;
}
