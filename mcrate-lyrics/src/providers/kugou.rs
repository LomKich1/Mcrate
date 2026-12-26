//! Kugou. API неофициальный; текст приходит в LRC, закодированном Base64.

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::Client;
use serde::Deserialize;

use super::credits::is_credit_line;
use super::http;
use crate::lrc::{plain_from_lrc, split_stamps};
use crate::{Lyrics, LyricsCandidate, LyricsError, LyricsProvider, LyricsSource, SearchTerm};

const SEARCH_URL: &str = "https://krcs.kugou.com/search";
const DOWNLOAD_URL: &str = "https://lyrics.kugou.com/download";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Mcrate/0.1.0";
/// Строка «исполнитель - название» стоит раньше этого времени, мс.
const TITLE_ROW_END_MS: u64 = 1_000;

pub struct KugouProvider {
    client: Client,
}

impl KugouProvider {
    pub fn new() -> Result<Self, LyricsError> {
        Ok(Self { client: http::client(USER_AGENT)? })
    }
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    candidates: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    id: String,
    accesskey: String,
    song: String,
    singer: String,
    /// Длительность, мс.
    duration: Option<u64>,
}

#[derive(Deserialize)]
struct DownloadResponse {
    #[serde(default)]
    content: String,
}

fn is_title_row(line: &str) -> bool {
    let (stamps, body) = split_stamps(line);
    stamps.first().is_some_and(|ms| *ms < TITLE_ROW_END_MS) && body.contains(" - ")
}

fn build_lyrics(candidate: &LyricsCandidate, raw: &str) -> Option<Lyrics> {
    let lrc = raw
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| !is_credit_line(line) && !is_title_row(line))
        .collect::<Vec<_>>()
        .join("\n");
    if crate::parse_lrc(&lrc).is_empty() {
        return None;
    }
    Some(Lyrics {
        source: LyricsSource::Kugou,
        title: candidate.title.clone(),
        artist: candidate.artist.clone(),
        album: None,
        duration_secs: candidate.duration_secs,
        plain: Some(plain_from_lrc(&lrc)),
        synced: Some(lrc),
        instrumental: false,
        source_url: None,
    })
}

#[async_trait]
impl LyricsProvider for KugouProvider {
    fn source(&self) -> LyricsSource {
        LyricsSource::Kugou
    }

    async fn search(&self, term: &SearchTerm) -> Result<Vec<LyricsCandidate>, LyricsError> {
        let keyword = match term.artist.as_deref() {
            Some(artist) => format!("{artist} - {}", term.title),
            None => term.title.clone(),
        };
        let params = [("ver", "1"), ("man", "yes"), ("client", "mobi"), ("keyword", &keyword)];
        let response: SearchResponse =
            http::json(self.client.get(SEARCH_URL).query(&params)).await?;
        let candidates = response.candidates.into_iter().map(|found| LyricsCandidate {
            // Для скачивания нужны оба значения.
            id: format!("{}:{}", found.id, found.accesskey),
            title: found.song,
            artist: found.singer,
            album: None,
            duration_secs: found.duration.map(|ms| (ms / 1000) as u32),
            lyrics: None,
        });
        Ok(candidates.collect())
    }

    async fn fetch(&self, candidate: &LyricsCandidate) -> Result<Option<Lyrics>, LyricsError> {
        let Some((id, key)) = candidate.id.split_once(':') else { return Ok(None) };
        let params = [
            ("ver", "1"),
            ("client", "pc"),
            ("id", id),
            ("accesskey", key),
            ("fmt", "lrc"),
            ("charset", "utf8"),
        ];
        let response: DownloadResponse =
            http::json(self.client.get(DOWNLOAD_URL).query(&params)).await?;
        let bytes = STANDARD
            .decode(response.content)
            .map_err(|error| LyricsError::Parse(format!("Kugou Base64: {error}")))?;
        Ok(build_lyrics(candidate, &String::from_utf8_lossy(&bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_title_row() {
        assert!(is_title_row("[00:00.00]Artist - Song"));
        assert!(!is_title_row("[00:30.00]wait - what"));
    }
}
