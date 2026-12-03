//! Страница альбома или плейлиста сервиса: список треков, загруженный в фоне (устроено как `artist.rs`).
//!
//! Сервис спрашиваем (`MusicProvider::playlist_tracks`), только если у альбома есть id и это не свои файлы.
//! Иначе (альбом из тегов, сингл без id, сервиса нет в приложении) или при неудаче показываются треки, которые
//! приложение уже знает (`known_album_tracks`), а причина лежит в `AlbumPage::problem`.
//! Ответы на прошлые открытия выбрасываются по номеру запроса.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, mpsc};

use mcrate_core::{AlbumRef, MusicProvider, ProviderError, ProviderKind, Track};
use tokio::runtime::Handle;

use crate::artist::{Part, Problem};

/// Всё, что экран альбома показывает. Обновляется вызовом `AlbumPages::poll`.
#[derive(Debug, Clone)]
pub struct AlbumPage {
    /// Чья это страница (так её открыли).
    pub album: AlbumRef,
    /// Треки в порядке альбома: «грузится» или «готово» (неудача заменяется знакомыми треками, см. `problem`).
    pub tracks: Part<Vec<Track>>,
    /// `true`: список собран из того, что приложение уже знает, а не получен от сервиса.
    pub from_known: bool,
    /// Почему сервис не дал треков. `None`, если дал или спрашивать было нечего (свои файлы, сингл без id).
    pub problem: Option<Problem>,
}

/// Треки альбома среди тех, что приложение уже знает, без повторов и в порядке источников.
/// Альбом сравнивается по id, а если id нет у одной из сторон, по названию. Если ничего не нашлось и id нет,
/// это сингл: берётся один трек того же сервиса с таким названием и без альбома (несколько одноимённых треков
/// разных авторов в один «альбом» не склеиваются).
pub fn known_album_tracks(album: &AlbumRef, sources: &[&[Track]]) -> Vec<Track> {
    let all: Vec<&Track> = sources.iter().flat_map(|list| list.iter()).filter(|t| t.provider == album.provider).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let found: Vec<Track> = all
        .iter()
        .copied()
        .filter(|t| t.album.as_ref().is_some_and(|own| same_album(own, album)))
        .filter(|t| seen.insert(t.id.as_str()))
        .cloned()
        .collect();
    if !found.is_empty() || !album.id.is_empty() {
        return found;
    }
    all.into_iter().find(|t| t.album.is_none() && t.title == album.title).cloned().into_iter().collect()
}

fn same_album(a: &AlbumRef, b: &AlbumRef) -> bool {
    if a.provider != b.provider {
        return false;
    }
    if !a.id.is_empty() && !b.id.is_empty() { a.id == b.id } else { a.title == b.title }
}

/// Ответ фоновой задачи: номер открытия и треки или причина неудачи.
struct Reply {
    request: u64,
    result: Result<Vec<Track>, Problem>,
}

/// Страница альбома, которую сейчас показывает приложение.
pub struct AlbumPages {
    runtime: Handle,
    providers: HashMap<ProviderKind, Arc<dyn MusicProvider>>,
    page: Option<AlbumPage>,
    /// Что приложение уже знает об открытом альбоме (запасной список).
    known: Vec<Track>,
    /// Номер текущего открытия, чтобы узнавать устаревшие ответы.
    request: u64,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
}

