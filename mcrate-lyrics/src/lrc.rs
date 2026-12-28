//! Разбор формата LRC (текст с временными метками).

/// Одна строка синхронного текста.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedLyricLine {
    /// Начало строки от старта трека, мс.
    pub timestamp_ms: u64,
    pub text: String,
}

/// Разбирает LRC: несколько меток в строке, `[offset:]`, пословные метки `<mm:ss.xx>`.
/// Пустые строки пропускаются.
pub fn parse_lrc(input: &str) -> Vec<TimedLyricLine> {
    let offset_ms = read_offset(input);
    let mut lines = Vec::new();
    for raw in input.lines() {
        let (stamps, rest) = split_stamps(raw);
        let text = strip_word_stamps(rest);
        if text.is_empty() {
            continue;
        }
        for stamp in stamps {
            // По соглашению LRC положительный offset показывает текст раньше.
            let timestamp_ms = stamp.saturating_add_signed(offset_ms.saturating_neg());
            lines.push(TimedLyricLine { timestamp_ms, text: text.clone() });
        }
    }
    lines.sort_by_key(|line| line.timestamp_ms);
    lines
}

/// Сохраняем пословные метки Enhanced LRC. Не угадываем границы слов в обычной строке.
pub fn parse_word_times(input: &str) -> Vec<(u64, u64, String)> {
    let offset = read_offset(input).saturating_neg();
    let mut words = Vec::new();
    for raw in input.lines() {
        let (stamps, body) = split_stamps(raw);
        let [line] = stamps.as_slice() else { continue };
        if !body.contains('<') { continue; }
        let mut start = *line;
        let mut row = Vec::new();
        let mut rest = body;
        loop {
            let (text, tag) = rest.split_once('<').map_or((rest, None), |(head, tail)| (head, tail.split_once('>')));
            let next = tag.and_then(|(time, _)| parse_stamp(time));
            let end = next.unwrap_or_else(|| start.saturating_add(300));
            if end < start || text.split_whitespace().count() > 1 {
                row.clear();
                break;
            }
            if !text.trim().is_empty() {
                row.push((start.saturating_add_signed(offset), end.saturating_add_signed(offset), text.trim().to_owned()));
            }
            let (Some(time), Some((_, tail))) = (next, tag) else { break };
            start = time;
            rest = tail;
        }
        if !row.is_empty() && row.iter().map(|w| w.2.as_str()).eq(strip_word_stamps(body).split_whitespace()) {
            words.extend(row);
        }
    }
    words.sort_by_key(|w| w.0);
    words
}

/// Обычный текст из LRC: без меток и служебных тегов, но с пометками вроде `[Chorus]`.
pub(crate) fn plain_from_lrc(input: &str) -> String {
    input
        .lines()
        .filter(|line| !is_metadata(line))
        .map(|line| strip_word_stamps(split_stamps(line).1))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Отделяет ведущие временные метки от остатка строки.
pub(crate) fn split_stamps(line: &str) -> (Vec<u64>, &str) {
    let mut rest = line.trim_start_matches('\u{feff}').trim();
    let mut stamps = Vec::new();
    while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
        let Some(stamp) = parse_stamp(tag) else { break };
        stamps.push(stamp);
        rest = tail.trim_start();
    }
    (stamps, rest)
}

fn read_offset(input: &str) -> i64 {
    input
        .lines()
        .find_map(|line| {
            let line = line.trim_start_matches('\u{feff}').trim().to_ascii_lowercase();
            line.strip_prefix("[offset:")?.strip_suffix(']')?.trim().parse().ok()
        })
        .unwrap_or(0)
}

fn is_metadata(line: &str) -> bool {
    let line = line.trim_start_matches('\u{feff}').trim().to_ascii_lowercase();
    ["[ar:", "[ti:", "[al:", "[au:", "[by:", "[re:", "[ve:", "[offset:", "[length:"]
        .iter()
        .any(|tag| line.starts_with(tag))
}

/// Понимает `mm:ss`, `mm:ss.xx`, `mm:ss:xx` и хвост `-1`, который NetEase ставит у строк об авторах.
fn parse_stamp(tag: &str) -> Option<u64> {
    let tag = match tag.split_once('-') {
        Some((head, tail)) if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) => head,
        _ => tag,
    };
    let (minutes, rest) = tag.split_once(':')?;
    let (seconds, fraction) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if !digits(minutes) || !digits(seconds) || !digits(fraction) {
        return None;
    }
    let minutes: u64 = minutes.parse().ok()?;
    let seconds: u64 = seconds.parse().ok()?;
    if seconds >= 60 {
        return None;
    }
    // Дополняем дробную часть до миллисекунд: "2" это 200 мс, "20" тоже.
    let millis: String = fraction.chars().chain("000".chars()).take(3).collect();
    let millis: u64 = millis.parse().ok()?;
    Some(minutes.saturating_mul(60_000).saturating_add(seconds * 1_000 + millis))
}

fn strip_word_stamps(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((head, tail)) = rest.split_once('<') {
        output.push_str(head);
        match tail.split_once('>') {
            Some((tag, after)) if parse_stamp(tag).is_some() => rest = after,
            _ => {
                output.push('<');
                rest = tail;
            }
        }
    }
    output.push_str(rest);
    output.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(timestamp_ms: u64, text: &str) -> TimedLyricLine {
        TimedLyricLine { timestamp_ms, text: text.into() }
    }

    #[test]
    fn parses_multiple_stamps_and_offset() {
        let lines = parse_lrc("[ar:A]\n[offset:100]\n[00:01.20][00:02.3]Hello\n[01:03:45]World");
        assert_eq!(lines, vec![line(1_100, "Hello"), line(2_200, "Hello"), line(63_350, "World")]);
    }

    #[test]
    fn exact_word_times_follow_offset_and_skip_plain_rows() {
        let words = parse_word_times("[offset:100]\n[00:01]без меток\n[00:04]<00:04.10>раз <00:04.50>два<00:05>");
        assert_eq!(words, vec![(4000, 4400, "раз".into()), (4400, 4900, "два".into())]);
    }

    #[test]
    fn skips_invalid_and_strips_word_stamps() {
        let lines = parse_lrc("[00:99.00]bad\n[00:04]<00:04.10>two <00:04.50>words <3");
        assert_eq!(lines, vec![line(4_000, "two words <3")]);
    }

    #[test]
    fn plain_text_keeps_section_marks() {
        assert_eq!(plain_from_lrc("[ti:S]\n[00:01.00]Line\n[Chorus]"), "Line\n[Chorus]");
    }
}
