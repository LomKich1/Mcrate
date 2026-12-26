//! Shared title cleanup and conservative candidate matching for lyrics providers.

use crate::LyricsQuery;

/// Produce a small set of title/artist variants for user-uploaded catalogue entries.
/// SoundCloud's `artist` field may be the uploader, so weak artist hints are omitted
/// unless a likely `Artist - Title` credit can be extracted from the title itself.
pub(super) fn query_variants(query: &LyricsQuery) -> Vec<LyricsQuery> {
    let mut variants = Vec::new();
    let cleaned = clean_soundcloud_title(&query.title);
    let artist_is_weak = query.artist_is_uploader || query.artist.trim().is_empty();
    let title_credit = split_artist_title(&cleaned);

    if artist_is_weak {
        if let Some((left, right)) = title_credit {
            // SoundCloud uploads use both "Artist - Title" and "Title - Artist".
            // Put credit-aware searches first; an exact upload title must not outrank them.
            push_variant(&mut variants, query, &right, &left, false);
            push_variant(&mut variants, query, &left, &right, false);
        }
        // Never send an uploader username as if it were the performing artist.
        push_variant(&mut variants, query, &cleaned, "", true);
    } else {
        push_variant(&mut variants, query, &query.title, &query.artist, false);
        if cleaned != query.title.trim() {
            push_variant(&mut variants, query, &cleaned, &query.artist, false);
        }
        if let Some((left, right)) = title_credit {
            let left_score = similarity(&left, &query.artist);
            let right_score = similarity(&right, &query.artist);
            if left_score >= 0.58 && left_score >= right_score {
                push_variant(&mut variants, query, &right, &left, false);
            } else if right_score >= 0.58 {
                push_variant(&mut variants, query, &left, &right, false);
            }
        }
    }

    // A title may already be clean and still be useful as an exact title-only lookup.
    if variants.is_empty() {
        push_variant(&mut variants, query, &cleaned, "", true);
    }
    variants.truncate(6);
    variants
}

fn push_variant(
    variants: &mut Vec<LyricsQuery>,
    original: &LyricsQuery,
    title: &str,
    artist: &str,
    artist_is_uploader: bool,
) {
    let title = title.trim();
    let artist = artist.trim();
    if title.is_empty() {
        return;
    }
    let title_key = normalize_name(title);
    let artist_key = normalize_name(artist);
    if variants.iter().any(|variant| {
        normalize_name(&variant.title) == title_key
            && normalize_name(&variant.artist) == artist_key
            && variant.artist_is_uploader == artist_is_uploader
    }) {
        return;
    }

    let mut variant = LyricsQuery::new(title, artist);
    variant.album = original.album.clone();
    variant.duration_secs = original.duration_secs;
    variant.artist_is_uploader = artist_is_uploader;
    variants.push(variant);
}

/// Remove common SoundCloud upload annotations while preserving meaningful title text.
pub(super) fn clean_soundcloud_title(value: &str) -> String {
    let without_brackets = remove_promotional_brackets(value);
    let mut title = without_brackets.trim().to_owned();

    // Promotional and technical suffixes are commonly separated from the title.
    for separator in [" | ", " – ", " — ", " - "] {
        if let Some((head, tail)) = title.rsplit_once(separator) {
            if is_noise_phrase(tail) {
                title = head.trim().to_owned();
            }
        }
    }

    title.trim_matches(|ch: char| ch.is_whitespace() || matches!(ch, '-' | '|' | '–' | '—' | ':' ))
        .to_owned()
}

fn remove_promotional_brackets(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let chars: Vec<(usize, char)> = value.char_indices().collect();
    let mut index = 0;
    while index < chars.len() {
        let (start, ch) = chars[index];
        let close = match ch {
            '[' => Some(']'),
            '(' => Some(')'),
            _ => None,
        };
        let Some(close) = close else {
            output.push(ch);
            index += 1;
            continue;
        };
        let mut end_index = index + 1;
        while end_index < chars.len() && chars[end_index].1 != close {
            end_index += 1;
        }
        if end_index == chars.len() {
            output.push(ch);
            index += 1;
            continue;
        }
        let end = chars[end_index].0;
        let content_start = start + ch.len_utf8();
        if is_noise_phrase(&value[content_start..end]) {
            index = end_index + 1;
        } else {
            output.push(ch);
            index += 1;
        }
    }
    output
}

