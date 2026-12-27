//! Подборки строятся общим ядром. Первая — быстрый выбор, остальные — миксы главной.
use crate::{Library, SongInfo};
use mcrate_core::{FeedSources, Subscriptions, Track, build_feed, quick_pick};
use std::time::{SystemTime, UNIX_EPOCH};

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
    let shelf = |mix: mcrate_core::Mix| Shelf { title: mix.title, tracks: mix.tracks.iter().map(SongInfo::from).collect() };
    shelves.extend(feed.mixes.into_iter().map(shelf));
    let mut picks: Vec<_> = feed.picks.into_iter().map(shelf).collect();
    if !feed.recent.is_empty() {
        picks.push(Shelf { title: "Снова в эфире".into(), tracks: feed.recent.iter().map(SongInfo::from).collect() });
    }
    if !quick.is_empty() && shelves.len() == 1 {
        shelves.push(Shelf { title: "Мой микс".into(), tracks: quick.iter().map(SongInfo::from).collect() });
    }
    (shelves, picks)
}
