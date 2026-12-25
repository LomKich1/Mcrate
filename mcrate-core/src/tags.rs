//! Теги треков и профиль вкуса.
//!
//! Жанр лежит в самом треке (`Track::genres`), а подробные теги (`tag_list` SoundCloud) приходят отдельным запросом и
//! кэшируются в `tags.txt`. Формат файла тот же, что у жанров, поэтому кэш переиспользует `GenreCache`.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::{GenreCache, Track};

/// Теги, которые ничего не говорят о музыке: по ним нельзя советовать.
const STOP_TAGS: [&str; 9] = ["music", "new", "free", "freedownload", "download", "soundcloud", "song", "track", "other"];

/// Ключ сравнения тегов: «Hip-Hop», «hip hop» и «#hiphop» это один тег.
pub fn tag_key(tag: &str) -> String {
    tag.chars().filter(|c| !matches!(c, ' ' | '-' | '_' | '#')).flat_map(char::to_lowercase).collect()
}

/// Кэш тегов на диске.
#[derive(Debug)]
pub struct TagCache(GenreCache);

impl TagCache {
    pub fn open(path: Option<PathBuf>) -> Self {
        Self(GenreCache::open(path))
    }

    /// Все известные теги трека: сначала жанры из самого трека, потом кэш, без повторов.
    pub fn tags_of(&self, track: &Track) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for tag in track.genres.iter().cloned().chain(self.0.genres_of(&bare(track))) {
            if !out.iter().any(|seen| tag_key(seen) == tag_key(&tag)) {
                out.push(tag);
            }
        }
        out
    }

    /// Надо ли спрашивать теги у сервиса (жанр в треке не в счёт: тегов обычно больше).
    pub fn needs_lookup(&self, track: &Track, now: u64) -> bool {
        self.0.needs_lookup(&bare(track), now)
    }

    /// Запоминает ответ сервиса одной записью файла. Пустой список значит «тегов нет».
    pub fn record_many(&mut self, results: &[(Track, Vec<String>)], now: u64) {
        let bare: Vec<(Track, Vec<String>)> = results.iter().map(|(t, tags)| (bare(t), tags.clone())).collect();
        self.0.record_many(bare.iter().map(|(t, tags)| (t, tags.clone())), now);
    }
}

/// Трек без жанров: `GenreCache` отдаёт жанры самого трека вместо кэша, а нам нужен именно кэш.
fn bare(track: &Track) -> Track {
    Track { id: track.id.clone(), provider: track.provider, ..Track::default() }
}

/// Насколько пользователю близок каждый тег.
#[derive(Debug, Default)]
pub struct TasteProfile {
    /// Ключ тега: подпись для показа и накопленный вес.
    weights: HashMap<String, (String, f64)>,
}

impl TasteProfile {
    /// Добавляет сигнал: трек с тегами `tags` весит `weight`.
    pub fn add(&mut self, tags: &[String], weight: f64) {
        for tag in tags {
            let key = tag_key(tag);
            if key.is_empty() || STOP_TAGS.contains(&key.as_str()) {
                continue;
            }
            self.weights.entry(key).or_insert_with(|| (tag.trim().to_owned(), 0.0)).1 += weight;
        }
    }

    /// Похожесть набора тегов на вкус. Делим на корень из числа тегов, чтобы треки с пачкой тегов не выигрывали всегда.
    pub fn score(&self, tags: &[String]) -> f64 {
        let max = self.weights.values().map(|(_, w)| *w).fold(0.0, f64::max);
        if max <= 0.0 || tags.is_empty() {
            return 0.0;
        }
        let sum: f64 = tags.iter().filter_map(|t| self.weights.get(&tag_key(t))).map(|(_, w)| w / max).sum();
        sum / (tags.len() as f64).sqrt()
    }

    /// Самые весомые теги (подписи), не больше `n`.
    pub fn top(&self, n: usize) -> Vec<String> {
        let mut all: Vec<&(String, f64)> = self.weights.values().collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        all.into_iter().take(n).map(|(name, _)| name.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderKind;

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn spelling_variants_are_one_tag() {
        assert_eq!(tag_key("#Hip-Hop"), tag_key("hip hop"));
    }

    #[test]
    fn cached_tags_extend_the_genre() {
        let mut cache = TagCache::open(None);
        let track = Track { id: "1".into(), provider: ProviderKind::SoundCloud, genres: names(&["Phonk"]), ..Track::default() };
        assert!(cache.needs_lookup(&track, 1), "жанр не отменяет поиск тегов");
        cache.record_many(&[(track.clone(), names(&["phonk", "drift"]))], 1);
        assert_eq!(cache.tags_of(&track), names(&["Phonk", "drift"]));
        assert!(!cache.needs_lookup(&track, 2));
    }

    #[test]
    fn profile_ranks_tags_and_skips_noise() {
        let mut profile = TasteProfile::default();
        profile.add(&names(&["phonk", "music"]), 3.0);
        profile.add(&names(&["jazz"]), 1.0);
        assert_eq!(profile.top(5), names(&["phonk", "jazz"]));
        assert!(profile.score(&names(&["Phonk"])) > profile.score(&names(&["jazz"])));
        assert_eq!(profile.score(&names(&["polka"])), 0.0);
    }
}
