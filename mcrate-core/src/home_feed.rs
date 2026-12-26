//! Лента главного экрана: подборки по тегам, миксы по авторам, недавнее и любимые авторы.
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
/// Сколько миксов по авторам показываем и сколько в каждом треков.
const MIXES_MAX: usize = 10;
const MIX_LEN: usize = 30;
/// Меньше этого микс не показывается.
const MIX_MIN: usize = 5;
/// Сколько треков самого автора берём в его микс.
const MIX_ANCHORS: usize = 8;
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

/// Список треков с названием: подборка по тегу или микс по автору.
#[derive(Debug, Clone)]
pub struct Mix {
    pub title: String,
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
    pub recent: Vec<Track>,
    pub picks: Vec<Mix>,
    pub mixes: Vec<Mix>,
    pub artists: Vec<FeedArtist>,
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

fn tag_mixes(profile: &TasteProfile, new: &[Track], familiar: &[Track], tags_of: &dyn Fn(&Track) -> Vec<String>) -> Vec<Mix> {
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
        mixes.push(Mix { title: tag, tracks });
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
    found.into_iter().take(ARTISTS_LEN * 2).map(|(artist, _)| artist).collect()
}

fn by_artist(track: &Track, name: &str) -> bool {
    track.artists.iter().any(|a| a.trim().to_lowercase() == name)
}

/// Микс по автору: его треки вперемешку с близкими по тегам, новыми и знакомыми.
fn artist_mix(artist: &FeedArtist, pool: &[&Track], tags_of: &dyn Fn(&Track) -> Vec<String>) -> Vec<Track> {
    let name = artist.artist.name.trim().to_lowercase();
    let own: Vec<Track> = pool.iter().filter(|t| by_artist(t, &name)).take(MIX_ANCHORS).map(|t| (*t).clone()).collect();
    let tags: HashSet<String> = own.iter().flat_map(tags_of).map(|t| tag_key(&t)).collect();
    let mut similar: Vec<(usize, &Track)> = pool
        .iter()
        .filter(|t| !by_artist(t, &name))
        .map(|t| (tags_of(t).iter().filter(|x| tags.contains(&tag_key(x))).count(), *t))
        .filter(|(shared, _)| *shared > 0)
        .collect();
    similar.sort_by_key(|(shared, _)| std::cmp::Reverse(*shared));
    let similar: Vec<Track> = similar.into_iter().map(|(_, t)| t.clone()).collect();
    if own.is_empty() {
        return Vec::new();
    }
    blend(&similar, &own, MIX_LEN)
}

fn artist_mixes(artists: &[FeedArtist], src: &FeedSources, tags_of: &dyn Fn(&Track) -> Vec<String>) -> Vec<Mix> {
    let known = known_weights(src);
    let mut seen = HashSet::new();
    let pool: Vec<&Track> =
        src.candidates.iter().chain(known.iter().map(|(t, _)| t)).chain(src.library).filter(|t| seen.insert(key(t))).collect();
    let mut out: Vec<Mix> = Vec::new();
    for artist in artists {
        let tracks = artist_mix(artist, &pool, tags_of);
        // Почти такой же микс, как уже есть, не нужен (авторы с одним и тем же тегом).
        let ids: HashSet<Key> = tracks.iter().map(key).collect();
        let repeats = out.iter().any(|m| m.tracks.iter().filter(|t| ids.contains(&key(t))).count() * 5 > ids.len() * 4);
        if tracks.len() >= MIX_MIN && !repeats {
            out.push(Mix { title: format!("Микс: {}", artist.artist.name), tracks });
        }
        if out.len() == MIXES_MAX {
            break;
        }
    }
    out
}

/// Строит всю ленту.
pub fn build_feed(src: &FeedSources, tags_of: &dyn Fn(&Track) -> Vec<String>) -> HomeFeed {
    let profile = taste_profile(src, tags_of);
    let new = discoveries(src, &profile, tags_of);
    let familiar = quick_pick(src.history, src.likes, src.subscriptions, src.now, 200);
    // Для миксов смотрим на большее число авторов, чем показываем: не у каждого наберётся треков.
    let artists = favourite_artists(src);
    HomeFeed {
        recent: src.history.items().iter().take(RECENT_LEN).cloned().collect(),
        picks: tag_mixes(&profile, &new, &familiar, tags_of),
        mixes: artist_mixes(&artists, src, tags_of),
        artists: artists.into_iter().take(ARTISTS_LEN).collect(),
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

    fn sources<'a>(history: &'a History, likes: &'a Likes, subs: &'a Subscriptions, candidates: &'a [Track]) -> FeedSources<'a> {
        FeedSources { history, likes, subscriptions: subs, library: &[], candidates, now: NOW }
    }

    fn feed(history: &History, subs: &Subscriptions, candidates: &[Track]) -> HomeFeed {
        build_feed(&sources(history, &Likes::open(None), subs, candidates), &|t| t.genres.clone())
    }

    #[test]
    fn empty_data_gives_empty_feed() {
        let f = feed(&History::open(None), &Subscriptions::open(None), &[]);
        assert!(f.mixes.is_empty() && f.picks.is_empty() && f.artists.is_empty());
    }

    #[test]
    fn candidates_with_listened_tags_come_first() {
        let mut h = History::open(None);
        h.push_at(track("heard", "A", "phonk"), NOW);
        let (likes, subs) = (Likes::open(None), Subscriptions::open(None));
        let candidates = [track("jazz", "B", "jazz"), track("phonk", "C", "phonk")];
        let src = sources(&h, &likes, &subs, &candidates);
        let tags = |t: &Track| t.genres.clone();
        assert_eq!(discoveries(&src, &taste_profile(&src, &tags), &tags)[0].id, "phonk");
    }

    #[test]
    fn subscription_alone_shapes_the_taste() {
        let mut subs = Subscriptions::open(None);
        subs.subscribe(&ArtistRef::new("Fav", ProviderKind::SoundCloud, None), Scope::All);
        let (h, likes) = (History::open(None), Likes::open(None));
        let candidates = [track("x", "Other", "polka"), track("y", "Fav", "dnb")];
        let src = sources(&h, &likes, &subs, &candidates);
        assert_eq!(taste_profile(&src, &|t| t.genres.clone()).top(3), ["dnb"]);
        assert_eq!(feed(&h, &subs, &candidates).artists[0].artist.name, "Fav");
    }

    #[test]
    fn artist_mix_collects_similar_tracks() {
        let mut h = History::open(None);
        h.push_at(track("own", "Star", "phonk"), NOW);
        let mut candidates: Vec<Track> = (0..6).map(|i| track(&i.to_string(), &format!("a{i}"), "phonk")).collect();
        candidates.push(track("far", "z", "jazz"));
        let f = feed(&h, &Subscriptions::open(None), &candidates);
        assert_eq!(f.mixes[0].title, "Микс: Star");
        assert!(f.mixes[0].tracks.iter().any(|t| t.id == "own"));
        assert!(f.mixes[0].tracks.iter().all(|t| t.id != "far"));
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