impl AlbumPages {
    /// Пустой загрузчик без сервисов. `runtime` должна быть многопоточной средой, живущей дольше загрузчика.
    pub fn new(runtime: Handle) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { runtime, providers: HashMap::new(), page: None, known: Vec::new(), request: 0, tx, rx }
    }

    /// Добавить сервис, у которого есть альбомы и плейлисты.
    pub fn with_provider(mut self, provider: Arc<dyn MusicProvider>) -> Self {
        self.providers.insert(provider.kind(), provider);
        self
    }

    /// Открыта ли уже страница этого альбома.
    pub fn is_open(&self, album: &AlbumRef) -> bool {
        self.page.as_ref().is_some_and(|page| page.album == *album)
    }

    /// Открыть альбом. `known`: результат `known_album_tracks`. Тот же альбом повторно не грузится (есть `reload`).
    pub fn open(&mut self, album: AlbumRef, known: Vec<Track>) {
        if !self.is_open(&album) {
            self.start(album, known);
        }
    }

    /// Загрузить открытый альбом заново (после ошибки).
    pub fn reload(&mut self) {
        if let Some(page) = self.page.take() {
            let known = std::mem::take(&mut self.known);
            self.start(page.album, known);
        }
    }

    /// Текущая страница.
    pub fn page(&self) -> Option<&AlbumPage> {
        self.page.as_ref()
    }

    /// Идёт ли загрузка (пока да, интерфейсу нужно перерисовываться и звать `poll`).
    pub fn is_busy(&self) -> bool {
        self.page.as_ref().is_some_and(|page| page.tracks.is_loading())
    }

    /// Вызывать каждый кадр: забирает пришедшие ответы.
    pub fn poll(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            if reply.request != self.request {
                continue; // устаревший ответ: открыт уже другой альбом
            }
            let Some(page) = self.page.as_mut() else { continue };
            match reply.result {
                Ok(tracks) => page.tracks = Part::Ready(tracks),
                Err(problem) => {
                    page.tracks = Part::Ready(self.known.clone());
                    page.from_known = true;
                    page.problem = Some(problem);
                }
            }
        }
    }

    fn start(&mut self, album: AlbumRef, known: Vec<Track>) {
        self.request += 1;
        let askable = album.provider != ProviderKind::Local && !album.id.is_empty();
        let provider = if askable { self.providers.get(&album.provider).cloned() } else { None };
        let page = match provider {
            Some(provider) => {
                self.spawn_remote(provider, album.id.clone());
                AlbumPage { album, tracks: Part::Loading, from_known: false, problem: None }
            }
            None => {
                let problem = askable.then_some(Problem::ServiceMissing);
                AlbumPage { album, tracks: Part::Ready(known.clone()), from_known: true, problem }
            }
        };
        self.known = known;
        self.page = Some(page);
    }

    fn spawn_remote(&self, provider: Arc<dyn MusicProvider>, id: String) {
        let (tx, request) = (self.tx.clone(), self.request);
        // Две задачи: паника во внутренней приходит во внешнюю как ошибка, и страница не «грузится вечно».
        let inner = self.runtime.spawn(async move { provider.playlist_tracks(&id).await });
        self.runtime.spawn(async move {
            let result = match inner.await {
                Ok(Ok(tracks)) => Ok(tracks),
                Ok(Err(ProviderError::Unsupported)) => Err(Problem::Unsupported),
                Ok(Err(error)) => Err(Problem::Failed(error.to_string())),
                Err(_) => Err(Problem::Failed("загрузка аварийно прервалась".to_string())),
            };
            let _ = tx.send(Reply { request, result });
        });
    }
}

#[cfg(test)]
mod tests {
    use mcrate_core::AlbumKind;
    use tokio::runtime::Runtime;

    use super::*;

    fn album(provider: ProviderKind, id: &str, title: &str) -> AlbumRef {
        AlbumRef { provider, id: id.to_string(), title: title.to_string(), kind: AlbumKind::Album }
    }

    fn track(id: &str, title: &str, album: Option<AlbumRef>) -> Track {
        Track { id: id.to_string(), title: title.to_string(), album, ..Track::default() }
    }

    fn ids(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|t| t.id.as_str()).collect()
    }

    #[test]
    fn known_tracks_of_an_album_are_collected_once() {
        let a = album(ProviderKind::Local, "X", "X");
        let first = [track("1", "a", Some(a.clone())), track("2", "b", None)];
        let second = [track("1", "a", Some(a.clone())), track("3", "c", Some(a.clone()))];
        assert_eq!(ids(&known_album_tracks(&a, &[&first, &second])), ["1", "3"]);
    }

    #[test]
    fn a_single_without_id_takes_only_one_track_with_that_title() {
        let list = [track("1", "Intro", None), track("2", "Intro", None)];
        assert_eq!(ids(&known_album_tracks(&album(ProviderKind::Local, "", "Intro"), &[&list])), ["1"]);
    }

    #[test]
    fn a_local_album_is_ready_at_once() {
        let rt = Runtime::new().unwrap();
        let mut pages = AlbumPages::new(rt.handle().clone());
        pages.open(album(ProviderKind::Local, "X", "X"), vec![track("1", "a", None)]);
        assert!(!pages.is_busy());
        let page = pages.page().unwrap();
        assert_eq!(page.tracks.ready().map(Vec::len), Some(1));
        assert_eq!(page.problem, None);
    }

    #[test]
    fn a_missing_service_is_explained() {
        let rt = Runtime::new().unwrap();
        let mut pages = AlbumPages::new(rt.handle().clone());
        pages.open(album(ProviderKind::SoundCloud, "5", "X"), Vec::new());
        assert_eq!(pages.page().unwrap().problem, Some(Problem::ServiceMissing));
    }
}
