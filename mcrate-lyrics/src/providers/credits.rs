//! Строки об авторах, которые NetEase и Kugou вставляют в начало текста.

use crate::lrc::split_stamps;

/// Подписи служебных строк с авторами.
const CREDIT_LABELS: &[&str] = &[
    "词", "曲", "词曲", "作词", "作曲", "编曲", "制作", "制作人", "演唱", "歌词", "原唱", "歌手",
    "混音", "母带", "和声", "录音", "监制", "吉他", "lyric", "lyrics", "lyricist", "composer",
    "arranger", "producer", "lyrics by", "composed by", "produced by", "uploaded by", "by",
];
/// До этого времени стоят строки об авторах, а не слова песни, мс.
const HEADER_END_MS: u64 = 1_000;
/// Подпись из значков или иероглифов длиннее этого считается уже текстом.
const MAX_SYMBOL_LABEL: usize = 6;

/// Эмодзи, спецсимволы или иероглифы: ни одной латинской или кириллической буквы.
fn is_symbol_label(label: &str) -> bool {
    let readable = |c: char| c.is_ascii_alphabetic() || ('\u{400}'..='\u{4ff}').contains(&c);
    !label.is_empty() && label.chars().count() <= MAX_SYMBOL_LABEL && !label.chars().any(readable)
}

/// Строка вида «作词 : Имя»: двоеточие бывает полноширинным и с пробелами вокруг.
pub(super) fn is_credit_line(line: &str) -> bool {
    let (stamps, body) = split_stamps(line);
    let in_header = stamps.first().is_some_and(|ms| *ms < HEADER_END_MS);
    body.split_once([':', '：']).is_some_and(|(label, _)| {
        let label = label.trim();
        CREDIT_LABELS.contains(&label.to_lowercase().as_str())
            || (in_header && is_symbol_label(label))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_header_rows_with_odd_stamp_and_symbols() {
        assert!(is_credit_line("[00:00.00-1] 作词 : Ivan"));
        assert!(is_credit_line("[00:00.00-1] 🎵🎵 : Ivan"));
        assert!(!is_credit_line("[00:30.00] 🎵 : la"));
    }

    #[test]
    fn detects_credit_lines_with_spaces() {
        assert!(is_credit_line("[00:00.00] 作词 : Someone"));
        assert!(is_credit_line("[00:01.00]曲：Someone"));
        assert!(!is_credit_line("[00:02.00]Listen: this is a line"));
    }
}
