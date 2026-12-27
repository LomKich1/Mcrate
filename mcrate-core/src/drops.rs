//! Дропы опираются на запуски звука, а не на содержимое очереди или дату последнего запуска за всё время.
use crate::track_codec::{decode_track, encode_track, save_or_log};
use crate::{Likes, ProviderKind, TasteProfile, Track};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// За день храним одну запись на трек. Повторы влияют на оценку, но не дублируют треки.
struct Entry {
    day: i64,
    count: u32,
    track: Track,
}

pub struct Drops {
    path: Option<PathBuf>,
    plays: Vec<Entry>,
    daily: Option<(i64, Vec<Track>)>,
    weekly: Option<(i64, Vec<Track>)>,
}

fn key(t: &Track) -> (ProviderKind, &str) {
    (t.provider, &t.id)
}

fn artist(t: &Track) -> String {
    t.artists.first().map(|s| s.trim().to_lowercase()).unwrap_or_default()
}

impl Drops {
    pub fn open(path: Option<PathBuf>) -> Self {
        let data = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let mut out = Self { path, plays: vec![], daily: None, weekly: None };
        for line in data.lines() {
            let mut parts = line.splitn(3, '\t');
            let (Some(kind), Some(day), Some(track)) =
                (parts.next(), parts.next().and_then(|s| s.parse().ok()), parts.next().and_then(decode_track))
            else {
                continue;
            };
            match kind {
                "D" => out.daily.get_or_insert_with(|| (day, vec![])).1.push(track),
                "W" => out.weekly.get_or_insert_with(|| (day, vec![])).1.push(track),
                _ => {
                    if let Ok(count @ 1..) = kind.parse() {
                        out.plays.push(Entry { day, count, track })
                    }
                }
            }
        }
        out
    }

    fn save(&self) {
        use std::fmt::Write;
        let mut text = String::new();
        for e in &self.plays {
            let _ = writeln!(text, "{}\t{}\t{}", e.count, e.day, encode_track(&e.track));
        }
        for (kind, snapshot) in [("D", &self.daily), ("W", &self.weekly)] {
            if let Some((day, songs)) = snapshot {
                for song in songs {
                    let _ = writeln!(text, "{kind}\t{day}\t{}", encode_track(song));
                }
            }
        }
        save_or_log(&self.path, "дропы", &text);
    }

    /// Номер локального дня от 01.01.1970 передаёт платформа: переход на летнее время не сдвигает границы.
    pub fn played(&mut self, day: i64, track: &Track) {
        self.plays.retain(|e| day.saturating_sub(e.day) < 7);
        if let Some(e) = self.plays.iter_mut().find(|e| e.day == day && key(&e.track) == key(track)) {
            e.count = e.count.saturating_add(1);
        } else {
            self.plays.push(Entry { day, count: 1, track: track.clone() });
        }
        self.save();
    }

    pub fn selection(&mut self, day: i64, weekly: bool, candidates: &[Track], likes: &Likes) -> Vec<Track> {
        self.build(day, weekly, candidates, likes, true)
    }

    /// Карточка главной не должна фиксировать состав до открытия или явного запуска.
    pub fn preview(&mut self, day: i64, weekly: bool, candidates: &[Track], likes: &Likes) -> Vec<Track> {
        self.build(day, weekly, candidates, likes, false)
    }

    fn build(&mut self, day: i64, weekly: bool, candidates: &[Track], likes: &Likes, commit: bool) -> Vec<Track> {
        // Эпоха начинается в четверг. Новый недельный снимок — в понедельник.
        let period = if weekly { day.saturating_add(3).div_euclid(7) } else { day };
        let slot = if weekly { &mut self.weekly } else { &mut self.daily };
        if let Some((_, tracks)) = slot.as_ref().filter(|(start, _)| *start == period) {
            return tracks.clone();
        }
        let window = if weekly { 7 } else { 1 };
        let events = self.plays.iter().filter(|e| (0..window).contains(&day.saturating_sub(e.day)));
        let tracks = rank(events, candidates, likes, day, weekly);
        // Первые один-два трека не замораживают выдачу на целую неделю.
        if commit && tracks.len() >= 3 {
            *slot = Some((period, tracks.clone()));
            self.save();
        }
        tracks
    }
}

