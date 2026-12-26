use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;

use crate::{Lyrics, LyricsMatch, LyricsQuery, LyricsSource};

#[derive(Debug)]
pub enum LyricsError {
    Network(String),
    Http { status: u16, message: String },
    Parse(String),
    UnsupportedSource(LyricsSource),
    NoSourcesEnabled,
}

impl fmt::Display for LyricsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(message) => write!(f, "lyrics network error: {message}"),
            Self::Http { status, message } => write!(f, "lyrics provider returned HTTP {status}: {message}"),
            Self::Parse(message) => write!(f, "lyrics response parse error: {message}"),
            Self::UnsupportedSource(source) => write!(f, "lyrics source {:?} is not available", source),
            Self::NoSourcesEnabled => write!(f, "no lyrics sources are enabled"),
        }
    }
}

impl std::error::Error for LyricsError {}

/// Adapter contract implemented by every lyrics service.
#[async_trait]
pub trait LyricsProvider: Send + Sync {
    fn source(&self) -> LyricsSource;
    async fn search(&self, query: &LyricsQuery) -> Result<Vec<LyricsMatch>, LyricsError>;
    async fn fetch(&self, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError>;
    async fn fetch_match(&self, _provider_id: &str) -> Result<Option<Lyrics>, LyricsError> {
        Ok(None)
    }
}

#[derive(Debug, Clone)]
pub struct LyricsEngineConfig {
    /// Source priority for automatic lookup. Only listed sources are queried.
    pub source_order: Vec<LyricsSource>,
    /// Maximum in-memory cached results. Zero disables cache writes.
    pub cache_capacity: usize,
}

impl Default for LyricsEngineConfig {
    fn default() -> Self {
        Self {
            source_order: vec![LyricsSource::NetEase, LyricsSource::Lrclib],
            cache_capacity: 128,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    source: LyricsSource,
    query: LyricsQuery,
}

/// Provider-agnostic lyrics engine. It does not depend on egui or application state.
pub struct LyricsEngine {
    providers: HashMap<LyricsSource, Arc<dyn LyricsProvider>>,
    config: LyricsEngineConfig,
    cache: RwLock<HashMap<CacheKey, Lyrics>>,
}

impl LyricsEngine {
    pub fn new(config: LyricsEngineConfig, providers: Vec<Arc<dyn LyricsProvider>>) -> Self {
        let providers = providers.into_iter().map(|p| (p.source(), p)).collect();
        Self { providers, config, cache: RwLock::new(HashMap::new()) }
    }

    pub fn available_sources(&self) -> Vec<LyricsSource> {
        self.config.source_order.iter().copied()
            .filter(|source| self.providers.contains_key(source))
            .collect()
    }

    pub async fn search(
        &self,
        source: LyricsSource,
        query: &LyricsQuery,
    ) -> Result<Vec<LyricsMatch>, LyricsError> {
        let provider = self.providers.get(&source)
            .ok_or(LyricsError::UnsupportedSource(source))?;
        provider.search(query).await
    }

    /// Fetch from one explicitly selected source.
    pub async fn fetch(
        &self,
        source: LyricsSource,
        query: &LyricsQuery,
    ) -> Result<Option<Lyrics>, LyricsError> {
        let key = CacheKey { source, query: query.clone() };
        if let Some(cached) = self.cache.read().ok().and_then(|c| c.get(&key).cloned()) {
            return Ok(Some(cached));
        }

        let provider = self.providers.get(&source)
            .ok_or(LyricsError::UnsupportedSource(source))?;
        let result = provider.fetch(query).await?;
        if let Some(lyrics) = &result {
            self.cache_result(key, lyrics.clone());
        }
        Ok(result)
    }

    /// Fetch a previously selected search result by the provider's stable identifier.
    pub async fn fetch_match(
        &self,
        source: LyricsSource,
        provider_id: &str,
    ) -> Result<Option<Lyrics>, LyricsError> {
        let provider = self.providers.get(&source)
            .ok_or(LyricsError::UnsupportedSource(source))?;
        provider.fetch_match(provider_id).await
    }

    /// Query NetEase and LRCLIB concurrently. Prefer whichever result contains timed lines;
    /// if neither is synchronized, prefer the first successful result in source order.
    pub async fn fetch_best(&self, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        let sources: Vec<_> = self.config.source_order.iter().copied()
            .filter(|source| self.providers.contains_key(source)).take(2).collect();
        if sources.is_empty() { return Err(LyricsError::NoSourcesEnabled); }
        if sources.len() == 1 { return self.fetch(sources[0], query).await; }

        let (first, second) = futures_util::future::join(
            self.fetch(sources[0], query),
            self.fetch(sources[1], query),
        ).await;
        let first = first.map_err(|error| error.to_string());
        let second = second.map_err(|error| error.to_string());

        let first_value = first.as_ref().ok().and_then(Option::as_ref);
        let second_value = second.as_ref().ok().and_then(Option::as_ref);
        let is_synced = |lyrics: &Lyrics| lyrics.synced.as_deref().is_some_and(|text| !crate::parse_lrc(text).is_empty());

        if let Some(lyrics) = first_value.filter(|lyrics| is_synced(lyrics)) { return Ok(Some(lyrics.clone())); }
        if let Some(lyrics) = second_value.filter(|lyrics| is_synced(lyrics)) { return Ok(Some(lyrics.clone())); }
        if let Some(lyrics) = first_value { return Ok(Some(lyrics.clone())); }
        if let Some(lyrics) = second_value { return Ok(Some(lyrics.clone())); }

        match (first, second) {
            (Err(a), Err(b)) => Err(LyricsError::Network(format!("NetEase: {a}; LRCLIB: {b}"))),
            (Err(error), Ok(None)) | (Ok(None), Err(error)) => Err(LyricsError::Network(error)),
            _ => Ok(None),
        }
    }

    /// Try enabled sources in configured priority order and return the first match.
    pub async fn fetch_first(
        &self,
        query: &LyricsQuery,
    ) -> Result<Option<Lyrics>, LyricsError> {
        let mut had_provider = false;
        for source in &self.config.source_order {
            if !self.providers.contains_key(source) { continue; }
            had_provider = true;
            if let Some(lyrics) = self.fetch(*source, query).await? {
                return Ok(Some(lyrics));
            }
        }
        if had_provider { Ok(None) } else { Err(LyricsError::NoSourcesEnabled) }
    }

    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.cache.write() {
            cache.clear();
        }
    }

    fn cache_result(&self, key: CacheKey, lyrics: Lyrics) {
        if self.config.cache_capacity == 0 { return; }
        if let Ok(mut cache) = self.cache.write() {
            if cache.len() >= self.config.cache_capacity {
                if let Some(oldest_key) = cache.keys().next().cloned() {
                    cache.remove(&oldest_key);
                }
            }
            cache.insert(key, lyrics);
        }
    }
}
