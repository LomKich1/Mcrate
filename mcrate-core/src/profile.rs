//! Профиль владельца: никнейм и дата создания. Учётных записей в приложении нет, профиль только локальный:
//! он лежит в `profile.txt` рядом с остальными данными и никуда не отправляется. Картинка аватарки лежит
//! отдельным файлом (`paths::avatar_file`), её разбор и сохранение делает `mcrate_providers::avatar`.
//!
//! Формат файла: строки `ключ<TAB>значение`. Известны `nickname` и `created` (секунды Unix). Незнакомые ключи
//! и нечитаемые строки пропускаются: так в профиль можно добавлять поля, не ломая чтение.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::track_codec::{escape, save_or_log, unescape};

/// Сколько символов в никнейме (у SoundCloud 35; 32 хватает, и имя помещается в карточку).
pub const NICKNAME_MAX_CHARS: usize = 32;

/// Секунд в сутках.
const SECS_PER_DAY: u64 = 86_400;

/// Профиль с сохранением в файл.
#[derive(Debug)]
pub struct Profile {
    nickname: Option<String>,
    /// Когда профиль создан (секунды Unix, UTC).
    created: u64,
    /// Куда сохранять; `None` = только в памяти (нет папки приложения, или тест).
    path: Option<PathBuf>,
}

impl Profile {
    /// Открывает профиль из файла `path`. Нет файла или в нём нет даты: профилем считается созданный сейчас, и он сохраняется.
    pub fn open(path: Option<PathBuf>) -> Self {
        Self::open_at(path, now_secs())
    }

    /// То же, но «сейчас» задано снаружи (для проверки без часов).
    fn open_at(path: Option<PathBuf>, now: u64) -> Self {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let (nickname, created) = parse(&text);
        let profile = Self { nickname, created: created.unwrap_or(now), path };
        if created.is_none() {
            profile.save(); // дату фиксируем сразу: иначе при каждом запуске она была бы «сегодня»
        }
        profile
    }

    /// Никнейм, если владелец его задал.
    pub fn nickname(&self) -> Option<&str> {
        self.nickname.as_deref()
    }

    /// Имя для показа: никнейм, а если его нет, `fallback` (например, имя пользователя Windows).
    pub fn display_name<'a>(&'a self, fallback: &'a str) -> &'a str {
        self.nickname().unwrap_or(fallback)
    }

    /// Задаёт никнейм (лишнее вычищается, см. `clean_nickname`); пустой возвращает имя по умолчанию.
    /// Возвращает `true`, если что-то изменилось (тогда профиль сохранён).
    pub fn set_nickname(&mut self, raw: &str) -> bool {
        let cleaned = clean_nickname(raw);
        if cleaned == self.nickname {
            return false;
        }
        self.nickname = cleaned;
        self.save();
        true
    }

    /// Дата создания профиля: (год, месяц 1-12, день 1-31) по UTC.
    pub fn created_date(&self) -> (i32, u32, u32) {
        civil_from_days((self.created / SECS_PER_DAY) as i64)
    }

    fn save(&self) {
        save_or_log(&self.path, "профиль", &serialize(self.nickname.as_deref(), self.created));
    }
}

/// Приводит введённое к никнейму: управляющие символы (перевод строки, табуляция) выбрасываются, пробелы по краям
/// обрезаются, длина ограничивается `NICKNAME_MAX_CHARS` символами (по символам, а не по байтам: иначе режется кириллица).
/// `None`, если ничего не осталось.
pub fn clean_nickname(raw: &str) -> Option<String> {
    let text: String = raw.chars().filter(|c| !c.is_control()).collect();
    let text: String = text.trim().chars().take(NICKNAME_MAX_CHARS).collect();
    let text = text.trim_end().to_string(); // обрезка по длине могла оставить пробел в конце
    (!text.is_empty()).then_some(text)
}

fn serialize(nickname: Option<&str>, created: u64) -> String {
    let mut out = format!("created\t{created}\n");
    if let Some(name) = nickname {
        out.push_str(&format!("nickname\t{}\n", escape(name)));
    }
    out
}

