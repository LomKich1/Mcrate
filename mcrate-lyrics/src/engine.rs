//! Выбор лучшего текста среди всех источников и кэш.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures_util::future::join_all;

use crate::matching::{score, TrackTiming};
use crate::title::{is_tempo_changed, search_terms};
use crate::{parse_lrc, Lyrics, LyricsCandidate, LyricsError, LyricsQuery, LyricsSource, SearchTerm};

/// При такой оценке остальные гипотезы уже не проверяются.
const CONFIDENT_SCORE: f32 = 0.93;
/// Синхронный текст предпочитается, если его оценка уступает лучшей не больше чем на это.
const SYNCED_MARGIN: f32 = 0.08;
/// Сколько лучших кандидатов источника пробовать, пока не найдётся текст.
const MAX_FETCHES: usize = 3;
/// Расхождение длительности, после которого метки времени считаются чужими, с.
const MAX_SYNC_DELTA_SECS: u32 = 6;

/// Контракт источника: только сеть и разбор ответа, без выбора совпадения.
#[async_trait]
pub trait LyricsProvider: Send + Sync {
    fn source(&self) -> LyricsSource;
    /// Бывает ли у источника синхронный текст. Если нет, хватает первого найденного.
    fn has_synced(&self) -> bool {
        true
    }
    async fn search(&self, term: &SearchTerm) -> Result<Vec<LyricsCandidate>, LyricsError>;
    async fn fetch(&self, candidate: &LyricsCandidate) -> Result<Option<Lyrics>, LyricsError>;
}

#[derive(Debug, Clone)]
pub struct LyricsEngineConfig {
    /// Приоритет источников при равных оценках.
    pub source_order: Vec<LyricsSource>,
    /// Размер кэша в памяти; ноль отключает его.
    pub cache_capacity: usize,
}

impl Default for LyricsEngineConfig {
    fn default() -> Self {
        Self {
            source_order: vec![
                LyricsSource::Lrclib,
                LyricsSource::NetEase,
                LyricsSource::Kugou,
                LyricsSource::Genius,
            ],
            cache_capacity: 128,
        }
    }
}

struct Scored {
    score: f32,
    lyrics: Lyrics,
}

pub struct LyricsEngine {
    providers: Vec<Arc<dyn LyricsProvider>>,
    cache_capacity: usize,
    /// Новые записи в конце, вытесняется самая давно использованная.
    cache: Mutex<VecDeque<(LyricsQuery, Lyrics)>>,
}

impl LyricsEngine {
    pub fn new(config: LyricsEngineConfig, providers: Vec<Arc<dyn LyricsProvider>>) -> Self {
        let providers = config
            .source_order
            .iter()
            .filter_map(|source| providers.iter().find(|p| p.source() == *source).cloned())
            .collect();
        Self { providers, cache_capacity: config.cache_capacity, cache: Mutex::new(VecDeque::new()) }
    }

    /// Опрашивает все источники одновременно. Ошибка одного не мешает остальным.
    pub async fn fetch_best(&self, query: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        if self.providers.is_empty() {
            return Err(LyricsError::NoSourcesEnabled);
        }
        if let Some(cached) = self.cached(query) {
            return Ok(Some(cached));
        }
        let terms = search_terms(query);
        let lookups = self.providers.iter().map(|p| lookup(p.as_ref(), query, &terms));
        let mut found = Vec::new();
        let mut failure = None;
        for result in join_all(lookups).await {
            match result {
                Ok(Some(scored)) => found.push(scored),
                Ok(None) => {}
                Err(error) => failure = Some(error),
            }
        }
        match choose(found) {
            Some(lyrics) => {
                self.remember(query, &lyrics);
                Ok(Some(lyrics))
            }
            None => failure.map_or(Ok(None), Err),
        }
    }

    /// Очистка полученных текстов не затрагивает настройки источников.
    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.cache.lock() { cache.clear(); }
    }

    fn cached(&self, query: &LyricsQuery) -> Option<Lyrics> {
        let mut cache = self.cache.lock().ok()?;
        let index = cache.iter().position(|(key, _)| key == query)?;
        let entry = cache.remove(index)?;
        let lyrics = entry.1.clone();
        cache.push_back(entry);
        Some(lyrics)
    }

    fn remember(&self, query: &LyricsQuery, lyrics: &Lyrics) {
        let Ok(mut cache) = self.cache.lock() else { return };
        cache.push_back((query.clone(), lyrics.clone()));
        while cache.len() > self.cache_capacity {
            cache.pop_front();
        }
    }
}

