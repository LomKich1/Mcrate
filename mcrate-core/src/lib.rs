//! mcrate-core: общие типы и интерфейс музыкальных сервисов.
//! (`//!` это комментарий-документация для всего файла)

use async_trait::async_trait; // макрос, который разрешает async fn в трейте
use std::path::PathBuf;
use thiserror::Error; // макрос для удобного описания ошибок // PathBuf = путь к файлу (владеющий, как String для текста)
mod added_log; // когда трек добавлен в коллекцию (дата лайка)
pub mod artist_page; // какие известные приложению треки принадлежат автору (свои файлы, сервис без ответа)
pub mod drops;
pub mod downloads; // метаданные скачанных онлайн-треков
pub mod filters; // теги-фильтры коллекций (жанр, сервис, источник)
pub mod genres; // кэш жанров треков и состояние «жанр неизвестен»
pub mod history; // история прослушивания на диске
pub mod home_feed; // лента главной: микс, подборки по тегам, любимые авторы
pub mod track_query;
pub mod import; // импорт списков треков из файлов (m3u, csv) в коллекции
pub mod likes; // понравившиеся треки на диске
pub mod likes_sync; // сверка понравившихся с аккаунтом сервиса
pub mod loudness; // потоковый замер EBU R128 и усиление нормализации
pub mod meta; // автор, альбом и жанр трека
pub mod paths; // где лежат файлы приложения
pub mod playlists; // плейлисты на диске
pub mod playlists_sync; // получение плейлистов аккаунта сервиса для сверки
pub mod tags; // теги треков и профиль вкуса
pub mod sync_schedule; // когда повторять сверки с аккаунтами
pub mod profile; // никнейм и дата создания профиля владельца
pub mod queue;
pub mod queue_persist;
pub mod queue_store; // очередь воспроизведения на диске
pub mod quick_pick; // подборка «Быстрый выбор» по истории, лайкам и подпискам
pub mod reset; // полный сброс: стирание всех локальных данных приложения
pub mod secrets; // секреты (токены) в хранилище системы
pub mod subscriptions; // подписки на авторов
mod track_codec; // запись трека строкой и атомарная запись файла (общее для history/likes/playlists)
pub use artist_page::{known_tracks_by, same_artist_name, track_is_by};
pub use downloads::Downloads;
pub use filters::{FilterContext, SourceKind, Tag, TagGroup, TagInfo, TagSelection, available_tags, filter_tracks};
pub use genres::{GenreCache, GenreState};
pub use history::{HISTORY_MAX, History, PlayStats};
pub use home_feed::{FeedArtist, FeedSources, HomeFeed, Mix, build_feed, taste_profile};
pub use tags::{TagCache, TasteProfile};
pub use likes::Likes;
pub use likes_sync::{LikesPushOutcome, LikesSyncPlan};
pub use meta::{PageInfo, AlbumKind, AlbumRef, ArtistDetails, ArtistInfo, ArtistLink, ArtistRef, PlaylistInfo};
pub use playlists::{Playlist, Playlists, PlaylistsSyncReport, RemoteLink, RemotePlaylist};
pub use profile::{NICKNAME_MAX_CHARS, Profile};
pub use queue::{PlayQueue, QueueSnapshot, RepeatMode};
pub use queue_store::{QueueStore, SavedQueue};
pub use quick_pick::quick_pick;
pub use subscriptions::{PushOutcome, Scope, Subscription, Subscriptions, SyncPlan};

/// Какой это сервис.
/// `derive` автоматически даёт типу набор способностей:
/// Debug = можно печатать для отладки, Clone/Copy = можно копировать,
/// PartialEq/Eq = можно сравнивать через ==, Hash = можно использовать как ключ в HashMap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    Yandex,
    Vk,
    SoundCloud,
    Spotify,
    YoutubeMusic,
    Local,
    Deezer,
}

impl ProviderKind {
    /// Все сервисы (в том числе свои файлы).
    pub const ALL: [ProviderKind; 7] =
        [Self::Yandex, Self::Vk, Self::SoundCloud, Self::Spotify, Self::YoutubeMusic, Self::Local, Self::Deezer];

