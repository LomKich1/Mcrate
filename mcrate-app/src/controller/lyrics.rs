//! Application-side bridge to the independent `mcrate-lyrics` engine.
//!
//! Network requests are spawned on the Controller runtime. The UI only reads the
//! resulting state; the engine queries all configured providers automatically.

use std::sync::{Arc, mpsc};

use mcrate_core::{AlbumKind, ProviderKind, Track};
use mcrate_lyrics::{
    Lyrics, LyricsEngine, LyricsEngineConfig, LyricsError, LyricsQuery, TimedLyricLine,
    GeniusProvider, KugouProvider, LrclibProvider, NetEaseProvider,
};
use tokio::runtime::{Handle, Runtime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LyricsStatus {
    Idle,
    Loading,
    Loaded,
    NotFound,
    MissingMetadata,
    Unavailable,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackKey {
    provider: ProviderKind,
    id: String,
    title: String,
    artists: String,
    album: Option<String>,
    duration_secs: u32,
    artist_is_uploader: bool,
}

impl From<&Track> for TrackKey {
    fn from(track: &Track) -> Self {
        Self {
            provider: track.provider,
            id: track.id.clone(),
            title: track.title.clone(),
            artists: track.artists.join(", "),
            album: track.album.as_ref().map(|album| album.title.clone()),
            duration_secs: track.duration_secs,
            artist_is_uploader: track.artist_is_uploader,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RequestKey {
    track: TrackKey,
}

struct LyricsCompleted {
    key: RequestKey,
    result: Result<Option<Lyrics>, LyricsError>,
}

/// Runtime bridge and view state. This type deliberately knows nothing about egui.
pub(super) struct LyricsState {
    engine: Arc<LyricsEngine>,
    current_track: Option<TrackKey>,
    requested: Option<RequestKey>,
    task: Option<tokio::task::JoinHandle<()>>,
    lyrics: Option<Lyrics>,
    /// Разобранные строки текущего текста: разбор один раз по приходу ответа, а не каждый кадр.
    timed: Vec<TimedLyricLine>,
    pub(super) words: Vec<(u64, u64, String)>,
    pub(super) reference: Vec<(i64, String)>,
    status: LyricsStatus,
    tx: mpsc::Sender<LyricsCompleted>,
    rx: mpsc::Receiver<LyricsCompleted>,
    startup_error: Option<String>,
}

fn reference_rows(timed: &[TimedLyricLine], plain: &str) -> Vec<(i64, String)> {
    if !timed.is_empty() {
        return timed.iter().map(|line| (line.timestamp_ms as i64, line.text.clone())).collect();
    }
    plain.lines().map(str::trim).filter(|s| !s.is_empty() && !(s.starts_with('[') && s.ends_with(']')))
        .map(|s| (-1, s.to_owned())).collect()
}

impl LyricsState {
    pub(super) fn new(rt: &Runtime) -> Self {
        // reqwest may create runtime-bound cleanup tasks while building its client.
        let _guard = rt.enter();
        let mut providers: Vec<Arc<dyn mcrate_lyrics::LyricsProvider>> = Vec::new();
        let mut startup_errors = Vec::new();

        match LrclibProvider::new() {
            Ok(provider) => providers.push(Arc::new(provider)),
            Err(error) => startup_errors.push(format!("LRCLIB: {error}")),
        }
        match NetEaseProvider::new() {
            Ok(provider) => providers.push(Arc::new(provider)),
            Err(error) => startup_errors.push(format!("NetEase: {error}")),
        }

        match KugouProvider::new() {
            Ok(provider) => providers.push(Arc::new(provider)),
            Err(error) => startup_errors.push(format!("Kugou: {error}")),
        }
        match GeniusProvider::new() {
            Ok(provider) => providers.push(Arc::new(provider)),
            Err(error) => startup_errors.push(format!("Genius: {error}")),
        }

        let engine = Arc::new(LyricsEngine::new(LyricsEngineConfig::default(), providers));
        let (tx, rx) = mpsc::channel();

        Self {
            engine,
            current_track: None,
            requested: None,
            task: None,
            lyrics: None,
            timed: Vec::new(),
            words: Vec::new(),
            reference: Vec::new(),
            status: LyricsStatus::Idle,
            tx,
            rx,
            startup_error: if startup_errors.is_empty() { None } else { Some(startup_errors.join("; ")) },
        }
    }

    pub(super) fn lyrics(&self) -> Option<&Lyrics> {
        self.lyrics.as_ref()
    }

    pub(super) fn timed_lines(&self) -> &[TimedLyricLine] {
        if self.lyrics.is_some() { &self.timed } else { &[] }
    }

    pub(super) fn status(&self) -> &LyricsStatus {
        &self.status
    }

    pub(super) fn is_loading(&self) -> bool {
        self.status == LyricsStatus::Loading
    }

    pub(super) fn ensure_for_track(&mut self, track: Option<&Track>, handle: &Handle) {
        let Some(track) = track else {
            if let Some(task) = self.task.take() { task.abort(); }
            self.current_track = None;
            self.requested = None;
            self.lyrics = None;
            self.status = LyricsStatus::Idle;
            return;
        };

        let track_key = TrackKey::from(track);
        if self.current_track.as_ref() != Some(&track_key) {
            self.current_track = Some(track_key.clone());
            self.requested = None;
            self.lyrics = None;
            self.status = LyricsStatus::Idle;
        }

        let request_key = RequestKey { track: track_key };
        if self.requested.as_ref() == Some(&request_key) {
            return;
        }
        self.requested = Some(request_key.clone());

        let artist = track.artists.join(", ").trim().to_owned();
        if track.title.trim().is_empty() || (artist.is_empty() && track.provider != ProviderKind::SoundCloud) {
            self.status = LyricsStatus::MissingMetadata;
            return;
        }

        let mut query = LyricsQuery::new(track.title.trim(), artist);
        if track.provider == ProviderKind::SoundCloud && track.artist_is_uploader {
            // Do not let the lyrics providers treat a SoundCloud uploader username as an artist credit.
            query = query.with_unreliable_artist();
        }
        if let Some(album) = track.album.as_ref().filter(|album| album.kind == AlbumKind::Album) {
            if !album.title.trim().is_empty() {
                query = query.with_album(album.title.trim());
            }
        }
        if track.duration_secs > 0 {
            query = query.with_duration(track.duration_secs);
        }

        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        let key = request_key;
        self.status = LyricsStatus::Loading;
        if let Some(task) = self.task.take() { task.abort(); }
        self.task = Some(handle.spawn(async move {
            let result = engine.fetch_best(&query).await;
            let _ = tx.send(LyricsCompleted { key, result });
        }));
    }

    pub(super) fn poll(&mut self) {
        while let Ok(completed) = self.rx.try_recv() {
            if self.requested.as_ref() != Some(&completed.key) {
                continue;
            }
            let synced = completed.result.as_ref().ok().and_then(Option::as_ref).and_then(|l| l.synced.as_deref());
            self.timed = synced.map(mcrate_lyrics::parse_lrc).unwrap_or_default();
            self.words = synced.map(mcrate_lyrics::parse_word_times).unwrap_or_default();
            self.reference.clear();
            match completed.result {
                Ok(Some(lyrics)) => {
                    if self.words.is_empty() && !lyrics.instrumental {
                        self.reference = reference_rows(&self.timed, lyrics.plain.as_deref().unwrap_or_default());
                    }
                    self.lyrics = Some(lyrics);
                    self.status = LyricsStatus::Loaded;
                }
                Ok(None) => {
                    self.lyrics = None;
                    self.status = LyricsStatus::NotFound;
                }
                Err(error) => {
                    self.lyrics = None;
                    self.status = match error {
                        LyricsError::NoSourcesEnabled => LyricsStatus::Unavailable,
                        other => LyricsStatus::Error(other.to_string()),
                    };
                }
            }
        }
    }

    pub(super) fn startup_error(&self) -> Option<&str> {
        self.startup_error.as_deref()
    }
}
