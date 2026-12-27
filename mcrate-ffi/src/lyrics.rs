//! Тот же движок поиска, сопоставления и разбора LRC, что у десктопного клиента.
use crate::online::{CatalogError, OnlineCatalog, SongInfo};
use mcrate_lyrics::{
    GeniusProvider, KugouProvider, LrclibProvider, Lyrics, LyricsEngine, LyricsProvider, LyricsQuery, NetEaseProvider, parse_lrc,
};
use std::sync::Arc;
use std::time::Duration;

#[derive(uniffi::Record)]
pub struct LineInfo {
    pub time_ms: i64,
    pub text: String,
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
    let mut lines: Vec<_> = parse_lrc(lyrics.synced.as_deref().unwrap_or_default())
        .into_iter()
        .map(|line| LineInfo { time_ms: line.timestamp_ms as i64, text: line.text })
        .collect();
    if lines.is_empty() {
        let plain = lyrics.plain.as_deref().or(lyrics.synced.as_deref()).unwrap_or_default();
        lines.extend(plain.lines().map(|text| LineInfo { time_ms: -1, text: text.into() }));
    }
    SongText { lines, instrumental: lyrics.instrumental, source: lyrics.source.key().into() }
}

#[uniffi::export]
impl OnlineCatalog {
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
        item.synced = None;
        assert_eq!(project(item).lines[1].time_ms, -1);
    }
}
