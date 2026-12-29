//! Общее хранилище плеера. Kotlin открывает документы, но не формирует пути к файлам данных.
//! На диск попадают идентификаторы и метаданные, а не временные адреса аудиопотоков.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use mcrate_core::drops::Drops;
use mcrate_core::queue_persist::{from_saved, to_saved};
use mcrate_core::{AlbumKind, AlbumRef, ArtistRef, Downloads, History, Likes, PlayQueue, Playlists, ProviderKind, QueueStore, Track};
use online::{SongInfo, key};

mod account;
mod artist;
mod imports;
mod lyrics;
mod online;
mod palette;
mod pcm_normalizer;
mod share;
mod shelves;
pub use online::OnlineCatalog;
pub use pcm_normalizer::PcmNormalizer;

uniffi::setup_scaffolding!();

#[derive(uniffi::Record)]
pub struct PlaylistState {
    pub tracks: Vec<SongInfo>,
    pub position: u32,
}

#[derive(uniffi::Record)]
pub struct CollectionState {
    pub local: Vec<SongInfo>,
    pub likes: Vec<SongInfo>,
    pub history: Vec<SongInfo>,
    pub mixes: Vec<shelves::Shelf>,
    pub picks: Vec<shelves::Shelf>,
    pub playlists: Vec<UserPlaylist>,
    pub downloads: Vec<SongInfo>,
    pub albums: Vec<shelves::Shelf>,
}

#[derive(uniffi::Record)]
pub struct UserPlaylist {
    pub id: u64,
    pub name: String,
    pub songs: Vec<SongInfo>,
}

struct Library {
    queue: PlayQueue<Track>,
    documents: PlayQueue<Track>,
    likes: Likes,
    history: History,
    drops: Drops,
    recommendations: shelves::Recommendations,
    playlists: Playlists,
    downloads: Downloads,
}

/// Media3 получает проекцию порядка Rust, включая совпадающие названия из разных сервисов.
#[derive(uniffi::Object)]
pub struct MusicLibrary {
    state: Mutex<Library>,
    store: QueueStore,
    documents: QueueStore,
}

fn track(info: SongInfo) -> Option<Track> {
    let (provider, id) = key(&info.id).ok()?;
    if !matches!(provider, ProviderKind::Local | ProviderKind::SoundCloud | ProviderKind::YoutubeMusic) {
        return None;
    }
    let cover_url =
        info.cover.filter(|url| if provider == ProviderKind::Local { url.starts_with("file://") } else { url.starts_with("https://") });
    Some(Track {
        id: id.into(),
        provider,
        title: info.title,
        genres: info.genres,
        album: info.album.filter(|t| !t.trim().is_empty()).map(|title| AlbumRef {
            provider,
            title,
            id: String::new(),
            kind: AlbumKind::Album,
        }),
        artist_refs: info.artist_id.map(|id| ArtistRef::new(&info.artist, provider, Some(id))).into_iter().collect(),
        artists: (!info.artist.is_empty()).then_some(info.artist).into_iter().collect(),
        duration_secs: (info.duration_ms / 1000).clamp(0, u32::MAX as i64) as u32,
        cover_url,
        ..Track::default()
    })
}

impl MusicLibrary {
    fn lock(&self) -> MutexGuard<'_, Library> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn extend_queue(queue: &mut PlayQueue<Track>, items: impl IntoIterator<Item = Track>, store: &QueueStore) {
    let mut ids: std::collections::HashSet<_> = queue.snapshot().items.into_iter().map(|t| (t.provider, t.id)).collect();
    let before = queue.revision();
    for item in items {
        if ids.insert((item.provider, item.id.clone())) {
            queue.push(item);
        }
    }
    if queue.revision() != before {
        store.save(&to_saved(queue.snapshot()));
    }
}

#[uniffi::export]
impl MusicLibrary {
    #[uniffi::constructor]
    pub fn open(files_dir: String) -> Arc<Self> {
        let dir = PathBuf::from(files_dir);
        let store = QueueStore::new(Some(dir.join("queue.txt")));
        let mut queue = PlayQueue::new();
        if let Some(saved) = store.load() {
            queue.restore(from_saved(saved));
        }
        let likes = Likes::open(Some(dir.join("likes.txt")));
        let history = History::open(Some(dir.join("history.txt")));
        // До разделения хранилищ локальные документы существовали только в очереди.
        let files = QueueStore::new(Some(dir.join("documents.txt")));
        let mut documents = PlayQueue::new();
        if let Some(saved) = files.load() {
            documents.restore(from_saved(saved));
        }
        let old = queue.snapshot().items.into_iter().filter(|t| t.provider == ProviderKind::Local);
        extend_queue(&mut documents, old, &files);
        let playlists = Playlists::open(Some(dir.join("playlists.txt")));
        let downloads = Downloads::open(Some(dir.join("downloads.txt")));
        let drops = Drops::open(Some(dir.join("drops.txt")));
        let recommendations = shelves::Recommendations::open(dir.join("tags.txt"));
        Arc::new(Self {
            state: Mutex::new(Library { queue, documents, likes, history, drops, recommendations, playlists, downloads }),
            store,
            documents: files,
        })
    }

