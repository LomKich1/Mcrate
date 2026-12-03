//! Подборка «Быстрый выбор» (T-01, движок, без сети): треки из всех сервисов сразу, отобранные по истории
//! прослушивания, лайкам и подпискам. Считается локально по данным владельца (решение Q3), ничего не запрашивая у сервисов.
//!
//! Кандидаты: всё, что есть в истории, и все понравившиеся треки (даже ни разу не игравшие). Оценка трека складывается из:
//! - частоты: логарифм числа прослушиваний, чтобы сотое прослушивание весило немного больше десятого;
//! - свежести: вес вдвое падает каждые две недели (`RECENCY_HALF_LIFE_SECS`); трек из старого файла истории, у которого
//!   время неизвестно, считается давним (`UNKNOWN_AGE_SECS`);
//! - лайка и подписки на любого из авторов трека (бонусы).
//!
//! Чтобы подборка не превратилась в дискографию одного автора, от одного автора берётся не больше `MAX_PER_ARTIST`
//! треков, пока есть другие кандидаты. Результат от запуска к запуску один и тот же (при равной оценке порядок
//! задаёт свежесть, затем id); перемешивать, если нужно, должен вызывающий.

use std::collections::{HashMap, HashSet};

use crate::genres::genre_key;
use crate::history::PlayStats;
use crate::{ArtistRef, History, Likes, ProviderKind, Subscriptions, Track};

/// Вес логарифма числа прослушиваний.
const PLAYS_WEIGHT: f64 = 1.0;
/// Вес свежести (от 0 до этого значения).
const RECENCY_WEIGHT: f64 = 2.0;
/// Бонус за лайк.
const LIKE_BONUS: f64 = 2.0;
/// Бонус за подписку на автора трека.
const SUBSCRIPTION_BONUS: f64 = 1.0;
/// За сколько секунд свежесть падает вдвое (14 суток).
const RECENCY_HALF_LIFE_SECS: f64 = 14.0 * 24.0 * 60.0 * 60.0;
/// Возраст прослушивания, когда время неизвестно (30 суток).
const UNKNOWN_AGE_SECS: u64 = 30 * 24 * 60 * 60;
/// Сколько треков одного автора берём, пока есть другие кандидаты.
pub const MAX_PER_ARTIST: usize = 2;

/// Кандидат с оценкой.
struct Candidate<'a> {
    track: &'a Track,
    score: f64,
    /// Когда последний раз играл (0 = не играл или неизвестно): для порядка при равной оценке.
    last_played: u64,
}

/// Подборка до `limit` треков, лучшие первыми. `now`: секунды Unix (для свежести).
pub fn quick_pick(history: &History, likes: &Likes, subscriptions: &Subscriptions, now: u64, limit: usize) -> Vec<Track> {
    let mut candidates = candidates(history, likes, subscriptions, now);
    candidates.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.last_played.cmp(&a.last_played))
            .then_with(|| a.track.id.cmp(&b.track.id))
    });
    limit_per_artist(candidates, limit)
}

/// Все кандидаты с оценкой, без повторов (трек определяют сервис и id).
fn candidates<'a>(history: &'a History, likes: &'a Likes, subs: &Subscriptions, now: u64) -> Vec<Candidate<'a>> {
    let mut seen: HashSet<(ProviderKind, &str)> = HashSet::new();
    let mut out = Vec::new();
    let played = history.entries().map(|(track, stats)| (track, Some(stats)));
    let only_liked = likes.items().iter().map(|track| (track, None));
    for (track, stats) in played.chain(only_liked) {
        if !seen.insert((track.provider, track.id.as_str())) {
            continue; // уже есть: из истории, со статистикой
        }
        let liked = likes.contains(track.provider, &track.id);
        let score = score(stats, liked, is_subscribed(subs, track), now);
        out.push(Candidate { track, score, last_played: stats.map_or(0, |s| s.last_played) });
    }
    out
}

/// Оценка трека. Не игравший (`stats == None`) получает только бонусы.
fn score(stats: Option<PlayStats>, liked: bool, subscribed: bool, now: u64) -> f64 {
    let mut total = 0.0;
    if let Some(stats) = stats {
        let age = if stats.last_played == 0 { UNKNOWN_AGE_SECS } else { now.saturating_sub(stats.last_played) };
        total += PLAYS_WEIGHT * f64::from(stats.plays).ln_1p();
        total += RECENCY_WEIGHT * 0.5f64.powf(age as f64 / RECENCY_HALF_LIFE_SECS);
    }
    if liked {
        total += LIKE_BONUS;
    }
    if subscribed {
        total += SUBSCRIPTION_BONUS;
    }
    total
}

