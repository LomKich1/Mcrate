//! На границе с Kotlin остаются только метаданные, стабильный ключ и безопасный код ошибки.
//! Сетевые вызовы выполняются с Dispatchers.IO, общий Tokio обслуживает сокеты и фоновые задачи.

use std::path::PathBuf;
use std::sync::Arc;

use mcrate_core::{MusicProvider, ProviderError, ProviderKind, StreamSource, Track};
use mcrate_providers::{SoundCloudProvider, YoutubeMusicProvider};
use tokio::runtime::{Builder, Runtime};

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CatalogError {
    #[error("Сервис недоступен")]
    Network,
    #[error("Требуется вход или подтверждение на сайте сервиса")]
    Authorization,
    #[error("Трек защищён DRM")]
    Protected,
    #[error("Сервис не предоставил доступный поток или ответ")]
    Unavailable,
}

impl From<ProviderError> for CatalogError {
    fn from(value: ProviderError) -> Self {
        match value {
            ProviderError::Network(_) => Self::Network,
            ProviderError::NotAuthorized | ProviderError::BotCheck => Self::Authorization,
            ProviderError::Drm(_) => Self::Protected,
            _ => Self::Unavailable,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SongInfo {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub duration_ms: i64,
    pub album: Option<String>,
    pub artist_id: Option<String>,
    pub genres: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct PublicPlaylist {
    pub name: String,
    pub songs: Vec<SongInfo>,
}

#[derive(uniffi::Record)]
pub struct SearchPageResult {
    pub tracks: Vec<SongInfo>,
    pub next: Option<String>,
}

impl From<&Track> for SongInfo {
    fn from(track: &Track) -> Self {
        let cover = track.cover_url.clone().filter(|url| url.starts_with("https://") || track.provider == ProviderKind::Local);
        Self {
            id: format!("{}:{}", track.provider.key(), track.id),
            title: track.title.clone(),
            artist: track.artists.join(", "),
            cover,
            duration_ms: i64::from(track.duration_secs) * 1000,
            album: track.album.as_ref().map(|a| a.title.clone()),
            artist_id: track.artist_refs.first().and_then(|a| a.id.clone()),
            genres: track.genres.clone(),
        }
    }
}

pub(super) fn key(id: &str) -> Result<(ProviderKind, &str), CatalogError> {
    let (source, id) = id.split_once(':').ok_or(CatalogError::Unavailable)?;
    let kind = ProviderKind::from_key(source).ok_or(CatalogError::Unavailable)?;
    if id.is_empty() || (kind == ProviderKind::Local && !id.starts_with("content://")) {
        return Err(CatalogError::Unavailable);
    }
    Ok((kind, id))
}

/// Временный URL существует только пока Media3 готовит источник. Не добавлять Debug или сериализацию.
#[derive(uniffi::Record)]
pub struct AudioLocation {
    pub url: String,
    pub hls: bool,
}

fn location(source: StreamSource) -> Result<AudioLocation, CatalogError> {
    match source {
        StreamSource::DirectUrl(url) if url.starts_with("https://") => Ok(AudioLocation { url, hls: false }),
        StreamSource::HlsPlaylist(url) if url.starts_with("https://") => Ok(AudioLocation { url, hls: true }),
        StreamSource::DrmCenc { .. } => Err(CatalogError::Protected),
        _ => Err(CatalogError::Unavailable),
    }
}

/// У каждого запроса свой сигнал: новая строка ввода прерывает сеть и отложенные повторы.
#[derive(uniffi::Object)]
pub struct SearchJob(tokio::sync::Notify);

#[uniffi::export]
impl SearchJob {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> { Arc::new(Self(tokio::sync::Notify::new())) }
    pub fn cancel(&self) { self.0.notify_one(); }
}

impl SearchJob {
    pub(super) async fn run<T>(&self, future: impl std::future::Future<Output = Result<T, ProviderError>>) -> Result<T, CatalogError> {
        tokio::select! {
            biased;
            _ = self.0.notified() => Err(CatalogError::Unavailable),
            answer = tokio::time::timeout(mcrate_providers::search::SEARCH_WAIT + std::time::Duration::from_secs(5), future) => {
                answer.map_err(|_| CatalogError::Network)?.map_err(CatalogError::from)
            }
        }
    }
}

#[derive(uniffi::Object)]
pub struct OfflineDownload(mcrate_net::DownloadProgress);

#[uniffi::export]
impl OfflineDownload {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self(mcrate_net::DownloadProgress::new()))
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }
}

#[derive(uniffi::Object)]
pub struct OnlineCatalog {
    pub(super) runtime: Runtime,
    pub(super) lyrics: mcrate_lyrics::LyricsEngine,
    pub(super) soundcloud: SoundCloudProvider,
    youtube: YoutubeMusicProvider,
    sc_proxy: Option<String>,
    yt_proxy: Option<String>,
}

impl OnlineCatalog {
    pub(super) fn provider(&self, kind: ProviderKind) -> Result<&dyn MusicProvider, CatalogError> {
        match kind {
            ProviderKind::SoundCloud => Ok(&self.soundcloud),
            ProviderKind::YoutubeMusic => Ok(&self.youtube),
            _ => Err(CatalogError::Unavailable),
        }
    }
}

/// Подсказки из текущей выдачи: не отправляем введённый текст ещё одному сервису.
#[uniffi::export]
pub fn suggestions(query: String, tracks: Vec<SongInfo>) -> Vec<String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return vec![];
    }
    let mut seen = std::collections::HashSet::from([needle.clone()]);
    let mut options = Vec::new();
    for track in tracks.iter().take(20) {
        for text in [&track.artist, &track.title] {
            let label = text.trim();
            let key = label.to_lowercase();
            if !label.is_empty() && label.chars().count() <= 60 && seen.insert(key.clone()) {
                let rank = if key.starts_with(&needle) {
                    0
                } else if key.contains(&needle) {
                    1
                } else {
                    2
                };
                options.push((rank, label.to_string()));
            }
        }
    }
    options.sort_by_key(|(rank, _)| *rank);
    options.into_iter().take(6).map(|(_, text)| text).collect()
}

