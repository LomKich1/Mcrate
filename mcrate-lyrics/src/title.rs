//! Разбор названия трека (часто это заголовок загрузки SoundCloud) в гипотезы поиска.

use crate::matching::{artist_similarity, normalize};
use crate::{LyricsQuery, SearchTerm};

/// Больше гипотез заметно удлиняет поиск и повышает риск чужого текста.
const MAX_TERMS: usize = 4;
/// Насколько часть заголовка должна быть похожа на исполнителя, чтобы считаться им.
const CREDIT_SIMILARITY: f32 = 0.7;

/// Слова, по которым скобка или хвост после разделителя признаются служебными.
/// Сравниваются целые слова: «prod» не должен срабатывать на «Prodigy».
const NOISE_WORDS: &[&str] = &[
    "official", "video", "audio", "visualizer", "lyrics", "download", "dl", "free", "prod",
    "produced", "premiere", "preview", "teaser", "reupload", "remaster", "remastered", "slowed",
    "reverb", "sped", "nightcore", "boosted", "remix", "bootleg", "edit", "version", "hq",
    "клип", "премьера", "ремикс",
];
/// Версии с изменённым темпом: метки времени оригинала к ним не подходят.
const TEMPO_WORDS: &[&str] = &["slowed", "sped", "nightcore", "daycore"];

/// Разделители «исполнитель / название» в заголовке.
const SEPARATORS: &[&str] = &[" - ", " – ", " — ", " | ", " ~ "];

fn has_word(value: &str, words: &[&str]) -> bool {
    value
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|token| words.contains(&token))
}

/// Изменён ли темп у загруженной версии.
pub(crate) fn is_tempo_changed(title: &str) -> bool {
    has_word(title, TEMPO_WORDS)
}

/// Убирает скобки со служебными пометками и упоминаниями приглашённых артистов.
fn strip_brackets(value: &str) -> String {
    let mut output = String::new();
    let mut inner = String::new();
    let mut depth = 0_usize;
    for c in value.chars() {
        match c {
            '(' | '[' | '{' | '（' | '【' => {
                depth += 1;
                inner.push(c);
            }
            ')' | ']' | '}' | '）' | '】' if depth > 0 => {
                depth -= 1;
                inner.push(c);
                if depth == 0 {
                    if !has_word(&inner, NOISE_WORDS) && !has_word(&inner, &["feat", "ft"]) {
                        output.push_str(&inner);
                    }
                    inner.clear();
                }
            }
            _ if depth > 0 => inner.push(c),
            _ => output.push(c),
        }
    }
    output.push_str(&inner); // незакрытая скобка остаётся как есть
    output
}

/// Отрезает «feat. …» и «prod. by …», стоящие без скобок.
fn cut_credits(value: &str) -> &str {
    // ASCII-регистр не меняет длины строки, поэтому индекс годится и для оригинала.
    let lower = value.to_ascii_lowercase();
    let end = [" feat ", " feat. ", " ft ", " ft. ", " prod. ", " prod by "]
        .iter()
        .filter_map(|marker| lower.find(marker))
        .min()
        .unwrap_or(value.len());
    &value[..end]
}

/// Убирает номер дорожки («01. ») и расширение файла.
fn strip_file_parts(value: &str) -> &str {
    let mut value = value.trim();
    for extension in [".mp3", ".wav", ".flac", ".m4a"] {
        let cut = value.len().saturating_sub(extension.len());
        if value.get(cut..).is_some_and(|tail| tail.eq_ignore_ascii_case(extension)) {
            value = &value[..cut];
        }
    }
    let rest = value.trim_start_matches(|c: char| c.is_ascii_digit());
    match rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
        Some(tail) if rest.len() < value.len() => tail,
        _ => value,
    }
}

fn trim_edges(value: &str) -> String {
    let edge = |c: char| c.is_whitespace() || "-–—|~:\"«»“”".contains(c);
    value.trim_matches(edge).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Делит заголовок по разделителям, отбрасывая служебные части.
fn title_parts(value: &str) -> Vec<String> {
    let mut unified = value.to_owned();
    for separator in SEPARATORS {
        unified = unified.replace(separator, "\n");
    }
    let parts: Vec<&str> = unified.split('\n').collect();
    parts
        .iter()
        .enumerate()
        // Первые две части не трогаем: там может быть песня с названием «Video» или «Free».
        .filter(|(index, part)| *index < 2 || !has_word(part, NOISE_WORDS))
        .map(|(_, part)| trim_edges(cut_credits(part)))
        .filter(|part| !part.is_empty())
        .collect()
}

fn push_term(terms: &mut Vec<SearchTerm>, title: &str, artist: Option<&str>) {
    let title = title.trim();
    let artist = artist.map(str::trim).filter(|a| !a.is_empty());
    let term = SearchTerm { title: title.to_owned(), artist: artist.map(str::to_owned) };
    let same = |other: &SearchTerm| {
        normalize(&other.title) == normalize(title)
            && other.artist.as_deref().map(normalize) == artist.map(normalize)
    };
    if !title.is_empty() && !terms.iter().any(same) {
        terms.push(term);
    }
}

/// Гипотезы в порядке убывания надёжности.
pub(crate) fn search_terms(query: &LyricsQuery) -> Vec<SearchTerm> {
    let cleaned = strip_brackets(strip_file_parts(&query.title));
    let parts = title_parts(&cleaned);
    let whole = trim_edges(cut_credits(&cleaned));
    let artist = query.artist.trim();
    let trusted = !query.artist_is_uploader && !artist.is_empty();
    let mut terms = Vec::new();

    if let [left, right, ..] = parts.as_slice() {
        if !trusted {
            push_term(&mut terms, right, Some(left));
            push_term(&mut terms, left, Some(right));
        } else if artist_similarity(artist, left) >= CREDIT_SIMILARITY {
            push_term(&mut terms, right, Some(artist));
        } else if artist_similarity(artist, right) >= CREDIT_SIMILARITY {
            push_term(&mut terms, left, Some(artist));
        }
    }
    // Загрузивший часто и есть автор: такая гипотеза требует совпадения имени, поэтому безопасна.
    push_term(&mut terms, &whole, Some(artist));
    if !trusted {
        push_term(&mut terms, &whole, None);
    }
    terms.truncate(MAX_TERMS);
    terms
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(title: &str, artist: Option<&str>) -> SearchTerm {
        SearchTerm { title: title.into(), artist: artist.map(Into::into) }
    }

    #[test]
    fn cleans_upload_title() {
        let query = LyricsQuery::new("01. Song (Official Video) ft. Guest.mp3", "Band");
        assert_eq!(search_terms(&query), vec![term("Song", Some("Band"))]);
    }

    #[test]
    fn noise_words_match_whole_words_only() {
        let query = LyricsQuery::new("The Prodigy - Breathe", "user").with_unreliable_artist();
        assert_eq!(search_terms(&query)[0], term("Breathe", Some("The Prodigy")));
    }

    #[test]
    fn uploader_gets_both_orders_and_title_only() {
        let query = LyricsQuery::new("A1 - B2 [FREE DL]", "up").with_unreliable_artist();
        let terms = search_terms(&query);
        assert!(terms.contains(&term("B2", Some("A1"))));
        assert!(terms.contains(&term("A1", Some("B2"))));
        assert!(terms.contains(&term("A1 - B2", None)));
    }
}
