//! Страница автора: сведения, популярное, все треки и альбомы одного автора, загруженные в фоне.
//!
//! Работает для любого сервиса, который реализует `MusicProvider` (методы `artist*`), и для своих файлов:
//! у них страницы на сервисе нет, автора собирают из треков, которые приложение уже знает (`mcrate_core::artist_page`).
//! Каждая часть страницы (`Part`) приходит отдельно и сама отвечает за свою судьбу: «грузится», «готово»,
//! «сервис так не умеет» или «ошибка». Поэтому один упавший запрос не прячет остальные.
//!
//! Если сервис не подключён, не умеет отдавать треки автора или не ответил, список треков берётся из того, что
//! приложение уже знает (`ArtistPage::from_known`), а причина лежит в `ArtistPage::problem`.
//! Автора без id (тег файла, «автора найдут по имени») сперва ищут по имени через `search_artists`, берётся только
//! точное совпадение имени: чужого автора по похожему имени лучше не показывать.
//!
//! Задачи прошлого автора не отменяются, их ответы просто выбрасываются (как в `search.rs`): отмена могла бы
//! оборвать долгую добычу `client_id` SoundCloud.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, mpsc};

use mcrate_core::{ArtistInfo, ArtistRef, MusicProvider, PlaylistInfo, ProviderError, ProviderKind, Track, same_artist_name};
use tokio::runtime::Handle; // Handle = «ручка» среды tokio: через неё запускают задачи

/// Одна часть страницы автора.
#[derive(Debug, Clone)]
pub enum Part<T> {
    /// Запрос ещё идёт.
    Loading,
    /// Ответ получен (может быть пустым).
    Ready(T),
    /// Сервис этого не умеет (или у своих файлов этого нет): часть просто не показывают.
    Unsupported,
    /// Запрос не удался (текст ошибки).
    Failed(String),
}

impl<T> Part<T> {
    /// Идёт ли ещё запрос.
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    /// Содержимое, если часть готова.
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }
}

/// Почему список треков автора пришёл не от сервиса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Сервиса нет в приложении (не подключён или не запустился): повторять нечего.
    ServiceMissing,
    /// Сервис не умеет отдавать треки автора: повторять нечего.
    Unsupported,
    /// Сервис не ответил или автора на нём не нашли (текст ошибки): запрос можно повторить.
    Failed(String),
}

/// Всё, что экран автора показывает. Обновляется вызовом `ArtistPages::poll`.
#[derive(Debug, Clone)]
pub struct ArtistPage {
    /// Чья это страница (так её открыли: у автора из тега файла id нет).
    pub artist: ArtistRef,
    /// Сведения с сервиса: имя, аватар, подписчики, число треков.
    pub info: Part<ArtistInfo>,
    /// Самые популярные треки автора.
    pub top: Part<Vec<Track>>,
    /// Все треки автора от нового к старому.
    pub tracks: Part<Vec<Track>>,
    /// Альбомы и плейлисты автора.
    pub playlists: Part<Vec<PlaylistInfo>>,
    /// `true`: список `tracks` собран из того, что приложение уже знает, а не получен от сервиса.
    pub from_known: bool,
    /// Почему сервис не дал треков. `None` у своих файлов: для них список из знакомых треков и есть нормальный ответ.
    pub problem: Option<Problem>,
}

impl ArtistPage {
    /// Ждёт ли страница ещё хоть какой-то ответ.
    pub fn is_loading(&self) -> bool {
        self.info.is_loading() || self.top.is_loading() || self.tracks.is_loading() || self.playlists.is_loading()
    }
}

/// Какая именно часть пришла.
enum PartReply {
    Info(Part<ArtistInfo>),
    Top(Part<Vec<Track>>),
    Tracks(Part<Vec<Track>>),
    Playlists(Part<Vec<PlaylistInfo>>),
}

/// Ответ фоновой задачи: к какой странице (по номеру открытия) и какая часть.
struct Reply {
    request: u64,
    part: PartReply,
}

/// Почему часть страницы не получилась: от этого зависит, станет она `Unsupported` или `Failed`.
pub(crate) enum Why {
    Unsupported,
    Failed(String),
}

impl Why {
    pub(crate) fn from_error(error: &ProviderError) -> Self {
        match error {
            ProviderError::Unsupported => Self::Unsupported,
            other => Self::Failed(other.to_string()),
        }
    }

    pub(crate) fn part<T>(&self) -> Part<T> {
        match self {
            Self::Unsupported => Part::Unsupported,
            Self::Failed(text) => Part::Failed(text.clone()),
        }
    }
}

