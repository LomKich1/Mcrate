//! Фоновый сбор данных для рекомендаций: теги знакомых треков и кандидаты (похожие, треки подписок, поиск по тегам).

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use mcrate_core::{MusicProvider, Track};
use tokio::runtime::Handle;

/// Что спросить у сервиса.
#[derive(Debug, Default, Clone)]
pub struct DiscoveryPlan {
    /// Треки, теги которых ещё неизвестны.
    pub untagged: Vec<Track>,
    /// Треки, к которым искать похожие.
    pub seeds: Vec<Track>,
    /// Id авторов из подписок.
    pub artist_ids: Vec<String>,
    /// Любимые теги.
    pub tags: Vec<String>,
}

/// Что удалось получить. Ошибки отдельных запросов пропускаются: часть данных лучше, чем ничего.
#[derive(Debug, Default)]
pub struct DiscoveryResult {
    pub candidates: Vec<Track>,
    pub tags: Vec<(Track, Vec<String>)>,
}

/// Запускает план в фоне и отдаёт результат без ожидания.
pub struct Discovery {
    runtime: Handle,
    provider: Arc<dyn MusicProvider>,
    pending: Option<Receiver<DiscoveryResult>>,
}

impl Discovery {
    pub fn new(runtime: Handle, provider: Arc<dyn MusicProvider>) -> Self {
        Self { runtime, provider, pending: None }
    }

    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn start(&mut self, plan: DiscoveryPlan) {
        let (tx, rx) = channel();
        let provider = Arc::clone(&self.provider);
        self.runtime.spawn(async move {
            // Получатель мог исчезнуть (сброс данных): тогда результат просто не нужен.
            let _ = tx.send(collect(provider.as_ref(), plan).await);
        });
        self.pending = Some(rx);
    }

    pub fn poll(&mut self) -> Option<DiscoveryResult> {
        let result = self.pending.as_ref()?.try_recv();
        if matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
            return None;
        }
        self.pending = None;
        result.ok()
    }
}

/// Android ждёт результат на рабочем потоке UniFFI, ПК запускает этот же сбор через Discovery.
pub async fn collect(provider: &dyn MusicProvider, plan: DiscoveryPlan) -> DiscoveryResult {
    let mut found: Vec<Track> = Vec::new();
    for seed in &plan.seeds {
        found.extend(provider.similar_tracks(seed).await.unwrap_or_default());
    }
    for id in &plan.artist_ids {
        found.extend(provider.artist_top_tracks(id).await.unwrap_or_default());
    }
    for tag in &plan.tags {
        found.extend(provider.tracks_by_tag(tag).await.unwrap_or_default());
    }
    let mut seen = HashSet::new();
    found.retain(|t| seen.insert(t.id.clone()));
    let mut untagged = plan.untagged;
    untagged.extend(found.iter().filter(|t| !untagged.iter().any(|u| u.id == t.id)).cloned().collect::<Vec<_>>());
    let tags = provider.track_tags(&untagged).await.unwrap_or_default();
    DiscoveryResult { candidates: found, tags }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use mcrate_core::{ProviderError, ProviderKind, ProviderResult, StreamSource};

    struct Fake;

    #[async_trait]
    impl MusicProvider for Fake {
        fn kind(&self) -> ProviderKind {
            ProviderKind::SoundCloud
        }
        async fn search(&self, _query: &str) -> ProviderResult<Vec<Track>> {
            Ok(Vec::new())
        }
        async fn get_stream(&self, _track: &Track) -> ProviderResult<StreamSource> {
            Err(ProviderError::Unsupported)
        }
        async fn set_like(&self, _track: &Track, _liked: bool) -> ProviderResult<()> {
            Ok(())
        }
        async fn tracks_by_tag(&self, tag: &str) -> ProviderResult<Vec<Track>> {
            Ok(vec![Track { id: tag.into(), ..Track::default() }])
        }
        async fn track_tags(&self, tracks: &[Track]) -> ProviderResult<Vec<(Track, Vec<String>)>> {
            Ok(tracks.iter().map(|t| (t.clone(), vec!["x".into()])).collect())
        }
    }

    #[tokio::test]
    async fn failed_sources_do_not_lose_the_rest() {
        let plan = DiscoveryPlan { seeds: vec![Track::default()], tags: vec!["a".into(), "a".into()], ..Default::default() };
        let result = collect(&Fake, plan).await;
        assert_eq!(result.candidates.len(), 1);
        assert_eq!(result.tags.len(), 1);
    }
}
