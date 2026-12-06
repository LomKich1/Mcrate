//! Текстовое оформление данных треков для экранов.

use mcrate_core::Track;

pub(crate) fn fmt_time(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub(crate) fn artists_text(track: &Track) -> String {
    if track.artists.is_empty() { "Неизвестный исполнитель".to_string() } else { track.artists.join(", ") }
}

/// «трек», «трека», «треков» по правилам русского языка.
pub(crate) fn tracks_word(n: usize) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=14) => "треков",
        (1, _) => "трек",
        (2..=4, _) => "трека",
        _ => "треков",
    }
}

/// Склонение по правилам русского языка: `1 подписчик`, `2 подписчика`, `5 подписчиков`.
pub(crate) fn plural_ru(n: u64, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    }
}

/// Число с разрядами по три цифры: `1 234 567`. Пробелы неразрывные, чтобы число не рвалось на две строки.
pub(crate) fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        // Цифры ASCII, поэтому длина в байтах равна числу цифр. Перед каждой тройкой справа ставим пробел.
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(ch);
    }
    out
}

/// «1 234 подписчика» для шапки экрана автора.
pub(crate) fn followers_text(n: u64) -> String {
    format!("{} {}", group_digits(n), plural_ru(n, "подписчик", "подписчика", "подписчиков"))
}

/// Текст не длиннее `rows` строк при ширине `width`: остальное обрезается многоточием. Нужен для описания автора, которое
/// в карточке и в шапке показывается коротко (целиком оно только в окне «Об исполнителе»).
pub(crate) fn clamped_text(text: &str, (size, color): (f32, egui::Color32), width: f32, rows: usize) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), egui::TextFormat::simple(egui::FontId::proportional(size), color));
    job.wrap.max_width = width;
    job.wrap.max_rows = rows;
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_digits_splits_thousands() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1000), "1\u{a0}000");
        assert_eq!(group_digits(1_234_567), "1\u{a0}234\u{a0}567");
    }

    #[test]
    fn followers_text_uses_russian_plural() {
        assert_eq!(followers_text(1), "1 подписчик");
        assert_eq!(followers_text(3), "3 подписчика");
        assert_eq!(followers_text(12), "12 подписчиков");
        assert_eq!(followers_text(21), "21 подписчик");
    }

    #[test]
    fn tracks_word_follows_russian_plural_rules() {
        for (n, word) in [
            (0, "треков"),
            (1, "трек"),
            (2, "трека"),
            (4, "трека"),
            (5, "треков"),
            (11, "треков"),
            (12, "треков"),
            (14, "треков"),
            (21, "трек"),
            (22, "трека"),
            (111, "треков"),
            (101, "трек"),
        ] {
            assert_eq!(tracks_word(n), word, "n = {n}");
        }
    }

    #[test]
    fn fmt_time_pads_seconds() {
        assert_eq!(fmt_time(0), "0:00");
        assert_eq!(fmt_time(65), "1:05");
        assert_eq!(fmt_time(3599), "59:59");
    }
}
