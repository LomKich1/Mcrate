//! Тот же движок поиска, сопоставления и разбора LRC, что у десктопного клиента.
use crate::online::{CatalogError, OnlineCatalog, SongInfo};
use mcrate_lyrics::{
    GeniusProvider, KugouProvider, LrclibProvider, Lyrics, LyricsEngine, LyricsProvider, LyricsQuery, NetEaseProvider, parse_lrc,
    parse_word_times,
};
use std::sync::Arc;
use std::time::Duration;

/// Абсолютное время от начала трека, как у строки. Текст включает пунктуацию.
#[derive(uniffi::Record)]
pub struct WordInfo {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(uniffi::Record)]
pub struct LineInfo {
    pub time_ms: i64,
    pub text: String,
    #[uniffi(default)]
    pub words: Vec<WordInfo>,
}

#[derive(uniffi::Record)]
pub struct SongText {
    pub lines: Vec<LineInfo>,
    pub instrumental: bool,
    pub source: String,
}

pub(super) fn engine(runtime: &tokio::runtime::Runtime) -> LyricsEngine {
    let _guard = runtime.enter();
    let mut providers: Vec<Arc<dyn LyricsProvider>> = vec![];
    if let Ok(p) = LrclibProvider::new() {
        providers.push(Arc::new(p));
    }
    if let Ok(p) = NetEaseProvider::new() {
        providers.push(Arc::new(p));
    }
    if let Ok(p) = KugouProvider::new() {
        providers.push(Arc::new(p));
    }
    if let Ok(p) = GeniusProvider::new() {
        providers.push(Arc::new(p));
    }
    LyricsEngine::new(Default::default(), providers)
}

fn project(lyrics: Lyrics) -> SongText {
    let synced = lyrics.synced.as_deref().unwrap_or_default();
    let mut rows = parse_lrc(synced).into_iter().peekable();
    let mut words = parse_word_times(synced).into_iter().peekable();
    let mut lines = Vec::with_capacity(rows.len());
    while let Some(line) = rows.next() {
        let until = rows.peek().map_or(u64::MAX, |next| next.timestamp_ms);
        let mut timed = Vec::new();
        while let Some((start, end, text)) = words.next_if(|w| w.0 < until) {
            timed.push(WordInfo { start_ms: start as i64, end_ms: end.min(until) as i64, text });
        }
        // Не переносим неполную разметку или слова соседней строки на похожий текст.
        if !timed.iter().map(|w| w.text.as_str()).eq(line.text.split_whitespace()) {
            timed.clear();
        }
        lines.push(LineInfo { time_ms: line.timestamp_ms as i64, text: line.text, words: timed });
    }
    if lines.is_empty() {
        let plain = lyrics.plain.as_deref().or(lyrics.synced.as_deref()).unwrap_or_default();
        lines.extend(plain.lines().map(|text| LineInfo { time_ms: -1, text: text.into(), words: vec![] }));
    }
    SongText { lines, instrumental: lyrics.instrumental, source: lyrics.source.key().into() }
}

#[uniffi::export]
impl OnlineCatalog {
    pub fn clear_lyrics_cache(&self) {
        self.lyrics.clear_cache();
    }

    pub fn song_text(&self, song: SongInfo) -> Result<Option<SongText>, CatalogError> {
        let mut query = LyricsQuery::new(song.title, song.artist);
        if song.duration_ms >= 1000 {
            query = query.with_duration((song.duration_ms / 1000) as u32);
        }
        if song.id.starts_with("soundcloud:") {
            query = query.with_unreliable_artist();
        }
        // Ограничен отдельный запрос текста, не общий клиент воспроизведения.
        self.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(18), self.lyrics.fetch_best(&query))
                .await
                .map_err(|_| CatalogError::Network)?
                .map_err(|_| CatalogError::Network)
                .map(|text| text.map(project))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_or_plain_lines() {
        let mut item = Lyrics {
            source: mcrate_lyrics::LyricsSource::Lrclib,
            title: String::new(),
            artist: String::new(),
            album: None,
            duration_secs: None,
            plain: Some("А\nБ".into()),
            synced: Some("[00:01.50]Б\n[00:00.05]А".into()),
            instrumental: false,
            source_url: None,
        };
        let timed = project(item.clone());
        assert_eq!((timed.lines[0].time_ms, timed.lines[1].time_ms), (50, 1500));
        assert!(timed.lines.iter().all(|line| line.words.is_empty()));
        item.synced = Some("[offset:100]\n[00:04]<00:04.1>да, <00:04.5>да<00:06>\n[00:01]да\n[00:05]обычная".into());
        let tagged = project(item.clone());
        assert!(tagged.lines[0].words.is_empty() && tagged.lines[2].words.is_empty());
        let line = &tagged.lines[1];
        assert_eq!((line.time_ms, line.text.as_str()), (3900, "да, да"));
        let words: Vec<_> = line.words.iter().map(|w| (w.start_ms, w.end_ms, w.text.as_str())).collect();
        assert_eq!(words, [(4000, 4400, "да,"), (4400, 4900, "да")]);
        item.synced = Some("[00:01]не <00:03>совпадает\n[00:02]текст".into());
        assert!(project(item.clone()).lines.iter().all(|line| line.words.is_empty()));
        item.synced = None;
        let plain = project(item);
        assert_eq!(plain.lines[1].time_ms, -1);
        assert!(plain.lines.iter().all(|line| line.words.is_empty()));
    }
}