/// Кандидаты одного источника по всем гипотезам, лучшие первыми.
async fn rank(
    provider: &dyn LyricsProvider,
    terms: &[SearchTerm],
    timing: TrackTiming,
) -> (Vec<(f32, LyricsCandidate)>, Option<LyricsError>) {
    let mut ranked: Vec<(f32, LyricsCandidate)> = Vec::new();
    let mut failure = None;
    for term in terms {
        match provider.search(term).await {
            Ok(found) => ranked.extend(
                found.into_iter().filter_map(|c| Some((score(term, &c, timing)?, c))),
            ),
            Err(error) => failure = Some(error),
        }
        if ranked.iter().any(|(s, _)| *s >= CONFIDENT_SCORE) {
            break;
        }
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen = std::collections::HashSet::new();
    ranked.retain(|(_, c)| seen.insert(c.id.clone()));
    (ranked, failure)
}

async fn lookup(
    provider: &dyn LyricsProvider,
    query: &LyricsQuery,
    terms: &[SearchTerm],
) -> Result<Option<Scored>, LyricsError> {
    let timing = TrackTiming {
        duration_secs: query.duration_secs,
        tempo_changed: is_tempo_changed(&query.title),
    };
    let (ranked, mut failure) = rank(provider, terms, timing).await;
    let mut plain_only: Option<Scored> = None;
    for (score, candidate) in ranked.into_iter().take(MAX_FETCHES) {
        match provider.fetch(&candidate).await {
            Ok(Some(mut lyrics)) if lyrics.has_text() => {
                drop_foreign_timing(&mut lyrics, timing);
                if is_synced(&lyrics) || !provider.has_synced() {
                    return Ok(Some(Scored { score, lyrics }));
                }
                if lyrics.has_text() {
                    plain_only.get_or_insert(Scored { score, lyrics });
                }
            }
            Ok(_) => {}
            Err(error) => failure = Some(error),
        }
    }
    match plain_only {
        Some(scored) => Ok(Some(scored)),
        None => failure.map_or(Ok(None), Err),
    }
}

fn is_synced(lyrics: &Lyrics) -> bool {
    lyrics.synced.as_deref().is_some_and(|text| !parse_lrc(text).is_empty())
}

/// Убирает метки времени от версии с другой длительностью или темпом, оставляя обычный текст.
fn drop_foreign_timing(lyrics: &mut Lyrics, timing: TrackTiming) {
    let far = matches!(
        (timing.duration_secs, lyrics.duration_secs),
        (Some(a), Some(b)) if a.abs_diff(b) > MAX_SYNC_DELTA_SECS
    );
    if (far || timing.tempo_changed) && lyrics.synced.is_some() {
        let synced = lyrics.synced.take().unwrap_or_default();
        lyrics.plain.get_or_insert_with(|| crate::lrc::plain_from_lrc(&synced));
    }
}

/// `found` идёт в порядке приоритета источников.
fn choose(found: Vec<Scored>) -> Option<Lyrics> {
    let best = found.iter().map(|s| s.score).fold(0.0, f32::max);
    let close = |s: &Scored| s.score >= best - SYNCED_MARGIN;
    let index = found
        .iter()
        .position(|s| close(s) && is_synced(&s.lyrics))
        .or_else(|| found.iter().position(|s| s.score >= best))?;
    found.into_iter().nth(index).map(|s| s.lyrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scored(score: f32, synced: Option<&str>) -> Scored {
        let lyrics = Lyrics {
            source: LyricsSource::Lrclib,
            title: score.to_string(),
            artist: String::new(),
            album: None,
            duration_secs: Some(200),
            plain: Some("text".into()),
            synced: synced.map(Into::into),
            instrumental: false,
            source_url: None,
        };
        Scored { score, lyrics }
    }

    #[test]
    fn clear_cache_removes_saved_service_results() {
        let engine = LyricsEngine::new(LyricsEngineConfig::default(), vec![]);
        let query = LyricsQuery::new("Тест", "Автор");
        engine.remember(&query, &scored(1.0, None).lyrics);
        assert!(engine.cached(&query).is_some());
        engine.clear_cache();
        assert!(engine.cached(&query).is_none());
    }

    #[test]
    fn synced_wins_only_when_score_is_close() {
        let close = choose(vec![scored(0.95, None), scored(0.9, Some("[00:01]a"))]);
        assert!(close.is_some_and(|l| l.synced.is_some()));
        let far = choose(vec![scored(0.95, None), scored(0.7, Some("[00:01]a"))]);
        assert!(far.is_some_and(|l| l.synced.is_none()));
    }

    #[test]
    fn foreign_timing_is_dropped() {
        let mut lyrics = scored(1.0, Some("[00:01]a")).lyrics;
        let timing = TrackTiming { duration_secs: Some(240), tempo_changed: false };
        drop_foreign_timing(&mut lyrics, timing);
        assert!(lyrics.synced.is_none() && lyrics.plain.is_some());
    }
}