    /// Короткое стабильное имя сервиса для имён файлов и сохранённых данных (не для показа пользователю).
    pub fn key(self) -> &'static str {
        match self {
            Self::Yandex => "yandex",
            Self::Vk => "vk",
            Self::SoundCloud => "soundcloud",
            Self::Spotify => "spotify",
            Self::YoutubeMusic => "youtube-music",
            Self::Local => "local",
            Self::Deezer => "deezer",
        }
    }

    /// Обратно: сервис по короткому имени (`None`, если такого нет).
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }
}

/// Один трек. `pub` значит «виден из других крейтов».
#[derive(Debug, Clone)]
pub struct Track {
    pub id: String,             // id трека внутри сервиса
    pub provider: ProviderKind, // откуда трек
    pub title: String,
    pub artists: Vec<String>, // Vec = список (динамический массив)
    /// SoundCloud sometimes fills `artists` with the uploader username when artist metadata is absent.
    pub artist_is_uploader: bool,
    pub duration_secs: u32,   // длительность в секундах, u32 = целое без знака
    /// Адрес картинки обложки (http/https) у онлайн-треков; `None`, если сервис её не дал.
    /// У своих файлов всегда `None`: их обложка лежит внутри файла (или рядом с ним), см. `mcrate_providers::covers`.
    pub cover_url: Option<String>,
    /// Авторы со ссылкой на сервис (для перехода на экран автора). Параллельны `artists` не обязаны быть: сервис может дать
    /// одну строку «А, Б» и один id загрузившего. Пусто, если сервис ничего не дал.
    pub artist_refs: Vec<ArtistRef>,
    /// Альбом или плейлист трека; `None`, если неизвестен.
    pub album: Option<AlbumRef>,
    /// Жанры (теги файла или поле сервиса). Пусто, если неизвестны.
    pub genres: Vec<String>,
    /// Кто сделал трек (композитор, издатель): для блока «Сведения». Пусто, если сервис ничего не дал.
    pub credits: TrackCredits,
}

/// Участники и права на трек, как их указал сервис. Всё необязательное: у большинства загрузок этого нет.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackCredits {
    /// Композитор и автор текста одной строкой (сервис не делит их по ролям).
    pub writers: Option<String>,
    /// Издатель или лейбл.
    pub publisher: Option<String>,
}

impl TrackCredits {
    /// Нет ни одной записи: блоку «Сведения» нечего добавить к исполнителю.
    pub fn is_empty(&self) -> bool {
        self.writers.is_none() && self.publisher.is_none()
    }
}

impl Default for Track {
    /// Пустой трек своего файла. Нужен только для записи `Track { поля, ..Default::default() }`: не настоящий трек (id пуст).
    fn default() -> Self {
        Self {
            id: String::new(),
            provider: ProviderKind::Local,
            title: String::new(),
            artists: Vec::new(),
            artist_is_uploader: false,
            duration_secs: 0,
            cover_url: None,
            artist_refs: Vec::new(),
            album: None,
            genres: Vec::new(),
            credits: TrackCredits::default(),
        }
    }
}

/// Откуда брать звук. У сервисов это отличается:
/// Yandex отдаёт подписанную ссылку на файл, VK отдаёт HLS (нарезанный на куски поток).
#[derive(Debug, Clone)]
pub enum StreamSource {
    DirectUrl(String),   // прямая ссылка на аудиофайл
    HlsPlaylist(String), // ссылка на HLS-плейлист (.m3u8)
    LocalFile(PathBuf),  // локальный файл, играем прямо с диска
    /// Widevine-защищённый CENC-поток: playlist URL + init data (PSSH) для CDM.
    /// license_token опционален (если есть — добавляется к URL запроса).
    DrmCenc {
        playlist_url: String,
        init_data: Vec<u8>,
        license_token: Option<String>,
    },
}

