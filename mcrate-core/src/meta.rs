//! Дополнительные сведения о треке: кто автор (со ссылкой на сервис), из какого он альбома или плейлиста и какого жанра.
//! Они лежат в `Track` рядом с обычными полями и пишутся в файлы историй, лайков и плейлистов (см. `track_codec`).

use crate::ProviderKind;

/// Автор трека вместе с тем, где его искать. Нужен, чтобы по клику открыть экран автора, а не искать по имени.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRef {
    /// Имя так, как его показывает сервис.
    pub name: String,
    /// Сервис, на котором у автора есть страница. Для своих файлов это `Local`.
    pub provider: ProviderKind,
    /// Идентификатор автора внутри сервиса. `None`, если сервис его не отдал (теги своих файлов): тогда автора находят по имени.
    pub id: Option<String>,
}

impl ArtistRef {
    pub fn new(name: impl Into<String>, provider: ProviderKind, id: Option<String>) -> Self {
        Self { name: name.into(), provider, id }
    }
}

/// Чем является «контейнер» трека.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumKind {
    Album,
    Playlist,
}

impl AlbumKind {
    /// Короткое стабильное имя для сохранённых данных (не для показа пользователю).
    pub fn key(self) -> &'static str {
        match self {
            Self::Album => "album",
            Self::Playlist => "playlist",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Album, Self::Playlist].into_iter().find(|k| k.key() == key)
    }
}

/// Альбом или плейлист, из которого трек. У своих файлов `id` совпадает с названием альбома из тега.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumRef {
    pub provider: ProviderKind,
    pub id: String,
    pub title: String,
    pub kind: AlbumKind,
}

/// Страница автора на сервисе: то, что нужно для шапки экрана автора и для результатов поиска авторов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistInfo {
    pub provider: ProviderKind,
    /// Идентификатор автора внутри сервиса (его и принимают методы `MusicProvider::artist_*`).
    pub id: String,
    pub name: String,
    /// Адрес аватара (http/https); `None`, если у автора его нет.
    pub avatar_url: Option<String>,
    pub followers: Option<u64>,
    pub track_count: Option<u32>,
    /// Дополнительные сведения: есть не у каждого сервиса и не в каждом ответе (списки авторов их не несут).
    pub details: ArtistDetails,
}

/// Подробности об авторе для окна «Об исполнителе» и шапки правой панели. Всё необязательное: чего сервис не отдал,
/// того в интерфейсе просто нет.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistDetails {
    /// Сервис подтвердил профиль (галочка у имени).
    pub verified: bool,
    /// Описание «о себе», как его написал автор.
    pub description: Option<String>,
    /// Откуда автор, одной строкой («Frankfurt, DE»).
    pub location: Option<String>,
    /// Адрес широкой картинки профиля (http/https); `None`, если автор её не ставил.
    pub header_url: Option<String>,
    /// Ссылки автора на другие сайты (соцсети и т. п.).
    pub links: Vec<ArtistLink>,
}

/// Ссылка автора на внешний сайт.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistLink {
    /// Подпись: название сервиса или то, что указал автор.
    pub title: String,
    /// Адрес (всегда http/https).
    pub url: String,
}

impl ArtistInfo {
    /// Ссылка на этого автора, как её хранит трек.
    pub fn to_ref(&self) -> ArtistRef {
        ArtistRef::new(self.name.clone(), self.provider, Some(self.id.clone()))
    }
}

/// Плейлист или альбом в списке (без треков: их отдаёт `MusicProvider::playlist_tracks`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistInfo {
    pub provider: ProviderKind,
    pub id: String,
    pub title: String,
    pub kind: AlbumKind,
    pub track_count: u32,
    /// Обложка плейлиста; `None`, если сервис её не дал (тогда берут обложку первого трека).
    pub cover_url: Option<String>,
}

impl PlaylistInfo {
    /// Ссылка на этот плейлист, как её хранит трек.
    pub fn to_ref(&self) -> AlbumRef {
        AlbumRef { provider: self.provider, id: self.id.clone(), title: self.title.clone(), kind: self.kind }
    }
}

/// Страница трека или плейлиста на сервисе.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PageInfo {
    /// Ссылка, которой можно поделиться.
    pub url: Option<String>,
    pub cover_url: Option<String>,
    pub description: Option<String>,
}
