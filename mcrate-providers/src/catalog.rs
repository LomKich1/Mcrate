//! Поиск по каталогам. В Track попадают только метаданные; временные ссылки на звук запрашиваем перед запуском.

mod deezer;
pub mod import;
mod vk;
mod yandex;

pub use deezer::DeezerProvider;
pub use vk::VkMusicProvider;
pub use yandex::YandexMusicProvider;

use std::time::Duration;

use mcrate_core::{AlbumKind, AlbumRef, ArtistRef, ProviderError, ProviderKind, ProviderResult, StreamSource, Track};
use reqwest::{Client, RequestBuilder, Url};
use serde_json::Value;

/// Редирект 307/308 повторяет POST вместе с токеном VK. Запросы к API не должны следовать за ним даже на HTTPS.
fn client() -> ProviderResult<Client> {
    mcrate_net::http::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .user_agent(concat!("Mcrate/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(mcrate_net::http::net_err)
}

fn token(value: &str) -> ProviderResult<&str> {
    let value = value.trim();
    if value.is_empty() || !value.bytes().all(|c| c.is_ascii_graphic()) {
        return Err(ProviderError::NotAuthorized);
    }
    Ok(value)
}

/// Не пересылаем пользователю тело ответа: в том числе в ошибках VK бывают параметры запроса.
async fn json(request: RequestBuilder) -> ProviderResult<Value> {
    let response = request.send().await.map_err(mcrate_net::http::net_err)?;
    let status = response.status();
    if matches!(status.as_u16(), 401 | 403) {
        return Err(ProviderError::NotAuthorized);
    }
    if !status.is_success() {
        return Err(ProviderError::Network(format!("HTTP {}", status.as_u16())));
    }
    let bytes = response.bytes().await.map_err(mcrate_net::http::net_err)?;
    serde_json::from_slice(&bytes).map_err(|_| ProviderError::UnexpectedResponse("ожидался JSON".into()))
}

fn tracks(items: &Value, parse: fn(&Value) -> Option<Track>) -> ProviderResult<Vec<Track>> {
    let items = items.as_array().ok_or_else(|| ProviderError::UnexpectedResponse("нет списка треков".into()))?;
    Ok(items.iter().filter_map(parse).collect())
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// В разных ответах один и тот же id бывает числом и строкой.
fn id(value: &Value) -> Option<String> {
    let number = value.as_u64().or_else(|| text(value)?.parse().ok())?;
    (number != 0).then(|| number.to_string())
}

fn artist(value: &Value, provider: ProviderKind) -> Option<ArtistRef> {
    Some(ArtistRef::new(text(&value["name"])?, provider, id(&value["id"])))
}

fn album(value: &Value, provider: ProviderKind) -> Option<AlbumRef> {
    Some(AlbumRef { provider, id: id(&value["id"])?, title: text(&value["title"])?.to_owned(), kind: AlbumKind::Album })
}

fn https(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https" && url.username().is_empty() && url.password().is_none()).then_some(url)
}

/// Обложка сохраняется в истории. Не записываем туда подписанные адреса.
fn cover(raw: &str) -> Option<String> {
    let url = https(raw)?;
    (url.query().is_none() && url.fragment().is_none()).then(|| url.into())
}

fn stream(raw: &Value) -> ProviderResult<StreamSource> {
    let url = text(raw).and_then(https).ok_or(ProviderError::Unsupported)?;
    if url.path().ends_with(".m3u8") { Ok(StreamSource::HlsPlaylist(url.into())) } else { Ok(StreamSource::DirectUrl(url.into())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_rejects_sensitive_or_non_https_urls() {
        assert!(cover("https://example.org/img?key=fake").is_none());
        assert!(cover("https://fake@example.org/img").is_none());
        assert!(cover("file:///img").is_none());
    }

    #[test]
    fn missing_or_malformed_auth_does_not_start_providers() {
        for raw in ["", "  ", "fake\r\nheader"] {
            assert!(matches!(VkMusicProvider::new(raw), Err(ProviderError::NotAuthorized)));
            assert!(matches!(YandexMusicProvider::new(raw), Err(ProviderError::NotAuthorized)));
        }
    }
}
