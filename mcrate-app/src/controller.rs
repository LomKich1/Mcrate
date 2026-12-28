//! Controller = мост между UI и ядром (mcrate-core / mcrate-audio / mcrate-providers).
//! UI не трогает провайдеры и плеер напрямую: все действия идут через этот тип.
//! Ядро (его делает LomKich) мы здесь НЕ меняем, только используем.
//!
//! Шаг 5c плана: Controller стал тонкой обёрткой над `PlaybackEngine`. Звук, очередь, смена трека,
//! «назад с порогом 3 с», перемотка и загрузка онлайн-треков живут в движке; здесь только:
//!   * команды (`play_list`, `next`, `seek_to`...) пересылаются движку;
//!   * каждый кадр (`tick`) читаем события и снимок состояния движка и копируем в поля для UI;
//!   * библиотека своих файлов (`LocalProvider`) и поиск главной (`UnifiedSearch`, сеть в фоне, UI не ждёт).
//!
//! Подписки на авторов: `Subscriptions` (ядро) — источник правды, файл `subscriptions.txt`. Локальное
//! переключение делаем сразу (кнопка не мигает), `set_follow` шлём в фоне; полная сверка с аккаунтом
//! запускается один раз после входа (`sync_subscriptions`).
//!
//! Лайки SoundCloud и YouTube Music: лайк ставится в `Likes` сразу и уходит в аккаунт в фоне; полная сверка лайков и
//! плейлистов идёт после входа и затем по расписанию (`controller/likes_sync.rs`).
//!
//! Жанры: `GenreCache` (ядро), файл `genres.txt`. Жанры из тегов игравшего трека запоминаются, чтобы знать их
//! и у копии того же трека без тегов.

mod home; // лента главной и рекомендации
pub(crate) mod import; // фоновый перенос метаданных в локальный плейлист
mod likes_sync; // лайки и плейлисты аккаунтов: отправка и повторяющаяся сверка
mod local_lyrics;
mod lyrics; // мост к независимому движку текстов
mod reset;
mod youtube_account; // вход в YouTube Music по cookie // полный сброс: стирание локальных данных и выход из сервисов
pub(crate) use lyrics::LyricsStatus;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mcrate_audio::{CacheStats, PlaybackEngine, PlaybackEvent, PlaybackSettings, RepeatMode, VisualizerFrame, Volume};
use mcrate_core::genres::now_secs;
use mcrate_core::secrets::TokenStore;
use mcrate_core::subscriptions::{apply_toggles, push_plan};
use mcrate_core::{
    AlbumRef, ArtistInfo, ArtistRef, GenreCache, History, Likes, MusicProvider, Playlists, Profile, ProviderKind, PushOutcome, QueueStore,
    Scope, Subscriptions, SyncPlan, Track, known_tracks_by, paths,
};
use mcrate_lyrics::Lyrics;
use mcrate_providers::{
    AlbumPage, AlbumPages, ArtistInfoLoader, ArtistPage, ArtistPages, CoverImage, CoverStore, DeezerProvider, LocalProvider, Part,
    SoundCloudProvider, UnifiedSearch, VkMusicProvider, YandexMusicProvider, YoutubeMusicProvider, avatar as avatar_store,
    known_album_tracks,
};

use crate::account::{Account, AccountEvent, AccountState, Service};
use crate::covers::{CoverHub, MAX_CACHED_FILES};

/// Как назвать сервис в интерфейсе («Свои файлы · в очереди: 3»).
pub fn provider_label(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Local => "Свои файлы",
        ProviderKind::SoundCloud => "SoundCloud",
        ProviderKind::Deezer => "Deezer",
        ProviderKind::Yandex => "Яндекс Музыка",
        ProviderKind::Vk => "VK Музыка",
        ProviderKind::Spotify => "Spotify",
        ProviderKind::YoutubeMusic => "YouTube Music",
    }
}

/// Сколько после перемотки показываем выбранную позицию, не дожидаясь снимка движка
/// (снимок обновляется раз в ~100 мс; без этого ползунок на миг прыгал бы назад).
const SEEK_HOLD: Duration = Duration::from_millis(300);
/// Только отсутствующие онлайн-треки, без дублей и в порядке списка.
fn pending_downloads(list: &[Track], downloaded: &[Track]) -> Vec<Track> {
    let mut seen: std::collections::HashSet<_> = downloaded.iter().map(|t| (t.provider, t.id.as_str())).collect();
    list.iter().filter(|t| t.provider != ProviderKind::Local && seen.insert((t.provider, t.id.as_str()))).cloned().collect()
}

/// Длина падения стрелки и время исчезновения значка после завершения скачивания.
pub(crate) const DOWNLOAD_ICON_DROP: Duration = Duration::from_millis(620);
pub(crate) const DOWNLOAD_ICON_FADE: Duration = Duration::from_millis(220);

/// Значок должен завершить падение даже при очень быстром скачивании, затем плавно исчезнуть.
fn download_visual_expired(visual: DownloadVisual, now: Instant) -> bool {
    let Some(finished_at) = visual.finished_at else { return false };
    let fade_start = (visual.started_at + DOWNLOAD_ICON_DROP).max(finished_at);
    now.saturating_duration_since(fade_start) >= DOWNLOAD_ICON_FADE
}

/// Состояние анимации скачивания для одной строки списка.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DownloadVisual {
    /// Момент начала скачивания: от него считается падение стрелки.
    pub(crate) started_at: Instant,
    /// Момент завершения: после анимации значок плавно исчезает.
    pub(crate) finished_at: Option<Instant>,
}

/// Сведения о кэше онлайн-треков, как их отдаёт движок.
#[derive(Debug, Clone)]
pub struct CacheInfo {
    /// Папка кэша.
    pub dir: PathBuf,
    /// Сколько треков и байт в кэше сейчас.
    pub stats: CacheStats,
    /// Сколько треков кэш хранит, старые сверх этого удаляются сами.
    pub limit: usize,
}

/// Режимы воспроизведения очереди движка.
#[derive(Debug, Clone, Copy)]
pub struct QueueView {
    shuffle: bool,
    repeat: RepeatMode,
}

impl QueueView {
    pub fn shuffle(&self) -> bool {
        self.shuffle
    }
    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }
}

pub struct Controller {
    // Многопоточная среда tokio, живёт всё время работы приложения. ВАЖНО (см. «Принятые решения»
    // в CLAUDE.md): HTTP-клиент SoundCloud держит соединения в среде, где впервые ходил в сеть. Если
    // она `current_thread` и поток занят, запрос из движка зависает до таймаута. Поэтому поиск
    // идёт в этой, многопоточной. Option нужен только ради `Drop` (см. ниже).
    rt: Option<tokio::runtime::Runtime>,
    /// Свои файлы. Arc (общий владелец): им пользуются и Controller (добавление, поиск), и движок.
    local: Arc<LocalProvider>,
    /// SoundCloud (`None`, если не создался сетевой клиент). Тот же объект, что у поиска и движка.
    soundcloud: Option<Arc<SoundCloudProvider>>,
    /// YouTube Music (`None`, если не создался сетевой клиент). Тот же объект, что у поиска и движка.
    youtube: Option<Arc<YoutubeMusicProvider>>,
    /// Вход в аккаунт YouTube Music и ответы его фоновых задач.
    yt_account: Account,
    yt_account_tx: std::sync::mpsc::Sender<AccountEvent>,
    yt_account_rx: std::sync::mpsc::Receiver<AccountEvent>,
    /// Вход в аккаунт SoundCloud: что показывать в настройках.
    account: Account,
    /// Ответы фоновых задач входа (их шлют задачи в среде tokio, читает `tick`).
    account_tx: std::sync::mpsc::Sender<AccountEvent>,
    account_rx: std::sync::mpsc::Receiver<AccountEvent>,
    /// Последний лайк, остановленный проверкой антибота: повторяем только после успешного входа.
    pending_robot_retry: Option<(Track, bool)>,
    /// Признак типизированной ошибки антибота для кнопки в toast.
    robot_check_status: Option<String>,
    /// Обложки (`None`, если не вышло создать HTTP-клиент: тогда везде заглушки).
    covers: Option<Arc<CoverHub>>,
    /// Отдельный движок текстов; Controller только запускает запросы и передаёт состояние UI.
    lyrics_state: lyrics::LyricsState,
    pub(crate) recognition: local_lyrics::Recognition,
    engine: Option<PlaybackEngine>,
    pub audio_error: Option<String>,

