//! Лента главной: когда пересчитывать и когда спрашивать сервис. Сам подбор в ядре (`home_feed`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mcrate_core::genres::now_secs;
use mcrate_core::tags::tag_key;
use mcrate_core::{ArtistRef, FeedSources, HomeFeed, Mix, ProviderKind, TagCache, Track, build_feed, paths, taste_profile};
use mcrate_providers::{AvatarLoader, Discovery, DiscoveryPlan, Page, PageLookup};

use super::Controller;

/// Не чаще этого спрашиваем сервис сами, когда меняются лайки или подписки.
const REFRESH_EVERY: Duration = Duration::from_secs(15 * 60);
/// Ограничения одного запроса, чтобы не заваливать неофициальный API.
const MAX_UNTAGGED: usize = 200;
const MAX_SEEDS: usize = 10;
const MAX_ARTISTS: usize = 6;
const MAX_TAGS: usize = 4;

/// От чего зависит лента: изменилось хоть что-то, значит пересчитываем.
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    last_played: Option<(ProviderKind, String)>,
    likes: usize,
    subscriptions: usize,
    library: usize,
    generation: u32,
}

/// Состояние ленты внутри контроллера.
pub(super) struct HomeState {
    tags: TagCache,
    discovery: Option<Discovery>,
    avatars: Option<AvatarLoader>,
    pages: Option<PageLookup>,
    candidates: Vec<Track>,
    feed: Arc<HomeFeed>,
    /// Обложка принадлежит тегу, а не позиции трека в меняющейся очереди рекомендаций.
    pick_covers: HashMap<String, Track>,
    stamp: Option<Stamp>,
    /// Растёт с каждым ответом сервиса.
    generation: u32,
    /// Когда спрашивали и сколько тогда было лайков и подписок.
    asked: Option<(Instant, usize, usize)>,
}

impl HomeState {
    pub(super) fn new(discovery: Option<Discovery>, avatars: Option<AvatarLoader>, pages: Option<PageLookup>) -> Self {
        Self {
            tags: TagCache::open(paths::tags_file()),
            discovery,
            avatars,
            pages,
            candidates: Vec::new(),
            feed: Default::default(),
            pick_covers: HashMap::new(),
            stamp: None,
            generation: 0,
            asked: None,
        }
    }

    /// Забыть всё (сброс данных). Незавершённый запрос отбрасывается вместе с приёмником.
    pub(super) fn reset(&mut self, discovery: Option<Discovery>, avatars: Option<AvatarLoader>, pages: Option<PageLookup>) {
        *self = Self::new(discovery, avatars, pages);
    }
}

/// Сохраняем обложку, пока видна подборка: после прослушивания её первый трек может даже выпасть из списка.
fn pick_covers(picks: &[Mix], previous: &mut HashMap<String, Track>) -> HashMap<String, Track> {
    let mut covers = HashMap::new();
    for mix in picks {
        let tag = tag_key(&mix.title);
        if let Some(cover) = previous.remove(&tag).or_else(|| mix.tracks.first().cloned()) {
            covers.insert(tag, cover);
        }
    }
    covers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_cover_survives_played_track_leaving_the_mix() {
        let mix = |id: &str| Mix { title: "Рок".into(), tracks: vec![Track { id: id.to_owned(), ..Default::default() }] };
        let mut covers = pick_covers(&[mix("old")], &mut HashMap::new());
        let updated = pick_covers(&[mix("new")], &mut covers);
        assert_eq!(updated[&tag_key("Рок")].id, "old");
    }
}

impl Controller {
    /// Обложка подборки не влияет на порядок воспроизведения.
    pub(crate) fn pick_cover(&self, mix: &Mix) -> Option<&Track> {
        self.home.pick_covers.get(&tag_key(&mix.title))
    }

    /// Лента главной (дёшево копируется: `Arc`).
    pub(crate) fn home_feed(&self) -> Arc<HomeFeed> {
        Arc::clone(&self.home.feed)
    }

    /// Идёт ли подбор новых треков.
    pub(crate) fn home_loading(&self) -> bool {
        self.home.discovery.as_ref().is_some_and(Discovery::is_busy)
    }

    /// Страница на SoundCloud (ссылка, картинка, описание). `None`: SoundCloud не подключён.
    pub(crate) fn page_info(&self, playlist: bool, id: &str) -> Option<Page> {
        self.home.pages.as_ref().map(|pages| pages.get(playlist, id))
    }

    pub(crate) fn pages_loading(&self) -> bool {
        self.home.pages.as_ref().is_some_and(PageLookup::is_busy)
    }

    /// Фото автора: из известного профиля, иначе запрашивается само. Пока его нет, `None`.
    pub(crate) fn artist_photo(&self, artist: &ArtistRef) -> Option<String> {
        let known = self.subscription_profile(artist).and_then(|info| info.avatar_url.clone());
        known.or_else(|| self.home.avatars.as_ref()?.url(artist))
    }

    /// Идёт ли загрузка фото авторов.
    pub(crate) fn avatars_loading(&self) -> bool {
        self.home.avatars.as_ref().is_some_and(AvatarLoader::is_busy)
    }

    /// Каждый кадр: принять ответ, при необходимости спросить снова и пересчитать ленту.
    pub(super) fn poll_home(&mut self) {
        if let Some(avatars) = &self.home.avatars {
            avatars.pump();
        }
        if let Some(result) = self.home.discovery.as_mut().and_then(Discovery::poll) {
            self.home.tags.record_many(&result.tags, now_secs());
            // Пустой ответ (нет сети) не стирает то, что уже есть.
            if !result.candidates.is_empty() {
                self.home.candidates = result.candidates;
            } else if let Some(asked) = &mut self.home.asked {
                // Не вышло: повторим через `REFRESH_EVERY`, даже если лайки не изменятся.
                (asked.1, asked.2) = (usize::MAX, usize::MAX);
            }
            self.home.generation += 1;
        }
        let stamp = Stamp {
            last_played: self.history.items().first().map(|t| (t.provider, t.id.clone())),
            likes: self.likes.items().len(),
            subscriptions: self.subscriptions.items().len(),
            library: self.library.len(),
            generation: self.home.generation,
        };
        self.ask_for_recommendations(&stamp);
        if self.home.stamp.as_ref() != Some(&stamp) {
            let tags = &self.home.tags;
            let feed = build_feed(&self.feed_sources(), &|t| tags.tags_of(t));
            self.home.pick_covers = pick_covers(&feed.picks, &mut self.home.pick_covers);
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
