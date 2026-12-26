//! mcrate-providers: реализации MusicProvider для конкретных сервисов и объединённый поиск по ним.

pub mod album; // страница альбома или плейлиста: треки в фоне
pub mod artist; // страница автора: сведения, популярное, треки и альбомы в фоне
pub mod artist_info; // сведения об одном авторе без страницы (правая панель)
pub mod avatar; // аватарка профиля: выбор файла, обрезка до квадрата, сохранение
pub mod avatars; // фото авторов для списков
pub mod discovery;
pub mod wallpaper; // своя картинка фона: поворот, цвет, кадр
pub mod lookup; // ссылка, картинка и описание страницы на сервисе // сбор тегов и кандидатов для рекомендаций
pub mod covers; // картинки обложек: из сети и из файлов
pub mod local;
pub mod search;
pub mod soundcloud;
pub mod youtube_music; // YouTube Music: поиск и звук (неофициальный InnerTube, без входа в аккаунт)
mod ytdlp_clients; // какой клиент YouTube сработал у yt-dlp на этом компьютере
mod ytdlp_install; // скачивание и обновление yt-dlp в папку приложения

pub use album::{AlbumPage, AlbumPages, known_album_tracks};
pub use artist::{ArtistPage, ArtistPages, Part, Problem};
pub use artist_info::ArtistInfoLoader;
pub use discovery::{Discovery, DiscoveryPlan, DiscoveryResult};
pub use avatars::AvatarLoader;
pub use lookup::{Page, PageLookup};
pub use covers::{CoverImage, CoverSize, CoverStore, cover_key};
pub use local::LocalProvider; // чтобы писать mcrate_providers::LocalProvider
pub use mcrate_net::StreamDownloader;
pub use search::{SearchScope, SourceStatus, UnifiedSearch};
pub use soundcloud::{SoundCloudProvider, StreamFormat}; // загрузчик переехал в mcrate-net; старый путь продолжает работать
pub use youtube_music::YoutubeMusicProvider;
