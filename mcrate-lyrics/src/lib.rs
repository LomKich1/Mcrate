//! Независимый движок текстов песен.
//!
//! Путь запроса: `title` разбирает название трека в гипотезы «название + исполнитель»,
//! `providers` ищут по ним кандидатов, `matching` оценивает, `engine` выбирает лучший,
//! `lrc` разбирает синхронный текст. HTTP-запросы делает только этот крейт.

mod engine;
mod lrc;
mod matching;
mod model;
mod providers;
mod title;

pub use engine::{LyricsEngine, LyricsEngineConfig, LyricsProvider};
pub use lrc::{parse_lrc, parse_word_times, TimedLyricLine};
pub use model::{
    Lyrics, LyricsCandidate, LyricsError, LyricsQuery, LyricsSource, LyricsTextKind, SearchTerm,
};
pub use providers::{GeniusProvider, KugouProvider, LrclibProvider, NetEaseProvider};
