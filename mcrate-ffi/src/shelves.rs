//! Подборки строятся общим ядром. Первая — быстрый выбор, остальные — миксы главной.
use crate::{Library, SongInfo};
use mcrate_core::{FeedSources, Subscriptions, Track, build_feed, quick_pick};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(uniffi::Record)]
pub struct Shelf {
    pub title: String,
    pub tracks: Vec<SongInfo>,
}

pub(super) fn build(state: &Library, library: &[Track]) -> Vec<Shelf> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let subscriptions = Subscriptions::open(None);
    let candidates = state.queue.snapshot().items;
    let src =
        FeedSources { history: &state.history, likes: &state.likes, subscriptions: &subscriptions, library, candidates: &candidates, now };
    let feed = build_feed(&src, &|t| t.genres.clone());
    let mut quick = quick_pick(src.history, src.likes, &subscriptions, now, 20);
    if quick.is_empty() {
        quick.extend(library.iter().take(20).cloned());
    }
    let mut shelves = vec![Shelf { title: "Быстрый выбор".into(), tracks: quick.iter().map(SongInfo::from).collect() }];
    for mix in feed.picks.into_iter().chain(feed.mixes) {
        shelves.push(Shelf { title: mix.title, tracks: mix.tracks.iter().map(SongInfo::from).collect() });
    }
    shelves
}
