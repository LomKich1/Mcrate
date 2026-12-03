//! Кэш жанров треков и состояние «жанр неизвестен» (T-14, движок, без сети).
//!
//! Жанр трека берётся из тегов файла или поля сервиса (`Track::genres`). Если там пусто, его могут узнать иначе
//! (внешний источник отложен, см. план), и результат запоминается здесь, чтобы не спрашивать снова. Кэш различает три
//! состояния (`GenreState`): жанр известен, жанр искали и не нашли (не искать снова до срока), жанр ещё не искали.
//! Хранится на диске (`genres.txt`) и переживает перезапуск, как лайки.
//!
//! Формат файла, по строке на запись (поля через табуляцию): ключ сервиса, id трека, время проверки (секунды Unix),
//! жанры через 0x1F (пусто = искали и не нашли). Строки, которые не удалось прочитать, пропускаются.
//!
//! Кэш не ходит в сеть сам: он только отвечает, нужен ли поиск (`needs_lookup`), и принимает результат (`record`).
//! Сам поиск делает вызывающий в фоновом потоке, не в `current_thread` и не в кадре интерфейса.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::track_codec::{escape, save_or_log, unescape};
use crate::{ProviderKind, Track};

const LIST_SEP: char = '\u{1f}';

/// Через сколько секунд повторять поиск жанра, который не нашли (30 суток): со временем источник мог его получить.
pub const RETRY_UNKNOWN_AFTER_SECS: u64 = 30 * 24 * 60 * 60;
/// Сколько записей кэша держим. Больше смысла нет: старейшие по времени проверки вытесняются.
const MAX_ENTRIES: usize = 20_000;
/// Сколько жанров запоминаем у одного трека.
const MAX_GENRES_PER_TRACK: usize = 8;
/// Самая длинная запомненная подпись жанра (в символах): длиннее обрезается.
const MAX_GENRE_CHARS: usize = 40;

/// Что известно о жанре трека.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GenreState {
    /// Жанры известны (из тегов трека или из кэша).
    Known(Vec<String>),
    /// Жанр искали и не нашли; новый поиск не нужен, пока не пройдёт `RETRY_UNKNOWN_AFTER_SECS`.
    Unknown,
    /// Жанр ещё не искали.
    Unchecked,
}

/// Запись кэша: когда проверили и что нашли (пусто = не нашли).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    checked_at: u64,
    genres: Vec<String>,
}

/// Кэш жанров с сохранением в файл.
#[derive(Debug)]
pub struct GenreCache {
    /// Ключ: сервис и id трека. `BTreeMap`, чтобы файл писался в одном и том же порядке.
    entries: BTreeMap<(&'static str, String), Entry>,
    /// Куда сохранять; `None` = только в памяти (нет папки приложения, или тест).
    path: Option<PathBuf>,
}

impl GenreCache {
    /// Открывает кэш из файла `path` (нет файла = пусто). `None` = только в памяти.
    pub fn open(path: Option<PathBuf>) -> Self {
        let entries = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|text| parse(&text)).unwrap_or_default();
        Self { entries, path }
    }

    /// Что известно о жанре трека. Теги самого трека главнее кэша: файл могли перетегировать после проверки.
    pub fn state(&self, track: &Track) -> GenreState {
        let own = clean(&track.genres);
        if !own.is_empty() {
            return GenreState::Known(own);
        }
        match self.entries.get(&key_of(track.provider, &track.id)) {
            Some(entry) if !entry.genres.is_empty() => GenreState::Known(entry.genres.clone()),
            Some(_) => GenreState::Unknown,
            None => GenreState::Unchecked,
        }
    }

    /// Жанры трека, если известны (теги трека или кэш), иначе пусто.
    pub fn genres_of(&self, track: &Track) -> Vec<String> {
        match self.state(track) {
            GenreState::Known(genres) => genres,
            GenreState::Unknown | GenreState::Unchecked => Vec::new(),
        }
    }