    pub fn playlist(&self) -> PlaylistState {
        let snap = self.lock().queue.snapshot();
        let tracks = snap.order.iter().map(|&i| SongInfo::from(&snap.items[i])).collect();
        PlaylistState { tracks, position: snap.pos as u32 }
    }

    pub fn collection(&self) -> CollectionState {
        let state = self.lock();
        let documents = state.documents.snapshot().items;
        let local = documents.iter().map(SongInfo::from).collect();
        let likes = state.likes.items().iter().map(SongInfo::from).collect();
        let history = state.history.items().iter().map(SongInfo::from).collect();
        let (mixes, picks) = shelves::build(&state, &documents);
        let playlists = state
            .playlists
            .list()
            .iter()
            .map(|p| UserPlaylist { id: p.id, name: p.name.clone(), songs: p.tracks.iter().map(SongInfo::from).collect() })
            .collect();
        let downloads = state.downloads.items().iter().map(SongInfo::from).collect();
        let albums = shelves::albums(&state, &documents);
        CollectionState { local, likes, history, mixes, picks, playlists, downloads, albums }
    }

    pub fn drop_tracks(&self, day: i64, weekly: bool, preview: bool) -> Vec<SongInfo> {
        let mut state = self.lock();
        let mut pool = state.queue.snapshot().items;
        pool.extend_from_slice(&state.recommendations.candidates);
        pool.extend(state.documents.snapshot().items);
        pool.extend_from_slice(state.likes.items());
        pool.extend_from_slice(state.downloads.items());
        pool.extend(state.playlists.list().iter().flat_map(|p| p.tracks.iter().cloned()));
        let Library { drops, likes, .. } = &mut *state;
        let tracks = if preview { drops.preview(day, weekly, &pool, likes) } else { drops.selection(day, weekly, &pool, likes) };
        tracks.iter().map(SongInfo::from).collect()
    }

    pub fn create_playlist(&self, name: String, song: Option<SongInfo>) -> bool {
        let tracks: Vec<_> = song.and_then(track).into_iter().collect();
        self.lock().playlists.create_with(&name, &tracks).is_some()
    }

    /// Сохраняет облачный плейлист в избранное по локальному id, не создавая повторную копию.
    pub fn favorite_playlist_copy(&self, name: String, songs: Vec<SongInfo>) -> Option<u64> {
        let name = name.trim();
        if name.is_empty() || songs.is_empty() {
            return None;
        }
        let mut tracks = songs.into_iter().map(track).collect::<Option<Vec<_>>>()?;
        let mut seen = std::collections::HashSet::new();
        tracks.retain(|t| seen.insert((t.provider, t.id.clone())));

        let mut state = self.lock();
        let lists = &mut state.playlists;
        let existing = lists
            .list()
            .iter()
            .find(|p| p.name == name && p.tracks.iter().map(|t| (t.provider, &t.id)).eq(tracks.iter().map(|t| (t.provider, &t.id))));
        let id = match existing {
            Some(p) => p.id,
            None => lists.create_with(name, &tracks)?,
        };
        if !lists.is_favorite(id) {
            lists.toggle_favorite(id);
        }
        Some(id)
    }

    pub fn toggle_favorite_playlist(&self, id: u64) {
        self.lock().playlists.toggle_favorite(id);
    }

    pub fn favorite_playlist_ids(&self) -> Vec<u64> {
        let state = self.lock();
        state.playlists.list().iter().filter(|p| state.playlists.is_favorite(p.id)).map(|p| p.id).collect()
    }

    pub fn change_playlist(&self, id: u64, song: SongInfo, add: bool) -> bool {
        let Some(item) = track(song) else { return false };
        let mut state = self.lock();
        if add { state.playlists.add_track(id, &item) } else { state.playlists.remove_track(id, item.provider, &item.id) }
    }

    pub fn move_playlist_track(&self, id: u64, song: SongInfo, to: u32) -> bool {
        let Some(item) = track(song) else { return false };
        self.lock().playlists.move_track(id, item.provider, &item.id, to as usize)
    }

