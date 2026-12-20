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

/// Дата по секундам Unix в виде «22 мая 2025 г.». Считается по UTC: часового пояса системы без лишних зависимостей
/// не узнать, а для списка «когда добавлено» точность до суток на границе полуночи не важна.
pub(crate) fn fmt_date(unix_secs: u64) -> String {
    const MONTHS: [&str; 12] =
        ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];
    let (year, month, day) = civil_from_days((unix_secs / 86_400) as i64);
    format!("{day} {} {year} г.", MONTHS[(month - 1) as usize])
}

/// Григорианская дата (год, месяц 1..=12, день 1..=31) по числу суток от 1970-01-01 (алгоритм Говарда Хиннанта).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Общая длительность списка словами: «15 ч 34 мин», «34 мин», «45 сек» (для шапки коллекции).
pub(crate) fn fmt_total_duration(total_secs: u64) -> String {
    let (hours, minutes) = (total_secs / 3600, total_secs % 3600 / 60);
    match (hours, minutes) {
        (0, 0) => format!("{} сек", total_secs),
        (0, m) => format!("{m} мин"),
        (h, m) => format!("{h} ч {m} мин"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_is_written_in_russian() {
        assert_eq!(fmt_date(0), "1 января 1970 г.");
        assert_eq!(fmt_date(1_747_872_000), "22 мая 2025 г.");
        assert_eq!(fmt_date(1_709_164_800), "29 февраля 2024 г."); // високосный день
        assert_eq!(fmt_date(1_735_689_599), "31 декабря 2024 г.");
    }

    #[test]
    fn total_duration_drops_empty_hours() {
        assert_eq!(fmt_total_duration(45), "45 сек");
        assert_eq!(fmt_total_duration(34 * 60 + 5), "34 мин");
        assert_eq!(fmt_total_duration(15 * 3600 + 34 * 60), "15 ч 34 мин");
        assert_eq!(fmt_total_duration(3600), "1 ч 0 мин");
    }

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
