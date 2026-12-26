//! Genius. Официальный API не отдаёт текст, поэтому он берётся из HTML страницы песни.
//! Способ неофициальный, нарушает условия Genius и ломается при смене вёрстки.

use async_trait::async_trait;
use reqwest::Client;
use serde_json::Value;

use super::http;
use crate::{Lyrics, LyricsCandidate, LyricsError, LyricsProvider, LyricsSource, SearchTerm};

const BASE_URL: &str = "https://genius.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Mcrate/0.1.0";
/// Атрибут блока с текстом.
const CONTAINER: &str = "data-lyrics-container=\"true\"";
/// Атрибут служебных вставок внутри блока (шапка с переводами и авторами).
const EXCLUDED: &str = "data-exclude-from-selection=\"true\"";

pub struct GeniusProvider {
    client: Client,
}

impl GeniusProvider {
    pub fn new() -> Result<Self, LyricsError> {
        Ok(Self { client: http::client(USER_AGENT)? })
    }
}

fn parse_hit(hit: &Value) -> Option<LyricsCandidate> {
    let song = hit.get("result")?;
    Some(LyricsCandidate {
        // Идентификатором служит путь страницы: по нему и скачивается текст.
        id: song.get("path")?.as_str()?.to_owned(),
        title: song.get("title")?.as_str()?.to_owned(),
        artist: song.pointer("/primary_artist/name")?.as_str()?.to_owned(),
        album: None,
        duration_secs: None,
        lyrics: None,
    })
}

/// Позиция `>`, закрывающего тег; `>` внутри кавычек не считается.
fn tag_end(html: &str) -> Option<usize> {
    let mut quote = None;
    for (index, c) in html.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(index),
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            _ => {}
        }
    }
    None
}

/// Текст одного блока: `html` начинается сразу после открывающего тега контейнера.
fn container_text(html: &str) -> String {
    let mut output = String::new();
    let mut rest = html;
    let mut depth = 1_usize;
    // Глубина, на которой началась пропускаемая вставка.
    let mut skip_from: Option<usize> = None;
    while depth > 0 {
        let Some(open) = rest.find('<') else { break };
        if skip_from.is_none() {
            output.push_str(&rest[..open]);
        }
        let Some(end) = tag_end(&rest[open..]) else { break };
        let tag = &rest[open + 1..open + end];
        rest = &rest[open + end + 1..];
        if tag == "br" || tag.starts_with("br ") || tag.starts_with("br/") {
            if skip_from.is_none() {
                output.push('\n');
            }
        } else if tag == "div" || tag.starts_with("div ") {
            if skip_from.is_none() && tag.contains(EXCLUDED) {
                skip_from = Some(depth);
            }
            depth += 1;
        } else if tag == "/div" {
            depth -= 1;
            if skip_from == Some(depth) {
                skip_from = None;
            }
        }
    }
    decode_entities(&output)
}

fn decode_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

fn decode_entities(text: &str) -> String {
    let mut parts = text.split('&');
    let mut output = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let decoded = part.split_once(';').and_then(|(name, tail)| Some((decode_entity(name)?, tail)));
        match decoded {
            Some((c, tail)) => {
                output.push(c);
                output.push_str(tail);
            }
            None => {
                output.push('&');
                output.push_str(part);
            }
        }
    }
    output
}

/// Склеивает все блоки текста страницы.
fn extract_lyrics(html: &str) -> Option<String> {
    let mut blocks = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find(CONTAINER) {
        let Some(end) = tag_end(&rest[at + CONTAINER.len()..]) else { break };
        rest = &rest[at + CONTAINER.len() + end + 1..];
        blocks.push(container_text(rest));
    }
    let text = blocks.join("\n");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[async_trait]
impl LyricsProvider for GeniusProvider {
    fn source(&self) -> LyricsSource {
        LyricsSource::Genius
    }

    fn has_synced(&self) -> bool {
        false
    }

    async fn search(&self, term: &SearchTerm) -> Result<Vec<LyricsCandidate>, LyricsError> {
        // Без длительности совпадение по одному названию всё равно будет отвергнуто.
        let Some(artist) = term.artist.as_deref() else { return Ok(Vec::new()) };
        let text = format!("{artist} {}", term.title);
        let request = self.client.get(format!("{BASE_URL}/api/search/song")).query(&[("q", &text)]);
        let payload: Value = http::json(request).await?;
        let hits = payload.pointer("/response/sections/0/hits").and_then(Value::as_array);
        Ok(hits.map(|h| h.iter().filter_map(parse_hit).collect()).unwrap_or_default())
    }

    async fn fetch(&self, candidate: &LyricsCandidate) -> Result<Option<Lyrics>, LyricsError> {
        let url = format!("{BASE_URL}{}", candidate.id);
        let html = http::text(self.client.get(&url)).await?;
        Ok(extract_lyrics(&html).map(|plain| Lyrics {
            source: LyricsSource::Genius,
            title: candidate.title.clone(),
            artist: candidate.artist.clone(),
            album: None,
            duration_secs: None,
            plain: Some(plain),
            synced: None,
            instrumental: false,
            source_url: Some(url),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_text_without_header() {
        let html = concat!(
            "<div data-lyrics-container=\"true\" class=\"a\">",
            "<div data-exclude-from-selection=\"true\"><div>Header</div></div>",
            "one<br/><a href=\"/x\"><span>two &amp; three</span></a></div>",
            "<p>ad</p><div data-lyrics-container=\"true\">it&#x27;s</div>",
        );
        assert_eq!(extract_lyrics(html).as_deref(), Some("one\ntwo & three\nit's"));
    }
}
