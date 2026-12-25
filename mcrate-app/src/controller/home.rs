//! Лента главной: когда пересчитывать и когда спрашивать сервис. Сам подбор в ядре (`home_feed`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use mcrate_core::genres::now_secs;
use mcrate_core::{FeedSources, HomeFeed, ProviderKind, TagCache, Track, build_feed, paths, taste_profile};
use mcrate_providers::{Discovery, DiscoveryPlan};

use super::Controller;

/// Не чаще этого спрашиваем сервис сами, когда меняются лайки или подписки.
const REFRESH_EVERY: Duration = Duration::from_secs(15 * 60);
/// Ограничения одного запроса, чтобы не заваливать неофициальный API.
const MAX_UNTAGGED: usize = 200;
const MAX_SEEDS: usize = 5;
const MAX_ARTISTS: usize = 6;
const MAX_TAGS: usize = 4;

/// От чего зависит лента: изменилось хоть что-то, значит пересчитываем.
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    last_played: Option<String>,
    likes: usize,
    subscriptions: usize,
    library: usize,
    generation: u32,
}

/// Состояние ленты внутри контроллера.
pub(super) struct HomeState {
    tags: TagCache,
    discovery: Option<Discovery>,
    candidates: Vec<Track>,
    feed: Arc<HomeFeed>,
    stamp: Option<Stamp>,
    /// Растёт с каждым ответом сервиса.
    generation: u32,
    /// Когда спрашивали и сколько тогда было лайков и подписок.
    asked: Option<(Instant, usize, usize)>,
}

impl HomeState {
    pub(super) fn new(discovery: Option<Discovery>) -> Self {
        Self {
            tags: TagCache::open(paths::tags_file()),
            discovery,
            candidates: Vec::new(),
            feed: Default::default(),
            stamp: None,
            generation: 0,
            asked: None,
        }
    }

    /// Забыть всё (сброс данных). Незавершённый запрос отбрасывается вместе с приёмником.
    pub(super) fn reset(&mut self, discovery: Option<Discovery>) {
        *self = Self::new(discovery);
    }
}

impl Controller {
    /// Лента главной (дёшево копируется: `Arc`).
    pub(crate) fn home_feed(&self) -> Arc<HomeFeed> {
        Arc::clone(&self.home.feed)
    }

    /// Идёт ли подбор новых треков.
    pub(crate) fn home_loading(&self) -> bool {
        self.home.discovery.as_ref().is_some_and(Discovery::is_busy)
    }

    /// Кнопка «Обновить» на главной.
    pub(crate) fn refresh_recommendations(&mut self) {
        self.home.asked = None;
    }

    /// Каждый кадр: принять ответ, при необходимости спросить снова и пересчитать ленту.
    pub(super) fn poll_home(&mut self) {
        if let Some(result) = self.home.discovery.as_mut().and_then(Discovery::poll) {
            self.home.tags.record_many(&result.tags, now_secs());
            // Пустой ответ (нет сети) не стирает то, что уже есть.
            if !result.candidates.is_empty() {
                self.home.candidates = result.candidates;
            }
            self.home.generation += 1;
        }
        let stamp = Stamp {
            last_played: self.history.items().first().map(|t| t.id.clone()),
            likes: self.likes.items().len(),
            subscriptions: self.subscriptions.items().len(),
            library: self.library.len(),
            generation: self.home.generation,
        };
        self.ask_for_recommendations(&stamp);
        if self.home.stamp.as_ref() != Some(&stamp) {
            let tags = &self.home.tags;
            let feed = build_feed(&self.feed_sources(), &|t| tags.tags_of(t));
            self.home.feed = Arc::new(feed);
            self.home.stamp = Some(stamp);
        }
    }

    fn feed_sources(&self) -> FeedSources<'_> {
        FeedSources {
            history: &self.history,
            likes: &self.likes,
            subscriptions: &self.subscriptions,
            library: &self.library,
            candidates: &self.home.candidates,
            now: now_secs(),
        }
    }

    fn ask_for_recommendations(&mut self, stamp: &Stamp) {
        let due = match self.home.asked {
            None => true,
            Some((at, likes, subs)) => (likes, subs) != (stamp.likes, stamp.subscriptions) && at.elapsed() >= REFRESH_EVERY,
        };
        if !due || self.home.discovery.as_ref().is_none_or(Discovery::is_busy) {
            return;
        }
        let plan = self.discovery_plan();
        // Пока не из чего строить вкус, не спрашиваем: спросим, когда появятся лайки или подписки.
        if plan.seeds.is_empty() && plan.artist_ids.is_empty() && plan.tags.is_empty() {
            return;
        }
        if let Some(discovery) = &mut self.home.discovery {
            discovery.start(plan);
            self.home.asked = Some((Instant::now(), stamp.likes, stamp.subscriptions));
        }
    }

    fn discovery_plan(&self) -> DiscoveryPlan {
        let now = now_secs();
        let soundcloud = |t: &&Track| t.provider == ProviderKind::SoundCloud;
        let known = || self.likes.items().iter().chain(self.history.items()).filter(soundcloud);
        let mut untagged: Vec<Track> = Vec::new();
        for track in known().filter(|t| self.home.tags.needs_lookup(t, now)) {
            if untagged.len() < MAX_UNTAGGED && !untagged.iter().any(|u| u.id == track.id) {
                untagged.push(track.clone());
            }
        }
        // Затравки: недавно сыгранные и свежие лайки вперемешку.
        let mut seeds: Vec<Track> = Vec::new();
        let recent = self.history.items().iter().filter(soundcloud).take(MAX_SEEDS);
        let liked = self.likes.items().iter().filter(soundcloud).take(MAX_SEEDS);
        for track in recent.zip(liked).flat_map(|(a, b)| [a, b]).chain(known()) {
            if seeds.len() < MAX_SEEDS && !seeds.iter().any(|s| s.id == track.id) {
                seeds.push(track.clone());
            }
        }
        let artist_ids = self
            .subscriptions
            .items()
            .iter()
            .flat_map(|s| s.refs.iter().filter(|r| r.provider == ProviderKind::SoundCloud && s.scope.covers(r.provider)))
            .filter_map(|r| r.id.clone())
            .take(MAX_ARTISTS)
            .collect();
        let tags = taste_profile(&self.feed_sources(), &|t| self.home.tags.tags_of(t)).top(MAX_TAGS);
        DiscoveryPlan { untagged, seeds, artist_ids, tags }
    }
}
