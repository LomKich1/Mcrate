use serde::{Deserialize, Serialize};

/// One line from an LRC (timestamped) lyrics document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedLyricLine {
    /// Start time in milliseconds from the beginning of the track.
    pub timestamp_ms: u64,
    pub text: String,
}

/// Parse standard LRC timestamps, including multiple timestamps on one line and `[offset:]`.
/// Metadata tags such as `[ar:]`, `[ti:]` and `[al:]` are ignored. Invalid timestamps are skipped.
pub fn parse_lrc(input: &str) -> Vec<TimedLyricLine> {
    let offset_ms = input.lines().find_map(|line| {
        let tag = line.trim().strip_prefix("[offset:")?.strip_suffix(']')?;
        tag.trim().parse::<i64>().ok()
    }).unwrap_or(0);

    let mut lines = Vec::new();
    for raw_line in input.lines() {
        let mut rest = raw_line.trim().trim_start_matches('\u{feff}');
        let mut timestamps = Vec::new();
        while let Some(after_open) = rest.strip_prefix('[') {
            let Some(end) = after_open.find(']') else { break };
            let Some(timestamp) = parse_lrc_timestamp(&after_open[..end]) else { break };
            timestamps.push(timestamp);
            rest = &after_open[end + 1..];
        }
        let text = rest.trim();
        if text.is_empty() { continue; }
        for timestamp_ms in timestamps {
            let adjusted = (timestamp_ms as i128 + offset_ms as i128).max(0) as u64;
            lines.push(TimedLyricLine { timestamp_ms: adjusted, text: text.to_owned() });
        }
    }
    lines.sort_by_key(|line| line.timestamp_ms);
    lines
}

fn parse_lrc_timestamp(tag: &str) -> Option<u64> {
    let (minutes, seconds) = tag.split_once(':')?;
    if minutes.is_empty() || seconds.is_empty() { return None; }
    let minutes = minutes.parse::<u64>().ok()?;
    let (whole_seconds, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    let whole_seconds = whole_seconds.parse::<u64>().ok()?;
    if whole_seconds >= 60 { return None; }
    let fraction: String = fraction.chars().take(3).collect();
    if !fraction.chars().all(|ch| ch.is_ascii_digit()) { return None; }
    let millis = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<u64>().ok()? * 100,
        2 => fraction.parse::<u64>().ok()? * 10,
        _ => fraction.parse::<u64>().ok()?,
    };
    Some(minutes.saturating_mul(60_000).saturating_add(whole_seconds.saturating_mul(1_000)).saturating_add(millis))
}

/// Stable identifier for a lyrics provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LyricsSource {
    Lrclib,
    LyricsOvh,
    LyricsDb,
    NetEase,
    Genius,
}

impl LyricsSource {
    pub fn key(self) -> &'static str {
        match self {
            Self::Lrclib => "lrclib",
            Self::LyricsOvh => "lyrics-ovh",
            Self::LyricsDb => "lyrics-db",
            Self::NetEase => "netease",
            Self::Genius => "genius",
        }
    }
}

/// Display metadata for a provider. `available` means a working adapter is bundled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsSourceInfo {
    pub id: LyricsSource,
    pub name: &'static str,
    pub homepage: &'static str,
    pub supports_search: bool,
    pub supports_synced: bool,
    pub available: bool,
}

impl LyricsSourceInfo {
    pub const fn new(
        id: LyricsSource,
        name: &'static str,
        homepage: &'static str,
        supports_search: bool,
        supports_synced: bool,
    ) -> Self {
        Self { id, name, homepage, supports_search, supports_synced, available: true }
    }
}

/// Search/fetch identity. Duration is seconds, matching mcrate-core::Track.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LyricsQuery {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    /// True when the supplied artist may be the uploader rather than the performer.
    pub artist_is_uploader: bool,
}

impl LyricsQuery {
    pub fn new(title: impl Into<String>, artist: impl Into<String>) -> Self {
        Self { title: title.into(), artist: artist.into(), album: None, duration_secs: None, artist_is_uploader: false }
    }

    pub fn with_album(mut self, album: impl Into<String>) -> Self {
        self.album = Some(album.into());
        self
    }

    pub fn with_duration(mut self, duration_secs: u32) -> Self {
        self.duration_secs = Some(duration_secs);
        self
    }

    /// Mark the artist field as a possible uploader name, not a verified artist credit.
    pub fn with_unreliable_artist(mut self) -> Self {
        self.artist_is_uploader = true;
        self
    }
}

/// One normalized lyrics result, independent of the provider response format.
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
        self.instrumental || self.plain.as_deref().is_some_and(|s| !s.trim().is_empty())
            || self.synced.as_deref().is_some_and(|s| !s.trim().is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricsTextKind {
    Plain,
    Synced,
}

/// Candidate returned by provider search. Lyrics are fetched after the user selects a match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsMatch {
    pub source: LyricsSource,
    pub provider_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    pub instrumental: bool,
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synced_text_can_fallback_to_plain() {
        let lyrics = Lyrics {
            source: LyricsSource::LyricsOvh,
            title: "Title".into(),
            artist: "Artist".into(),
            album: None,
            duration_secs: None,
            plain: Some("words".into()),
            synced: None,
            instrumental: false,
            source_url: None,
        };
        assert_eq!(lyrics.text(LyricsTextKind::Synced), Some("words"));
        assert!(lyrics.has_text());
    }

    #[test]
    fn instrumental_result_is_valid_without_text() {
        let lyrics = Lyrics {
            source: LyricsSource::Lrclib,
            title: "Track".into(),
            artist: "Artist".into(),
            album: None,
            duration_secs: None,
            plain: None,
            synced: None,
            instrumental: true,
            source_url: None,
        };
        assert!(lyrics.has_text());
    }
    #[test]
    fn parses_lrc_timestamps_and_multiple_tags() {
        let lines = parse_lrc("[ar:Artist]\n[offset:100]\n[00:01.20][00:02.3]Hello\n[01:03.456]World");
        assert_eq!(lines, vec![
            TimedLyricLine { timestamp_ms: 1_300, text: "Hello".into() },
            TimedLyricLine { timestamp_ms: 2_400, text: "Hello".into() },
            TimedLyricLine { timestamp_ms: 63_556, text: "World".into() },
        ]);
    }

    #[test]
    fn ignores_metadata_and_invalid_timestamps() {
        let lines = parse_lrc("[ti:Song]\n[00:99.00]bad\n[00:04]valid");
        assert_eq!(lines, vec![TimedLyricLine { timestamp_ms: 4_000, text: "valid".into() }]);
    }

}