    /// Нужно ли искать жанр трека: его нет в тегах, и либо ещё не искали, либо «не нашли» давно (`now` в секундах Unix).
    pub fn needs_lookup(&self, track: &Track, now: u64) -> bool {
        if !clean(&track.genres).is_empty() {
            return false;
        }
        match self.entries.get(&key_of(track.provider, &track.id)) {
            None => true,
            Some(entry) if !entry.genres.is_empty() => false,
            Some(entry) => now.saturating_sub(entry.checked_at) >= RETRY_UNKNOWN_AFTER_SECS,
        }
    }

    /// Запоминает результат поиска. Пустой список (или одни пустые подписи) значит «не нашли». Сохраняет файл.
    pub fn record(&mut self, track: &Track, genres: &[String], now: u64) {
        self.insert(track, genres, now);
        self.save();
    }

    /// То же для нескольких треков с одной записью файла: так поиск по всей коллекции не пишет файл на каждый трек.
    pub fn record_many<'a>(&mut self, results: impl IntoIterator<Item = (&'a Track, Vec<String>)>, now: u64) {
        for (track, genres) in results {
            self.insert(track, &genres, now);
        }
        self.save();
    }

    /// Забывает запись трека (например, чтобы искать заново). `true`, если запись была.
    pub fn forget(&mut self, provider: ProviderKind, id: &str) -> bool {
        let removed = self.entries.remove(&key_of(provider, id)).is_some();
        if removed {
            self.save();
        }
        removed
    }

    /// Сколько треков в кэше.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Пуст ли кэш.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn insert(&mut self, track: &Track, genres: &[String], now: u64) {
        self.entries.insert(key_of(track.provider, &track.id), Entry { checked_at: now, genres: clean(genres) });
        self.evict_oldest();
    }

    /// Держит кэш в пределах `MAX_ENTRIES`: убирает самые давно проверенные записи.
    fn evict_oldest(&mut self) {
        while self.entries.len() > MAX_ENTRIES {
            let oldest = self.entries.iter().min_by_key(|(_, entry)| entry.checked_at).map(|(key, _)| key.clone());
            match oldest {
                Some(key) => self.entries.remove(&key),
                None => break,
            };
        }
    }

    fn save(&self) {
        save_or_log(&self.path, "кэш жанров", &serialize(&self.entries));
    }
}

