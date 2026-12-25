//! Лента главного экрана: персональный микс, подборки по тегам, недавнее и любимые авторы.
//!
//! Всё считается локально. Вкус складывается из прослушиваний, лайков и подписок; кандидаты это свои файлы и треки,
//! которые приложение заранее получило у сервисов (`candidates`).

use std::collections::{HashMap, HashSet};

use crate::tags::{TasteProfile, tag_key};
use crate::{ArtistRef, History, Likes, ProviderKind, Subscriptions, Track, quick_pick};

/// Вес лайка.
const LIKE_WEIGHT: f64 = 2.0;
/// Суммарный вес одной подписки: делится между известными треками автора, чтобы большой каталог не задавил остальное.
const SUBSCRIPTION_WEIGHT: f64 = 2.0;
/// Прибавка к оценке нового трека, если автор в подписках.
const SUBSCRIBED_BONUS: f64 = 0.6;
/// За сколько секунд вес старого прослушивания падает вдвое (до половины исходного).
const HALF_LIFE_SECS: f64 = 30.0 * 24.0 * 60.0 * 60.0;
/// Прибавка подписке в списке любимых авторов.
const SUBSCRIBED_ARTIST_BONUS: f64 = 5.0;
const MIX_LEN: usize = 30;
const RECENT_LEN: usize = 14;
const ARTISTS_LEN: usize = 14;
const PICKS_MAX: usize = 6;
const PICK_LEN: usize = 40;
/// Меньше этого подборка по тегу не показывается.
const PICK_MIN: usize = 3;
/// Сколько треков одного автора берём в новые рекомендации.
const PER_ARTIST: usize = 3;

/// Данные владельца, из которых строится лента.
pub struct FeedSources<'a> {
    pub history: &'a History,
    pub likes: &'a Likes,
    pub subscriptions: &'a Subscriptions,
    /// Свои файлы.
    pub library: &'a [Track],
    /// Треки, полученные у сервисов для рекомендаций.
    pub candidates: &'a [Track],
    /// Сейчас, секунды Unix.
    pub now: u64,
}

/// Подборка по одному тегу.
#[derive(Debug, Clone)]
pub struct TagMix {
    pub tag: String,
    pub tracks: Vec<Track>,
}

/// Любимый автор и трек, чья обложка годится вместо фото.
#[derive(Debug, Clone)]
pub struct FeedArtist {
    pub artist: ArtistRef,
    pub sample: Option<Track>,
}

/// Готовая лента.
#[derive(Debug, Clone, Default)]
pub struct HomeFeed {
    pub mix: Vec<Track>,
    pub recent: Vec<Track>,
    pub picks: Vec<TagMix>,
    pub artists: Vec<FeedArtist>,
    /// Главные теги вкуса.
    pub top_tags: Vec<String>,
}

type Key = (ProviderKind, String);

fn key(track: &Track) -> Key {
    (track.provider, track.id.clone())
}

fn refs_of(track: &Track) -> Vec<ArtistRef> {
    if track.artist_refs.is_empty() {
        return track.artists.iter().map(|n| ArtistRef::new(n.as_str(), track.provider, None)).collect();
    }
    track.artist_refs.clone()
}

fn subscribed(subs: &Subscriptions, track: &Track) -> bool {
    refs_of(track).iter().any(|a| subs.is_subscribed(a))
}

/// Вес каждого знакомого трека (сыгранного или лайкнутого).
fn known_weights(src: &FeedSources) -> Vec<(Track, f64)> {
    let mut out: Vec<(Track, f64)> = Vec::new();
    let mut at: HashMap<Key, usize> = HashMap::new();
    for (track, stats) in src.history.entries() {
        let age = src.now.saturating_sub(stats.last_played) as f64;
        let fresh = 0.5 + 0.5 * 0.5f64.powf(age / HALF_LIFE_SECS);
        at.insert(key(track), out.len());
        out.push((track.clone(), f64::from(stats.plays).ln_1p() * fresh));
    }
    for track in src.likes.items() {
        match at.get(&key(track)) {
            Some(&i) => out[i].1 += LIKE_WEIGHT,
            None => {
                at.insert(key(track), out.len());
                out.push((track.clone(), LIKE_WEIGHT));
            }
        }
    }
    out
}

