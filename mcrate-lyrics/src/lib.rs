//! Independent lyrics engine for Mcrate.
//!
//! The crate owns provider integrations, source selection, result normalization and caching.
//! UI code should depend on this public API only; it must not make provider HTTP requests.

mod engine;
mod model;
mod providers;

pub use engine::{LyricsEngine, LyricsEngineConfig, LyricsError, LyricsProvider};
pub use model::{
    parse_lrc, Lyrics, LyricsMatch, LyricsQuery, LyricsSource, LyricsSourceInfo, LyricsTextKind,
    TimedLyricLine,
};
pub use providers::{LrclibProvider, NetEaseProvider};

/// Built-in sources in their default lookup order.
pub fn built_in_sources() -> Vec<LyricsSourceInfo> {
    vec![
        LyricsSourceInfo::new(LyricsSource::NetEase, "NetEase Cloud Music", "https://music.163.com", true, true),
        LyricsSourceInfo::new(LyricsSource::Lrclib, "LRCLIB", "https://lrclib.net", true, true),
    ]
}
