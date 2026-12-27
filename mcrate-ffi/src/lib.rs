//! Мост к общей очереди. Android хранит разрешения на документы и открывает `content://`
//! через Media3, Rust не пытается превратить эти адреса в пути файловой системы.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use mcrate_core::queue_persist::{from_saved, to_saved};
use mcrate_core::{PlayQueue, ProviderKind, QueueStore, Track};

mod online;
pub use online::OnlineCatalog;

uniffi::setup_scaffolding!();

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LocalTrack {
    pub uri: String,
    pub title: String,
}

impl From<&Track> for LocalTrack {
    fn from(track: &Track) -> Self {
        Self { uri: track.id.clone(), title: track.title.clone() }
    }
}

#[derive(uniffi::Record)]
pub struct LocalPlaylist {
    pub tracks: Vec<LocalTrack>,
    pub position: u32,
}

/// Media3 получает проекцию порядка Rust. Переходы (включая кнопки гарнитуры)
/// возвращаются в ядро по индексу, поэтому совпадающие названия не путаются.
#[derive(uniffi::Object)]
pub struct LocalQueue {
    queue: Mutex<PlayQueue<Track>>,
    store: QueueStore,
}

impl LocalQueue {
    fn lock(&self) -> MutexGuard<'_, PlayQueue<Track>> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[uniffi::export]
impl LocalQueue {
    #[uniffi::constructor]
    pub fn open(files_dir: String) -> Arc<Self> {
        let store = QueueStore::new(Some(PathBuf::from(files_dir).join("queue.txt")));
        let mut queue = PlayQueue::new();
        if let Some(saved) = store.load()
            && saved.tracks.iter().all(|t| t.provider == ProviderKind::Local && t.id.starts_with("content://"))
        {
            queue.restore(from_saved(saved));
        }
        Arc::new(Self { queue: Mutex::new(queue), store })
    }

    pub fn playlist(&self) -> LocalPlaylist {
        let snap = self.lock().snapshot();
        let tracks = snap.order.iter().map(|&i| LocalTrack::from(&snap.items[i])).collect();
        LocalPlaylist { tracks, position: snap.pos as u32 }
    }

    /// Вызывается только для документов с долговременным разрешением на чтение.
    pub fn append(&self, tracks: Vec<LocalTrack>) {
        let mut queue = self.lock();
        let mut ids: std::collections::HashSet<_> = queue.snapshot().items.into_iter().map(|t| t.id).collect();
        let before = queue.revision();
        for track in tracks {
            if track.uri.starts_with("content://") && ids.insert(track.uri.clone()) {
                queue.push(Track { id: track.uri, title: track.title, ..Track::default() });
            }
        }
        if queue.revision() != before {
            self.store.save(&to_saved(queue.snapshot()));
        }
    }

    pub fn select(&self, position: u32) {
        let mut queue = self.lock();
        let position = position as usize;
        if position < queue.len() && position != queue.index() {
            let mut snap = queue.snapshot();
            snap.pos = position;
            queue.restore(snap);
            self.store.save(&to_saved(queue.snapshot()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_keep_order_and_position_across_restart() {
        let dir = std::env::temp_dir().join(format!("mcrate-ffi-{}", std::process::id()));
        let open = || LocalQueue::open(dir.to_string_lossy().into_owned());
        let queue = open();
        let track = |uri: &str| LocalTrack { uri: uri.into(), title: "Один\tи тот же заголовок".into() };
        let a = track("content://music/1");
        let b = track("content://music/2");
        queue.append(vec![a.clone(), track("file:///not-a-document"), b.clone(), a.clone()]);
        queue.select(1);
        queue.select(99);
        let state = open().playlist();
        assert_eq!(state.position, 1);
        assert_eq!(state.tracks, vec![a, b]);
        std::fs::remove_file(dir.join("queue.txt")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
