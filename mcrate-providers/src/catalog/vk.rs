//! VK Музыка: методы audio доступны не каждому приложению. Отказ VK не обходим.

use async_trait::async_trait;
use mcrate_core::{MusicProvider, ProviderError, ProviderKind, ProviderResult, StreamSource, Track};
use serde_json::Value;

use super::{album, client, cover, id, json, stream, text, token, tracks};

pub struct VkMusicProvider {
    client: reqwest::Client,
    token: String,
}

impl VkMusicProvider {
    pub fn new(raw: &str) -> ProviderResult<Self> {
        Ok(Self { token: token(raw)?.to_owned(), client: client()? })
    }

    /// Токен идёт только в теле формы к API, не в строке запроса и не к серверу аудио.
    pub(super) fn request(&self, method: &str, param: (&str, &str)) -> reqwest::RequestBuilder {
        self.client.post(format!("https://api.vk.com/method/audio.{method}")).form(&[
            ("access_token", self.token.as_str()),
            ("v", "5.199"),
            param,
        ])
    }
}

#[async_trait]
impl MusicProvider for VkMusicProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Vk
    }

    async fn search(&self, query: &str) -> ProviderResult<Vec<Track>> {
        let response = json(self.request("search", ("q", query))).await?;
        tracks(&result(&response)?["items"], track)
    }

    async fn get_stream(&self, track: &Track) -> ProviderResult<StreamSource> {
        if track.provider != self.kind() || !valid_id(&track.id) {
            return Err(ProviderError::Unsupported);
        }
        let response = json(self.request("getById", ("audios", &track.id))).await?;
        audio(&response, &track.id)
    }

    async fn set_like(&self, _: &Track, _: bool) -> ProviderResult<()> {
        Err(ProviderError::Unsupported)
    }
}

pub(super) fn result(response: &Value) -> ProviderResult<&Value> {
    if let Some(error) = response.get("error") {
        return Err(match error["error_code"].as_u64() {
            Some(5 | 7 | 15 | 27 | 28) => ProviderError::NotAuthorized,
            Some(14) => ProviderError::BotCheck,
            Some(code) => ProviderError::UnexpectedResponse(format!("VK: код {code}")),
            None => ProviderError::UnexpectedResponse("ошибка VK".into()),
        });
    }
    response.get("response").ok_or_else(|| ProviderError::UnexpectedResponse("нет ответа VK".into()))
}

/// У разных владельцев может быть один номер записи. У группы owner_id отрицательный.
pub(super) fn audio_id(item: &Value) -> Option<String> {
    Some(format!("{}_{}", item["owner_id"].as_i64()?, id(&item["id"])?))
}

pub(super) fn valid_id(value: &str) -> bool {
    value.split_once('_').is_some_and(|(owner, id)| owner.parse::<i64>().is_ok() && id.parse::<u64>().is_ok())
}

fn audio(response: &Value, expected: &str) -> ProviderResult<StreamSource> {
    let result = result(response)?;
    let items = result.get("items").unwrap_or(result);
    let item = &items[0];
    if audio_id(item).as_deref() != Some(expected) || item["is_restricted"] == true {
        return Err(ProviderError::Unsupported);
    }
    stream(&item["url"])
}

fn track(item: &Value) -> Option<Track> {
    let provider = ProviderKind::Vk;
    let release = &item["album"];
    let cover_url = ["photo_600", "photo_300", "photo_135"].iter().find_map(|key| cover(text(&release["thumb"][key])?));
    Some(Track {
        provider,
        id: audio_id(item)?,
        title: text(&item["title"])?.to_owned(),
        duration_secs: item["duration"].as_u64().unwrap_or_default().try_into().ok()?,
        artists: vec![text(&item["artist"])?.to_owned()],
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
    fn audio_id_includes_owner_and_only_exact_match_can_play() {
        let item = json!({"owner_id":-2,"id":9,"artist":"А","title":"Б","duration":128,"url":"https://example.org/list.m3u8?x=1"});
        let t = track(&item).unwrap();
        assert_eq!((t.provider, t.id.as_str()), (ProviderKind::Vk, "-2_9"));
        assert!(valid_id(&t.id));
        assert!(!valid_id("-2_9,1_2"));
        let response = json!({"response":[item]});
        assert!(matches!(audio(&response, &t.id), Ok(StreamSource::HlsPlaylist(_))));
        assert!(audio(&response, "2_9").is_err());
        assert!(audio(&json!({"response":[{"owner_id":-2,"id":9,"url":""}]}), &t.id).is_err());
    }

    #[test]
    fn api_errors_never_echo_response_body() {
        let response = json!({"error":{"error_code":15,"error_msg":"fake-secret"}});
        assert!(matches!(result(&response), Err(ProviderError::NotAuthorized)));
        let response = json!({"error":{"error_code":999,"error_msg":"fake-secret"}});
        assert!(!result(&response).unwrap_err().to_string().contains("fake-secret"));
    }
}
