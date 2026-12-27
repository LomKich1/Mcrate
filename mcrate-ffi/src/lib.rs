//! Общее хранилище плеера. Kotlin открывает документы, но не формирует пути к файлам данных.
//! На диск попадают идентификаторы и метаданные, а не временные адреса аудиопотоков.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use mcrate_core::queue_persist::{from_saved, to_saved};
use mcrate_core::{History, Likes, PlayQueue, ProviderKind, QueueStore, Track};
use online::{SongInfo, key};

mod lyrics;
mod online;
mod shelves;
pub use online::OnlineCatalog;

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
}

struct Library {
    queue: PlayQueue<Track>,
    documents: PlayQueue<Track>,
    likes: Likes,
    history: History,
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
        Arc::new(Self { state: Mutex::new(Library { queue, documents, likes, history }), store, documents: files })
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
        let mixes = shelves::build(&state, &documents);
        CollectionState { local, likes, history, mixes }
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

    pub fn toggle_like(&self, song: SongInfo) {
        if let Some(track) = track(song) {
            self.lock().likes.toggle(&track);
        }
    }

    /// Вызывается после начала звука, а не при выборе трека или восстановлении очереди.
    pub fn played(&self, media_id: String) {
        let mut state = self.lock();
        if let Some(item) = state.queue.current().filter(|t| SongInfo::from(*t).id == media_id).cloned() {
            state.history.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> SongInfo {
        SongInfo {
            id: id.into(), title: "Один\tзаголовок".into(), artist: "Исполнитель".into(), cover: None, duration_ms: 123000
        }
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
        fresh.played(list[2].id.clone());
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
        library.played(c.id.clone());
        assert!(library.collection().history.is_empty());
        library.played(b.id.clone());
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
        for file in ["queue.txt", "documents.txt", "history.txt", "likes.txt"] {
            std::fs::remove_file(dir.join(file)).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
