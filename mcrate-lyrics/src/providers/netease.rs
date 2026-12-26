use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde_json::Value;

use crate::{Lyrics, LyricsError, LyricsMatch, LyricsProvider, LyricsQuery, LyricsSource};

use super::matching::{query_variants, score_candidate, strip_lrc_timestamps};

const BASE_URL: &str = "https://music.163.com";

pub struct NetEaseProvider {
    client: Client,
}

#[derive(Debug, Clone)]
struct SongCandidate {
    id: String,
    title: String,
    artist: String,
    album: Option<String>,
    duration_secs: Option<u32>,
    score: f32,
}

impl NetEaseProvider {
    pub fn new() -> Result<Self, LyricsError> {
        let client = Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Mcrate/0.1.0")
            .timeout(std::time::Duration::from_secs(18))
            .connect_timeout(std::time::Duration::from_secs(7))
            .build()
            .map_err(|error| LyricsError::Network(format!("NetEase client: {error}")))?;
        Ok(Self { client })
    }

    async fn find_song(&self, query: &LyricsQuery) -> Result<Option<SongCandidate>, LyricsError> {
        if query.title.trim().is_empty() {
            return Ok(None);
        }

        let mut best: Option<SongCandidate> = None;
        for variant in query_variants(query) {
            let search = if variant.artist.trim().is_empty() {
                variant.title.trim().to_owned()
            } else {
                format!("{} {}", variant.title.trim(), variant.artist.trim())
            };
            let url = format!("{BASE_URL}/api/cloudsearch/pc");
            let response = self.client.get(&url)
                .header(reqwest::header::REFERER, "https://music.163.com/")
                .query(&[("s", search.as_str()), ("type", "1"), ("limit", "10"), ("offset", "0")])
                .send().await.map_err(|error| LyricsError::Network(format!("NetEase search failed: {error}")))?;
            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.unwrap_or_default();
                return Err(LyricsError::Http { status: status.as_u16(), message: format!("NetEase search: {}", body.chars().take(240).collect::<String>()) });
            }
            let payload: Value = response.json().await
                .map_err(|error| LyricsError::Parse(format!("NetEase search JSON: {error}")))?;
            if let Some(code) = payload.get("code").and_then(Value::as_i64) {
                if code != 200 {
                    return Err(LyricsError::Http { status: code.clamp(100, 599) as u16, message: "NetEase rejected song search".into() });
                }
            }
            let songs = payload.get("result").and_then(|value| value.get("songs"))
                .or_else(|| payload.get("data").and_then(|value| value.get("songs")))
                .and_then(Value::as_array);
            let Some(songs) = songs else { continue };

            for song in songs {
                let Some(id) = song.get("id").and_then(|value| {
                    value.as_i64().map(|number| number.to_string())
                        .or_else(|| value.as_str().map(str::to_owned))
                }) else { continue };
                let Some(title) = song.get("name").and_then(Value::as_str).map(str::to_owned) else { continue };
                let artist = artist_credit(song);
                if artist.is_empty() { continue; }
                let album = song.get("al").or_else(|| song.get("album"))
                    .and_then(|value| value.get("name")).and_then(Value::as_str).map(str::to_owned);
                let duration_ms = song.get("dt").or_else(|| song.get("duration"))
                    .and_then(Value::as_u64);
                let duration_secs = duration_ms.map(|value| (value / 1000).min(u32::MAX as u64) as u32);
                let Some(score) = score_candidate(&variant, &title, &artist, duration_secs) else { continue };
                let candidate = SongCandidate { id, title, artist, album, duration_secs, score };
                if best.as_ref().is_none_or(|current| candidate.score > current.score) {
                    best = Some(candidate);
                }
            }
        }
        Ok(best)
    }

    async fn fetch_song_lyrics(&self, song: SongCandidate, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        let url = format!("{BASE_URL}/api/song/lyric");
        let response = self.client.get(&url)
            .header(reqwest::header::REFERER, "https://music.163.com/")
            .query(&[("id", song.id.as_str()), ("lv", "-1"), ("kv", "-1"), ("tv", "-1")])
            .send().await.map_err(|error| LyricsError::Network(format!("NetEase lyrics request failed: {error}")))?;
        if response.status() == StatusCode::NOT_FOUND { return Ok(None); }
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(LyricsError::Http { status: status.as_u16(), message: format!("NetEase lyrics: {}", body.chars().take(240).collect::<String>()) });
        }
        let payload: Value = response.json().await
            .map_err(|error| LyricsError::Parse(format!("NetEase lyrics JSON: {error}")))?;
        let lrc = payload.get("lrc").and_then(|value| value.get("lyric"))
            .and_then(Value::as_str).unwrap_or_default().trim();
        if lrc.is_empty() { return Ok(None); }

        let cleaned_lrc = remove_credit_lines(lrc);
        if cleaned_lrc.trim().is_empty() { return Ok(None); }
        let plain = strip_lrc_timestamps(&cleaned_lrc);
        Ok(Some(Lyrics {
            source: LyricsSource::NetEase,
            title: if song.title.is_empty() { query.title.clone() } else { song.title },
            artist: if song.artist.is_empty() { query.artist.clone() } else { song.artist },
            album: song.album.or_else(|| query.album.clone()),
            duration_secs: song.duration_secs.or(query.duration_secs),
            plain: (!plain.is_empty()).then_some(plain),
            synced: Some(cleaned_lrc),
            instrumental: false,
            source_url: Some(format!("{BASE_URL}/#/song?id={}", song.id)),
        }))
    }
}