    pub queue: QueueView,
    /// Трек, который сыграет следующим (снимок движка `PlaybackState::next`); `None`, если очередь кончается.
    pub next_track: Option<Track>,
    /// Ближайшие треки очереди после текущего (снимок движка `PlaybackState::upcoming`) для списка «Очередь».
    pub upcoming: std::sync::Arc<Vec<Track>>,
    pub library: Vec<Track>,
    /// Онлайн-треки, у которых есть постоянный аудиофайл в папке загрузок.
    pub downloaded: Vec<Track>,
    /// Когда скачан каждый трек из `downloaded`: секунды Unix по времени файла. Нет записи, если время неизвестно.
    downloaded_times: std::collections::HashMap<(ProviderKind, String), u64>,
    /// Текущий трек (в том числе пока он грузится): копия `state().current` движка.
    pub now: Option<Track>,
    pub(crate) moved_back: bool,
    pub volume: Volume,
    pub status: Option<String>,
    /// Ошибка пользовательской загрузки; успешное сохранение не вызывает уведомление.
    pub download_status: Option<String>,
    /// Ключи треков с активной анимацией скачивания на обложке строки.
    download_visuals: Arc<HashMap<LikeKey, DownloadVisual>>,
    /// Последняя ошибка воспроизведения (трек не запустился, оборвалась загрузка).
    /// Стирается, когда пошёл следующий трек.
    pub play_error: Option<String>,
    /// История прослушивания (хранится на диске, см. `mcrate_core::History`).
    pub history: History,
    /// Понравившиеся треки (хранятся на диске, см. `mcrate_core::Likes`).
    pub likes: Likes,
    /// Те же лайки как множество ключей `(сервис, id)`: строки списков проверяют лайк по нему за O(1).
    /// Пересобирается при каждом изменении лайков.
    liked: Arc<HashSet<LikeKey>>,
    /// Плейлисты владельца (хранятся на диске, см. `mcrate_core::Playlists`).
    pub playlists: Playlists,
    /// Профиль владельца: никнейм и дата создания (хранится на диске, см. `mcrate_core::Profile`).
    pub profile: Profile,
    /// Аватарка профиля (`None`: не задана или не прочиталась). `Arc`, потому что текстуру ищут по адресу картинки:
    /// пока аватарка не заменена, адрес остаётся тем же (см. `ui/widgets/cover_images.rs`).
    avatar: Option<Arc<CoverImage>>,
    /// Идёт ли разбор выбранной картинки (он в фоне: большое фото разбирается заметное время).
    avatar_busy: bool,
    /// Почему аватарку не удалось поставить или убрать (для экрана профиля).
    avatar_error: Option<String>,
    /// Ответы фоновых задач разбора аватарки (шлёт задача в среде tokio, читает `tick`).
    avatar_tx: std::sync::mpsc::Sender<Result<Arc<CoverImage>, String>>,
    avatar_rx: std::sync::mpsc::Receiver<Result<Arc<CoverImage>, String>>,
    /// Поиск главной: свои файлы и сервисы одним списком (`mcrate_providers::UnifiedSearch`).
    pub find: UnifiedSearch,
    /// Страница открытого автора: сведения, популярное, треки и альбомы (`mcrate_providers::ArtistPages`).
    artists: ArtistPages,
    /// Сведения об авторе играющего трека для правой панели; страницу открытого автора не трогает.
    side_artist: ArtistInfoLoader,
    /// Страница открытого альбома или плейлиста сервиса: треки (`mcrate_providers::AlbumPages`).
    albums: AlbumPages,
    /// Кэш жанров треков (на диске, `genres.txt`).
    genres: GenreCache,
    /// Лента главной: теги, кандидаты и готовые подборки.
    home: home::HomeState,
    /// Подписки на авторов (на диске, `subscriptions.txt`).
    pub subscriptions: Subscriptions,
    /// Ответы фоновых задач подписок (шлёт задача в среде tokio, читает `tick`).
    subscriptions_tx: std::sync::mpsc::Sender<SubscriptionsEvent>,
    subscriptions_rx: std::sync::mpsc::Receiver<SubscriptionsEvent>,
    /// Идёт ли сейчас сверка (для перерисовки и чтобы не запускать вторую).
    subscriptions_syncing: bool,
    /// Переключения подписок за время идущей сверки (автор и новое состояние), см. `apply_toggles`.
    subscriptions_toggled: Vec<(ArtistRef, bool)>,
    /// Сверка уже запускалась с момента последнего входа (сбрасывается при выходе).
    subscriptions_synced_since_sign_in: bool,
    /// Ответы фоновых задач лайков (шлёт задача в среде tokio, читает `tick`).
    likes_tx: std::sync::mpsc::Sender<likes_sync::LikesEvent>,
    likes_rx: std::sync::mpsc::Receiver<likes_sync::LikesEvent>,
    /// Сверка лайков и плейлистов: что идёт сейчас, очередь и расписание.
    sync: likes_sync::SyncState,
    /// Лайки, поставленные или снятые за время идущей сверки (трек и новое состояние), см. `apply_toggles`.
    likes_toggled: Vec<(Track, bool)>,
    /// Профили авторов из сверки подписок и открытых страниц: аватар и число подписчиков.
    /// В `subscriptions.txt` хранятся только имя и id, поэтому экран подписок берёт превью отсюда.
    subscription_profiles: HashMap<(ProviderKind, String), ArtistInfo>,

    // --- копия снимка движка (обновляется в `tick`) ---
    playing: bool,
    loading: bool,
    position: Duration,
    download_progress: Option<f32>,
    /// Последний атомарный снимок амплитуды из mcrate-audio.
    visualizer: VisualizerFrame,
    /// Пауза, нажатая, пока онлайн-трек ещё грузится («стартовать на паузе»).
    pause_intent: bool,
    seek_hold: Option<(Duration, Instant)>,
}