/// Текущее время в секундах Unix (для `needs_lookup` и `record`). До 1970 года не бывает, но на всякий случай 0.
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Ключ для сравнения жанров без учёта регистра и лишних пробелов: «Drum &  Bass» и «drum & bass» один жанр.
/// Нужен фильтрам по жанру (T-15), чтобы теги из разных источников сходились.
pub fn genre_key(genre: &str) -> String {
    genre.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn key_of(provider: ProviderKind, id: &str) -> (&'static str, String) {
    (provider.key(), id.to_owned())
}

/// Чистит список жанров: лишние пробелы убраны, пустые и повторы (без учёта регистра) выброшены, длина и число
/// ограничены. Порядок сохраняется: первый жанр главный.
fn clean(genres: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for genre in genres {
        let text: String = genre.split_whitespace().collect::<Vec<_>>().join(" ");
        let text: String = text.chars().take(MAX_GENRE_CHARS).collect();
        let text = text.trim().to_owned();
        if text.is_empty() || out.iter().any(|seen| genre_key(seen) == genre_key(&text)) {
            continue;
        }
        out.push(text);
        if out.len() == MAX_GENRES_PER_TRACK {
            break;
        }
    }
    out
}

fn serialize(entries: &BTreeMap<(&'static str, String), Entry>) -> String {
    let mut out = String::new();
    for ((provider, id), entry) in entries {
        let genres: Vec<String> = entry.genres.iter().map(|g| escape(g)).collect();
        out.push_str(&format!("{provider}\t{}\t{}\t{}\n", escape(id), entry.checked_at, genres.join(&LIST_SEP.to_string())));
    }
    out
}

fn parse(text: &str) -> BTreeMap<(&'static str, String), Entry> {
    let mut entries = BTreeMap::new();
    for line in text.lines() {
        let mut fields = line.split('\t');
        let (Some(provider), Some(id), Some(checked_at)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let genres = fields.next().unwrap_or("");
        let (Some(provider), Ok(checked_at)) = (ProviderKind::from_key(provider), checked_at.parse::<u64>()) else { continue };
        let genres: Vec<String> = genres.split(LIST_SEP).filter(|g| !g.is_empty()).map(unescape).collect();
        entries.insert(key_of(provider, &unescape(id)), Entry { checked_at, genres: clean(&genres) });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track_codec::tests::{cleanup, temp_file, track};

    const DAY: u64 = 24 * 60 * 60;

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_track_never_checked_needs_a_lookup() {
        let cache = GenreCache::open(None);
        let t = track("a", ProviderKind::Local);
        assert_eq!(cache.state(&t), GenreState::Unchecked);
        assert!(cache.needs_lookup(&t, 1_000));
        assert!(cache.genres_of(&t).is_empty());
    }

    #[test]
    fn own_tags_win_and_need_no_lookup() {
        let mut cache = GenreCache::open(None);
        let mut t = track("a", ProviderKind::Local);
        t.genres = names(&["Rock"]);
        assert_eq!(cache.state(&t), GenreState::Known(names(&["Rock"])));
        assert!(!cache.needs_lookup(&t, 1_000));
        // Кэш с другим жанром тегам трека не мешает: файл могли перетегировать.
        cache.record(&t, &names(&["Jazz"]), 10);
        assert_eq!(cache.genres_of(&t), names(&["Rock"]));
    }

    #[test]
    fn recorded_genres_become_known() {
        let mut cache = GenreCache::open(None);
        let t = track("a", ProviderKind::SoundCloud);
        cache.record(&t, &names(&["Drum & Bass", "Electronic"]), 100);
        assert_eq!(cache.state(&t), GenreState::Known(names(&["Drum & Bass", "Electronic"])));
        assert!(!cache.needs_lookup(&t, 100 + 365 * DAY), "найденный жанр не протухает");
    }

    #[test]
    fn nothing_found_is_unknown_until_the_retry_time() {
        let mut cache = GenreCache::open(None);
        let t = track("a", ProviderKind::Local);
        cache.record(&t, &[], 1_000);
        assert_eq!(cache.state(&t), GenreState::Unknown);
        assert!(cache.genres_of(&t).is_empty());
        assert!(!cache.needs_lookup(&t, 1_000 + RETRY_UNKNOWN_AFTER_SECS - 1), "рано повторять");
        assert!(cache.needs_lookup(&t, 1_000 + RETRY_UNKNOWN_AFTER_SECS), "срок вышел, можно искать снова");
    }

    #[test]
    fn blank_genres_count_as_nothing_found() {
        let mut cache = GenreCache::open(None);
        let t = track("a", ProviderKind::Local);
        cache.record(&t, &names(&["", "   ", "\t"]), 5);
        assert_eq!(cache.state(&t), GenreState::Unknown);
    }

    #[test]
    fn a_later_result_replaces_unknown() {
        let mut cache = GenreCache::open(None);
        let t = track("a", ProviderKind::Local);
        cache.record(&t, &[], 1);
        cache.record(&t, &names(&["Pop"]), 2);
        assert_eq!(cache.state(&t), GenreState::Known(names(&["Pop"])));
    }

    #[test]
    fn same_id_from_different_services_are_different_tracks() {
        let mut cache = GenreCache::open(None);
        cache.record(&track("1", ProviderKind::Local), &names(&["Rock"]), 1);
        assert_eq!(cache.state(&track("1", ProviderKind::SoundCloud)), GenreState::Unchecked);
        assert_eq!(cache.state(&track("1", ProviderKind::Local)), GenreState::Known(names(&["Rock"])));
    }

    #[test]
    fn genres_are_cleaned() {
        let long = "я".repeat(MAX_GENRE_CHARS + 20);
        let many: Vec<String> = (0..20).map(|i| format!("g{i}")).collect();
        assert_eq!(clean(&names(&["  Drum   &  Bass ", "drum & bass", "DRUM & BASS", "Pop"])), names(&["Drum & Bass", "Pop"]));
        assert_eq!(clean(&[long])[0].chars().count(), MAX_GENRE_CHARS);
        assert_eq!(clean(&many).len(), MAX_GENRES_PER_TRACK);
    }

    #[test]
    fn genre_key_ignores_case_and_spaces() {
        assert_eq!(genre_key("  Drum &   Bass"), genre_key("drum & bass"));
        assert_ne!(genre_key("Rock"), genre_key("Pop"));
    }

    #[test]
    fn forget_makes_a_track_unchecked_again() {
        let mut cache = GenreCache::open(None);
        let t = track("a", ProviderKind::Local);
        cache.record(&t, &names(&["Rock"]), 1);
        assert!(cache.forget(ProviderKind::Local, "a"));
        assert!(!cache.forget(ProviderKind::Local, "a"));
        assert_eq!(cache.state(&t), GenreState::Unchecked);
    }

    #[test]
    fn oldest_entries_are_evicted_over_the_limit() {
        let mut cache = GenreCache::open(None);
        let tracks: Vec<Track> = (0..MAX_ENTRIES + 5).map(|i| track(&i.to_string(), ProviderKind::Local)).collect();
        cache.record_many(tracks.iter().enumerate().map(|(i, t)| (t, names(&[&format!("g{i}")]))), 1);
        assert_eq!(cache.len(), MAX_ENTRIES);
        // Время у всех одинаковое, поэтому проверяем только предел; а с разным временем уходят самые старые:
        let mut cache = GenreCache::open(None);
        for i in 0..MAX_ENTRIES + 1 {
            cache.insert(&tracks[i], &names(&["x"]), i as u64);
        }
        assert_eq!(cache.state(&tracks[0]), GenreState::Unchecked, "самая старая запись вытеснена");
        assert_eq!(cache.state(&tracks[MAX_ENTRIES]), GenreState::Known(names(&["x"])));
    }

    #[test]
    fn survives_restart_with_unknown_and_special_characters() {
        let path = temp_file("genres", "restart");
        let mut cache = GenreCache::open(Some(path.clone()));
        let weird = track("C:\\музыка\\a\tb.mp3", ProviderKind::Local);
        let nothing = track("b", ProviderKind::SoundCloud);
        cache.record(&weird, &names(&["Drum\u{1e}n\u{1f}Bass", "Пост-панк"]), 77);
        cache.record(&nothing, &[], 88);
        let reopened = GenreCache::open(Some(path.clone()));
        assert_eq!(reopened.len(), 2);
        assert_eq!(reopened.state(&weird), GenreState::Known(names(&["Drum\u{1e}n\u{1f}Bass", "Пост-панк"])));
        assert_eq!(reopened.state(&nothing), GenreState::Unknown);
        assert!(reopened.needs_lookup(&nothing, 88 + RETRY_UNKNOWN_AFTER_SECS), "время проверки тоже сохранилось");
        assert!(!reopened.needs_lookup(&nothing, 89));
        cleanup(&path);
    }

    #[test]
    fn broken_lines_are_skipped() {
        let text = "local\ta\t5\tRock\nмусор\nlocal\tb\tне-число\tPop\nunknown_service\tc\t1\tJazz\nlocal\td\t9\t\n";
        let entries = parse(text);
        assert_eq!(entries.len(), 2, "читаются только целые строки известных сервисов");
        assert_eq!(entries[&("local", "d".to_owned())].genres, Vec::<String>::new());
    }

    #[test]
    fn file_is_written_in_a_stable_order() {
        let mut a = GenreCache::open(None);
        let mut b = GenreCache::open(None);
        let (t1, t2) = (track("1", ProviderKind::Local), track("2", ProviderKind::Local));
        a.record(&t1, &names(&["X"]), 1);
        a.record(&t2, &names(&["Y"]), 2);
        b.record(&t2, &names(&["Y"]), 2);
        b.record(&t1, &names(&["X"]), 1);
        assert_eq!(serialize(&a.entries), serialize(&b.entries));
    }
}