/// NetEase may append uploader credit rows to the lyric body. They are metadata,
/// not sung lines; some clients render the CJK labels as missing-glyph boxes.
fn remove_credit_lines(lrc: &str) -> String {
    let credit_prefixes = [
        "词:", "曲:", "词曲:", "作词:", "作曲:", "编曲:", "制作:", "演唱:",
        "歌词:", "原唱:", "歌手:", "词：", "曲：", "词曲：", "作词：", "作曲：",
        "编曲：", "制作：", "演唱：", "歌词：", "原唱：", "歌手：",
        "Lyric:", "Lyrics:", "Lyricist:", "Composer:", "Arranger:",
        "Producer:", "Uploaded by:", "By:",
    ];
    lrc.lines().filter(|line| {
        let mut body = line.trim();
        while let Some(rest) = body.strip_prefix('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[..end];
            if tag.contains(':') && tag.split_once(':').is_some_and(|(m, s)| m.chars().all(|c| c.is_ascii_digit()) && !s.is_empty()) {
                body = rest[end + 1..].trim_start();
            } else { break; }
        }
        !credit_prefixes.iter().any(|prefix| body.starts_with(prefix))
    }).collect::<Vec<_>>().join("\n")
}

fn artist_credit(song: &Value) -> String {
    let artists = song.get("ar").or_else(|| song.get("artists")).and_then(Value::as_array);
    artists.map(|artists| {
        artists.iter().filter_map(|artist| artist.get("name").and_then(Value::as_str))
            .collect::<Vec<_>>().join(", ")
    }).unwrap_or_default()
}

#[async_trait]
impl LyricsProvider for NetEaseProvider {
    fn source(&self) -> LyricsSource { LyricsSource::NetEase }

    async fn search(&self, query: &LyricsQuery) -> Result<Vec<LyricsMatch>, LyricsError> {
        Ok(self.find_song(query).await?.map(|song| LyricsMatch {
            source: LyricsSource::NetEase,
            provider_id: Some(song.id),
            title: song.title,
            artist: song.artist,
            album: song.album,
            duration_secs: song.duration_secs,
            instrumental: false,
        }).into_iter().collect())
    }

    async fn fetch(&self, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        let Some(song) = self.find_song(query).await? else { return Ok(None) };
        self.fetch_song_lyrics(song, query).await
    }

    async fn fetch_match(&self, provider_id: &str) -> Result<Option<Lyrics>, LyricsError> {
        let song = SongCandidate {
            id: provider_id.to_owned(),
            title: String::new(),
            artist: String::new(),
            album: None,
            duration_secs: None,
            score: 1.0,
        };
        self.fetch_song_lyrics(song, &LyricsQuery::new("", "")).await
    }
}

#[cfg(test)]
mod credit_tests {
    use super::remove_credit_lines;

    #[test]
    fn removes_netease_lyricist_and_composer_credit_rows() {
        let source = "[00:01.00]First line\n[00:02.00]词: uploader\n[00:03.00]曲: uploader\n[00:04.00]Second line";
        assert_eq!(remove_credit_lines(source), "[00:01.00]First line\n[00:04.00]Second line");
    }
}
