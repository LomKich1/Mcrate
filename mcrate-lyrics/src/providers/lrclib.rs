//! LRCLIB: поиск сразу возвращает тексты, отдельный запрос за ними не нужен.

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

use super::http;
use crate::{Lyrics, LyricsCandidate, LyricsError, LyricsProvider, LyricsSource, SearchTerm};

const BASE_URL: &str = "https://lrclib.net";

pub struct LrclibProvider {
    client: Client,
}

impl LrclibProvider {
    pub fn new() -> Result<Self, LyricsError> {
        let agent = concat!("Mcrate/", env!("CARGO_PKG_VERSION"), " (lyrics client)");
        Ok(Self { client: http::client(agent)? })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: u64,
    track_name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    instrumental: Option<bool>,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl Record {
    fn into_candidate(self) -> LyricsCandidate {
        let title = self.track_name.unwrap_or_default();
        let artist = self.artist_name.unwrap_or_default();
        let duration_secs = self.duration.map(|v| v.round() as u32);
        let lyrics = Lyrics {
            source: LyricsSource::Lrclib,
            title: title.clone(),
            artist: artist.clone(),
            album: self.album_name.clone(),
            duration_secs,
            plain: self.plain_lyrics,
            synced: self.synced_lyrics,
            instrumental: self.instrumental.unwrap_or(false),
            source_url: Some(format!("{BASE_URL}/api/get/{}", self.id)),
        };
        LyricsCandidate {
            id: self.id.to_string(),
            title,
            artist,
            album: self.album_name,
            duration_secs,
            lyrics: lyrics.has_text().then_some(lyrics),
        }
    }
}

#[async_trait]
impl LyricsProvider for LrclibProvider {
    fn source(&self) -> LyricsSource {
        LyricsSource::Lrclib
    }

    async fn search(&self, term: &SearchTerm) -> Result<Vec<LyricsCandidate>, LyricsError> {
        let mut params = vec![("track_name", term.title.as_str())];
        if let Some(artist) = term.artist.as_deref() {
            params.push(("artist_name", artist));
        }
        let request = self.client.get(format!("{BASE_URL}/api/search")).query(&params);
        let records: Vec<Record> = http::json(request).await?;
        Ok(records
            .into_iter()
            .map(Record::into_candidate)
            .filter(|c| c.lyrics.is_some())
            .collect())
    }

    async fn fetch(&self, candidate: &LyricsCandidate) -> Result<Option<Lyrics>, LyricsError> {
        Ok(candidate.lyrics.clone())
    }
}