/// Страница автора, которую сейчас показывает приложение. Меняется вызовами методов; ответы из сети забирает `poll`.
pub struct ArtistPages {
    runtime: Handle,
    providers: HashMap<ProviderKind, Arc<dyn MusicProvider>>,
    page: Option<ArtistPage>,
    /// Что приложение уже знает об открытом авторе (запасной список треков).
    known: Vec<Track>,
    /// Номер текущего открытия, чтобы узнавать устаревшие ответы.
    request: u64,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
}

impl ArtistPages {
    /// Пустой загрузчик без сервисов. `runtime` должна быть многопоточной средой, живущей дольше загрузчика.
    pub fn new(runtime: Handle) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { runtime, providers: HashMap::new(), page: None, known: Vec::new(), request: 0, tx, rx }
    }

    /// Добавить сервис, у которого есть страницы авторов. Свои файлы добавлять не нужно: их автор собирается из тегов.
    pub fn with_provider(mut self, provider: Arc<dyn MusicProvider>) -> Self {
        self.providers.insert(provider.kind(), provider);
        self
    }

    /// Открыта ли уже страница этого автора (тогда `open` ничего не делает).
    pub fn is_open(&self, artist: &ArtistRef) -> bool {
        self.page.as_ref().is_some_and(|page| page.artist == *artist)
    }

    /// Открыть страницу автора. `known`: треки автора, которые приложение уже знает (см. `mcrate_core::known_tracks_by`).
    /// Тот же автор повторно не перезагружается: для этого есть `reload`.
    pub fn open(&mut self, artist: ArtistRef, known: Vec<Track>) {
        if self.is_open(&artist) {
            return;
        }
        self.start(artist, known);
    }

    /// Загрузить страницу открытого автора заново (после ошибки).
    pub fn reload(&mut self) {
        if let Some(page) = self.page.take() {
            let known = std::mem::take(&mut self.known);
            self.start(page.artist, known);
        }
    }

    /// Текущая страница.
    pub fn page(&self) -> Option<&ArtistPage> {
        self.page.as_ref()
    }

    /// Идёт ли загрузка (пока да, интерфейсу нужно перерисовываться и звать `poll`).
    pub fn is_busy(&self) -> bool {
        self.page.as_ref().is_some_and(ArtistPage::is_loading)
    }

    /// Вызывать каждый кадр: забирает пришедшие ответы.
    pub fn poll(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            if reply.request != self.request {
                continue; // устаревший ответ: открыт уже другой автор
            }
            let Some(page) = self.page.as_mut() else { continue };
            match reply.part {
                PartReply::Info(part) => page.info = part,
                PartReply::Top(part) => page.top = part,
                PartReply::Tracks(part) => {
                    page.tracks = part;
                    use_known_if_service_failed(page, &self.known);
                }
                PartReply::Playlists(part) => page.playlists = part,
            }
        }
    }

    /// Начинает загрузку страницы с нуля.
    fn start(&mut self, artist: ArtistRef, known: Vec<Track>) {
        self.request += 1;
        // Свои файлы страницы на сервисе не имеют, их автор собирается из знакомых треков.
        let remote = if artist.provider == ProviderKind::Local { None } else { self.providers.get(&artist.provider).cloned() };
        let page = match remote {
            Some(provider) => {
                self.spawn_remote(provider, artist.clone());
                loading_page(artist)
            }
            // Без сети: знакомые треки сразу. Если автор с сервиса, которого в приложении нет, это стоит объяснить.
            None => {
                let service_missing = artist.provider != ProviderKind::Local;
                known_page(artist, &known, service_missing)
            }
        };
        self.known = known;
        self.page = Some(page);
    }

    /// Запускает загрузку всех частей страницы автора сервиса.
    fn spawn_remote(&self, provider: Arc<dyn MusicProvider>, artist: ArtistRef) {
        let (tx, request, handle) = (self.tx.clone(), self.request, self.runtime.clone());
        self.runtime.spawn(async move {
            let resolved = match artist.id.clone() {
                Some(id) => Ok(id),
                None => find_artist_id(&handle, &provider, &artist.name).await,
            };
            let id = match resolved {
                Ok(id) => id,
                Err(why) => {
                    send_all(&tx, request, &why);
                    return;
                }
            };
            spawn_part(&handle, &tx, request, PartReply::Info, {
                let (p, id) = (Arc::clone(&provider), id.clone());
                async move { p.artist(&id).await }
            });
            spawn_part(&handle, &tx, request, PartReply::Top, {
                let (p, id) = (Arc::clone(&provider), id.clone());
                async move { p.artist_top_tracks(&id).await }
            });
            spawn_part(&handle, &tx, request, PartReply::Tracks, {
                let (p, id) = (Arc::clone(&provider), id.clone());
                async move { p.artist_tracks(&id).await }
            });
            spawn_part(&handle, &tx, request, PartReply::Playlists, async move { provider.artist_playlists(&id).await });
        });
    }
}

