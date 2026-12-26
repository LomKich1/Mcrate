use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde::Deserialize;

use crate::{Lyrics, LyricsError, LyricsMatch, LyricsProvider, LyricsQuery, LyricsSource};

use super::matching::{query_variants, score_candidate};

const BASE_URL: &str = "https://lrclib.net";

pub struct LrclibProvider {
    client: Client,
}

impl LrclibProvider {
    pub fn new() -> Result<Self, LyricsError> {
        let client = Client::builder()
            .user_agent(concat!("Mcrate/", env!("CARGO_PKG_VERSION"), " (lyrics client)"))
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        Ok(Self { client })
    }

    async fn request(&self, query: &LyricsQuery) -> Result<Option<LrclibRecord>, LyricsError> {
        // The exact endpoint is useful only when the artist credit is trustworthy.
        if !query.artist_is_uploader && !query.artist.trim().is_empty() {
            let endpoint = format!("{BASE_URL}/api/get");
            let mut request = self.client.get(&endpoint)
                .query(&[("track_name", query.title.as_str()), ("artist_name", query.artist.as_str())]);
            if let Some(album) = query.album.as_deref() {
                request = request.query(&[("album_name", album)]);
            }
            if let Some(duration) = query.duration_secs.filter(|d| *d > 0) {
                request = request.query(&[("duration", duration)]);
            }

            let response = request.send().await.map_err(|error| {
                LyricsError::Network(format!("LRCLIB exact lookup {} failed: {error}", endpoint))
            })?;
            let status = response.status();
            if status.is_success() {
                let record = response.json::<LrclibRecord>().await
                    .map_err(|error| LyricsError::Parse(format!("LRCLIB exact response: {error}")))?;
                if record.has_lyrics() {
                    return Ok(Some(record));
                }
            } else if status != StatusCode::NOT_FOUND {
                let retry_after = response.headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok())
                    .map(|value| format!("; Retry-After: {value}"))
                    .unwrap_or_default();
                let body = response.text().await.unwrap_or_default();
                return Err(LyricsError::Http {
                    status: status.as_u16(),
                    message: format!("LRCLIB exact lookup {endpoint}{retry_after}: {}", body.chars().take(240).collect::<String>()),
                });
            }
        }

        // Try a bounded set of cleaned titles and title-derived artist credits. A SoundCloud
        // uploader name is intentionally omitted from the request and from candidate scoring.
        let mut best: Option<(f32, LrclibRecord)> = None;
        for variant in query_variants(query) {
            let records = self.search_records(&variant).await?;
            for record in records {
                if !record.has_lyrics() {
                    continue;
                }
                let title = record.track_name.as_deref().or(record.name.as_deref()).unwrap_or_default();
                let artist = record.artist_name.as_deref().unwrap_or_default();
                let duration = record.duration.map(|value| value.round().clamp(0.0, u32::MAX as f64) as u32);
                let Some(score) = score_candidate(&variant, title, artist, duration) else { continue };
                if best.as_ref().is_none_or(|(best_score, _)| score > *best_score) {
                    best = Some((score, record));
                }
            }
        }
        Ok(best.map(|(_, record)| record))
    }

    async fn search_records(&self, query: &LyricsQuery) -> Result<Vec<LrclibRecord>, LyricsError> {
        let mut request = self.client.get(format!("{BASE_URL}/api/search"))
            .query(&[("track_name", query.title.as_str())]);
        if !query.artist.trim().is_empty() && !query.artist_is_uploader {
            request = request.query(&[("artist_name", query.artist.as_str())]);
        }
        if let Some(album) = query.album.as_deref().filter(|value| !value.trim().is_empty()) {
            request = request.query(&[("album_name", album)]);
        }
        let response = request.send().await.map_err(|e| LyricsError::Network(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(LyricsError::Http { status: status.as_u16(), message: response.text().await.unwrap_or_default() });
        }
        response.json::<Vec<LrclibRecord>>().await
            .map_err(|e| LyricsError::Parse(e.to_string()))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibRecord {
    id: u64,
    track_name: Option<String>,
    name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    instrumental: Option<bool>,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl LrclibRecord {
    fn has_lyrics(&self) -> bool {
        self.instrumental.unwrap_or(false)
            || self.plain_lyrics.as_deref().is_some_and(|text| !text.trim().is_empty())
            || self.synced_lyrics.as_deref().is_some_and(|text| !text.trim().is_empty())
    }

    fn into_lyrics(self) -> Lyrics {
        Lyrics {
            source: LyricsSource::Lrclib,
            title: self.track_name.or(self.name).unwrap_or_default(),
            artist: self.artist_name.unwrap_or_default(),
            album: self.album_name,
            duration_secs: self.duration.map(|v| v.round() as u32),
            plain: self.plain_lyrics,
            synced: self.synced_lyrics,
            instrumental: self.instrumental.unwrap_or(false),
            source_url: Some(format!("{BASE_URL}/api/get/{}", self.id)),
        }
    }
}

#[async_trait]
impl LyricsProvider for LrclibProvider {
    fn source(&self) -> LyricsSource { LyricsSource::Lrclib }

    async fn search(&self, query: &LyricsQuery) -> Result<Vec<LyricsMatch>, LyricsError> {
        let mut matches: Vec<(f32, LyricsMatch)> = Vec::new();
        for variant in query_variants(query) {
            for record in self.search_records(&variant).await? {
                let title = record.track_name.as_deref().or(record.name.as_deref()).unwrap_or_default();
                let artist = record.artist_name.as_deref().unwrap_or_default();
                let duration = record.duration.map(|value| value.round().clamp(0.0, u32::MAX as f64) as u32);
                let Some(score) = score_candidate(&variant, title, artist, duration) else { continue };
                matches.push((score, LyricsMatch {
                    source: LyricsSource::Lrclib,
                    provider_id: Some(record.id.to_string()),
                    title: record.track_name.or(record.name).unwrap_or_default(),
                    artist: record.artist_name.unwrap_or_default(),
                    album: record.album_name,
                    duration_secs: duration,
                    instrumental: record.instrumental.unwrap_or(false),
                }));
            }
        }
        matches.sort_by(|left, right| right.0.total_cmp(&left.0));
        let mut seen = std::collections::HashSet::new();
        Ok(matches.into_iter()
            .filter_map(|(_, candidate)| {
                let key = candidate.provider_id.as_deref().unwrap_or_default().to_owned();
                seen.insert(key).then_some(candidate)
            })
            .take(20)
            .collect())
    }

    async fn fetch(&self, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        Ok(self.request(query).await?.map(LrclibRecord::into_lyrics))
    }

    async fn fetch_match(&self, provider_id: &str) -> Result<Option<Lyrics>, LyricsError> {
        let id = provider_id.parse::<u64>().map_err(|e| LyricsError::Parse(e.to_string()))?;
        let response = self.client.get(format!("{BASE_URL}/api/get/{id}"))
            .send().await.map_err(|e| LyricsError::Network(e.to_string()))?;
        if response.status() == StatusCode::NOT_FOUND { return Ok(None); }
        let status = response.status();
        if !status.is_success() {
            return Err(LyricsError::Http { status: status.as_u16(), message: response.text().await.unwrap_or_default() });
        }
        let record = response.json::<LrclibRecord>().await
            .map_err(|e| LyricsError::Parse(e.to_string()))?;
        Ok(Some(record.into_lyrics()))
    }
}