fn parse(text: &str) -> (Option<String>, Option<u64>) {
    let (mut nickname, mut created) = (None, None);
    for line in text.lines() {
        match line.split_once('\t') {
            Some(("nickname", value)) => nickname = clean_nickname(&unescape(value)),
            Some(("created", value)) => created = value.trim().parse().ok(),
            _ => {} // незнакомый ключ или мусор
        }
    }
    (nickname, created)
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Дата по числу суток от 1970-01-01 (алгоритм Говарда Хиннанта «civil_from_days»: считает по 400-летним циклам
/// григорианского календаря, поэтому верно учитывает високосные годы). Часовых поясов нет: дата по UTC.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468; // сдвиг к 0000-03-01: так високосный день оказывается в конце года
    let era = z.div_euclid(146_097); // номер 400-летнего цикла
    let day_of_era = z.rem_euclid(146_097); // день внутри цикла, 0..146096
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100); // от 1 марта
    let mp = (5 * day_of_year + 2) / 153; // месяц, считая с марта: 0 = март
    let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year as i32, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track_codec::tests::{cleanup, temp_file};

    #[test]
    fn nickname_is_cleaned() {
        assert_eq!(clean_nickname("  Лом \t Кич\n").as_deref(), Some("Лом  Кич"), "управляющие символы выброшены, края обрезаны");
        assert_eq!(clean_nickname("   "), None);
        assert_eq!(clean_nickname("\n\t"), None);
        let long = "я".repeat(NICKNAME_MAX_CHARS + 10);
        assert_eq!(clean_nickname(&long).unwrap().chars().count(), NICKNAME_MAX_CHARS, "режется по символам, а не по байтам");
        let spaced = format!("{} {}", "a".repeat(NICKNAME_MAX_CHARS - 1), "b");
        assert_eq!(clean_nickname(&spaced).unwrap(), "a".repeat(NICKNAME_MAX_CHARS - 1), "пробел на границе обрезки не остаётся");
    }

    #[test]
    fn dates_match_the_calendar() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29), "високосный день 2000 года");
        assert_eq!(civil_from_days(20_789), (2026, 12, 2));
        assert_eq!(civil_from_days(47_541), (2100, 3, 1), "2100 не високосный");
    }

    #[test]
    fn new_profile_gets_a_date_and_keeps_it() {
        let path = temp_file("profile", "create");
        let first = Profile::open_at(Some(path.clone()), 20_789 * SECS_PER_DAY + 100);
        assert_eq!((first.nickname(), first.created_date()), (None, (2026, 12, 2)));
        let later = Profile::open_at(Some(path.clone()), 30_000 * SECS_PER_DAY);
        assert_eq!(later.created_date(), (2026, 12, 2), "дата не сдвигается при следующем запуске");
        cleanup(&path);
    }

    #[test]
    fn nickname_survives_restart_and_can_be_cleared() {
        let path = temp_file("profile", "nick");
        let mut p = Profile::open_at(Some(path.clone()), 0);
        assert!(p.set_nickname("  Лом\\Кич "));
        assert!(!p.set_nickname("Лом\\Кич"), "то же имя: ничего не меняется");
        assert_eq!(Profile::open_at(Some(path.clone()), 5).nickname(), Some("Лом\\Кич"), "обратная косая не портит файл");
        assert!(p.set_nickname("   "));
        assert_eq!(Profile::open_at(Some(path.clone()), 5).nickname(), None);
        assert_eq!(p.display_name("Гость"), "Гость");
        cleanup(&path);
    }

    #[test]
    fn broken_file_does_not_lose_the_rest() {
        let path = temp_file("profile", "broken");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap(); // временной папки ещё может не быть
        std::fs::write(&path, "мусор без табуляции\nнеизвестно\tзначение\ncreated\tне число\nnickname\tИмя\n").unwrap();
        let p = Profile::open_at(Some(path.clone()), 20_789 * SECS_PER_DAY);
        assert_eq!(p.nickname(), Some("Имя"));
        assert_eq!(p.created_date(), (2026, 12, 2), "нечитаемая дата заменена сегодняшней");
        cleanup(&path);
    }

    #[test]
    fn without_a_folder_it_works_in_memory() {
        let mut p = Profile::open_at(None, 0);
        assert!(p.set_nickname("Я"));
        assert_eq!(p.display_name("Гость"), "Я");
    }
}
