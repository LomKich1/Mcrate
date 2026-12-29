//! mcrate-net: всё, что ходит в сеть и не привязано к одному сервису:
//! общий HTTP-клиент и скачивание звука (прямые ссылки и HLS, в том числе
//! с шифрованием AES-128 и кусками в MPEG-TS).
//! Этим пользуются и провайдеры (mcrate-providers), и движок воспроизведения (mcrate-audio).

pub mod cenc; // разбор CENC-метаданных (schm) и AES-CTR дешифровка сэмплов
pub mod drm; // типы DRM и строгая проверка scheme_type из MP4
#[cfg(not(target_os = "android"))]
pub mod widevine; // загрузка и инициализация Widevine CDM (widevinecdm.dll)
pub mod http;
pub mod read_retry;
pub mod progress; // состояние идущей загрузки (играть, пока качается)
pub mod stream;
pub mod ts; // разбор MPEG-TS (звук внутри HLS-кусков)

pub use progress::{Available, DownloadProgress};
pub use stream::StreamDownloader; // чтобы писать mcrate_net::StreamDownloader
