//! Оценка того, насколько найденный трек совпадает с гипотезой.

use crate::{LyricsCandidate, SearchTerm};

/// Минимальное сходство названия, когда исполнитель тоже сверяется.
const MIN_TITLE: f32 = 0.80;
/// Минимальное сходство исполнителя.
const MIN_ARTIST: f32 = 0.65;
/// Без исполнителя название должно совпадать почти точно.
const MIN_TITLE_ALONE: f32 = 0.94;
/// Допуск длительности, когда исполнитель совпал, с.
const MAX_DELTA_SECS: u32 = 30;
/// Допуск длительности при поиске по одному названию, с.
const MAX_DELTA_ALONE_SECS: u32 = 5;

/// Нижний регистр без пунктуации и диакритики; слова разделены одним пробелом.
pub(crate) fn normalize(value: &str) -> String {
    let folded: String = value
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !matches!(c, '\'' | '’' | '`' | '\u{300}'..='\u{36f}'))
        .map(fold)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ī' => 'i',
        'ñ' | 'ń' => 'n',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' => 'o',
        'ś' | 'š' => 's',
        'ú' | 'ù' | 'û' | 'ü' | 'ū' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        'ё' => 'е',
        other => other,
    }
}

/// Расстояние Левенштейна (число правок между строками).
fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current[j + 1] = substitution.min(current[j] + 1).min(previous[j + 1] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

/// Сходство 0..=1. Подстрока не считается совпадением: «Hello» и «Hello Goodbye» это разные песни.
pub(crate) fn similarity(left: &str, right: &str) -> f32 {
    // Пробелы убираем, чтобы «dont start» и «don t start» совпадали.
    let a: Vec<char> = normalize(left).chars().filter(|c| *c != ' ').collect();
    let b: Vec<char> = normalize(right).chars().filter(|c| *c != ' ').collect();
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    1.0 - edit_distance(&a, &b) as f32 / a.len().max(b.len()) as f32
}

/// Делит строку исполнителей на отдельные имена.
fn artist_names(value: &str) -> Vec<String> {
    let mut unified = value.to_lowercase();
    for separator in [",", "&", "/", ";", " x ", " feat. ", " feat ", " ft. ", " ft "] {
        unified = unified.replace(separator, "\n");
    }
    unified.split('\n').map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

/// Сходство исполнителей: достаточно совпадения одного имени из списка.
pub(crate) fn artist_similarity(left: &str, right: &str) -> f32 {
    let right_names = artist_names(right);
    artist_names(left)
        .iter()
        .flat_map(|a| right_names.iter().map(move |b| similarity(a, b)))
        .fold(similarity(left, right), f32::max)
}

/// Название кандидата без пометок в скобках и после « - ».
fn base_title(title: &str) -> &str {
    let end = [" (", " [", " - "].iter().filter_map(|m| title.find(m)).min();
    &title[..end.unwrap_or(title.len())]
}

/// Что известно о проигрываемом треке помимо гипотезы.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrackTiming {
    pub duration_secs: Option<u32>,
    /// Темп изменён, длительность сравнивать бессмысленно.
    pub tempo_changed: bool,
}

/// Оценка 0..=1; `None`, если риск чужого текста слишком велик.
pub(crate) fn score(term: &SearchTerm, found: &LyricsCandidate, timing: TrackTiming) -> Option<f32> {
    let title = similarity(&term.title, &found.title)
        .max(similarity(&term.title, base_title(&found.title)) * 0.97);
    let delta = match (timing.duration_secs, found.duration_secs) {
        (Some(a), Some(b)) if !timing.tempo_changed => Some(a.abs_diff(b)),
        _ => None,
    };
    let closeness = delta.map_or(0.5, |d| 1.0 - d.min(MAX_DELTA_SECS) as f32 / MAX_DELTA_SECS as f32);

    let Some(artist) = term.artist.as_deref() else {
        let fits = delta.is_some_and(|d| d <= MAX_DELTA_ALONE_SECS);
        // Потолок ниже 0.9: совпадение с исполнителем всегда должно выигрывать.
        return (fits && title >= MIN_TITLE_ALONE).then_some(title * 0.65 + closeness * 0.2);
    };
    let artist = artist_similarity(artist, &found.artist);
    let too_long = delta.is_some_and(|d| d > MAX_DELTA_SECS);
    (title >= MIN_TITLE && artist >= MIN_ARTIST && !too_long)
        .then_some(title * 0.55 + artist * 0.30 + closeness * 0.15)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(title: &str, artist: &str, duration: u32) -> LyricsCandidate {
        LyricsCandidate {
            id: "1".into(),
            title: title.into(),
            artist: artist.into(),
            album: None,
            duration_secs: Some(duration),
            lyrics: None,
        }
    }

    const TIMING: TrackTiming = TrackTiming { duration_secs: Some(200), tempo_changed: false };

    #[test]
    fn substring_title_is_rejected() {
        let term = SearchTerm { title: "Hello".into(), artist: None };
        assert!(score(&term, &found("Hello Goodbye", "X", 200), TIMING).is_none());
    }

    #[test]
    fn one_artist_of_many_is_enough() {
        let term = SearchTerm { title: "Song".into(), artist: Some("Second".into()) };
        assert!(score(&term, &found("Song (Live)", "First, Second", 205), TIMING).is_some());
    }

    #[test]
    fn title_only_requires_close_duration() {
        let term = SearchTerm { title: "Song".into(), artist: None };
        assert!(score(&term, &found("Song", "X", 202), TIMING).is_some());
        assert!(score(&term, &found("Song", "X", 220), TIMING).is_none());
    }
}