    pub fn rename_playlist(&self, id: u64, name: String) -> bool {
        self.lock().playlists.rename(id, &name)
    }

    pub fn delete_playlist(&self, id: u64) -> bool {
        self.lock().playlists.delete(id)
    }

    pub fn set_downloaded(&self, song: SongInfo, saved: bool) {
        if let Some(item) = track(song) {
            let mut state = self.lock();
            if saved {
                state.downloads.add(&item);
            } else {
                state.downloads.remove(item.provider, &item.id);
            }
        }
    }

    pub fn append(&self, tracks: Vec<SongInfo>) {
        let mut state = self.lock();
        let items: Vec<_> = tracks.into_iter().filter_map(track).collect();
        extend_queue(&mut state.documents, items.iter().filter(|t| t.provider == ProviderKind::Local).cloned(), &self.documents);
        extend_queue(&mut state.queue, items, &self.store);
    }

    /// При выборе трека заменяем очередь именно списком, из которого его открыли.
    pub fn play_list(&self, tracks: Vec<SongInfo>, selected: u32) -> bool {
        let selected = selected as usize;
        let mut start = None;
        let mut items = Vec::with_capacity(tracks.len());
        for (index, song) in tracks.into_iter().enumerate() {
            if let Some(item) = track(song) {
                if index == selected {
                    start = Some(items.len());
                }
                items.push(item);
            }
        }
        let Some(start) = start else { return false };
        let mut state = self.lock();
        state.queue.set(items, start);
        self.store.save(&to_saved(state.queue.snapshot()));
        true
    }

    pub fn select(&self, position: u32) {
        let mut state = self.lock();
        let queue = &mut state.queue;
        let position = position as usize;
        if position < queue.len() && position != queue.index() {
            let mut snap = queue.snapshot();
            snap.pos = position;
            queue.restore(snap);
            self.store.save(&to_saved(queue.snapshot()));
        }
    }

    pub fn like_tracks(&self, songs: Vec<SongInfo>) -> u32 {
        self.lock().likes.add_tracks(songs.into_iter().filter_map(track)) as u32
    }

    /// Только локальное добавление: исчезновение записи в сетевом ответе не снимает лайк.
    pub fn import_cloud_likes(&self, service: String, songs: Vec<SongInfo>) -> u32 {
        let provider = match service.as_str() {
            "soundcloud" => ProviderKind::SoundCloud,
            "youtube-music" => ProviderKind::YoutubeMusic,
            _ => return 0,
        };
        self.lock().likes.import_cloud(provider, songs.into_iter().filter_map(track)) as u32
    }

    pub fn toggle_like(&self, song: SongInfo) {
        if let Some(track) = track(song) {
            self.lock().likes.toggle(&track);
        }
    }

