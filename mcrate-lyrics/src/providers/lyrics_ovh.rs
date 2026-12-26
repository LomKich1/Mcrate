use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde::Deserialize;

use crate::{Lyrics, LyricsError, LyricsMatch, LyricsProvider, LyricsQuery, LyricsSource};

use super::matching::query_variants;

const BASE_URL: &str = "https://api.lyrics.ovh";

pub struct LyricsOvhProvider {
    client: Client,
}

impl LyricsOvhProvider {
    pub fn new() -> Result<Self, LyricsError> {
        let client = Client::builder()
            .user_agent(concat!("Mcrate/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        Ok(Self { client })
    }
}

#[derive(Deserialize)]
struct LyricsOvhResponse {
    lyrics: String,
}

#[async_trait]
impl LyricsProvider for LyricsOvhProvider {
    fn source(&self) -> LyricsSource { LyricsSource::LyricsOvh }

    async fn search(&self, _query: &LyricsQuery) -> Result<Vec<LyricsMatch>, LyricsError> {
        // The service's suggestion endpoint is based on Deezer catalog search and has a
        // different result model. Keep provider search empty until a stable typed contract exists.
        Ok(Vec::new())
    }

    async fn fetch(&self, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        if query.title.trim().is_empty() {
            return Ok(None);
        }
        for variant in query_variants(query) {
            // Lyrics.ovh has no candidate metadata to validate. Only query variants with a
            // credible artist, never the SoundCloud uploader fallback.
            if variant.artist.trim().is_empty() || variant.artist_is_uploader {
                continue;
            }
            let mut url = reqwest::Url::parse(BASE_URL)
                .map_err(|error| LyricsError::Parse(error.to_string()))?;
            url.path_segments_mut().map_err(|_| LyricsError::Parse("invalid base URL".into()))?
                .extend(["v1", variant.artist.trim(), variant.title.trim()]);

            let response = self.client.get(url).send().await
                .map_err(|error| LyricsError::Network(error.to_string()))?;
            if response.status() == StatusCode::NOT_FOUND {
                continue;
            }
            let status = response.status();
            if !status.is_success() {
                return Err(LyricsError::Http { status: status.as_u16(), message: response.text().await.unwrap_or_default() });
            }
            let payload = response.json::<LyricsOvhResponse>().await
                .map_err(|error| LyricsError::Parse(error.to_string()))?;
            let text = payload.lyrics.trim().to_owned();
            if text.is_empty() {
                continue;
            }
            return Ok(Some(Lyrics {
                source: LyricsSource::LyricsOvh,
                title: variant.title,
                artist: variant.artist,
                album: variant.album,
                duration_secs: variant.duration_secs,
                plain: Some(text),
                synced: None,
                instrumental: false,
                source_url: Some("https://lyrics.ovh".into()),
            }));
        }
        Ok(None)
    }
}