impl Controller {
    /// Собирает контроллер: библиотека на диске, провайдеры, движок воспроизведения и каналы фоновых задач.
    ///
    /// Длиннее 60 строк намеренно: это линейная сборка полей по порядку, в котором они зависят друг от друга
    /// (например, провайдеры создаются раньше движка и поиска, которые их получают); разрез только размазал бы эту цепочку.
    pub fn new() -> Self {
        let rt =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("не удалось создать tokio runtime");
        let lyrics_state = lyrics::LyricsState::new(&rt);

        // Библиотека сохраняется между запусками. Если папку приложения определить не удалось,
        // работаем только в памяти (как раньше).
        let local = Arc::new(match paths::library_file() {
            Some(path) => LocalProvider::with_storage(path),
            None => LocalProvider::new(),
        });
        // load() заново читает сохранённые пути. Возвращает пути, которые не загрузились.
        let (unavailable, load_error) = match local.load() {
            Ok(list) => (list.len(), None),
            Err(e) => (0, Some(e.to_string())),
        };
        // Пустой запрос = все треки (так устроен LocalProvider::search).
        let library = rt.block_on(local.search("")).unwrap_or_default();
        let status = match (load_error, unavailable) {
            (Some(e), _) => Some(format!("Не удалось загрузить библиотеку: {e}")),
            (None, 0) => None,
            (None, n) => Some(format!("Не найдено файлов: {n} (удалены или перемещены)")),
        };

        let find = UnifiedSearch::new(rt.handle().clone()).with_instant(local.clone());
        // Новый сервис подключается здесь: `find.with_remote(..)`, а при сбое запуска `with_unavailable`.
        let (soundcloud, find) = match start_soundcloud(&rt) {
            Ok(p) => (Some(p.clone()), find.with_remote(p)),
            Err(e) => (None, find.with_unavailable(ProviderKind::SoundCloud, e)),
        };
        // YouTube Music: без входа в аккаунт, поэтому отдельного состояния аккаунта у него нет.
        let (youtube, find) = match YoutubeMusicProvider::new() {
            Ok(p) => {
                let p = Arc::new(p);
                (Some(p.clone()), find.with_remote(p))
            }
            Err(e) => (None, find.with_unavailable(ProviderKind::YoutubeMusic, e.to_string())),
        };

        // Страницы авторов: все сервисы с методами `artist*`. Свои файлы сюда не нужны: их автор собирается из тегов.
        let artists = match &soundcloud {
            Some(sc) => ArtistPages::new(rt.handle().clone()).with_provider(sc.clone()),
            None => ArtistPages::new(rt.handle().clone()),
        };
        // Сведения об авторе для правой панели: те же сервисы, один запрос вместо целой страницы.
        let side_artist = match &soundcloud {
            Some(sc) => ArtistInfoLoader::new(rt.handle().clone()).with_provider(sc.clone()),
            None => ArtistInfoLoader::new(rt.handle().clone()),
        };
        // Страницы альбомов: те же сервисы (метод `playlist_tracks`). Свои файлы сюда не нужны: их альбом собирается из тегов.
        let albums = match &soundcloud {
            Some(sc) => AlbumPages::new(rt.handle().clone()).with_provider(sc.clone()),
            None => AlbumPages::new(rt.handle().clone()),
        };

        // Обложки: клиент создаём внутри среды tokio, как и SoundCloud. Старые картинки из кэша чистим в фоне.
        let covers = {
            let _guard = rt.enter();
            CoverStore::new(paths::covers_dir()).ok().map(Arc::new).map(|store| {
                let pruner = Arc::clone(&store);
                rt.spawn_blocking(move || pruner.prune_cache(MAX_CACHED_FILES));
                CoverHub::new(store, rt.handle().clone())
            })
        };

        // Движок получает всех провайдеров и сам просит у нужного ссылку на звук (по `Track.provider`).
        // Нет звукового устройства: UI всё равно запускаем, ошибку покажем пользователю.
        let (account_tx, account_rx) = std::sync::mpsc::channel();
        let account = restore_account(&rt, soundcloud.as_ref(), &account_tx);
        let (yt_account_tx, yt_account_rx) = std::sync::mpsc::channel();
        let yt_account = youtube_account::restore_youtube_account(&rt, youtube.as_ref(), &yt_account_tx);
        let mut providers: Vec<Arc<dyn MusicProvider>> = vec![local.clone()];
        if let Some(sc) = &soundcloud {
            providers.push(sc.clone());
        }
        if let Some(yt) = &youtube {
            providers.push(yt.clone());
        }
        let find = register_catalogs(&rt, find, &mut providers, &TokenStore::new());
        let (engine, audio_error) = match PlaybackEngine::new(providers) {
            Ok(e) => (Some(e), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let volume = Volume::default(); // сохранённую вернёт `restore_volume`
        if let Some(engine) = &engine {
            engine.set_volume(volume.gain());
        }

        let history = History::open(paths::history_file());
        let likes = Likes::open(paths::likes_file());
        let playlists = Playlists::open(paths::playlists_file());
        let profile = Profile::open(paths::profile_file());
        // Сохранённая аватарка маленькая (до 256 на 256), читается сразу; нет файла или он испорчен: будет буква имени.
        let avatar = paths::avatar_file().and_then(|path| avatar_store::load_avatar(&path)).map(Arc::new);
        let (avatar_tx, avatar_rx) = std::sync::mpsc::channel();
        let genres = GenreCache::open(paths::genres_file());
        let subscriptions = Subscriptions::open(paths::subscriptions_file());
        let (subscriptions_tx, subscriptions_rx) = std::sync::mpsc::channel();
        let (likes_tx, likes_rx) = std::sync::mpsc::channel();
        let (mut downloaded, downloaded_times) = split_download_times(PlaybackEngine::list_downloaded_tracks_dated());
        restore_download_metadata(&mut downloaded, &history, &likes, &playlists);
        let home = home::HomeState::new(
            new_discovery(&rt, soundcloud.as_ref()),
            new_avatars(&rt, soundcloud.as_ref()),
            new_pages(&rt, soundcloud.as_ref()),
        );
        let now = restore_playback(engine.as_ref(), &history, QueueStore::new(paths::queue_file()));
        Self {
            rt: Some(rt),
            local,
            soundcloud,
            youtube,
            yt_account,
            yt_account_tx,
            yt_account_rx,
            account,
            account_tx,
            account_rx,
            pending_robot_retry: None,
            robot_check_status: None,
            covers,
            lyrics_state,
            recognition: Default::default(),
            engine,
            audio_error,
            queue: QueueView { shuffle: false, repeat: RepeatMode::Off },
            next_track: None,
            upcoming: Default::default(),
            library,
            downloaded,
            downloaded_times,
            now,
            moved_back: false,
            volume,
            status,
            download_status: None,
            download_visuals: Arc::new(HashMap::new()),
            play_error: None,
            history,
            liked: Arc::new(liked_keys(likes.items())),
            likes,
            playlists,
            profile,
            avatar,
            avatar_busy: false,
            avatar_error: None,
            avatar_tx,
            avatar_rx,
            find,
            artists,
            side_artist,
            albums,
            genres,
            home,
            subscriptions,
            subscriptions_tx,
            subscriptions_rx,
            subscriptions_syncing: false,
            subscriptions_toggled: Vec::new(),
            subscriptions_synced_since_sign_in: false,
            likes_tx,
            likes_rx,
            sync: Default::default(),
            likes_toggled: Vec::new(),
            subscription_profiles: HashMap::new(),
            playing: false,
            loading: false,
            position: Duration::ZERO,
            download_progress: None,
            visualizer: VisualizerFrame::default(),
            pause_intent: false,
            seek_hold: None,
        }
    }

    /// Хаб обложек для интерфейса (`None`: загрузчик не создался).
    pub(crate) fn covers(&self) -> Option<Arc<CoverHub>> {
        self.covers.clone()
    }

    fn rt(&self) -> &tokio::runtime::Runtime {
        self.rt.as_ref().expect("среда tokio живёт до Drop")
    }

    /// Обновляем поиск и аудиодвижок одной и той же сессией только после успешного сохранения.
    pub(crate) fn set_catalog_token(&mut self, kind: ProviderKind, token: Option<&str>) -> Result<(), String> {
        if !matches!(kind, ProviderKind::Yandex | ProviderKind::Vk) {
            return Err("Неизвестный каталог".into());
        }
        let store = TokenStore::new();
        let provider: Option<Arc<dyn MusicProvider>> = if let Some(token) = token {
            let _guard = self.rt().enter();
            let client: Arc<dyn MusicProvider> = match kind {
                ProviderKind::Yandex => Arc::new(YandexMusicProvider::new(token).map_err(|e| e.to_string())?),
                _ => Arc::new(VkMusicProvider::new(token).map_err(|e| e.to_string())?),
            };
            store.save(kind, token).map_err(|_| "Не удалось сохранить токен в системном хранилище".to_owned())?;
            Some(client)
        } else {
            store.delete(kind).map_err(|_| "Не удалось удалить токен из системного хранилища".to_owned())?;
            None
        };
        self.find.set_remote(kind, provider.clone());
        if let Some(engine) = &self.engine {
            engine.set_provider(kind, provider);
        }
        Ok(())
    }

    // ---------- библиотека ----------

    /// Добавить файлы и папки (из диалога или drag&drop). Папки читаются без вложенных.
    pub fn add_paths(&mut self, paths: &[PathBuf]) {
        let (mut added, mut failed) = (0usize, 0usize);
        for path in paths {
            if path.is_dir() {
                match self.local.add_folder(path) {
                    Ok(n) => added += n,
                    Err(_) => failed += 1,
                }
            } else if self.local.add_file(path).is_ok() {
                added += 1;
            } else {
                failed += 1;
            }
        }
        // Пустой запрос = все треки (так устроен LocalProvider::search).
        self.library = self.rt().block_on(self.local.search("")).unwrap_or_default();
        self.find.refresh_instant(); // открытый поиск на главной сразу видит новые файлы
        self.status = Some(match (added, failed) {
            (0, 0) => "Ничего не добавлено".to_string(),
            (a, 0) => format!("Добавлено треков: {a}"),
            (a, f) => format!("Добавлено: {a}, не удалось прочитать: {f}"),
        });
    }

    // ---------- воспроизведение ----------

    /// Заменить очередь списком `items` и начать с элемента `start`.
    pub fn play_list(&mut self, items: Vec<Track>, start: usize) {
        if items.is_empty() {
            return;
        }
        let Some(engine) = &self.engine else {
            self.status = Some(format!("Нет звукового устройства: {}", self.audio_error.clone().unwrap_or_default()));
            return;
        };
        engine.play_queue(items, start);
        self.status = None;
        self.play_error = None;
    }

    pub fn toggle_pause(&mut self) {
        if self.now.is_none() {
            return;
        }
        if let Some(engine) = &self.engine {
            engine.toggle_pause();
        }
    }

    /// Сыграть `offset`-й из ближайших треков очереди (0 = следующий). Очередь при этом остаётся той же, только текущий
    /// трек перескакивает вперёд.
    pub fn play_upcoming(&mut self, offset: usize) {
        if let Some(engine) = &self.engine {
            engine.play_upcoming(offset);
        }
    }

    pub fn next(&mut self) {
        if let Some(engine) = &self.engine {
            engine.next();
        }
    }

    pub fn prev(&mut self) {
        // Порог 3 секунд («назад» перезапускает трек) считает сам движок.
        if let Some(engine) = &self.engine {
            engine.prev();
        }
    }

    /// Вызывать каждый кадр: забирает события и снимок состояния движка и результаты поиска.
    pub fn tick(&mut self) {
        // Здесь, а не в отрисовке: отложенный запрос в сеть и приём ответов не зависят от числа проходов кадра.
        self.find.poll(Instant::now());
        self.artists.poll();
        self.poll_side_artist();
        self.albums.poll();
        self.poll_account();
        self.poll_youtube_account();
        self.poll_avatar();
        self.poll_subscriptions();
        self.poll_likes();
        self.poll_home();
        self.lyrics_state.poll();
        self.drive_sync();
        // Первая сверка подписок после входа: одна на сеанс входа, повторно не дёргаем.
        if !self.subscriptions_synced_since_sign_in && matches!(self.soundcloud_state(), AccountState::SignedIn { .. }) {
            self.subscriptions_synced_since_sign_in = true;
            self.sync_subscriptions();
        }
        let Some(engine) = &self.engine else { return };
        let events = engine.poll_events();
        let state = engine.state();
        let mut downloads_changed = false;

        for event in events {
            match event {
                PlaybackEvent::Loading(_) => self.pause_intent = false,
                PlaybackEvent::PauseChanged(paused) => self.pause_intent = paused,
                PlaybackEvent::TrackChanged(track) => {
                    self.pause_intent = false;
                    if let Some(track) = track {
                        self.status = None;
                        self.play_error = None;
                        // Пишем в поле напрямую, а не через `self.remember(..)`: `engine` выше
                        // занимает `self.engine` только для чтения, и метод на всём `&mut self`
                        // Rust не пропускает (borrow checker, проверка заимствований).
                        // Обращение к отдельному полю `self.history` ему не мешает.
                        // По той же причине жанры пишет свободная функция, получающая только `self.genres`.
                        remember_genres(&mut self.genres, &track);
                        self.history.push(track);
                    }
                }
                PlaybackEvent::ModeChanged { shuffle, repeat } => {
                    self.queue.shuffle = shuffle;
                    self.queue.repeat = repeat;
                }
                PlaybackEvent::DownloadStarted(track) => {
                    let key = (track.provider, track.id.clone());
                    Arc::make_mut(&mut self.download_visuals).insert(key, DownloadVisual { started_at: Instant::now(), finished_at: None });
                    self.download_status = None;
                }
                PlaybackEvent::DownloadFinished { track, result } => {
                    let key = (track.provider, track.id.clone());
                    if let Some(visual) = Arc::make_mut(&mut self.download_visuals).get_mut(&key) {
                        visual.finished_at = Some(Instant::now());
                    }
                    downloads_changed |= result.is_ok();
                    self.download_status = match result {
                        Err(reason) if reason == "загрузка отменена" => None,
                        Err(reason) => Some(format!("Не удалось скачать «{}»: {reason}", track.title)),
                        Ok(_) => None,
                    };
                }
                PlaybackEvent::TrackFailed { track, reason } => {
                    let msg = format!("Не удалось сыграть «{}»: {reason}", track.title);
                    self.status = Some(msg.clone());
                    self.play_error = Some(msg);
                }
                PlaybackEvent::Error(reason) => {
                    self.status = Some(reason.clone());
                    self.play_error = Some(reason);
                }
                PlaybackEvent::QueueChanged { .. } | PlaybackEvent::QueueEnded => {}
            }
        }

        if downloads_changed {
            (self.downloaded, self.downloaded_times) = split_download_times(engine.downloaded_tracks_dated());
            restore_download_metadata(&mut self.downloaded, &self.history, &self.likes, &self.playlists);
        }
        if self.now.as_ref().map(|t| (&t.id, t.provider)) != state.current.as_ref().map(|t| (&t.id, t.provider)) {
            self.seek_hold = None;
        }
        self.now = state.current;
        self.moved_back = state.moved_back;
        self.next_track = state.next;
        self.upcoming = state.upcoming;
        self.playing = state.is_playing;
        self.loading = state.is_loading;
        self.position = state.position;
        self.download_progress = state.download_progress;
        self.visualizer = engine.visualizer();

        // Громкость не копируем: её хозяин Controller (ползунок двигается плавно, а снимок отстаёт на кадр).
        self.queue = QueueView { shuffle: state.shuffle, repeat: state.repeat };
        let now = Instant::now();
        if self.download_visuals.values().any(|visual| download_visual_expired(*visual, now)) {
            Arc::make_mut(&mut self.download_visuals).retain(|_, visual| !download_visual_expired(*visual, now));
        }
    }

    /// Играет ли сейчас музыка. Пока онлайн-трек грузится, считаем, что «играет»
    /// (на кнопке пауза, нажатие отменяет автозапуск), если только пользователь не нажал паузу.
    pub fn is_playing(&self) -> bool {
        self.playing || (self.loading && !self.pause_intent)
    }

    /// Онлайн-трек выбран и скачивается, звука ещё нет.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Сколько процентов трека скачано (только пока он докачивается во время игры).
    pub fn download_percent(&self) -> Option<u32> {
        self.download_progress.map(|f| (f.clamp(0.0, 1.0) * 100.0).round() as u32)
    }

    pub(crate) fn use_recognition(&self, prefs: &crate::settings::Preferences) -> bool {
        prefs.local_lyrics || (prefs.lyrics_fallback && match self.lyrics_status() {
            LyricsStatus::Loaded => !self.lyrics_state.reference.is_empty() && (self.lyrics_lines().is_empty() || prefs.word_lyrics),
            LyricsStatus::NotFound | LyricsStatus::MissingMetadata | LyricsStatus::Unavailable | LyricsStatus::Error(_) => true,
            _ => false,
        })
    }

    pub(crate) fn update_lyrics(&mut self, prefs: &crate::settings::Preferences, visible: bool) {
        let handle = self.rt().handle().clone();
        let track = self.now.as_ref();
        self.lyrics_state.ensure_for_track(if prefs.local_lyrics { None } else { track }, &handle);
        if self.use_recognition(prefs) {
            let reference = if self.lyrics().is_some() { self.lyrics_state.reference.as_slice() } else { &[] };
            self.recognition.configure(prefs.lyrics_model, reference);
            self.recognition.update(track, visible, prefs.auto_recognize, prefs.lyrics_gpu, || {
                let track = track?;
                if track.provider == ProviderKind::Local {
                    Some(PathBuf::from(&track.id))
                } else {
                    self.engine.as_ref()?.available_file(track)
                }
            });
        } else {
            self.recognition.suspend();
        }
    }

    pub(crate) fn lyrics(&self) -> Option<&Lyrics> {
        self.lyrics_state.lyrics()
    }

    /// Строки синхронного текста; пусто, если его нет.
    pub(crate) fn lyrics_lines(&self) -> &[mcrate_lyrics::TimedLyricLine] {
        self.lyrics_state.timed_lines()
    }

    pub(crate) fn lyrics_words(&self) -> &[(u64, u64, String)] {
        &self.lyrics_state.words
    }

    pub(crate) fn lyrics_status(&self) -> &LyricsStatus {
        self.lyrics_state.status()
    }

    pub(crate) fn lyrics_startup_error(&self) -> Option<&str> {
        self.lyrics_state.startup_error()
    }

    /// Нужна ли перерисовка без участия мыши: играет, грузится, идёт поиск или сверка подписок.
    pub fn needs_repaint(&self) -> bool {
        self.is_playing()
            || self.loading
            || self.find.is_busy()
            || self.home_loading()
            || self.avatars_loading()
            || self.pages_loading()
            || self.artists.is_busy()
            || self.side_artist.is_busy()
            || self.albums.is_busy()
            || self.account.is_busy()
            || self.avatar_busy
            || self.subscriptions_syncing
            || self.account_syncing()
            || self.recognition.running()
            || self.lyrics_state.is_loading()
    }

    // ---------- автор ----------

    /// Открыть страницу автора (если она уже открыта, ничего не делает; звать можно каждый кадр).
    /// Заодно собирает то, что приложение уже знает об авторе (библиотека, скачанное, лайки, плейлисты, история):
    /// у своих файлов страницы на сервисе нет, а у сервиса без ответа это запасной список треков.
    pub fn open_artist_page(&mut self, artist: &ArtistRef) {
        if self.artists.is_open(artist) {
            return;
        }
        let known = known_tracks_by(artist, &self.known_sources());
        self.artists.open(artist.clone(), known);
    }

    /// Страница открытого автора (`None`, пока автор не открыт).
    pub fn artist_page(&self) -> Option<&ArtistPage> {
        self.artists.page()
    }

    /// Загрузить страницу открытого автора заново (кнопка «Повторить» после ошибки).
    pub fn reload_artist_page(&mut self) {
        self.artists.reload();
    }

    /// Все списки треков, которые приложение уже знает: по ним собираются запасные списки автора и альбома.
    fn known_sources(&self) -> Vec<&[Track]> {
        let mut sources: Vec<&[Track]> =
            vec![self.library.as_slice(), self.downloaded.as_slice(), self.likes.items(), self.history.items()];
        sources.extend(self.playlists.list().iter().map(|playlist| playlist.tracks.as_slice()));
        sources
    }

    // ---------- альбом ----------

    /// Открыть страницу альбома или плейлиста (если она уже открыта, ничего не делает; звать можно каждый кадр).
    /// Как и у автора, заранее собирает треки, которые приложение уже знает: у альбома из тегов и у сингла без id
    /// страницы на сервисе нет, а у сервиса без ответа это запасной список.
    /// Возвращает `true`, если открыт другой альбом (список на экране нужно пересчитать).
    pub fn open_album_page(&mut self, album: &AlbumRef) -> bool {
        if self.albums.is_open(album) {
            return false;
        }
        let known = known_album_tracks(album, &self.known_sources());
        self.albums.open(album.clone(), known);
        true
    }

    /// Страница открытого альбома (`None`, пока альбом не открыт).
    pub fn album_page(&self) -> Option<&AlbumPage> {
        self.albums.page()
    }

    /// Треки открытого альбома в его порядке. Пусто, пока они грузятся или альбом не открыт.
    pub fn album_tracks(&self) -> &[Track] {
        self.albums.page().and_then(|page| page.tracks.ready()).map_or(&[], Vec::as_slice)
    }

    /// Загрузить открытый альбом заново (кнопка «Повторить» после ошибки).
    pub fn reload_album_page(&mut self) {
        self.albums.reload();
    }

    // ---------- подписки ----------

    /// Подписан ли пользователь на этого автора (по локальным подпискам).
    pub fn is_subscribed(&self, artist: &ArtistRef) -> bool {
        self.subscriptions.is_subscribed(artist)
    }

    /// Профиль автора для экрана подписок: аватар и число подписчиков из последней сверки или открытой страницы.
    pub fn subscription_profile(&self, artist: &ArtistRef) -> Option<&ArtistInfo> {
        let id = artist.id.as_deref()?;
        self.subscription_profiles.get(&(artist.provider, id.to_string()))
    }

    /// Сведения об авторе для правой панели. Первый вызов для автора запускает загрузку, дальше ничего не стоит:
    /// можно звать каждый кадр.
    pub fn side_artist(&mut self, artist: &ArtistRef) -> Option<&Part<ArtistInfo>> {
        self.side_artist.load(artist);
        self.side_artist.get(artist)
    }

    /// Забирает ответ загрузчика панели и запоминает профиль (его же увидит экран подписок).
    fn poll_side_artist(&mut self) {
        self.side_artist.poll();
        if let Some(info) = self.side_artist.take_fresh() {
            self.remember_artist_profile(info);
        }
    }

    /// Запомнить сведения об авторе (аватар, подписчики), чтобы экран подписок мог их показать.
    /// UI вызывает, когда страница автора уже загрузила `ArtistInfo`.
    pub fn remember_artist_profile(&mut self, info: ArtistInfo) {
        if info.id.is_empty() {
            return;
        }
        self.subscription_profiles.insert((info.provider, info.id.clone()), info);
    }

    /// Запомнить профили из ответа `followings` / сверки.
    fn remember_subscription_profiles(&mut self, remote: &[ArtistInfo]) {
        for info in remote {
            if !info.id.is_empty() {
                self.subscription_profiles.insert((info.provider, info.id.clone()), info.clone());
            }
        }
    }

    /// Переключить подписку на автора. Локально меняем сразу (кнопка не мигает), `set_follow` шлём в фоне.
    /// Если запрос не удался, локальное состояние откатываем при получении ответа (см. `poll_subscriptions`).
    /// v1: двойной клик в окне полёта запроса может временно разойтись с сервером; следующая сверка это починит.
    pub fn toggle_subscription(&mut self, artist: &ArtistRef) {
        let Some(sc) = self.soundcloud.clone() else { return };
        let Some(id) = artist.id.clone() else { return }; // без id сервис не знает, кого фоловить
        let follow = !self.subscriptions.is_subscribed(artist);
        if follow {
            self.subscriptions.subscribe(artist, Scope::Only(vec![artist.provider]));
        } else {
            self.subscriptions.unsubscribe(artist, Some(artist.provider));
        }
        if self.subscriptions_syncing {
            self.subscriptions_toggled.push((artist.clone(), follow));
        }
        let (tx, artist_clone) = (self.subscriptions_tx.clone(), artist.clone());
        self.rt().spawn(async move {
            if let Err(e) = sc.set_follow(&id, follow).await {
                let _ = tx.send(SubscriptionsEvent::ToggleFailed { artist: artist_clone, message: e.to_string() });
            }
        });
    }

    /// Полная сверка подписок с аккаунтом: `sync_plan` → `apply_pulled` → `push_plan` → `finish_sync`.
    /// Запускается один раз после входа (см. `tick`); вручную можно звать повторно.
    /// В фоне только сеть. Сами подписки меняет лишь этот поток (`poll_subscriptions`): иначе фоновая копия
    /// перезаписала бы файл и клики, сделанные во время сверки, потерялись бы.
    /// Ошибку показываем в `status`, успех не шумит.
    pub fn sync_subscriptions(&mut self) {
        if self.subscriptions_syncing {
            return;
        }
        let Some(sc) = self.soundcloud.clone() else { return };
        if !matches!(self.soundcloud_state(), AccountState::SignedIn { .. }) {
            return;
        }
        self.subscriptions_syncing = true;
        self.subscriptions_toggled.clear();
        let tx = self.subscriptions_tx.clone();
        self.rt().spawn(async move {
            let remote = sc.followings().await.map_err(|e| e.to_string());
            let _ = tx.send(SubscriptionsEvent::Fetched(remote));
        });
    }

    /// Вторая часть сверки: список аккаунта получен. Применяем пришедшее и отправляем своё в фоне.
    fn push_subscriptions(&mut self, mut remote: Vec<ArtistInfo>) {
        let Some(sc) = self.soundcloud.clone() else {
            self.subscriptions_syncing = false;
            return;
        };
        apply_toggles(&mut remote, &self.subscriptions_toggled);
        self.remember_subscription_profiles(&remote);
        let plan: SyncPlan = self.subscriptions.sync_plan(ProviderKind::SoundCloud, &remote);
        self.subscriptions.apply_pulled(ProviderKind::SoundCloud, &plan);
        let tx = self.subscriptions_tx.clone();
        self.rt().spawn(async move {
            let outcome = push_plan(sc.as_ref(), &plan).await;
            let _ = tx.send(SubscriptionsEvent::Pushed { remote, outcome });
        });
    }

    /// Конец сверки: запоминаем, что теперь согласовано с аккаунтом.
    fn finish_subscriptions_sync(&mut self, mut remote: Vec<ArtistInfo>, outcome: PushOutcome) {
        self.subscriptions_syncing = false;
        // Клики во время отправки тоже уже ушли в аккаунт.
        apply_toggles(&mut remote, &self.subscriptions_toggled);
        self.remember_subscription_profiles(&remote);
        self.subscriptions.finish_sync(ProviderKind::SoundCloud, &remote, &outcome);
        if let Some(why) = outcome.stopped_by {
            self.status = Some(format!("Не удалось сверить подписки: {why}"));
        }
    }

    /// Забирает ответы фоновых задач подписок. Флаг сверки гасят только события самой сверки.
    fn poll_subscriptions(&mut self) {
        if self.drop_stale_sync_events() {
            return;
        }
        while let Ok(event) = self.subscriptions_rx.try_recv() {
            match event {
                SubscriptionsEvent::Fetched(Ok(remote)) => self.push_subscriptions(remote),
                SubscriptionsEvent::Fetched(Err(e)) => {
                    self.subscriptions_syncing = false;
                    self.status = Some(format!("Не удалось сверить подписки: {e}"));
                }
                SubscriptionsEvent::Pushed { remote, outcome } => self.finish_subscriptions_sync(remote, outcome),
                SubscriptionsEvent::ToggleFailed { artist, message } => {
                    // Неудачное переключение до аккаунта не дошло: сверка не должна его учитывать.
                    if let Some(i) = self.subscriptions_toggled.iter().rposition(|(a, _)| *a == artist) {
                        self.subscriptions_toggled.remove(i);
                    }
                    // Откат: возвращаем локальное состояние к тому, что было до клика.
                    if self.subscriptions.is_subscribed(&artist) {
                        self.subscriptions.unsubscribe(&artist, Some(artist.provider));
                    } else {
                        self.subscriptions.subscribe(&artist, Scope::Only(vec![artist.provider]));
                    }
                    self.status = Some(format!("Не удалось изменить подписку на «{}»: {message}", artist.name));
                }
            }
        }
    }

    // ---------- профиль ----------

    /// Аватарка профиля, если она есть.
    pub fn avatar(&self) -> Option<&Arc<CoverImage>> {
        self.avatar.as_ref()
    }

    /// Идёт ли разбор выбранной картинки.
    pub fn avatar_busy(&self) -> bool {
        self.avatar_busy
    }

    /// Почему аватарку не удалось поставить или убрать.
    pub fn avatar_error(&self) -> Option<&str> {
        self.avatar_error.as_deref()
    }

    /// Делает аватарку из выбранного файла: обрезка до квадрата и сохранение идут в фоне, итог придёт в `tick`.
    /// Пока прошлый выбор разбирается, новый игнорируется. Прежняя аватарка остаётся, если картинка не подошла.
    pub fn set_avatar_from(&mut self, source: PathBuf) {
        if self.avatar_busy {
            return;
        }
        let Some(dest) = paths::avatar_file() else {
            self.avatar_error = Some("Не найдена папка приложения: аватарку некуда сохранить.".to_string());
            return;
        };
        self.avatar_busy = true;
        self.avatar_error = None;
        let tx = self.avatar_tx.clone();
        // spawn_blocking: чтение и разбор картинки это работа процессора и диска, а не ожидание сети.
        self.rt().spawn_blocking(move || {
            let result = avatar_store::import_avatar(&source, &dest).map(Arc::new).map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
    }

    /// Убирает аватарку (файл удаляется): снова показывается буква имени.
    pub fn remove_avatar(&mut self) {
        self.avatar = None;
        self.avatar_error = paths::avatar_file()
            .and_then(|path| avatar_store::remove_avatar(&path).err())
            .map(|e| format!("Не удалось удалить файл аватарки: {e}"));
    }

    /// Забирает ответы фоновых задач аватарки.
    fn poll_avatar(&mut self) {
        while let Ok(result) = self.avatar_rx.try_recv() {
            self.avatar_busy = false;
            match result {
                Ok(image) => {
                    self.avatar = Some(image);
                    self.avatar_error = None;
                }
                Err(e) => self.avatar_error = Some(e),
            }
        }
    }

    // ---------- аккаунт SoundCloud ----------

    /// Вошёл ли пользователь и под каким именем.
    pub fn soundcloud_state(&self) -> &AccountState {
        self.account.state()
    }

    /// Почему не удалось войти (для окна ввода токена).
    pub fn soundcloud_error(&self) -> Option<&str> {
        self.account.error()
    }

    /// Предупреждение вне окна: токен не сохранился или вход устарел.
    pub fn soundcloud_notice(&self) -> Option<&str> {
        self.account.notice()
    }

    /// Используется ли свой client_id SoundCloud вместо добытого с сайта.
    pub fn soundcloud_has_own_client_id(&self) -> bool {
        self.soundcloud.as_ref().is_some_and(|sc| sc.has_client_id_override())
    }

    /// Включает свой client_id и сохраняет его в хранилище паролей (не в файлы и не в логи).
    /// Ошибка: текст для окна ввода. Если ключ применился, но не сохранился, об этом тоже сказано.
    pub fn soundcloud_set_client_id(&mut self, raw: &str) -> Result<(), String> {
        let sc = self.soundcloud.as_ref().ok_or_else(|| "SoundCloud сейчас недоступен: не создался сетевой клиент.".to_string())?;
        sc.set_client_id_override(raw).map_err(|e| e.to_string())?;
        TokenStore::with_service(CLIENT_ID_SERVICE)
            .save(ProviderKind::SoundCloud, raw.trim())
            .map_err(|e| format!("Ключ применён до закрытия программы, но не сохранён: {e}"))
    }

    /// Возвращает автоматический client_id и удаляет свой из хранилища паролей.
    pub fn soundcloud_clear_client_id(&mut self) -> Result<(), String> {
        if let Some(sc) = &self.soundcloud {
            sc.clear_client_id_override();
        }
        TokenStore::with_service(CLIENT_ID_SERVICE).delete(ProviderKind::SoundCloud).map_err(|e| e.to_string())
    }

    /// Окно ввода токена закрыли без входа: прежняя ошибка больше не нужна.
    pub fn soundcloud_dismiss_error(&mut self) {
        self.account.clear_error();
    }

    /// Требуется ли ручная проверка SoundCloud после ответа антибота.
    pub fn soundcloud_robot_check_required(&self) -> bool {
        self.robot_check_status.as_deref().is_some_and(|text| self.status.as_deref() == Some(text))
    }

    /// Кнопка восстановления уже открыла окно: не прикрепляем действие к следующим уведомлениям.
    pub fn soundcloud_robot_check_prompt_opened(&mut self) {
        self.robot_check_status = None;
    }

    /// Войти по токену (значение `oauth_token` с сайта). Проверка идёт в фоне, итог придёт в `tick`.
    /// Принятый токен сохраняется в хранилище паролей Windows, а не в файле.
    pub fn soundcloud_sign_in(&mut self, raw_token: &str) {
        let Some(sc) = self.soundcloud.clone() else {
            self.account.fail("SoundCloud сейчас недоступен: не создался сетевой клиент.");
            return;
        };
        if !self.account.begin_sign_in() {
            return;
        }
        let (raw, tx) = (raw_token.to_owned(), self.account_tx.clone());
        self.rt().spawn(async move {
            let result = sc.login_with_token(&raw).await;
            let storage_error = match (&result, sc.current_token()) {
                (Ok(_), Some(token)) => TokenStore::new().save(ProviderKind::SoundCloud, &token).err().map(|e| e.to_string()),
                _ => None,
            };
            let _ = tx.send(AccountEvent::SignIn { result, storage_error });
        });
    }

    /// Выйти: токен забывается в приложении и удаляется из хранилища паролей.
    pub fn soundcloud_sign_out(&mut self) {
        if let Some(sc) = &self.soundcloud {
            sc.logout();
        }
        self.pending_robot_retry = None;
        self.robot_check_status = None;
        let storage_error = TokenStore::new().delete(ProviderKind::SoundCloud).err().map(|e| e.to_string());
        self.account.sign_out(storage_error);
        // Следующий вход снова запустит сверку подписок.
        self.subscriptions_synced_since_sign_in = false;
        self.forget_likes_sync(ProviderKind::SoundCloud);
    }

    /// Забирает ответы фоновых задач входа.
    fn poll_account(&mut self) {
        while let Ok(event) = self.account_rx.try_recv() {
            let signed_in = matches!(&event, AccountEvent::SignIn { result: Ok(_), .. });
            if self.account.apply(event) {
                // Сервис отказал в сохранённом токене: перестаём его отправлять и стираем из хранилища.
                if let Some(sc) = &self.soundcloud {
                    sc.logout();
                }
                let _ = TokenStore::new().delete(ProviderKind::SoundCloud);
            } else if signed_in {
                // Убираем устаревший toast CAPTCHA до запуска повторного запроса: иначе старое сообщение
                // остаётся на экране даже после успешного лайка и создаёт впечатление, что ничего не произошло.
                if let Some(previous) = self.robot_check_status.take()
                    && self.status.as_deref() == Some(previous.as_str())
                {
                    self.status = None;
                }
                if let Some((track, liked)) = self.pending_robot_retry.take() {
                    self.retry_robot_like(&track, liked);
                }
            }
        }
    }

    /// Неблокирующий снимок последних уровней сигнала для фонового визуализатора.
    pub fn visualizer(&self) -> &VisualizerFrame {
        &self.visualizer
    }

    pub fn position(&self) -> Duration {
        match self.seek_hold {
            Some((target, at)) if at.elapsed() < SEEK_HOLD => target,
            _ => self.position,
        }
    }

    pub fn seek_to(&mut self, secs: f32) {
        if let Some(engine) = &self.engine {
            let target = Duration::from_secs_f32(secs.max(0.0));
            engine.seek(target);
            self.seek_hold = Some((target, Instant::now()));
        }
    }

    pub fn set_volume(&mut self, level: f32) {
        self.volume.set(level);
        self.send_volume();
    }

    /// Кнопка динамика: выключить звук или вернуть прежнюю громкость.
    pub fn toggle_mute(&mut self) {
        self.volume.toggle_mute();
        self.send_volume();
    }

    /// Вернуть громкость с прошлого запуска.
    pub fn restore_volume(&mut self, volume: Volume) {
        self.volume = volume;
        self.send_volume();
    }

    fn send_volume(&self) {
        if let Some(engine) = &self.engine {
            engine.set_volume(self.volume.gain()); // кривая ползунка применяется здесь, движок получает амплитуду
        }
    }

    /// Что сейчас в кэше онлайн-треков (для экрана «Хранилище и кеш»). `None`, если звукового движка нет.
    pub fn cache_info(&self) -> Option<CacheInfo> {
        let engine = self.engine.as_ref()?;
        Some(CacheInfo { dir: engine.cache_dir().to_path_buf(), stats: engine.cache_stats(), limit: engine.cache_limit() })
    }

    /// Добавить трек в конец очереди (если ничего не играло и очередь пуста, движок сам начнёт его играть).
    pub fn add_to_queue(&mut self, track: Track) {
        let Some(engine) = &self.engine else {
            self.status = Some(format!("Нет звукового устройства: {}", self.audio_error.clone().unwrap_or_default()));
            return;
        };
        engine.add_to_queue(track);
    }

    /// Стоит ли лайк на треке.
    pub fn is_liked(&self, track: &Track) -> bool {
        self.liked.contains(&(track.provider, track.id.clone()))
    }

    /// Множество лайкнутых треков (дёшево копируется: это `Arc`), его отдают строкам списков.
    pub fn liked_keys(&self) -> Arc<HashSet<LikeKey>> {
        Arc::clone(&self.liked)
    }

    /// Состояния анимации скачивания, которые строки списков используют для обложек.
    pub(crate) fn download_visuals(&self) -> Arc<HashMap<LikeKey, DownloadVisual>> {
        Arc::clone(&self.download_visuals)
    }

    /// Поставить или снять лайк; возвращает, стоит ли он теперь. Всё делает ядро (`Likes::toggle`);
    /// лайк трека SoundCloud заодно уходит в аккаунт.
    pub fn toggle_like(&mut self, track: &Track) -> bool {
        let liked = self.likes.toggle(track);
        self.liked = Arc::new(liked_keys(self.likes.items()));
        self.send_like(track, liked);
        liked
    }

    /// Убирает трек из понравившихся и обновляет быстрый набор для сердечек в строках.
    pub fn remove_like(&mut self, track: &Track) -> bool {
        let removed = self.likes.remove(track.provider, &track.id);
        if removed {
            self.liked = Arc::new(liked_keys(self.likes.items()));
            self.send_like(track, false);
        }
        removed
    }

    /// Удаляет скачанный файл через движок и сразу убирает трек из списка библиотеки.
    pub fn remove_downloaded_track(&mut self, track: &Track) -> Result<(), String> {
        if let Some(engine) = &self.engine {
            engine.remove_downloaded_track(track)?;
        } else {
            PlaybackEngine::remove_downloaded_track_from_disk(track)?;
        }
        self.downloaded.retain(|item| !(item.provider == track.provider && item.id == track.id));
        self.downloaded_times.remove(&(track.provider, track.id.clone()));
        Ok(())
    }

    /// Когда треку поставлен лайк (секунды Unix). `None`: лайка нет или дата неизвестна (см. `Likes::added_at`).
    pub fn liked_at(&self, track: &Track) -> Option<u64> {
        self.likes.added_at(track.provider, &track.id)
    }

    /// Когда трек скачан (секунды Unix по времени файла). `None`: трека нет среди загрузок или время неизвестно.
    pub fn downloaded_at(&self, track: &Track) -> Option<u64> {
        self.downloaded_times.get(&(track.provider, track.id.clone())).copied()
    }

    /// Перечитать список постоянных загрузок (например, при повторном открытии экрана).
    pub fn refresh_downloads(&mut self) {
        (self.downloaded, self.downloaded_times) = split_download_times(PlaybackEngine::list_downloaded_tracks_dated());
        restore_download_metadata(&mut self.downloaded, &self.history, &self.likes, &self.playlists);
    }

    /// Скачать онлайн-трек, не меняя очередь и текущее воспроизведение.
    pub fn download_track(&mut self, track: Track) {
        let Some(engine) = &self.engine else {
            self.download_status = Some(format!("Нет звукового движка: {}", self.audio_error.clone().unwrap_or_default()));
            return;
        };
        engine.download_track(track);
    }

    /// Общая кнопка для понравившихся и плейлистов. При отмене затрагиваем только треки открытого списка.
    pub(crate) fn toggle_list_download(&mut self, list: &[Track]) {
        if self.list_downloading(list) {
            if let Some(engine) = &self.engine {
                engine.cancel_downloads(list.iter().filter(|t| self.downloading(t)).cloned().collect());
            }
            return;
        }
        let tracks = pending_downloads(list, &self.downloaded);
        if tracks.is_empty() {
            return;
        }
        let Some(engine) = &self.engine else {
            self.download_status = Some(format!("Нет звукового движка: {}", self.audio_error.clone().unwrap_or_default()));
            return;
        };
        engine.download_tracks(tracks);
    }

    fn downloading(&self, track: &Track) -> bool {
        self.download_visuals.get(&(track.provider, track.id.clone())).is_some_and(|visual| visual.finished_at.is_none())
    }

    /// Завершающая анимация обложки уже не считается активным скачиванием.
    pub(crate) fn list_downloading(&self, list: &[Track]) -> bool {
        !self.download_visuals.is_empty() && list.iter().any(|track| self.downloading(track))
    }

    /// Очистить кэш онлайн-треков. Играющий и готовящийся следующий трек остаются; движок делает это
    /// в своём потоке, поэтому новый размер видно через `cache_info` со следующего кадра.
    pub fn cache_clear(&self) {
        if let Some(engine) = &self.engine {
            engine.cache_clear();
        }
    }

    /// Передать движку настройки воспроизведения (нормализация громкости). Можно звать на ходу.
    pub fn set_playback_settings(&self, settings: PlaybackSettings) {
        if let Some(engine) = &self.engine {
            engine.set_settings(settings);
        }
    }

    pub fn toggle_shuffle(&mut self) {
        let on = !self.queue.shuffle;
        if let Some(engine) = &self.engine {
            engine.set_shuffle(on);
            self.queue.shuffle = on; // сразу показываем новое значение, движок подтвердит событием
        }
    }

    /// Следующий режим повтора выбирает движок; новое значение приходит событием `ModeChanged` в `tick`.
    pub fn cycle_repeat(&self) {
        if let Some(engine) = &self.engine {
            engine.cycle_repeat();
        }
    }

    pub fn repeat_mode(&self) -> RepeatMode {
        self.queue.repeat()
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        // Сначала движок (его поток может ещё ходить к провайдерам), потом среда tokio.
        self.engine = None;
        // Не ждём фоновые задачи (например, зависший DNS-запрос поиска): иначе окно закрывалось бы долго.
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

/// Имя «папки» в хранилище паролей для своего client_id SoundCloud: отдельно от токена входа (`mcrate`).
const CLIENT_ID_SERVICE: &str = "mcrate-client-id";

fn new_pages(rt: &tokio::runtime::Runtime, soundcloud: Option<&Arc<SoundCloudProvider>>) -> Option<mcrate_providers::PageLookup> {
    soundcloud.map(|sc| mcrate_providers::PageLookup::new(rt.handle().clone(), sc.clone()))
}

/// Фото авторов тоже берём у SoundCloud.
fn new_avatars(rt: &tokio::runtime::Runtime, soundcloud: Option<&Arc<SoundCloudProvider>>) -> Option<mcrate_providers::AvatarLoader> {
    soundcloud.map(|sc| mcrate_providers::AvatarLoader::new(rt.handle().clone(), sc.clone()))
}

/// Подбор рекомендаций умеет только SoundCloud.
fn new_discovery(rt: &tokio::runtime::Runtime, soundcloud: Option<&Arc<SoundCloudProvider>>) -> Option<mcrate_providers::Discovery> {
    soundcloud.map(|sc| mcrate_providers::Discovery::new(rt.handle().clone(), sc.clone()))
}

/// Поиск и движок получают один и тот же клиент. Без сохранённого токена источник остаётся видимым, но запросов не делает.
fn register_catalogs(
    rt: &tokio::runtime::Runtime,
    mut find: UnifiedSearch,
    providers: &mut Vec<Arc<dyn MusicProvider>>,
    store: &TokenStore,
) -> UnifiedSearch {
    fn shared<P: MusicProvider + 'static>(provider: mcrate_core::ProviderResult<P>) -> Result<Arc<dyn MusicProvider>, String> {
        Ok(Arc::new(provider.map_err(|e| e.to_string())?))
    }

    let _guard = rt.enter();
    let token = |kind| {
        store
            .load(kind)
            .map_err(|_| "не удалось прочитать токен из хранилища".to_owned())?
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| "Откройте «Настройки → Интеграции» и выберите сервис в разделе «Доступ по OAuth».".to_owned())
    };
    let (yandex, vk) = (ProviderKind::Yandex, ProviderKind::Vk);
    for (kind, provider) in [
        (ProviderKind::Deezer, shared(DeezerProvider::new())),
        (yandex, token(yandex).and_then(|t| shared(YandexMusicProvider::new(&t)))),
        (vk, token(vk).and_then(|t| shared(VkMusicProvider::new(&t)))),
    ] {
        find = match provider {
            Ok(p) => {
                providers.push(p.clone());
                find.with_remote(p)
            }
            Err(reason) => find.with_unavailable(kind, reason),
        };
    }
    find
}

/// Запускает провайдер SoundCloud и в фоне готовит ему `client_id`. Ошибка: не создался HTTP-клиент.
fn start_soundcloud(rt: &tokio::runtime::Runtime) -> Result<Arc<SoundCloudProvider>, String> {
    // `enter()` = «считать, что мы внутри среды tokio»: HTTP-клиенту это может понадобиться при создании.
    let _guard = rt.enter();
    let provider = SoundCloudProvider::new().map_err(|e| e.to_string())?;
    let provider = Arc::new(match paths::soundcloud_client_id_file() {
        // client_id публичный; без файла он добывался бы с сайта при каждом запуске (~30 с)
        Some(file) => provider.with_client_id_file(file),
        None => provider,
    });
    // Свой client_id, если пользователь его вставлял; нет записи или хранилище недоступно: работаем с добытым.
    if let Ok(Some(own)) = TokenStore::with_service(CLIENT_ID_SERVICE).load(ProviderKind::SoundCloud) {
        let _ = provider.set_client_id_override(&own);
    }
    // client_id добываем в фоне при запуске, чтобы первый поиск не ждал (при первом запуске
    // это до ~30 с, дальше он берётся из файла). Ошибку не показываем: поиск попробует сам.
    let warm = Arc::clone(&provider);
    rt.spawn(async move {
        let _ = warm.prepare().await;
    });
    Ok(provider)
}

/// Вход при запуске: если в хранилище паролей есть токен, отдаём его SoundCloud и в фоне узнаём имя аккаунта.
/// Хранилище недоступно или пусто: просто нет входа (ошибку не показываем, окно ввода всегда под рукой).
fn restore_account(
    rt: &tokio::runtime::Runtime,
    soundcloud: Option<&Arc<SoundCloudProvider>>,
    tx: &std::sync::mpsc::Sender<AccountEvent>,
) -> Account {
    let Some(sc) = soundcloud else { return Account::default() };
    let Ok(Some(token)) = TokenStore::new().load(ProviderKind::SoundCloud) else { return Account::default() };
    sc.set_token(Some(&token));
    if !sc.has_token() {
        return Account::default(); // в хранилище лежит что-то непохожее на токен
    }
    let (sc, tx) = (Arc::clone(sc), tx.clone());
    rt.spawn(async move {
        let _ = tx.send(AccountEvent::Name(sc.me().await));
    });
    Account::restored(Service::SoundCloud)
}

/// Ключ лайкнутого трека: сервис и id (у разных сервисов id могут совпасть).
pub type LikeKey = (ProviderKind, String);

/// Множество ключей по списку лайкнутых треков.
fn liked_keys(items: &[Track]) -> HashSet<LikeKey> {
    items.iter().map(|t| (t.provider, t.id.clone())).collect()
}

/// Запоминает жанры из тегов трека. Файл переписывается, только если в кэше этих жанров ещё не было.
fn remember_genres(cache: &mut GenreCache, track: &Track) {
    if track.genres.is_empty() {
        return;
    }
    // Копия без тегов: так `state` отвечает по самому кэшу, а не по тегам трека.
    let mut bare = track.clone();
    bare.genres.clear();
    let own = cache.genres_of(track);
    if !own.is_empty() && cache.genres_of(&bare) != own {
        cache.record(track, &own, now_secs());
    }
}

/// Возвращает в плеер то, что играло до закрытия, без запуска. Сначала очередь целиком (с порядком, позицией и режимами:
/// по ней можно листать вперёд и назад), а если её нет или она испорчена, последний трек из истории. Заодно включает
/// сохранение очереди на время работы. Возвращает текущий трек; `None`: восстанавливать нечего или звука нет.
fn restore_playback(engine: Option<&PlaybackEngine>, history: &History, store: QueueStore) -> Option<Track> {
    let engine = engine?;
    engine.set_queue_store(store.clone());
    if let Some(saved) = store.load()
        && let Some(current) = saved.current().cloned()
    {
        engine.restore_queue(saved);
        return Some(current);
    }
    restore_last_track(Some(engine), history)
}

/// Последний игравший трек (первый в истории) возвращается в плеер без запуска. `None`: истории или звука нет.
fn restore_last_track(engine: Option<&PlaybackEngine>, history: &History) -> Option<Track> {
    let (engine, last) = (engine?, history.items().first()?);
    engine.restore_track(last.clone());
    Some(last.clone())
}

/// Старые файлы появились до индекса `downloads.txt`: дополняем их метаданные данными,
/// которые уже сохранены в истории, лайках или плейлистах. Идентификатор и сервис всегда должны совпасть.
/// Делит список загрузок с временем файла на треки и таблицу времени. Время 0 (файловая система его не дала) в таблицу не идёт.
fn split_download_times(listed: Vec<(Track, u64)>) -> (Vec<Track>, std::collections::HashMap<(ProviderKind, String), u64>) {
    let times = listed.iter().filter(|(_, secs)| *secs > 0).map(|(track, secs)| ((track.provider, track.id.clone()), *secs)).collect();
    (listed.into_iter().map(|(track, _)| track).collect(), times)
}

fn restore_download_metadata(downloaded: &mut [Track], history: &History, likes: &Likes, playlists: &Playlists) {
    let mut known = history.items().to_vec();
    known.extend(likes.items().iter().cloned());
    for playlist in playlists.list() {
        known.extend(playlist.tracks.iter().cloned());
    }
    for track in downloaded.iter_mut() {
        let Some(saved) = known.iter().find(|saved| saved.provider == track.provider && saved.id == track.id) else { continue };
        if track.artists.is_empty() || track.duration_secs == 0 {
            *track = saved.clone();
        } else if track.cover_url.is_none() {
            track.cover_url = saved.cover_url.clone(); // скачан до появления обложек: берём адрес из истории, лайков или плейлиста
        }
    }
}

/// Ответ фоновых задач подписок.
enum SubscriptionsEvent {
    /// Первая часть сверки: подписки аккаунта (или почему их не получить).
    Fetched(Result<Vec<ArtistInfo>, String>),
    /// Своё отправлено в аккаунт: `remote` это список до отправки, `outcome` её итог.
    Pushed { remote: Vec<ArtistInfo>, outcome: PushOutcome },
    /// Одиночное переключение не удалось: откатить локально и сказать пользователю.
    ToggleFailed { artist: ArtistRef, message: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, provider: ProviderKind) -> Track {
        Track {
            id: id.to_string(),
            provider,
            title: id.to_string(),
            artists: vec![],
            duration_secs: 1,
            cover_url: None,
            ..Default::default()
        }
    }

    #[test]
    fn catalogs_without_tokens_only_register_deezer_for_playback() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let mut providers = Vec::new();
        let store = TokenStore::with_service("mcrate-test-empty-catalogs");
        let find = register_catalogs(&rt, UnifiedSearch::new(rt.handle().clone()), &mut providers, &store);
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].kind(), ProviderKind::Deezer);
        for kind in [ProviderKind::Yandex, ProviderKind::Vk] {
            assert!(find.statuses().any(|(k, status)| k == kind && matches!(status, mcrate_providers::SourceStatus::Unavailable(_))));
        }
    }

    #[test]
    fn playlist_download_skips_saved_local_and_repeated_tracks() {
        let song = |provider, id: &str| Track { provider, id: id.into(), ..Track::default() };
        let a = song(ProviderKind::SoundCloud, "1");
        let b = song(ProviderKind::YoutubeMusic, "1");
        let c = song(ProviderKind::SoundCloud, "2");
        let list = [a.clone(), b.clone(), song(ProviderKind::Local, "3"), b, c];
        let pending = pending_downloads(&list, &[a]);
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].provider, ProviderKind::YoutubeMusic);
        assert_eq!(pending[1].id, "2");
    }

    #[test]
    fn short_download_keeps_the_arrow_until_it_lands_then_fades() {
        let started_at = Instant::now();
        let visual = DownloadVisual { started_at, finished_at: Some(started_at + Duration::from_millis(80)) };
        assert!(!download_visual_expired(visual, started_at + DOWNLOAD_ICON_DROP));
        assert!(download_visual_expired(visual, started_at + DOWNLOAD_ICON_DROP + DOWNLOAD_ICON_FADE));
    }

    #[test]
    fn active_download_visual_does_not_expire() {
        let now = Instant::now();
        let visual = DownloadVisual { started_at: now, finished_at: None };
        assert!(!download_visual_expired(visual, now + Duration::from_secs(60)));
    }

    #[test]
    fn liked_keys_tell_services_apart() {
        let keys = liked_keys(&[track("1", ProviderKind::Local), track("2", ProviderKind::SoundCloud)]);
        assert!(keys.contains(&(ProviderKind::Local, "1".to_string())));
        assert!(keys.contains(&(ProviderKind::SoundCloud, "2".to_string())));
        assert!(!keys.contains(&(ProviderKind::SoundCloud, "1".to_string())), "тот же id другого сервиса это другой трек");
        assert_eq!(keys.len(), 2);
    }
}