/// Какая DRM-система защищает поток, если у трека нет обычного (незашифрованного) варианта.
/// `Display` сразу даёт текст для пользователя (через `ProviderError::Drm`), поэтому формулировки
/// для Widevine и FairPlay разные: для Widevine путь когда-нибудь появится (официальный CDM),
/// для FairPlay на Windows — нет, и это стоит сказать прямо, а не одинаковым «DRM не поддерживается».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrmKind {
    /// CENC/Widevine. Технически решаемо официальным CDM, которого в проекте сегодня нет.
    Widevine,
    /// Apple FairPlay. На Windows для него нет официального CDM — это не «пока нет», а насовсем.
    FairPlay,
}

impl std::fmt::Display for DrmKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DrmKind::Widevine => write!(f, "трек защищён DRM (Widevine) и сейчас не может быть воспроизведён"),
            DrmKind::FairPlay => write!(f, "DRM (FairPlay) на Windows не поддерживается"),
        }
    }
}

/// Ошибки провайдеров. `#[error("...")]` задаёт текст ошибки.
#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("сервис не подключён или токен недействителен")]
    NotAuthorized,
    /// Антибот сервиса требует капчу. Повторять запрос бесполезно; ответ сервиса сюда не кладём: в нём адрес с параметрами.
    #[error("сервис требует проверку «вы не робот» и не принял запрос; сделайте это действие на сайте")]
    BotCheck,
    #[error("ошибка сети: {0}")] // {0} подставит строку из скобок ниже
    Network(String),
    #[error("неожиданный ответ сервиса (возможно, API изменился): {0}")]
    UnexpectedResponse(String),
    #[error("этот сервис так не умеет")]
    Unsupported,
    #[error("ошибка с локальным файлом: {0}")]
    LocalFile(String),
    /// У трека нет обычного варианта потока, только DRM. Текст сообщения зависит от системы (см. `DrmKind`).
    #[error("{0}")]
    Drm(DrmKind),
}

/// Сокращение: вместо Result<T, ProviderError> пишем ProviderResult<T>.
/// Result = «либо успех со значением T, либо ошибка».
pub type ProviderResult<T> = Result<T, ProviderError>;

/// Интерфейс, который должен реализовать каждый сервис (Yandex, VK и т.д.).
/// Аналогия из UE5: Blueprint Interface.
/// `Send + Sync` значит «безопасно использовать из разных потоков».
#[async_trait]
pub trait MusicProvider: Send + Sync {
    /// Какой это сервис.
    fn kind(&self) -> ProviderKind;

    /// Поиск треков по строке. `&self` = «читаем объект, не меняя»; `&str` = ссылка на строку.
    async fn search(&self, query: &str) -> ProviderResult<Vec<Track>>;

    /// Получить источник звука для трека.
    async fn get_stream(&self, track: &Track) -> ProviderResult<StreamSource>;

    /// Поставить или снять лайк.
    async fn set_like(&self, track: &Track, liked: bool) -> ProviderResult<()>;

    /// Все лайки аккаунта на сервисе, самый свежий первым. Без входа `NotAuthorized`. Список обязан быть полным:
    /// по нему сверка решает, что лайк снят на сайте, поэтому обрезанный ответ сервис должен отдавать ошибкой.
    async fn liked_tracks(&self) -> ProviderResult<Vec<Track>> {
        Err(ProviderError::Unsupported)
    }

    // Авторы, плейлисты и похожие треки. Не каждый сервис это умеет: по умолчанию `Unsupported`,
    // чтобы существующие провайдеры не пришлось менять. Кто умеет, переопределяет нужные методы.

    /// Поиск авторов по строке.
    async fn search_artists(&self, _query: &str) -> ProviderResult<Vec<ArtistInfo>> {
        Err(ProviderError::Unsupported)
    }

    /// Страница автора по его id.
    async fn artist(&self, _artist_id: &str) -> ProviderResult<ArtistInfo> {
        Err(ProviderError::Unsupported)
    }

    /// Плейлисты и альбомы автора.
    async fn artist_playlists(&self, _artist_id: &str) -> ProviderResult<Vec<PlaylistInfo>> {
        Err(ProviderError::Unsupported)
    }

    /// Лучшие (самые популярные) треки автора.
    async fn artist_top_tracks(&self, _artist_id: &str) -> ProviderResult<Vec<Track>> {
        Err(ProviderError::Unsupported)
    }