/// Страница, у которой все части ещё грузятся.
fn loading_page(artist: ArtistRef) -> ArtistPage {
    ArtistPage {
        artist,
        info: Part::Loading,
        top: Part::Loading,
        tracks: Part::Loading,
        playlists: Part::Loading,
        from_known: false,
        problem: None,
    }
}

/// Страница без сети: только знакомые треки. `service_missing`: автор сервиса, которого в приложении нет.
fn known_page(artist: ArtistRef, known: &[Track], service_missing: bool) -> ArtistPage {
    let problem = service_missing.then_some(Problem::ServiceMissing);
    ArtistPage {
        artist,
        info: Part::Unsupported,
        top: Part::Unsupported,
        tracks: Part::Ready(known.to_vec()),
        playlists: Part::Unsupported,
        from_known: true,
        problem,
    }
}

/// Сервис не дал список треков (не умеет или ошибка): подставляем знакомые треки и запоминаем причину.
fn use_known_if_service_failed(page: &mut ArtistPage, known: &[Track]) {
    let problem = match &page.tracks {
        Part::Unsupported => Some(Problem::Unsupported),
        Part::Failed(text) => Some(Problem::Failed(text.clone())),
        _ => return,
    };
    page.tracks = Part::Ready(known.to_vec());
    page.from_known = true;
    page.problem = problem;
}

/// Находит id автора по имени: поиск авторов сервиса, точное совпадение имени (без регистра и лишних пробелов).
pub(crate) async fn find_artist_id(handle: &Handle, provider: &Arc<dyn MusicProvider>, name: &str) -> Result<String, Why> {
    let (p, query) = (Arc::clone(provider), name.to_owned());
    // Две задачи: паника во внутренней приходит во внешнюю как ошибка, и страница не «грузится вечно».
    let found = match handle.spawn(async move { p.search_artists(&query).await }).await {
        Ok(answer) => answer.map_err(|e| Why::from_error(&e))?,
        Err(_) => return Err(Why::Failed("поиск автора аварийно прервался".to_string())),
    };
    found
        .into_iter()
        .find(|info| same_artist_name(&info.name, name))
        .map(|info| info.id)
        .ok_or_else(|| Why::Failed("автор не найден на сервисе".to_string()))
}

/// Запускает один запрос части страницы и отправляет ответ, в том числе при аварийном падении запроса.
fn spawn_part<T, F>(handle: &Handle, tx: &mpsc::Sender<Reply>, request: u64, wrap: fn(Part<T>) -> PartReply, job: F)
where
    T: Send + 'static,
    F: Future<Output = Result<T, ProviderError>> + Send + 'static,
{
    let inner = handle.spawn(job);
    let tx = tx.clone();
    handle.spawn(async move {
        let part = match inner.await {
            Ok(Ok(value)) => Part::Ready(value),
            Ok(Err(error)) => Why::from_error(&error).part(),
            Err(_) => Part::Failed("загрузка аварийно прервалась".to_string()),
        };
        let _ = tx.send(Reply { request, part: wrap(part) }); // страница уже закрыта: отправлять некому
    });
}