fn is_noise_phrase(value: &str) -> bool {
    let normalized = normalize_name(value);
    [
        "officialaudio", "officialvideo", "musicvideo", "lyricsvideo", "lyricvideo",
        "visualizer", "officialvisualizer", "freedownload", "freedl", "download",
        "streamnow", "outnow", "availableon", "linkinbio", "prodby", "producedby",
        "soundcloudrepost", "reupload", "reuploaded", "preview", "teaser",
        "slowedandreverb", "slowedreverb", "slowed", "reverb", "spedup", "nightcore",
        "bassboosted", "instrumentalversion", "karaokeversion", "remastered", "remix",
        "prod", "producer", "typebeat", "beatlease",
    ]
    .iter()
    .any(|marker| normalized.contains(marker))
}

fn split_artist_title(value: &str) -> Option<(String, String)> {
    for separator in [" - ", " – ", " — ", " | "] {
        let Some((left, right)) = value.split_once(separator) else { continue };
        let left = left.trim();
        let right = right.trim();
        if left.chars().count() < 2 || right.chars().count() < 2 {
            continue;
        }
        if is_noise_phrase(left) || is_noise_phrase(right) {
            continue;
        }
        return Some((left.to_owned(), right.to_owned()));
    }
    None
}

/// Similarity in the inclusive range 0..=1. Token overlap helps with featuring credits
/// and reordered punctuation; edit distance still penalizes substantially different titles.
pub(super) fn similarity(left: &str, right: &str) -> f32 {
    let left_normalized = normalize_name(left);
    let right_normalized = normalize_name(right);
    if left_normalized.is_empty() || right_normalized.is_empty() {
        return if left_normalized.is_empty() && right_normalized.is_empty() { 1.0 } else { 0.0 };
    }
    if left_normalized == right_normalized {
        return 1.0;
    }

    let a: Vec<char> = left_normalized.chars().collect();
    let b: Vec<char> = right_normalized.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            let insertion = current[j] + 1;
            let deletion = previous[j + 1] + 1;
            current[j + 1] = substitution.min(insertion).min(deletion);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let edit_score = 1.0 - previous[b.len()] as f32 / a.len().max(b.len()) as f32;

    let left_tokens = normalized_tokens(left);
    let right_tokens = normalized_tokens(right);
    let token_score = if left_tokens.is_empty() || right_tokens.is_empty() {
        0.0
    } else {
        let intersection = left_tokens.iter().filter(|token| right_tokens.contains(token)).count();
        intersection as f32 / left_tokens.len().max(right_tokens.len()) as f32
    };

    // Substring match is useful for credits such as "Artist" vs "Artist feat. Guest".
    let containment_score = if left_normalized.len() >= 5 && right_normalized.len() >= 5
        && (left_normalized.contains(right_normalized.as_str()) || right_normalized.contains(left_normalized.as_str()))
    {
        0.94
    } else {
        0.0
    };
    edit_score.max(token_score * 0.92).max(containment_score)
}

fn normalized_tokens(value: &str) -> Vec<String> {
    value.split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| normalize_name(token))
        .filter(|token| !token.is_empty())
        .collect()
}

pub(super) fn normalize_name(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for ch in value.chars().flat_map(char::to_lowercase) {
        let folded = match ch {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'ç' | 'ć' | 'č' => "c",
            'ď' | 'đ' => "d",
            'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' => "e",
            'í' | 'ì' | 'î' | 'ï' | 'ī' => "i",
            'ł' => "l",
            'ñ' | 'ń' => "n",
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' => "o",
            'ř' => "r",
            'ś' | 'š' => "s",
            'ť' => "t",
            'ú' | 'ù' | 'û' | 'ü' | 'ū' => "u",
            'ý' | 'ÿ' => "y",
            'ž' | 'ź' | 'ż' => "z",
            'ß' => "ss",
            _ => {
                if ch.is_alphanumeric() {
                    output.push(ch);
                }
                continue;
            }
        };
        output.push_str(folded);
    }
    output
}

