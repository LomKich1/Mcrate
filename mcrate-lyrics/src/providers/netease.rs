//! NetEase Cloud Music. API неофициальный и может измениться без предупреждения.

use async_trait::async_trait;
use reqwest::header::REFERER;
use reqwest::{Client, RequestBuilder};
use serde_json::Value;

use super::credits::is_credit_line;
use super::http;
use crate::lrc::plain_from_lrc;
use crate::{Lyrics, LyricsCandidate, LyricsError, LyricsProvider, LyricsSource, SearchTerm};

const BASE_URL: &str = "https://music.163.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Mcrate/0.1.0";
/// Такой строкой NetEase помечает треки без слов.
const INSTRUMENTAL_MARK: &str = "纯音乐";
pub struct NetEaseProvider {
    client: Client,
}

impl NetEaseProvider {
    pub fn new() -> Result<Self, LyricsError> {
        Ok(Self { client: http::client(USER_AGENT)? })
    }

    /// NetEase сообщает об отказе полем `code` внутри успешного HTTP-ответа.
    async fn call(&self, request: RequestBuilder) -> Result<Value, LyricsError> {
        let payload: Value = http::json(request.header(REFERER, BASE_URL)).await?;
        match payload.get("code").and_then(Value::as_i64) {
            Some(code) if code != 200 => {
                Err(LyricsError::Http { status: code.clamp(0, 999) as u16 })
            }
            _ => Ok(payload),
        }
    }
}

fn parse_song(song: &Value) -> Option<LyricsCandidate> {
    let artist = song
        .get("ar")
        .or_else(|| song.get("artists"))?
        .as_array()?
        .iter()
        .filter_map(|a| a.get("name")?.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let album = song.get("al").or_else(|| song.get("album"));
    let duration_ms = song.get("dt").or_else(|| song.get("duration")).and_then(Value::as_u64);
    Some(LyricsCandidate {
        id: song.get("id")?.as_u64()?.to_string(),
        title: song.get("name")?.as_str()?.to_owned(),
        artist,
        album: album.and_then(|a| a.get("name")?.as_str()).map(str::to_owned),
        duration_secs: duration_ms.map(|ms| (ms / 1000) as u32),
        lyrics: None,
    })
}

fn build_lyrics(candidate: &LyricsCandidate, raw: &str) -> Option<Lyrics> {
    let lrc = raw.lines().filter(|l| !is_credit_line(l)).collect::<Vec<_>>().join("\n");
    let instrumental = lrc.contains(INSTRUMENTAL_MARK);
    let plain = plain_from_lrc(&lrc);
    if plain.is_empty() && !instrumental {
        return None;
    }
    // Часть ответов приходит без меток времени: тогда это только обычный текст.
    let synced = !instrumental && !crate::parse_lrc(&lrc).is_empty();
    Some(Lyrics {
        source: LyricsSource::NetEase,
        title: candidate.title.clone(),
        artist: candidate.artist.clone(),
        album: candidate.album.clone(),
        duration_secs: candidate.duration_secs,
        plain: (!instrumental).then_some(plain),
        synced: synced.then_some(lrc),
        instrumental,
        source_url: Some(format!("{BASE_URL}/#/song?id={}", candidate.id)),
    })
}

#[async_trait]
impl LyricsProvider for NetEaseProvider {
    fn source(&self) -> LyricsSource {
        LyricsSource::NetEase
    }

    async fn search(&self, term: &SearchTerm) -> Result<Vec<LyricsCandidate>, LyricsError> {
        let text = match term.artist.as_deref() {
            Some(artist) => format!("{artist} {}", term.title),
            None => term.title.clone(),
        };
        let params = [("s", text.as_str()), ("type", "1"), ("limit", "10"), ("offset", "0")];
        let request = self.client.get(format!("{BASE_URL}/api/cloudsearch/pc")).query(&params);
        let payload = self.call(request).await?;
        let songs = payload.pointer("/result/songs").and_then(Value::as_array);
        Ok(songs.map(|s| s.iter().filter_map(parse_song).collect()).unwrap_or_default())
    }

    async fn fetch(&self, candidate: &LyricsCandidate) -> Result<Option<Lyrics>, LyricsError> {
        let params = [("id", candidate.id.as_str()), ("lv", "-1"), ("kv", "-1"), ("tv", "-1")];
        let request = self.client.get(format!("{BASE_URL}/api/song/lyric")).query(&params);
        let payload = self.call(request).await?;
        let raw = payload.pointer("/lrc/lyric").and_then(Value::as_str);
        Ok(raw.and_then(|raw| build_lyrics(candidate, raw)))
    }
}
