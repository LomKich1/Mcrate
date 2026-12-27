//! Подборки строятся общим ядром. Первая — быстрый выбор, остальные — миксы главной.
use crate::{Library, SongInfo};
use mcrate_core::{FeedSources, Subscriptions, Track, build_feed, quick_pick};
use mcrate_core::{ProviderKind, TagCache, genres::now_secs, taste_profile};
use mcrate_providers::{DiscoveryPlan, DiscoveryResult};
use std::time::{Duration, Instant};

pub(super) struct Recommendations {
    pub candidates: Vec<Track>,
    tags: TagCache,
    last: Option<Instant>,
}

impl Recommendations {
    pub fn open(path: std::path::PathBuf) -> Self {
        Self { candidates: vec![], tags: TagCache::open(Some(path)), last: None }
    }

    pub fn apply(&mut self, result: DiscoveryResult) -> bool {
        if result.candidates.is_empty() && result.tags.is_empty() {
            return false;
        }
        self.tags.record_many(&result.tags, now_secs());
        if !result.candidates.is_empty() {
            self.candidates = result.candidates;
            for t in &mut self.candidates {
                t.genres = self.tags.tags_of(t);
            }
        }
        true
    }
}

/// Чередуем свежие лайки и историю, как в controller/home.rs. Не отправляем ни локальные файлы, ни их теги.
pub(super) fn plan(state: &mut Library) -> Option<DiscoveryPlan> {
    let rec = &mut state.recommendations;
    if rec.last.is_some_and(|at| at.elapsed() < Duration::from_secs(15 * 60)) {
        return None;
    }
    let sc = |t: &&Track| t.provider == ProviderKind::SoundCloud;
    let recent = state.history.items().iter().filter(sc);
    let liked = state.likes.items().iter().filter(sc);
    let mixed = recent.clone().zip(liked.clone()).flat_map(|(a, b)| [a, b]);
    let mut seen = std::collections::HashSet::new();
    let known: Vec<_> = mixed.chain(recent).chain(liked).filter(|t| seen.insert(t.id.clone())).take(200).cloned().collect();
    if known.is_empty() {
        return None;
    }
    rec.last = Some(Instant::now());
    let now = now_secs();
    let src = FeedSources {
        history: &state.history,
        likes: &state.likes,
        subscriptions: &Subscriptions::open(None),
        library: &[],
        candidates: &[],
        now,
    };
    let tags = taste_profile(&src, &|t| if t.provider == ProviderKind::SoundCloud { rec.tags.tags_of(t) } else { vec![] }).top(4);
    let seeds = known.iter().take(10).cloned().collect();
    let untagged = known.into_iter().filter(|t| rec.tags.needs_lookup(t, now)).collect();
    Some(DiscoveryPlan { untagged, seeds, tags, artist_ids: vec![] })
}

#[derive(uniffi::Record)]
pub struct Shelf {
    pub title: String,
    pub tracks: Vec<SongInfo>,
}

/// Не смешиваем одноимённые релизы разных авторов и не считаем трек дважды из-за лайка.
pub(super) fn grouped(state: &Library, library: &[Track]) -> (Vec<Shelf>, Vec<Shelf>) {
    use std::collections::{BTreeMap, HashSet};
    let mut albums: BTreeMap<(String, String), Shelf> = BTreeMap::new();
    let mut artists: BTreeMap<String, Shelf> = BTreeMap::new();
    let mut seen = HashSet::new();
    let pool = library
        .iter()
        .chain(state.downloads.items())
        .chain(state.likes.items())
        .chain(state.history.items())
        .chain(state.playlists.list().iter().flat_map(|p| &p.tracks));
    for item in pool {
        if !seen.insert((item.provider, &item.id)) {
            continue;
        }
        let song = SongInfo::from(item);
        let artist = song.artist.trim().to_lowercase();
        if !artist.is_empty() {
            artists.entry(artist.clone()).or_insert_with(|| Shelf { title: song.artist.clone(), tracks: vec![] }).tracks.push(song.clone());
        }
        if let Some(title) = song.album.clone() {
            albums.entry((title.trim().to_lowercase(), artist)).or_insert_with(|| Shelf { title, tracks: vec![] }).tracks.push(song);
        }
    }
    (albums.into_values().collect(), artists.into_values().collect())
}

pub(super) fn build(state: &Library, library: &[Track]) -> (Vec<Shelf>, Vec<Shelf>) {
    let now = now_secs();
    let subscriptions = Subscriptions::open(None);
    let mut candidates = state.recommendations.candidates.clone();
    candidates.extend(state.queue.snapshot().items);
    let src =
        FeedSources { history: &state.history, likes: &state.likes, subscriptions: &subscriptions, library, candidates: &candidates, now };
    let feed = build_feed(&src, &|t| state.recommendations.tags.tags_of(t));
    let mut quick = quick_pick(src.history, src.likes, &subscriptions, now, 20);
    if quick.is_empty() {
        quick.extend(library.iter().take(20).cloned());
    }
    let mut shelves = vec![Shelf { title: "Быстрый выбор".into(), tracks: quick.iter().map(SongInfo::from).collect() }];
    let shelf = |mix: mcrate_core::Mix| Shelf { title: mix.title, tracks: mix.tracks.iter().map(SongInfo::from).collect() };
    shelves.extend(feed.mixes.into_iter().map(shelf));
    let mut picks: Vec<_> = feed.picks.into_iter().map(shelf).collect();
    if picks.is_empty() && !feed.recent.is_empty() {
        picks.push(Shelf { title: "Снова в эфире".into(), tracks: feed.recent.iter().map(SongInfo::from).collect() });
    }
    if !quick.is_empty() && shelves.len() == 1 {
        shelves.push(Shelf { title: "Мой микс".into(), tracks: quick.iter().map(SongInfo::from).collect() });
    }
    (shelves, picks)
}