#[uniffi::export]
impl OnlineCatalog {
    #[uniffi::constructor]
    pub fn open(cache_dir: String) -> Result<Arc<Self>, CatalogError> {
        Self::routed(cache_dir, None, None)
    }

    #[uniffi::constructor]
    pub fn routed(cache_dir: String, sc_proxy: Option<String>, yt_proxy: Option<String>) -> Result<Arc<Self>, CatalogError> {
        let runtime = Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|_| CatalogError::Network)?;
        let mut soundcloud = SoundCloudProvider::new()?.with_client_id_file(PathBuf::from(cache_dir).join("soundcloud_client_id.txt"));
        let mut youtube = YoutubeMusicProvider::new()?;
        if sc_proxy.is_some() {
            soundcloud = soundcloud.with_http_client(mcrate_net::http::routed_client(sc_proxy.clone())?);
        }
        if yt_proxy.is_some() {
            youtube = youtube.with_http_client(mcrate_net::http::routed_client(yt_proxy.clone())?);
        }
        let lyrics = crate::lyrics::engine(&runtime);
        Ok(Arc::new(Self { runtime, lyrics, soundcloud, youtube, sc_proxy, yt_proxy }))
    }

    /// Проверяем выдачу гостевого каталога, не используем токены и историю пользователя.
    pub fn probe_service(&self, soundcloud: bool) -> bool {
        self.runtime.block_on(async {
            let search = async {
                if soundcloud {
                    self.soundcloud.search_page("Vivaldi", 0).await
                } else {
                    self.youtube.search_page("Vivaldi", None).await
                }
            };
            matches!(tokio::time::timeout(std::time::Duration::from_secs(if soundcloud { 9 } else { 6 }), search).await,
                Ok(Ok((rows, _))) if !rows.is_empty())
        })
    }

    /// Только метаданные публичного списка, в исходном порядке и без обращения к аккаунту.
    pub fn public_playlist(&self, service: String, link: String) -> Result<PublicPlaylist, CatalogError> {
        let (name, tracks) = match service.as_str() {
            "soundcloud" => self.runtime.block_on(self.soundcloud.public_playlist(&link))?,
            "youtube-music" => self.runtime.block_on(self.youtube.public_playlist(&link))?,
            _ => return Err(CatalogError::Unavailable),
        };
        Ok(PublicPlaylist { name, songs: tracks.iter().map(SongInfo::from).collect() })
    }

    pub fn search(&self, source: String, query: String) -> Result<Vec<SongInfo>, CatalogError> {
        let provider = self.provider(ProviderKind::from_key(&source).ok_or(CatalogError::Unavailable)?)?;
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let tracks = self.runtime.block_on(mcrate_providers::search::interactive(provider, &query))?;
        Ok(tracks.iter().map(SongInfo::from).collect())
    }

    pub fn search_page(&self, source: String, query: String, cursor: Option<String>, job: Arc<SearchJob>) -> Result<SearchPageResult, CatalogError> {
        if query.trim().is_empty() {
            return Ok(SearchPageResult { tracks: vec![], next: None });
        }
        let provider = self.provider(ProviderKind::from_key(&source).ok_or(CatalogError::Unavailable)?)?;
        let query = mcrate_core::track_query::TrackQuery::new(&query);
        let page = async {
            let (mut tracks, next) = match source.as_str() {
                "soundcloud" => {
                    let offset = cursor.as_deref().unwrap_or("0").parse().map_err(|_| ProviderError::Unsupported)?;
                    self.soundcloud.search_page(&query.primary, offset).await
                }
                "youtube-music" => self.youtube.search_page(&query.primary, cursor.as_deref()).await,
                _ => Err(ProviderError::Unsupported),
            }?;
            if cursor.is_none() {
                tracks = mcrate_providers::search::ranked(provider, &query, tracks).await;
            }
            Ok((tracks, next))
        };
        let (songs, next) = self.runtime.block_on(job.run(page))?;
        Ok(SearchPageResult {
            tracks: songs.iter().map(SongInfo::from).collect(),
            next: next.filter(|n| !n.is_empty() && Some(n) != cursor.as_ref()),
        })
    }

    /// Важно: пока идёт сеть, очередь, лайки и история не заблокированы.
    pub fn refresh_feed(&self, library: Arc<crate::MusicLibrary>) -> bool {
        let Some(plan) = crate::shelves::plan(&mut library.lock()) else { return false };
        let result = self.runtime.block_on(async {
            let collect = mcrate_providers::discovery::collect(&self.soundcloud, plan);
            tokio::time::timeout(std::time::Duration::from_secs(25), collect).await
        });
        let Ok(result) = result else { return false };
        library.lock().recommendations.apply(result)
    }

    /// В метаданные не попадают ни подпись ссылки, ни промежуточное имя файла.
    pub fn download_track(&self, media_id: String, destination: String, job: Arc<OfflineDownload>) -> Result<(), CatalogError> {
        let (provider, id) = key(&media_id)?;
        if job.0.is_cancelled() {
            return Err(CatalogError::Unavailable);
        }
        let original = if provider == ProviderKind::SoundCloud {
            self.runtime.block_on(self.soundcloud.downloadable_file(id)).ok().filter(|url| url.starts_with("https://"))
        } else {
            None
        };
        let source = if job.0.is_cancelled() {
            return Err(CatalogError::Unavailable);
        } else if let Some(url) = original {
            StreamSource::DirectUrl(url)
        } else {
            let stream = self.resolve(media_id)?;
            if stream.hls { StreamSource::HlsPlaylist(stream.url) } else { StreamSource::DirectUrl(stream.url) }
        };
        self.runtime.block_on(async {
            if job.0.is_cancelled() {
                return Err(CatalogError::Unavailable);
            }
            let proxy = if provider == ProviderKind::SoundCloud { &self.sc_proxy } else { &self.yt_proxy };
            let downloader = mcrate_net::StreamDownloader::with_client(mcrate_net::http::routed_client(proxy.clone())?);
            downloader.download_progressive(&source, std::path::Path::new(&destination), &job.0).await?;
            Ok(())
        })
    }

    pub fn resolve(&self, id: String) -> Result<AudioLocation, CatalogError> {
        let (kind, id) = key(&id)?;
        let provider = self.provider(kind)?;
        let track = Track { provider: kind, id: id.into(), ..Track::default() };
        self.runtime.block_on(async { location(provider.get_stream(&track).await?) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Реальная сеть, только метаданные публичных каталогов"]
    fn live_track_order() {
        let dir = std::env::temp_dir().join(format!("mcrate-query-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let catalog = OnlineCatalog::open(dir.to_string_lossy().into_owned()).unwrap();
        let mut complete = false;
        for source in ["soundcloud", "youtube-music"] {
            let mut ok = 0;
            for q in ["Кино Группа крови", "Группа крови — Кино", "группа крови кино"] {
                let result = catalog.search_page(source.into(), q.into(), None, SearchJob::new());
                let Ok(page) = result else { eprintln!("{source}: ошибка каталога"); break };
                let hit = page.tracks.iter().position(|song| {
                    let label = format!("{} {}", song.title, song.artist).to_lowercase();
                    ["кино", "группа", "крови"].iter().all(|word| label.contains(word))
                });
                eprintln!("{source}: {q}: {} результатов, первое совпадение: {:?}", page.tracks.len(), hit.map(|i| i + 1));
                ok += usize::from(hit.is_some());
            }
            complete |= ok == 3;
        }
        let _ = std::fs::remove_dir_all(dir);
        assert!(complete);
    }

    #[test]
    fn cancelled_search_drops_pending_requests() {
        let rt = Builder::new_current_thread().enable_all().build().unwrap();
        let job = SearchJob::new();
        job.cancel();
        let pending = std::future::pending::<Result<(), ProviderError>>();
        assert!(matches!(rt.block_on(job.run(pending)), Err(CatalogError::Unavailable)));
    }

    #[test]
    fn public_playlist_rejects_unknown_and_mismatched_services() {
        let catalog = OnlineCatalog::open(std::env::temp_dir().to_string_lossy().into_owned()).unwrap();
        for (service, link) in [
            ("soundcloud", "https://music.youtube.com/playlist?list=PLabc"),
            ("youtube-music", "https://soundcloud.com/example/sets/public"),
            ("youtube", "https://music.youtube.com/playlist?list=PLabc"),
        ] {
            assert!(matches!(catalog.public_playlist(service.into(), link.into()), Err(CatalogError::Unavailable)));
        }
    }

    #[test]
    fn cancelled_download_does_not_start_a_request_or_create_a_file() {
        let dir = std::env::temp_dir();
        let file = dir.join(format!("mcrate-cancelled-{}.part", std::process::id()));
        let catalog = OnlineCatalog::open(dir.to_string_lossy().into_owned()).unwrap();
        let job = OfflineDownload::new();
        job.cancel();
        let result = catalog.download_track("soundcloud:123".into(), file.to_string_lossy().into_owned(), job);
        assert!(matches!(result, Err(CatalogError::Unavailable)));
        assert!(!file.exists());
    }

    #[test]
    fn suggestions_prioritise_prefix_and_exclude_repetitions() {
        let song = SongInfo {
            id: "soundcloud:1".into(),
            title: "Волна".into(),
            artist: "Радио".into(),
            cover: None,
            duration_ms: 0,
            album: None,
            artist_id: None,
            genres: vec![],
        };
        assert_eq!(suggestions(" вол ".into(), vec![song.clone(), song.clone()]), ["Волна", "Радио"]);
        assert_eq!(suggestions("ВОЛНА".into(), vec![song]), ["Радио"]);
    }

    #[test]
    fn same_id_from_two_services_remains_distinct() {
        for provider in [ProviderKind::YoutubeMusic, ProviderKind::SoundCloud] {
            let track = Track { id: "123".into(), provider, ..Track::default() };
            assert_eq!(key(&SongInfo::from(&track).id).unwrap(), (provider, "123"));
        }
        assert!(key("local:https://example.org").is_err());
    }

    #[test]
    fn transport_requires_https_and_does_not_expose_provider_details() {
        assert!(location(StreamSource::HlsPlaylist("https://example.org/a".into())).unwrap().hls);
        assert!(!location(StreamSource::DirectUrl("https://example.org/b".into())).unwrap().hls);
        assert!(location(StreamSource::DirectUrl("http://example.org".into())).is_err());
        let error = CatalogError::from(ProviderError::Network("private-data".into()));
        assert!(!error.to_string().contains("private-data"));
    }
}