/// Score a catalogue candidate against one query variant. `None` means it is too risky.
pub(super) fn score_candidate(
    query: &LyricsQuery,
    candidate_title: &str,
    candidate_artist: &str,
    candidate_duration: Option<u32>,
) -> Option<f32> {
    let title_score = similarity(&query.title, candidate_title);
    let weak_artist = query.artist_is_uploader || query.artist.trim().is_empty();
    let artist_score = if weak_artist { 0.0 } else { similarity(&query.artist, candidate_artist) };

    if weak_artist {
        if title_score < 0.94 {
            return None;
        }
    } else if title_score < 0.76 || artist_score < 0.50 {
        return None;
    }

    let duration_score = match (query.duration_secs, candidate_duration) {
        (Some(expected), Some(actual)) => {
            let delta = expected.abs_diff(actual);
            let max_delta = if weak_artist { 15 } else { 40 };
            if delta > max_delta {
                return None;
            }
            1.0 - delta as f32 / max_delta as f32
        }
        _ if weak_artist => return None,
        _ => 0.5,
    };

    if weak_artist {
        Some(title_score * 0.78 + duration_score * 0.22)
    } else {
        Some(title_score * 0.56 + artist_score * 0.34 + duration_score * 0.10)
    }
}

pub(super) fn strip_lrc_timestamps(text: &str) -> String {
    text.lines()
        .filter_map(|line| {
            let mut rest = line.trim();
            loop {
                let Some(after_open) = rest.strip_prefix('[') else { break };
                let Some(end) = after_open.find(']') else { break };
                let tag = &after_open[..end];
                if !is_timestamp_tag(tag) {
                    break;
                }
                rest = after_open[end + 1..].trim_start();
            }
            (!rest.is_empty()).then(|| rest.to_owned())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_timestamp_tag(value: &str) -> bool {
    let Some((minutes, seconds)) = value.split_once(':') else { return false };
    !minutes.is_empty()
        && minutes.chars().all(|c| c.is_ascii_digit())
        && !seconds.is_empty()
        && seconds.chars().all(|c| c.is_ascii_digit() || c == '.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_ignores_punctuation_and_case() {
        assert_eq!(similarity("Don't Start Now", "dont-start now"), 1.0);
    }

    #[test]
    fn matching_handles_accents_and_featured_artist_suffixes() {
        assert!(similarity("Beyonce", "Beyoncé feat. Jay-Z") >= 0.7);
    }

    #[test]
    fn strips_soundcloud_promotional_annotations() {
        assert_eq!(
            clean_soundcloud_title("Song Name [FREE DOWNLOAD] (Official Audio)"),
            "Song Name"
        );
    }

    #[test]
    fn extracts_both_artist_title_orders_when_uploader_is_unknown() {
        let mut query = LyricsQuery::new("Artist Name - Actual Song [FREE DOWNLOAD]", "uploader123")
            .with_duration(210);
        query.artist_is_uploader = true;
        let variants = query_variants(&query);
        assert!(variants.iter().any(|variant| variant.title == "Actual Song" && variant.artist == "Artist Name"));
        assert!(variants.iter().any(|variant| variant.title == "Artist Name" && variant.artist == "Actual Song"));
        assert!(variants.iter().all(|variant| variant.artist != "uploader123"));
    }

    #[test]
    fn weak_artist_requires_duration_or_near_exact_title() {
        let mut query = LyricsQuery::new("Unknown Song", "uploader").with_duration(200);
        query.artist_is_uploader = true;
        assert!(score_candidate(&query, "Unknown Song", "Different Artist", Some(200)).is_some());
        assert!(score_candidate(&query, "Unknown Song", "Different Artist", Some(260)).is_none());
        assert!(score_candidate(&query, "Unknown Songs", "Different Artist", None).is_none());
    }

    #[test]
    fn strips_multiple_timestamps_but_keeps_lrc_sections() {
        assert_eq!(
            strip_lrc_timestamps("[00:01.00][00:02.00]Line\n[Chorus]\n[00:03.50]Next"),
            "Line\n[Chorus]\nNext"
        );
    }
}