fn rank<'a>(events: impl Iterator<Item = &'a Entry>, candidates: &'a [Track], likes: &Likes, day: i64, weekly: bool) -> Vec<Track> {
    let mut songs = Vec::new();
    let mut weights = HashMap::new();
    let mut authors = HashMap::new();
    let mut tags = TasteProfile::default();
    for e in events {
        let age = day.saturating_sub(e.day) as f64;
        // На неделе возвращение к песне в разные дни важнее повтора на одном сеансе.
        let weight = if weekly { (1.0 + f64::from(e.count).ln_1p()) * 0.9_f64.powf(age) } else { f64::from(e.count).sqrt() };
        *weights.entry(key(&e.track)).or_insert(0.0) += weight;
        let name = artist(&e.track);
        if !name.is_empty() {
            *authors.entry(name).or_insert(0.0) += weight;
        }
        tags.add(&e.track.genres, weight);
        songs.push(&e.track);
    }
    if songs.is_empty() {
        return vec![];
    }
    let mut seen = HashSet::new();
    let mut scored = Vec::new();
    for t in songs.into_iter().chain(candidates) {
        if !seen.insert(key(t)) {
            continue;
        }
        let name = artist(t);
        let affinity = authors.get(&name).copied().unwrap_or(0.0).sqrt();
        let heard = weights.get(&key(t)).copied().unwrap_or(0.0);
        let genre = tags.score(&t.genres);
        if heard == 0.0 && affinity == 0.0 && genre == 0.0 {
            continue;
        }
        let mut score = heard + affinity + genre;
        if weekly {
            if likes.contains(t.provider, &t.id) {
                score += 1.5;
            }
            if heard == 0.0 {
                score += 0.8;
            }
        }
        scored.push((score, name, t));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    // На неделе сначала берём по одной песне каждого исполнителя, затем следующие по рейтингу.
    if weekly {
        let mut positions = HashMap::new();
        let mut rounds = HashMap::new();
        for (_, name, t) in &scored {
            let n = positions.entry(name.clone()).or_insert(0usize);
            rounds.insert(key(t), *n);
            *n += 1;
        }
        scored.sort_by_key(|(_, _, t)| rounds[&key(t)]);
    }
    scored.into_iter().take(if weekly { 30 } else { 15 }).map(|(_, _, t)| t.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track_codec::tests::{cleanup, temp_file, track};
    fn song(id: &str) -> Track {
        track(id, ProviderKind::Local)
    }

    #[test]
    fn cold_start_periods_and_replays() {
        let mut d = Drops::open(None);
        let likes = Likes::open(None);
        assert!(d.selection(10, false, &[song("1")], &likes).is_empty());
        for id in ["1", "2", "2"] {
            d.played(10, &song(id));
        }
        let today = d.selection(10, false, &[song("1")], &likes);
        assert_eq!(today.len(), 2);
        assert_eq!(today[0].id, "2");
        assert!(d.selection(11, false, &[], &likes).is_empty());
        assert_eq!(d.selection(16, true, &[], &likes).len(), 2);
        assert!(d.selection(17, true, &[], &likes).is_empty());
    }

    #[test]
    fn weekly_rewards_returning_and_varies_artists() {
        let mut d = Drops::open(None);
        let mut other = song("3");
        other.artists = vec!["Другой".into()];
        for day in 4..=8 {
            d.played(day, &song("1"));
        }
        for _ in 0..9 {
            d.played(8, &song("2"));
        }
        d.played(8, &other);
        let out = d.selection(8, true, &[], &Likes::open(None));
        assert_eq!(out.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["1", "3", "2"]);
    }

    #[test]
    fn snapshots_survive_restart_and_expire_on_monday() {
        let path = temp_file("drops", "week");
        let likes = Likes::open(None);
        let mut d = Drops::open(Some(path.clone()));
        d.played(9, &song("1"));
        let pool = [song("2"), song("3")];
        assert_eq!(d.preview(9, true, &pool, &likes).len(), 3);
        assert_eq!(d.preview(9, true, &[], &likes).len(), 1);
        for week in [true, false] {
            assert_eq!(d.selection(9, week, &pool, &likes).len(), 3);
        }
        let mut fresh = Drops::open(Some(path.clone()));
        assert_eq!(fresh.selection(9, false, &[], &likes).len(), 3);
        assert_eq!(fresh.selection(10, true, &[], &likes).len(), 3);
        assert_eq!(fresh.selection(11, true, &[], &likes).len(), 1);
        cleanup(&path);
    }
}
