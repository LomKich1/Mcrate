use super::*;

fn fixture(name: &str) -> (std::path::PathBuf, Arc<MusicLibrary>, Arc<OnlineCatalog>) {
    let path = std::env::temp_dir().join(format!("mcrate-import-{name}-{}", std::process::id()));
    let dir = path.to_string_lossy().into_owned();
    (path, MusicLibrary::open(dir.clone()), OnlineCatalog::open(dir).unwrap())
}

fn song(title: &str) -> SongInfo {
    SongInfo {
        id: format!("local:content://fixture/{title}"),
        title: title.into(),
        artist: "Example".into(),
        cover: None,
        duration_ms: 180000,
        album: None,
        artist_id: None,
        genres: vec![],
    }
}

#[test]
fn review_preserves_order_and_never_edits_queue_or_likes() {
    let (path, library, catalog) = fixture("confirm");
    library.append(vec![song("First"), song("Second")]);
    let before = library.playlist().tracks;
    let job = TransferJob::create();
    let csv = b"Artist,Track Name\nExample,Second\nExample,Second\n,First\nExample,Absent\nA,https://example.org/private";
    let result = catalog.import_file(library.clone(), job.clone(), "local".into(), "list.csv".into(), csv.to_vec());
    assert_eq!((job.progress().done, result.duplicates, result.skipped), (4, 1, 1));
    assert_eq!(result.missing, ["Example — Absent"]);
    assert_eq!(result.matches.len(), 2);
    assert!(result.matches[0].confident && !result.matches[1].confident);
    assert!(library.collection().playlists.is_empty());
    let songs = vec![song("Second"), song("First")];
    assert_eq!(library.save_import(None, "New".into(), vec![result.matches[0].song.clone()]), Some(1));
    let id = library.collection().playlists[0].id;
    assert_eq!(library.save_import(Some(id), String::new(), songs.clone()), Some(1));
    assert_eq!(library.save_import(Some(id), String::new(), songs.clone()), Some(0));
    assert_eq!(library.save_import(None, "Empty".into(), vec![]), None);
    assert_eq!(library.save_import(Some(id + 1), "Deleted".into(), songs.clone()), None);
    let reopened = MusicLibrary::open(path.to_string_lossy().into_owned());
    assert_eq!(reopened.collection().playlists[0].songs, songs);
    assert_eq!(reopened.playlist().tracks, before);
    assert!(reopened.collection().likes.is_empty());
    let _ = std::fs::remove_dir_all(path);
}

#[test]
fn link_validation_and_cancel_do_not_send_requests() {
    let (path, library, catalog) = fixture("cancel");
    for (url, source) in [
        ("https://music.yandex.ru/album/2/track/7", "yandex"),
        ("https://vk.com/audio-1_2", "vk"),
        ("https://www.deezer.com/playlist/42", "deezer"),
    ] {
        assert_eq!(import_source(url.into()).as_deref(), Some(source));
    }
    assert!(import_source("https://vk.com.invalid/audio-1_2".into()).is_none());
    let job = TransferJob::create();
    let report = catalog.import_link(library.clone(), job.clone(), "local".into(), "https://vk.com/audio-1_2".into(), None);
    assert!(report.message.unwrap().contains("токена"));
    job.cancel();
    let report = catalog.import_file(library.clone(), job, "soundcloud".into(), "list.txt".into(), b"A,B".to_vec());
    assert_eq!(report.message.as_deref(), Some("Поиск отменён"));
    assert!(library.collection().playlists.is_empty());
    let _ = std::fs::remove_dir_all(path);
}

#[test]
fn android_export_reader_obeys_size_limit_and_ignores_spotify_urls() {
    assert!(parse_list_bytes("List.csv", &vec![b'a'; 8 * 1024 * 1024 + 1]).is_err());
    let data = br#"{"tracks":[{"artist":"A","track":"First","uri":"spotify:track:1"},{"track":"spotify:track:2"}]}"#;
    let list = parse_list_bytes("YourLibrary.json", data).unwrap();
    assert_eq!((list.entries.len(), list.skipped), (1, 1));
    assert_eq!(list.entries[0].title, "First");
}