/// Профиль вкуса по тегам: знакомые треки плюс треки авторов из подписок.
pub fn taste_profile(src: &FeedSources, tags_of: &dyn Fn(&Track) -> Vec<String>) -> TasteProfile {
    let mut profile = TasteProfile::default();
    for (track, weight) in known_weights(src) {
        profile.add(&tags_of(&track), weight);
    }
    let mut by_artist: HashMap<String, Vec<&Track>> = HashMap::new();
    for track in src.candidates.iter().chain(src.library).filter(|t| subscribed(src.subscriptions, t)) {
        let name = track.artists.first().map(|n| n.to_lowercase()).unwrap_or_default();
        by_artist.entry(name).or_default().push(track);
    }
    for tracks in by_artist.values() {
        for track in tracks {
            profile.add(&tags_of(track), SUBSCRIPTION_WEIGHT / tracks.len() as f64);
        }
    }
    profile
}

/// Незнакомые треки, лучшие первыми.
fn discoveries(src: &FeedSources, profile: &TasteProfile, tags_of: &dyn Fn(&Track) -> Vec<String>) -> Vec<Track> {
    let mut seen: HashSet<Key> = known_weights(src).iter().map(|(t, _)| key(t)).collect();
    let mut scored: Vec<(f64, &Track)> = Vec::new();
    for track in src.candidates.iter().chain(src.library) {
        if seen.insert(key(track)) {
            let bonus = if subscribed(src.subscriptions, track) { SUBSCRIBED_BONUS } else { 0.0 };
            scored.push((profile.score(&tags_of(track)) + bonus, track));
        }
    }
    // Сортировка устойчивая: при равной оценке остаётся порядок сервиса (у похожих треков он осмысленный).
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    scored
        .into_iter()
        .filter(|(_, t)| {
            let n = per_artist.entry(t.artists.first().map(|a| a.to_lowercase()).unwrap_or_default()).or_insert(0);
            *n += 1;
            *n <= PER_ARTIST
        })
        .map(|(_, t)| t.clone())
        .collect()
}

/// Чередует два новых трека и один знакомый, без повторов.
fn blend(new: &[Track], familiar: &[Track], limit: usize) -> Vec<Track> {
    let (mut new, mut familiar) = (new.iter(), familiar.iter());
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    loop {
        let step: Vec<&Track> = new.by_ref().take(2).chain(familiar.next()).collect();
        if step.is_empty() || out.len() >= limit {
            break;
        }
        out.extend(step.into_iter().filter(|t| seen.insert(key(t))).cloned());
    }
    out.truncate(limit);
    out
}

fn tag_mixes(profile: &TasteProfile, new: &[Track], familiar: &[Track], tags_of: &dyn Fn(&Track) -> Vec<String>) -> Vec<TagMix> {
    let mut used: HashSet<Key> = HashSet::new();
    let mut mixes = Vec::new();
    for tag in profile.top(PICKS_MAX * 3) {
        let wanted = tag_key(&tag);
        let has = |t: &&Track| tags_of(t).iter().any(|x| tag_key(x) == wanted);
        let new: Vec<Track> = new.iter().filter(has).cloned().collect();
        let familiar: Vec<Track> = familiar.iter().filter(has).cloned().collect();
        let tracks = blend(&new, &familiar, PICK_LEN);
        // Подборка из тех же треков, что уже есть в предыдущих, не нужна.
        let fresh = tracks.iter().filter(|t| !used.contains(&key(t))).count();
        if tracks.len() < PICK_MIN || fresh * 2 < tracks.len() {
            continue;
        }
        used.extend(tracks.iter().map(key));
        mixes.push(TagMix { tag, tracks });
        if mixes.len() == PICKS_MAX {
            break;
        }
    }
    mixes
}

