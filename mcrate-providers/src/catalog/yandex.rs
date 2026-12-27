//! Яндекс Музыка: неофициальный HTTP API, доступ зависит от OAuth-токена, региона и подписки.

use async_trait::async_trait;
use mcrate_core::{MusicProvider, ProviderError, ProviderKind, ProviderResult, StreamSource, Track};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use serde_json::Value;

use super::{album, artist, client, cover, id, json, stream, text, token, tracks};

pub struct YandexMusicProvider {
    client: reqwest::Client,
    authorization: HeaderValue,
}

impl YandexMusicProvider {
    /// Сюда передаётся сам токен, без префикса OAuth.
    pub fn new(raw: &str) -> ProviderResult<Self> {
        let mut authorization = HeaderValue::from_str(&format!("OAuth {}", token(raw)?)).map_err(|_| ProviderError::NotAuthorized)?;
        authorization.set_sensitive(true);
        Ok(Self { client: client()?, authorization })
    }

    /// Плейлист может содержать только идентификаторы вместо полных карточек треков.
    pub(super) fn track_batch(&self, ids: &[String]) -> reqwest::RequestBuilder {
        let fields: Vec<_> = ids.iter().map(|id| ("track-ids", id)).collect();
        self.client.post("https://api.music.yandex.net/tracks").header(AUTHORIZATION, self.authorization.clone()).form(&fields)
    }

    pub(super) fn request(&self, path: &str) -> reqwest::RequestBuilder {
        self.client.get(format!("https://api.music.yandex.net/{path}")).header(AUTHORIZATION, self.authorization.clone())
    }
}

#[async_trait]
impl MusicProvider for YandexMusicProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Yandex
    }

    async fn search(&self, query: &str) -> ProviderResult<Vec<Track>> {
        let request = self.request("search").query(&[("text", query), ("type", "track"), ("page", "0")]);
        search_tracks(&json(request).await?)
    }

    async fn get_stream(&self, track: &Track) -> ProviderResult<StreamSource> {
        if track.provider != self.kind() || track.id.parse::<u64>().is_err() {
            return Err(ProviderError::Unsupported);
        }
        let response = json(self.request(&format!("tracks/{}/download-info", track.id))).await?;
        direct_stream(&response)
    }

    async fn set_like(&self, _: &Track, _: bool) -> ProviderResult<()> {
        Err(ProviderError::Unsupported)
    }
}

fn search_tracks(response: &Value) -> ProviderResult<Vec<Track>> {
    let found = &response["result"]["tracks"];
    if found["total"] == 0 {
        return Ok(Vec::new());
    }
    tracks(&found["results"], track)
}

/// Обычный downloadInfoUrl ведёт к служебным данным, а не к аудио. Не вычисляем подписи и не открываем такие ссылки.
fn direct_stream(response: &Value) -> ProviderResult<StreamSource> {
    response["result"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["direct"] == true && item["codec"] == "mp3" && item["preview"] != true)
        .find_map(|item| stream(&item["downloadInfoUrl"]).ok())
        .ok_or(ProviderError::Unsupported)
}

fn track(item: &Value) -> Option<Track> {
    let provider = ProviderKind::Yandex;
    let artist_refs: Vec<_> = item["artists"].as_array()?.iter().filter_map(|a| artist(a, provider)).collect();
    if artist_refs.is_empty() || item["available"] == false {
        return None;
    }
    let release = &item["albums"][0];
    let cover_url = text(&item["coverUri"]).or_else(|| text(&release["coverUri"])).and_then(|uri| {
        let uri = uri.trim_start_matches("https://").replace("%%", "400x400");
        cover(&format!("https://{uri}"))
    });
    Some(Track {
        provider,
        id: id(&item["id"])?,
        title: text(&item["title"])?.to_owned(),
        duration_secs: (item["durationMs"].as_u64().unwrap_or_default() / 1000).try_into().ok()?,
        artists: artist_refs.iter().map(|a| a.name.clone()).collect(),
        artist_refs,
        album: album(release, provider),
        cover_url,
        ..Track::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_preserves_artists_album_and_converts_duration() {
        let response = json!({"result":{"tracks":{"results":[{"id":"12","title":"Трек","durationMs":219500,
            "artists":[{"id":3,"name":"А"},{"name":"Б"}],"albums":[{"id":9,"title":"Альбом","coverUri":"example.org/c/%%"}]}]}}});
        let t = search_tracks(&response).unwrap().pop().unwrap();
        assert_eq!((t.provider, t.id.as_str(), t.duration_secs), (ProviderKind::Yandex, "12", 219));
        assert_eq!(t.artists, ["А", "Б"]);
        assert_eq!(t.album.unwrap().id, "9");
        assert_eq!(t.cover_url.as_deref(), Some("https://example.org/c/400x400"));
        assert!(search_tracks(&json!({"result":{"tracks":{"total":0}}})).unwrap().is_empty());
        assert!(search_tracks(&json!({"error":{}})).is_err());
    }

    #[test]
    fn only_direct_unprotected_mp3_is_audio() {
        let mut response = json!({"result":[{"codec":"mp3","downloadInfoUrl":"https://example.org/item"}]});
        assert!(direct_stream(&response).is_err());
        response["result"][0]["direct"] = json!(true);
        assert!(matches!(direct_stream(&response), Ok(StreamSource::DirectUrl(_))));
        response["result"][0]["codec"] = json!("aac-mp4");
        assert!(direct_stream(&response).is_err());
    }
}