/// Подписан ли владелец хоть на одного автора трека. Если сервис не дал авторов со ссылками (старая история), берём
/// имена из `artists`: подписки умеют находить автора по имени.
fn is_subscribed(subs: &Subscriptions, track: &Track) -> bool {
    if track.artist_refs.is_empty() {
        return track.artists.iter().any(|name| subs.is_subscribed(&ArtistRef::new(name.as_str(), track.provider, None)));
    }
    track.artist_refs.iter().any(|artist| subs.is_subscribed(artist))
}

/// Автор трека для лимита (главный, в нижнем регистре); `None`, если авторов нет: такие треки не ограничиваются.
fn artist_key(track: &Track) -> Option<String> {
    let name = track.artist_refs.first().map(|a| a.name.as_str()).or_else(|| track.artists.first().map(String::as_str))?;
    Some(genre_key(name)).filter(|key| !key.is_empty()) // тот же приём сравнения: без регистра и лишних пробелов
}

/// Первый проход берёт не больше `MAX_PER_ARTIST` на автора; если места осталось, второй добирает пропущенных
/// в том же порядке оценок. Итоговый порядок: по оценке.
fn limit_per_artist(sorted: Vec<Candidate>, limit: usize) -> Vec<Track> {
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut taken = vec![false; sorted.len()];
    let mut count = 0;
    for (i, c) in sorted.iter().enumerate() {
        if count >= limit {
            break;
        }
        let allowed = artist_key(c.track).is_none_or(|key| {
            let n = per_artist.entry(key).or_insert(0);
            *n += 1;
            *n <= MAX_PER_ARTIST
        });
        if allowed {
            taken[i] = true;
            count += 1;
        }
    }
    for flag in taken.iter_mut().filter(|t| !**t) {
        if count >= limit {
            break;
        }
        *flag = true;
        count += 1;
    }
    sorted.iter().zip(&taken).filter(|(_, t)| **t).map(|(c, _)| c.track.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scope;

    const DAY: u64 = 24 * 60 * 60;
    const NOW: u64 = 100 * DAY;

    fn track(id: &str, provider: ProviderKind, artist: &str) -> Track {
        Track { id: id.into(), provider, title: id.into(), artists: vec![artist.into()], ..Track::default() }
    }

    fn ids(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|t| t.id.as_str()).collect()
    }

    fn pick(history: &History, likes: &Likes, subs: &Subscriptions, limit: usize) -> Vec<Track> {
        quick_pick(history, likes, subs, NOW, limit)
    }

    fn empty() -> (History, Likes, Subscriptions) {
        (History::open(None), Likes::open(None), Subscriptions::open(None))
    }

    #[test]
    fn nothing_known_gives_nothing() {
        let (h, l, s) = empty();
        assert!(pick(&h, &l, &s, 10).is_empty());
    }

    #[test]
    fn more_plays_rank_higher_at_equal_recency() {
        let (mut h, l, s) = empty();
        h.push_at(track("rare", ProviderKind::Local, "А"), NOW - DAY);
        for _ in 0..6 {
            h.push_at(track("often", ProviderKind::Local, "Б"), NOW - DAY);
        }
        assert_eq!(ids(&pick(&h, &l, &s, 10)), ["often", "rare"]);
    }

    #[test]
    fn fresh_play_beats_stale_one_with_same_count() {
        let (mut h, l, s) = empty();
        h.push_at(track("old", ProviderKind::Local, "А"), NOW - 60 * DAY);
        h.push_at(track("new", ProviderKind::Local, "Б"), NOW - DAY);
        assert_eq!(ids(&pick(&h, &l, &s, 10)), ["new", "old"]);
    }

    #[test]
    fn like_lifts_a_track_and_unplayed_likes_are_candidates() {
        let (mut h, mut l, s) = empty();
        h.push_at(track("plain", ProviderKind::Local, "А"), NOW - DAY);
        h.push_at(track("liked", ProviderKind::SoundCloud, "Б"), NOW - 3 * DAY);
        l.toggle(&track("liked", ProviderKind::SoundCloud, "Б"));
        l.toggle(&track("never", ProviderKind::SoundCloud, "В"));
        let got = pick(&h, &l, &s, 10);
        // Понравившийся и сыгранный впереди. Сыгранный вчера обычный трек (около 2,6) выше, чем никогда не игравший
        // понравившийся (2,0), но тот всё равно попал в подборку.
        assert_eq!(ids(&got), ["liked", "plain", "never"]);
    }

    #[test]
    fn subscription_to_an_author_lifts_their_tracks() {
        let (mut h, l, mut s) = empty();
        h.push_at(track("other", ProviderKind::SoundCloud, "Чужой"), NOW - DAY);
        h.push_at(track("mine", ProviderKind::SoundCloud, "Любимый"), NOW - DAY - 1);
        s.subscribe(&ArtistRef::new("любимый ", ProviderKind::SoundCloud, None), Scope::All);
        assert_eq!(ids(&pick(&h, &l, &s, 10)), ["mine", "other"]);
    }

    #[test]
    fn subscription_matches_by_author_id_when_available() {
        let (mut h, l, mut s) = empty();
        let by_id = Track { artist_refs: vec![ArtistRef::new("Имя в треке", ProviderKind::SoundCloud, Some("42".into()))], ..track("a", ProviderKind::SoundCloud, "Имя в треке") };
        h.push_at(by_id, NOW - 5 * DAY);
        h.push_at(track("b", ProviderKind::SoundCloud, "Другой"), NOW - 5 * DAY + 1);
        s.subscribe(&ArtistRef::new("Совсем иное имя", ProviderKind::SoundCloud, Some("42".into())), Scope::All);
        assert_eq!(ids(&pick(&h, &l, &s, 10))[0], "a");
    }

    #[test]
    fn legacy_history_without_time_is_treated_as_old() {
        let (mut h, l, s) = empty();
        // Запись из старого файла: время неизвестно. Сравниваем с треком, сыгранным 20 суток назад.
        h.push_at(track("legacy", ProviderKind::Local, "А"), 0); // last_played == 0
        h.push_at(track("recent", ProviderKind::Local, "Б"), NOW - 20 * DAY);
        assert_eq!(ids(&pick(&h, &l, &s, 10)), ["recent", "legacy"]);
    }

    #[test]
    fn same_author_is_limited_while_others_exist_then_filled_back() {
        let (mut h, l, s) = empty();
        for i in 0..4 {
            h.push_at(track(&format!("a{i}"), ProviderKind::Local, "Один"), NOW - DAY - i);
        }
        h.push_at(track("b", ProviderKind::SoundCloud, "Другой"), NOW - 40 * DAY);
        // По оценке впереди четыре трека «Один», но берём только два, а третье место отдаём «Другому».
        assert_eq!(ids(&pick(&h, &l, &s, 3)), ["a0", "a1", "b"]);
        // Кандидатов мало: недобранные места занимают пропущенные треки того же автора.
        assert_eq!(pick(&h, &l, &s, 10).len(), 5);
    }

    #[test]
    fn respects_limit_and_mixes_services() {
        let (mut h, l, s) = empty();
        h.push_at(track("sc", ProviderKind::SoundCloud, "А"), NOW - DAY);
        h.push_at(track("local", ProviderKind::Local, "Б"), NOW - 2 * DAY);
        h.push_at(track("yandex", ProviderKind::Yandex, "В"), NOW - 3 * DAY);
        let got = pick(&h, &l, &s, 2);
        assert_eq!(ids(&got), ["sc", "local"]);
        assert!(pick(&h, &l, &s, 0).is_empty());
    }

    #[test]
    fn same_id_in_two_services_are_two_candidates_and_duplicates_are_merged() {
        let (mut h, mut l, s) = empty();
        h.push_at(track("1", ProviderKind::Local, "А"), NOW - DAY);
        h.push_at(track("1", ProviderKind::SoundCloud, "Б"), NOW - DAY);
        l.toggle(&track("1", ProviderKind::Local, "А")); // уже в истории: второй раз кандидатом не становится
        assert_eq!(pick(&h, &l, &s, 10).len(), 2);
    }

    #[test]
    fn order_is_stable_for_equal_scores() {
        let (mut h, l, s) = empty();
        h.push_at(track("b", ProviderKind::Local, "Б"), NOW - DAY);
        h.push_at(track("a", ProviderKind::Local, "А"), NOW - DAY);
        let first = ids(&pick(&h, &l, &s, 10)).join(",");
        assert_eq!(first, ids(&pick(&h, &l, &s, 10)).join(","));
        assert_eq!(first, "a,b");
    }
}