fn favourite_artists(src: &FeedSources) -> Vec<FeedArtist> {
    let mut found: Vec<(FeedArtist, f64)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut add = |artist: ArtistRef, sample: Option<&Track>, weight: f64| {
        let name = artist.name.trim().to_lowercase();
        if name.is_empty() {
            return;
        }
        let i = *at.entry(name).or_insert_with(|| {
            found.push((FeedArtist { artist, sample: None }, 0.0));
            found.len() - 1
        });
        found[i].1 += weight;
        if found[i].0.sample.is_none() {
            found[i].0.sample = sample.cloned();
        }
    };
    for sub in src.subscriptions.items() {
        if let Some(artist) = sub.refs.iter().find(|r| sub.scope.covers(r.provider)) {
            add(artist.clone(), None, SUBSCRIBED_ARTIST_BONUS);
        }
    }
    for (track, weight) in known_weights(src) {
        if let Some(artist) = refs_of(&track).into_iter().next() {
            add(artist, Some(&track), weight);
        }
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.artist.name.cmp(&b.0.artist.name)));
    found.into_iter().take(ARTISTS_LEN).map(|(artist, _)| artist).collect()
}

/// Строит всю ленту.
pub fn build_feed(src: &FeedSources, tags_of: &dyn Fn(&Track) -> Vec<String>) -> HomeFeed {
    let profile = taste_profile(src, tags_of);
    let new = discoveries(src, &profile, tags_of);
    let familiar = quick_pick(src.history, src.likes, src.subscriptions, src.now, 200);
    HomeFeed {
        mix: blend(&new, &familiar, MIX_LEN),
        recent: src.history.items().iter().take(RECENT_LEN).cloned().collect(),
        picks: tag_mixes(&profile, &new, &familiar, tags_of),
        artists: favourite_artists(src),
        top_tags: profile.top(3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scope;

    const NOW: u64 = 10_000_000;

    fn track(id: &str, artist: &str, tag: &str) -> Track {
        Track {
            id: id.into(),
            provider: ProviderKind::SoundCloud,
            artists: vec![artist.into()],
            genres: vec![tag.into()],
            ..Track::default()
        }
    }

    fn feed(history: &History, subs: &Subscriptions, candidates: &[Track]) -> HomeFeed {
        let likes = Likes::open(None);
        let src = FeedSources { history, likes: &likes, subscriptions: subs, library: &[], candidates, now: NOW };
        build_feed(&src, &|t| t.genres.clone())
    }

    #[test]
    fn empty_data_gives_empty_feed() {
        let f = feed(&History::open(None), &Subscriptions::open(None), &[]);
        assert!(f.mix.is_empty() && f.picks.is_empty() && f.artists.is_empty());
    }

    #[test]
    fn candidates_with_listened_tags_come_first() {
        let mut h = History::open(None);
        h.push_at(track("heard", "A", "phonk"), NOW);
        let f = feed(&h, &Subscriptions::open(None), &[track("jazz", "B", "jazz"), track("phonk", "C", "phonk")]);
        assert_eq!(f.mix[0].id, "phonk");
        assert_eq!(f.top_tags, ["phonk"]);
    }

    #[test]
    fn subscription_alone_shapes_the_taste() {
        let mut subs = Subscriptions::open(None);
        subs.subscribe(&ArtistRef::new("Fav", ProviderKind::SoundCloud, None), Scope::All);
        let candidates = [track("x", "Other", "polka"), track("y", "Fav", "dnb")];
        let f = feed(&History::open(None), &subs, &candidates);
        assert_eq!(f.mix[0].id, "y");
        assert_eq!(f.top_tags, ["dnb"]);
        assert_eq!(f.artists[0].artist.name, "Fav");
    }

    #[test]
    fn tag_mix_needs_enough_tracks() {
        let mut h = History::open(None);
        h.push_at(track("1", "A", "phonk"), NOW);
        let subs = Subscriptions::open(None);
        assert!(feed(&h, &subs, &[]).picks.is_empty());
        let f = feed(&h, &subs, &[track("2", "B", "phonk"), track("3", "C", "phonk")]);
        assert_eq!(f.picks.len(), 1);
        assert_eq!(f.picks[0].tracks.len(), 3);
    }
}