    /// Вызывается после начала звука, а не при выборе трека или восстановлении очереди.
    pub fn played(&self, media_id: String, day: i64) {
        let mut state = self.lock();
        if let Some(item) = state.queue.current().filter(|t| SongInfo::from(*t).id == media_id).cloned() {
            state.drops.played(day, &item);
            state.history.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> SongInfo {
        SongInfo {
            id: id.into(),
            title: "Один\tзаголовок".into(),
            artist: "Исполнитель".into(),
            cover: None,
            duration_ms: 123000,
            album: None,
            artist_id: None,
            genres: vec!["House".into()],
        }
    }

    #[test]
    fn cloud_snapshots_only_add_local_likes_and_keep_manual_removals() {
        let dir = std::env::temp_dir().join(format!("mcrate-cloud-likes-{}", std::process::id()));
        let open = || MusicLibrary::open(dir.to_string_lossy().into_owned());
        let a = song("soundcloud:15");
        let b = song("youtube-music:aB_123-xYz0");
        let library = open();
        let batch = vec![a.clone(), b.clone(), a.clone()];
        assert_eq!(library.import_cloud_likes("soundcloud".into(), batch.clone()), 1);
        assert_eq!(library.import_cloud_likes("youtube-music".into(), batch.clone()), 1);
        assert_eq!(library.import_cloud_likes("soundcloud".into(), vec![]), 0);
        assert_eq!(open().collection().likes, [a.clone(), b.clone()]);
        library.toggle_like(a);
        let fresh = open();
        assert_eq!(fresh.import_cloud_likes("soundcloud".into(), batch), 0);
        assert_eq!(fresh.collection().likes, [b]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn like_tracks_skips_invalid_and_existing_songs_and_persists_order() {
        let dir = std::env::temp_dir().join(format!("mcrate-bulk-likes-{}", std::process::id()));
        let open = || MusicLibrary::open(dir.to_string_lossy().into_owned());
        let library = open();
        let old = song("soundcloud:1");
        let a = song("soundcloud:2");
        let b = song("youtube-music:2");
        library.toggle_like(old.clone());
        let batch = vec![a.clone(), old.clone(), song("local:file:///invalid"), b.clone(), a.clone()];
        assert_eq!(library.like_tracks(batch.clone()), 2);
        let fresh = open();
        assert_eq!(fresh.like_tracks(batch), 0);
        assert_eq!(fresh.like_tracks(vec![]), 0);
        assert_eq!(fresh.collection().likes, [a, b, old]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn favorite_playlist_copy_reuses_only_matching_name_and_ordered_song_ids() {
        let dir = std::env::temp_dir().join(format!("mcrate-favorite-copy-{}", std::process::id()));
        let open = || MusicLibrary::open(dir.to_string_lossy().into_owned());
        let library = open();
        let a = song("soundcloud:1");
        let b = song("youtube-music:1");
        assert!(library.create_playlist("Микс".into(), Some(a.clone())));
        let id = library.collection().playlists[0].id;
        assert!(library.change_playlist(id, b.clone(), true));
        let mut renamed = a.clone();
        renamed.title = "Новое название".into();
        let batch = vec![renamed, b.clone(), a.clone()];
        assert_eq!(library.favorite_playlist_copy(" Микс ".into(), batch.clone()), Some(id));
        assert_eq!(library.favorite_playlist_copy("Микс".into(), batch.clone()), Some(id));
        let reversed = library.favorite_playlist_copy("Микс".into(), vec![b.clone(), a.clone()]).unwrap();
        let other = library.favorite_playlist_copy("Другой".into(), batch).unwrap();
        let fresh = open();
        assert_eq!(fresh.favorite_playlist_ids(), [id, reversed, other]);
        let lists = fresh.collection().playlists;
        assert_eq!(lists.len(), 3);
        assert_eq!(lists[0].songs, [a, b]);
        assert_eq!(lists[2].songs.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn favorite_playlist_copy_rejects_empty_or_invalid_input_without_partial_writes() {
        let dir = std::env::temp_dir().join(format!("mcrate-invalid-copy-{}", std::process::id()));
        let library = MusicLibrary::open(dir.to_string_lossy().into_owned());
        let a = song("soundcloud:1");
        assert_eq!(library.favorite_playlist_copy("  ".into(), vec![a.clone()]), None);
        assert_eq!(library.favorite_playlist_copy("Микс".into(), vec![]), None);
        assert_eq!(library.favorite_playlist_copy("Микс".into(), vec![a, song("invalid")]), None);
        assert!(library.collection().playlists.is_empty());
        assert!(!dir.join("playlists.txt").exists());
    }

    #[test]
    fn favorite_playlist_ids_follow_local_playlist_order_and_survive_restart() {
        let dir = std::env::temp_dir().join(format!("mcrate-favorite-playlists-{}", std::process::id()));
        let open = || MusicLibrary::open(dir.to_string_lossy().into_owned());
        let library = open();
        assert!(library.create_playlist("Первый".into(), None));
        assert!(library.create_playlist("Второй".into(), None));
        let lists = library.collection().playlists;
        let (first, second) = (lists[0].id, lists[1].id);
        library.toggle_favorite_playlist(second);
        library.toggle_favorite_playlist(first);
        library.toggle_favorite_playlist(u64::MAX);
        let fresh = open();
        assert_eq!(fresh.favorite_playlist_ids(), [first, second]);
        fresh.toggle_favorite_playlist(first);
        assert_eq!(fresh.favorite_playlist_ids(), [second]);
        assert!(fresh.delete_playlist(second));
        assert!(open().favorite_playlist_ids().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn playlist_and_album_survive_restart_and_remove_without_touching_downloads() {
        let dir = std::env::temp_dir().join(format!("mcrate-groups-{}", std::process::id()));
        let open = || MusicLibrary::open(dir.to_string_lossy().into_owned());
        let mut item = song("soundcloud:1234");
        item.album = Some("Альбом".into());
        item.artist_id = Some("321".into());
        let library = open();
        assert!(library.create_playlist("Мой плейлист".into(), Some(item.clone())));
        library.set_downloaded(item.clone(), true);
        let fresh = open();
        let data = fresh.collection();
        assert_eq!(data.albums[0].tracks, vec![item.clone()]);
        let artist = fresh.known_artist("soundcloud".into(), item.artist.clone(), item.artist_id.clone(), vec![]).unwrap();
        assert_eq!(artist.tracks, vec![item.clone()]);
        let id = data.playlists[0].id;
        assert!(fresh.rename_playlist(id, "Микс".into()));
        assert!(fresh.change_playlist(id, item.clone(), false));
        assert!(fresh.delete_playlist(id));
        assert_eq!(open().collection().downloads, vec![item]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn artist_uses_play_counts_keeps_collections_separate_and_groups_album_tags() {
        let dir = std::env::temp_dir().join(format!("mcrate-artist-{}", std::process::id()));
        let library = MusicLibrary::open(dir.to_string_lossy().into_owned());
        let make = |id: &str, owner: &str| {
            let mut t = song(id);
            t.artist_id = Some(owner.into());
            t.album = Some("Альбом".into());
            t
        };
        let a = make("soundcloud:1", "12");
        let b = make("soundcloud:2", "12");
        library.play_list(vec![a.clone(), b.clone()], 1);
        library.played(b.id.clone(), 1);
        library.played(b.id.clone(), 2);
        library.select(0);
        library.played(a.id.clone(), 2);
        let context = vec![a.clone(), make("soundcloud:3", "34"), make("youtube-music:4", "12")];
        let artist = library.known_artist("soundcloud".into(), a.artist.clone(), a.artist_id.clone(), context).unwrap();
        assert_eq!(artist.popular, [b.clone(), a.clone()]);
        assert_eq!(artist.tracks, [a, b]);
        assert_eq!(artist.albums.len(), 1);
        assert_eq!(artist.albums[0].tracks, artist.tracks);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn search_queue_keeps_documents_and_selected_index_across_restart() {
        let dir = std::env::temp_dir().join(format!("mcrate-list-{}", std::process::id()));
        let open = || MusicLibrary::open(dir.to_string_lossy().into_owned());
        let local = song("local:content://music/1");
        open().append(vec![local.clone()]);
        std::fs::remove_file(dir.join("documents.txt")).unwrap(); // прежний формат
        let library = open();
        let list: Vec<_> = (1..=3).map(|i| song(&format!("soundcloud:{i}"))).collect();
        assert!(library.play_list(list.clone(), 1));
        assert!(!library.play_list(list.clone(), 9));
        let fresh = open();
        assert_eq!(fresh.collection().local, vec![local]);
        assert_eq!(fresh.playlist().tracks, list);
        assert_eq!(fresh.playlist().position, 1);
        fresh.select(2);
        fresh.played(list[2].id.clone(), 10);
        assert_eq!(open().drop_tracks(10, false, false)[0], list[2]);
        assert!(open().drop_tracks(11, false, false).is_empty());
        assert!(!fresh.collection().picks.is_empty());
        let mut data = fresh.lock();
        let plan = shelves::plan(&mut data).unwrap();
        assert_eq!(plan.seeds.len(), 1);
        assert_eq!(plan.seeds[0].id, "3");
        assert!(shelves::plan(&mut data).is_none());
        drop(data);
        assert_eq!(fresh.collection().mixes[0].tracks[0], list[2]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn documents_and_online_tracks_survive_restart_without_duplicates() {
        let dir = std::env::temp_dir().join(format!("mcrate-ffi-{}", std::process::id()));
        let open = || MusicLibrary::open(dir.to_string_lossy().into_owned());
        let library = open();
        let a = song("local:content://music/1");
        let b = song("soundcloud:123");
        let c = song("youtube-music:123");
        library.append(vec![a.clone(), song("local:file:///not-a-document"), b.clone(), a.clone(), c.clone()]);
        library.select(1);
        library.select(99);
        library.played(c.id.clone(), 10);
        assert!(library.drop_tracks(10, true, false).is_empty());
        assert!(library.collection().history.is_empty());
        library.played(b.id.clone(), 10);
        library.toggle_like(c.clone());
        let fresh = open();
        let state = fresh.playlist();
        assert_eq!(state.position, 1);
        assert_eq!(state.tracks, vec![a.clone(), b.clone(), c.clone()]);
        assert_eq!(fresh.collection().local, vec![a]);
        assert_eq!(fresh.collection().history, vec![b]);
        assert_eq!(fresh.collection().likes, vec![c.clone()]);
        fresh.toggle_like(c);
        assert!(open().collection().likes.is_empty());
        for file in ["queue.txt", "documents.txt", "history.txt", "likes.txt", "drops.txt"] {
            std::fs::remove_file(dir.join(file)).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