    /// Все треки автора от самого нового к самому старому (у больших каталогов сервис может отдать не всё: см. реализацию).
    async fn artist_tracks(&self, _artist_id: &str) -> ProviderResult<Vec<Track>> {
        Err(ProviderError::Unsupported)
    }

    /// Треки плейлиста или альбома по id в порядке плейлиста.
    async fn playlist_tracks(&self, _playlist_id: &str) -> ProviderResult<Vec<Track>> {
        Err(ProviderError::Unsupported)
    }

    /// Все плейлисты аккаунта пользователя на сервисе (без альбомов). Без входа `NotAuthorized`. Как и `liked_tracks`,
    /// список обязан быть полным: по нему сверка решает, что плейлист удалён на сервисе.
    async fn my_playlists(&self) -> ProviderResult<Vec<PlaylistInfo>> {
        Err(ProviderError::Unsupported)
    }

    /// Свежие теги треков этого сервиса. В ответе только те треки, про которые сервис ответил (пустой список = тегов нет).
    async fn track_tags(&self, _tracks: &[Track]) -> ProviderResult<Vec<(Track, Vec<String>)>> {
        Err(ProviderError::Unsupported)
    }

    /// Страница плейлиста (`playlist`) или трека: ссылка, картинка, описание.
    async fn page_info(&self, _playlist: bool, _id: &str) -> ProviderResult<PageInfo> {
        Err(ProviderError::Unsupported)
    }

    /// Треки с данным тегом или жанром.
    async fn tracks_by_tag(&self, _tag: &str) -> ProviderResult<Vec<Track>> {
        Err(ProviderError::Unsupported)
    }

    /// Треки, похожие на данный.
    async fn similar_tracks(&self, _track: &Track) -> ProviderResult<Vec<Track>> {
        Err(ProviderError::Unsupported)
    }

    /// Авторы, на которых подписан аккаунт пользователя на сервисе. Без входа `NotAuthorized`.
    async fn followings(&self) -> ProviderResult<Vec<ArtistInfo>> {
        Err(ProviderError::Unsupported)
    }

    /// Подписаться на автора (`follow == true`) или отписаться на сервисе. Без входа `NotAuthorized`.
    async fn set_follow(&self, _artist_id: &str, _follow: bool) -> ProviderResult<()> {
        Err(ProviderError::Unsupported)
    }
}

/// Общее для тестов ядра.
#[cfg(test)]
pub(crate) mod testutil {
    /// Свой крошечный исполнитель: ядро не зависит от tokio, а тестовые провайдеры отвечают сразу.
    pub(crate) fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
        use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
        fn noop(_: *const ()) {}
        fn clone(_: *const ()) -> RawWaker {
            RawWaker::new(std::ptr::null(), &VTABLE)
        }
        static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
        let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
        let mut cx = Context::from_waker(&waker);
        let mut f = std::pin::pin!(f);
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::block_on;
    use super::*;

    /// Провайдер, который умеет только обязательное: проверяем, что новые методы по умолчанию честно отвечают «не умею».
    struct Minimal;

    #[async_trait]
    impl MusicProvider for Minimal {
        fn kind(&self) -> ProviderKind {
            ProviderKind::Local
        }
        async fn search(&self, _: &str) -> ProviderResult<Vec<Track>> {
            Ok(Vec::new())
        }
        async fn get_stream(&self, _: &Track) -> ProviderResult<StreamSource> {
            Err(ProviderError::Unsupported)
        }
        async fn set_like(&self, _: &Track, _: bool) -> ProviderResult<()> {
            Err(ProviderError::Unsupported)
        }
    }

    #[test]
    fn new_provider_methods_default_to_unsupported() {
        let p = Minimal;
        let t = Track::default();
        assert!(matches!(block_on(p.search_artists("x")), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.artist("1")), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.artist_playlists("1")), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.artist_top_tracks("1")), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.artist_tracks("1")), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.playlist_tracks("1")), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.my_playlists()), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.similar_tracks(&t)), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.followings()), Err(ProviderError::Unsupported)));
        assert!(matches!(block_on(p.set_follow("1", true)), Err(ProviderError::Unsupported)));
    }
}