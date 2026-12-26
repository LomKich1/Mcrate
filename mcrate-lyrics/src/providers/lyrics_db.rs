use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde_json::Value;

use crate::{Lyrics, LyricsError, LyricsMatch, LyricsProvider, LyricsQuery, LyricsSource};

use super::matching::{query_variants, strip_lrc_timestamps};

const BASE_URL: &str = "https://lyricsdb.kollod.dev";
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

/// Public LyricsDB resolver. It aggregates several upstream lyrics catalogues and
/// exposes a single fuzzy lookup endpoint. No API key is required.
pub struct LyricsDbProvider {
    client: Client,
}

impl LyricsDbProvider {
    pub fn new() -> Result<Self, LyricsError> {
        let client = Client::builder()
            .user_agent(concat!("Mcrate/", env!("CARGO_PKG_VERSION"), " (lyrics client)"))
            .timeout(std::time::Duration::from_secs(22))
            .connect_timeout(std::time::Duration::from_secs(7))
            .build()
            .map_err(|error| LyricsError::Network(format!("LyricsDB client: {error}")))?;
        Ok(Self { client })
    }

    async fn fetch_variant(&self, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        let mut url = reqwest::Url::parse(&format!("{BASE_URL}/api/lyrics/fuzzy"))
            .map_err(|error| LyricsError::Parse(format!("LyricsDB URL: {error}")))?;
        {
            let mut params = url.query_pairs_mut();
            params.append_pair("title", query.title.trim());
            params.append_pair("artist", query.artist.trim());
            if let Some(album) = query.album.as_deref().filter(|value| !value.trim().is_empty()) {
                params.append_pair("album", album.trim());
            }
            if let Some(duration) = query.duration_secs.filter(|value| *value > 0) {
                params.append_pair("duration", &duration.to_string());
            }
            params.append_pair("format", "lrc");
        }

        let response = self.client.get(url.clone()).send().await.map_err(|error| {
            LyricsError::Network(format!("LyricsDB request to {} failed: {error}", url))
        })?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .map(|value| format!("; Retry-After: {value}"))
                .unwrap_or_default();
            let body = response.text().await.unwrap_or_default();
            return Err(LyricsError::Http {
                status: status.as_u16(),
                message: format!("LyricsDB {}{retry_after}: {}", url, body.chars().take(240).collect::<String>()),
            });
        }

        if response.content_length().is_some_and(|size| size > MAX_RESPONSE_BYTES as u64) {
            return Err(LyricsError::Parse("LyricsDB response exceeds 2 MiB".into()));
        }
        let body = response.text().await.map_err(|error| {
            LyricsError::Network(format!("failed reading LyricsDB response from {}: {error}", url))
        })?;
        if body.len() > MAX_RESPONSE_BYTES {
            return Err(LyricsError::Parse("LyricsDB response exceeds 2 MiB".into()));
        }

        let content = if body.trim_start().starts_with('{') {
            let payload: Value = serde_json::from_str(&body)
                .map_err(|error| LyricsError::Parse(format!("LyricsDB JSON: {error}")))?;
            payload
                .get("lyrics")
                .or_else(|| payload.get("lrc"))
                .or_else(|| payload.get("lyric"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        } else {
            body
        };
        let synced = content.trim().to_owned();
        if synced.is_empty() {
            return Ok(None);
        }

        let plain = strip_lrc_timestamps(&synced);
        Ok(Some(Lyrics {
            source: LyricsSource::LyricsDb,
            title: query.title.clone(),
            artist: query.artist.clone(),
            album: query.album.clone(),
            duration_secs: query.duration_secs,
            plain: (!plain.is_empty()).then_some(plain),
            synced: Some(synced),
            instrumental: false,
            source_url: Some(BASE_URL.to_owned()),
        }))
    }
}

#[async_trait]
impl LyricsProvider for LyricsDbProvider {
    fn source(&self) -> LyricsSource {
        LyricsSource::LyricsDb
    }

    async fn search(&self, query: &LyricsQuery) -> Result<Vec<LyricsMatch>, LyricsError> {
        let result = self.fetch(query).await?;
        Ok(result
            .map(|lyrics| LyricsMatch {
                source: LyricsSource::LyricsDb,
                provider_id: None,
                title: lyrics.title,
                artist: lyrics.artist,
                album: lyrics.album,
                duration_secs: lyrics.duration_secs,
                instrumental: lyrics.instrumental,
            })
            .into_iter()
            .collect())
    }

    async fn fetch(&self, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        if query.title.trim().is_empty() {
            return Ok(None);
        }

        for variant in query_variants(query) {
            // LyricsDB's fuzzy endpoint does not expose a reliable candidate identity in
            // every response format. Do not query it with an uploader username or with no
            // artist credit: that can return a different song with the same title.
            if variant.artist.trim().is_empty() || variant.artist_is_uploader {
                continue;
            }
            if let Some(lyrics) = self.fetch_variant(&variant).await? {
                return Ok(Some(lyrics));
            }
        }
        Ok(None)
    }



}