/// Сообщает всем частям страницы одну и ту же неудачу (автора не нашли, поиск не ответил).
fn send_all(tx: &mpsc::Sender<Reply>, request: u64, why: &Why) {
    let parts = [PartReply::Info(why.part()), PartReply::Top(why.part()), PartReply::Tracks(why.part()), PartReply::Playlists(why.part())];
    for part in parts {
        let _ = tx.send(Reply { request, part });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use async_trait::async_trait;
    use mcrate_core::{AlbumKind, ProviderResult, StreamSource};
    use tokio::runtime::Runtime;

    use super::*;

    /// Поддельный сервис с авторами: запоминает, что у него спрашивали.
    struct Fake {
        kind: ProviderKind,
        authors: Vec<ArtistInfo>,
        /// Не умеет отдавать треки автора (`artist_tracks` отвечает `Unsupported`).
        no_tracks: bool,
        calls: Mutex<Vec<String>>,
    }

    impl Fake {
        fn new(kind: ProviderKind, authors: &[(&str, &str)]) -> Self {
            let info = |(id, name): &(&str, &str)| ArtistInfo {
                provider: kind,
                id: id.to_string(),
                name: name.to_string(),
                avatar_url: None,
                followers: Some(10),
                track_count: Some(2),
                details: Default::default(),
            };
            Self { kind, authors: authors.iter().map(info).collect(), no_tracks: false, calls: Mutex::default() }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn note(&self, call: &str) {
            self.calls.lock().unwrap().push(call.to_string());
        }

        fn track(&self, id: &str) -> Track {
            Track { id: id.to_string(), provider: self.kind, ..Track::default() }
        }
    }

    #[async_trait]
    impl MusicProvider for Fake {
        fn kind(&self) -> ProviderKind {
            self.kind
        }

        async fn search(&self, _query: &str) -> ProviderResult<Vec<Track>> {
            Ok(Vec::new())
        }

        async fn get_stream(&self, _track: &Track) -> ProviderResult<StreamSource> {
            Err(ProviderError::Unsupported)
        }

        async fn set_like(&self, _track: &Track, _liked: bool) -> ProviderResult<()> {
            Err(ProviderError::Unsupported)
        }

        async fn search_artists(&self, query: &str) -> ProviderResult<Vec<ArtistInfo>> {
            self.note(&format!("search_artists:{query}"));
            Ok(self.authors.clone())
        }

        async fn artist(&self, artist_id: &str) -> ProviderResult<ArtistInfo> {
            self.note(&format!("artist:{artist_id}"));
            self.authors.iter().find(|a| a.id == artist_id).cloned().ok_or(ProviderError::Network("нет такого".into()))
        }

        async fn artist_top_tracks(&self, artist_id: &str) -> ProviderResult<Vec<Track>> {
            Ok(vec![self.track(&format!("top-{artist_id}"))])
        }

        async fn artist_tracks(&self, artist_id: &str) -> ProviderResult<Vec<Track>> {
            if self.no_tracks {
                return Err(ProviderError::Unsupported);
            }
            Ok(vec![self.track(&format!("all-{artist_id}-1")), self.track(&format!("all-{artist_id}-2"))])
        }

        async fn artist_playlists(&self, artist_id: &str) -> ProviderResult<Vec<PlaylistInfo>> {
            let info = PlaylistInfo {
                provider: self.kind,
                id: format!("pl-{artist_id}"),
                title: "Альбом".into(),
                kind: AlbumKind::Album,
                track_count: 2,
                cover_url: None,
            };
            Ok(vec![info])
        }
    }

    fn runtime() -> Runtime {
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
    }

    /// Ждёт ответов (не дольше пары секунд), как это делает приложение: опрашивает `poll` каждый кадр.
    fn settle(pages: &mut ArtistPages) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            pages.poll();
            if !pages.is_busy() || Instant::now() > deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn known(id: &str, provider: ProviderKind) -> Track {
        Track { id: id.to_string(), provider, artists: vec!["Кино".into()], ..Track::default() }
    }

    fn ids(part: &Part<Vec<Track>>) -> Vec<String> {
        part.ready().map(|tracks| tracks.iter().map(|t| t.id.clone()).collect()).unwrap_or_default()
    }

    #[test]
    fn local_artist_is_built_from_known_tracks_without_network() {
        let rt = runtime();
        let mut pages = ArtistPages::new(rt.handle().clone());
        pages.open(ArtistRef::new("Кино", ProviderKind::Local, None), vec![known("l1", ProviderKind::Local)]);
        let page = pages.page().unwrap();
        assert!(!pages.is_busy());
        assert_eq!(ids(&page.tracks), ["l1"]);
        assert!(page.from_known && page.problem.is_none(), "у своих файлов это нормальный ответ, а не поломка");
        assert!(matches!(page.info, Part::Unsupported) && matches!(page.playlists, Part::Unsupported));
    }

    #[test]
    fn service_artist_with_id_loads_every_part_from_the_service() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &[("42", "Кино")]));
        let mut pages = ArtistPages::new(rt.handle().clone()).with_provider(sc.clone());
        pages.open(ArtistRef::new("Кино", ProviderKind::SoundCloud, Some("42".into())), Vec::new());
        assert!(pages.is_busy(), "сразу после открытия части ещё грузятся");
        settle(&mut pages);
        let page = pages.page().unwrap();
        assert_eq!(page.info.ready().map(|i| i.id.as_str()), Some("42"));
        assert_eq!(ids(&page.top), ["top-42"]);
        assert_eq!(ids(&page.tracks), ["all-42-1", "all-42-2"]);
        assert_eq!(page.playlists.ready().map(Vec::len), Some(1));
        assert!(!page.from_known && page.problem.is_none());
        assert!(sc.calls().iter().all(|c| !c.starts_with("search_artists")), "с id искать по имени незачем");
    }

    #[test]
    fn artist_without_id_is_found_by_exact_name_not_by_similar_one() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &[("1", "Кино Клуб"), ("2", "  кино ")]));
        let mut pages = ArtistPages::new(rt.handle().clone()).with_provider(sc.clone());
        pages.open(ArtistRef::new("Кино", ProviderKind::SoundCloud, None), Vec::new());
        settle(&mut pages);
        assert_eq!(ids(&pages.page().unwrap().tracks), ["all-2-1", "all-2-2"]);
        assert!(sc.calls().contains(&"search_artists:Кино".to_string()));
    }

    #[test]
    fn unknown_author_falls_back_to_known_tracks_and_says_why() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &[("1", "Совсем другой")]));
        let mut pages = ArtistPages::new(rt.handle().clone()).with_provider(sc);
        pages.open(ArtistRef::new("Кино", ProviderKind::SoundCloud, None), vec![known("s1", ProviderKind::SoundCloud)]);
        settle(&mut pages);
        let page = pages.page().unwrap();
        assert_eq!(ids(&page.tracks), ["s1"]);
        assert!(page.from_known);
        assert!(matches!(&page.problem, Some(Problem::Failed(text)) if text.contains("не найден")));
    }

    #[test]
    fn service_without_artist_tracks_keeps_the_other_parts_and_uses_known_tracks() {
        let rt = runtime();
        let mut fake = Fake::new(ProviderKind::SoundCloud, &[("42", "Кино")]);
        fake.no_tracks = true;
        let mut pages = ArtistPages::new(rt.handle().clone()).with_provider(Arc::new(fake));
        pages.open(ArtistRef::new("Кино", ProviderKind::SoundCloud, Some("42".into())), vec![known("s1", ProviderKind::SoundCloud)]);
        settle(&mut pages);
        let page = pages.page().unwrap();
        assert_eq!(ids(&page.tracks), ["s1"]);
        assert_eq!(ids(&page.top), ["top-42"], "популярное осталось");
        assert!(page.from_known);
        assert_eq!(page.problem, Some(Problem::Unsupported), "повторять нечего: сервис так не умеет");
    }

    #[test]
    fn service_that_is_not_connected_shows_known_tracks_at_once() {
        let rt = runtime();
        let mut pages = ArtistPages::new(rt.handle().clone());
        pages.open(ArtistRef::new("Кино", ProviderKind::Yandex, Some("5".into())), vec![known("y1", ProviderKind::Yandex)]);
        let page = pages.page().unwrap();
        assert!(!pages.is_busy());
        assert_eq!(ids(&page.tracks), ["y1"]);
        assert_eq!(page.problem, Some(Problem::ServiceMissing));
    }

    #[test]
    fn opening_the_same_author_again_does_not_restart_loading() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &[("42", "Кино")]));
        let mut pages = ArtistPages::new(rt.handle().clone()).with_provider(sc.clone());
        let artist = ArtistRef::new("Кино", ProviderKind::SoundCloud, Some("42".into()));
        pages.open(artist.clone(), Vec::new());
        settle(&mut pages);
        pages.open(artist, Vec::new());
        assert!(!pages.is_busy());
        assert_eq!(sc.calls().iter().filter(|c| c.starts_with("artist:")).count(), 1);
    }

    #[test]
    fn answers_for_a_previous_author_are_dropped() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &[("1", "Первый"), ("2", "Второй")]));
        let mut pages = ArtistPages::new(rt.handle().clone()).with_provider(sc);
        pages.open(ArtistRef::new("Первый", ProviderKind::SoundCloud, Some("1".into())), Vec::new());
        pages.open(ArtistRef::new("Второй", ProviderKind::SoundCloud, Some("2".into())), Vec::new());
        settle(&mut pages);
        let page = pages.page().unwrap();
        assert_eq!(ids(&page.tracks), ["all-2-1", "all-2-2"]);
        assert_eq!(page.info.ready().map(|i| i.id.as_str()), Some("2"));
    }
}
