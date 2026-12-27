//! Deezer: публичный каталог и только предоставленные самим API фрагменты preview.

use async_trait::async_trait;
use mcrate_core::{MusicProvider, ProviderError, ProviderKind, ProviderResult, StreamSource, Track};
use serde_json::Value;

use super::{album, artist, client, cover, id, json, stream, text, tracks};

/// Публичные фрагменты длятся до 30 секунд; duration в API относится к полной записи.
const PREVIEW_SECS: u32 = 30;

pub struct DeezerProvider {
    client: reqwest::Client,
}

impl DeezerProvider {
    pub fn new() -> ProviderResult<Self> {
        Ok(Self { client: client()? })
    }
}

#[async_trait]
impl MusicProvider for DeezerProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Deezer
    }

    async fn search(&self, query: &str) -> ProviderResult<Vec<Track>> {
        let request = self.client.get("https://api.deezer.com/search/track").query(&[("q", query), ("limit", "30")]);
        let response = json(request).await?;
        tracks(&response["data"], track)
    }

    async fn get_stream(&self, track: &Track) -> ProviderResult<StreamSource> {
        if track.provider != self.kind() || track.id.parse::<u64>().is_err() {
            return Err(ProviderError::Unsupported);
        }
        let response = json(self.client.get(format!("https://api.deezer.com/track/{}", track.id))).await?;
        if id(&response["id"]).as_deref() != Some(&track.id) {
            return Err(ProviderError::Unsupported);
        }
        stream(&response["preview"])
    }

    async fn set_like(&self, _: &Track, _: bool) -> ProviderResult<()> {
        Err(ProviderError::Unsupported)
    }
}

fn track(item: &Value) -> Option<Track> {
    stream(&item["preview"]).ok()?;
    let provider = ProviderKind::Deezer;
    let artist = artist(&item["artist"], provider)?;
    let release = &item["album"];
    let cover_url = ["cover_big", "cover_medium", "cover"].iter().find_map(|key| cover(text(&release[key])?));
    Some(Track {
        provider,
        id: id(&item["id"])?,
        title: text(&item["title"])?.to_owned(),
        duration_secs: item["duration"].as_u64().unwrap_or(PREVIEW_SECS.into()).min(PREVIEW_SECS.into()) as u32,
        artists: vec![artist.name.clone()],
        artist_refs: vec![artist],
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
    fn only_public_previews_with_preview_duration() {
        let mut item = json!({"id": 123, "title": "Song", "duration": 210, "artist": {"name": "Band", "id": 42},
            "album": {"id": 3, "title": "Album", "cover_medium": "https://example.org/album.jpg"}});
        assert!(track(&item).is_none());
        item["preview"] = json!("https://example.org/preview.mp3");
        let t = track(&item).unwrap();
        assert_eq!((t.provider, t.id.as_str(), t.duration_secs), (ProviderKind::Deezer, "123", 30));
        assert_eq!(t.artist_refs[0].id.as_deref(), Some("42"));
        assert_eq!(t.album.unwrap().title, "Album");
        assert_eq!(t.cover_url.as_deref(), Some("https://example.org/album.jpg"));
    }
}
