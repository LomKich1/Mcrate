//! Общие типы движка текстов.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Ошибки источников. URL в сообщения не попадают: в них может быть запрос пользователя.
#[derive(Debug)]
pub enum LyricsError {
    Network(String),
    Http { status: u16 },
    Parse(String),
    NoSourcesEnabled,
}

impl fmt::Display for LyricsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(message) => write!(f, "сетевая ошибка: {message}"),
            Self::Http { status } => write!(f, "источник ответил HTTP {status}"),
            Self::Parse(message) => write!(f, "не удалось разобрать ответ: {message}"),
            Self::NoSourcesEnabled => write!(f, "нет доступных источников текстов"),
        }
    }
}

impl std::error::Error for LyricsError {}

/// Идентификатор источника.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LyricsSource {
    Lrclib,
    NetEase,
    Kugou,
    Genius,
}

impl LyricsSource {
    pub fn key(self) -> &'static str {
        match self {
            Self::Lrclib => "lrclib",
            Self::NetEase => "netease",
            Self::Kugou => "kugou",
            Self::Genius => "genius",
        }
    }
}

/// Сведения о треке, для которого нужен текст.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LyricsQuery {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    /// `artist` может быть именем загрузившего, а не исполнителем.
    pub artist_is_uploader: bool,
}

impl LyricsQuery {
    pub fn new(title: impl Into<String>, artist: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            artist: artist.into(),
            album: None,
            duration_secs: None,
            artist_is_uploader: false,
        }
    }

    pub fn with_album(mut self, album: impl Into<String>) -> Self {
        self.album = Some(album.into());
        self
    }

    pub fn with_duration(mut self, duration_secs: u32) -> Self {
        self.duration_secs = Some(duration_secs);
        self
    }

    pub fn with_unreliable_artist(mut self) -> Self {
        self.artist_is_uploader = true;
        self
    }
}

/// Одна гипотеза о том, что это за песня.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchTerm {
    pub title: String,
    /// `None`: искать только по названию.
    pub artist: Option<String>,
}

/// Найденный источником трек.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsCandidate {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    /// Текст, если источник отдал его прямо в результатах поиска.
    pub lyrics: Option<Lyrics>,
}

/// Текст песни в едином виде.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lyrics {
    pub source: LyricsSource,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    pub plain: Option<String>,
    pub synced: Option<String>,
    pub instrumental: bool,
    pub source_url: Option<String>,
}

impl Lyrics {
    pub fn text(&self, kind: LyricsTextKind) -> Option<&str> {
        match kind {
            LyricsTextKind::Plain => self.plain.as_deref().or(self.synced.as_deref()),
            LyricsTextKind::Synced => self.synced.as_deref().or(self.plain.as_deref()),
        }
    }

    pub fn has_text(&self) -> bool {
        let filled = |text: &Option<String>| text.as_deref().is_some_and(|t| !t.trim().is_empty());
        self.instrumental || filled(&self.plain) || filled(&self.synced)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricsTextKind {
    Plain,
    Synced,
}
