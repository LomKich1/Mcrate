//! История прослушивания: последние сыгранные треки, самый свежий первым, и счётчик прослушиваний каждого.
//! Хранится на диске и переживает перезапуск приложения.
//!
//! Файл `history.txt`: одна строка = один трек (формат строки в `track_codec`). Нечитаемые строки
//! пропускаются: порча одной записи не должна стирать всю историю.
//!
//! Статистика (`PlayStats`: сколько раз и когда последний раз сыгран) пишется восьмым полем строки, `число,время`
//! (время в секундах Unix). Чтобы восьмое поле всегда стояло на своём месте, строка трека до него дополняется
//! пустыми полями до семи. Строки старого формата (без восьмого поля) читаются как есть: у такого трека одно
//! прослушивание, время неизвестно (`last_played == 0`). Старая сборка строку с восьмым полем не прочтёт и
//! пропустит как повреждённую, поэтому после возврата на старую сборку история будет пустой.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::genres::now_secs;
use crate::track_codec::{decode_track, encode_track, save_or_log};
use crate::{ProviderKind, Track};

/// Сколько треков помним в истории.
pub const HISTORY_MAX: usize = 700;
/// Сколько полей в строке трека до статистики (см. `track_codec`).
const TRACK_FIELDS: usize = 7;

/// Сколько раз и когда последний раз сыгран трек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayStats {
    /// Число прослушиваний (трек считается сыгранным, когда начинает играть).
    pub plays: u32,
    /// Когда начали играть в последний раз, секунды Unix. 0 = неизвестно (запись из старого файла).
    pub last_played: u64,
}

impl PlayStats {
    /// Статистика трека из старого файла: одно прослушивание, время неизвестно.
    const LEGACY: PlayStats = PlayStats { plays: 1, last_played: 0 };
}

/// Ключ трека в статистике: сервис и id.
type StatsKey = (ProviderKind, String);

/// История прослушивания с сохранением в файл.
#[derive(Debug)]
pub struct History {
    items: Vec<Track>,
    /// Статистика треков из `items`. Отдельная таблица, а не параллельный список: так порядок треков и статистика
    /// не могут разойтись. Для трека, которого нет в таблице, считается `PlayStats::LEGACY`.
    stats: HashMap<StatsKey, PlayStats>,
    /// Куда сохранять; `None` = сохранение выключено (нет папки приложения, или тест).
    path: Option<PathBuf>,
}

impl History {
    /// Открывает историю из файла `path` (нет файла = пустая история). `None` = только в памяти.
    pub fn open(path: Option<PathBuf>) -> Self {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let (items, stats) = parse(&text);
        Self { items, stats, path }
    }

    /// Треки, самый свежий первым.
    pub fn items(&self) -> &[Track] {
        &self.items
    }

    /// Статистика трека; `None`, если его нет в истории.
    pub fn stats_of(&self, provider: ProviderKind, id: &str) -> Option<PlayStats> {
        self.items.iter().any(|t| t.provider == provider && t.id == id).then(|| stats_for(&self.stats, provider, id))
    }

    /// Треки со статистикой, самый свежий первым. Для подборок (`quick_pick`).
    pub fn entries(&self) -> impl Iterator<Item = (&Track, PlayStats)> {
        self.items.iter().map(|t| (t, stats_for(&self.stats, t.provider, &t.id)))
    }

    /// Записать прослушивание сейчас: трек наверх (прежняя запись о нём убирается, счётчик растёт), обрезать до
    /// `HISTORY_MAX` и сохранить. Если сохранить не вышло, только сообщаем в консоль: историю в памяти не теряем.
    pub fn push(&mut self, track: Track) {
        self.push_at(track, now_secs());
    }

    /// То же с явным временем (секунды Unix): так время можно подставить в проверках.
    pub fn push_at(&mut self, track: Track, now: u64) {
        push_front(&mut self.items, &mut self.stats, track, now);
        save_or_log(&self.path, "историю", &serialize(&self.items, &self.stats));
    }
}

fn stats_for(stats: &HashMap<StatsKey, PlayStats>, provider: ProviderKind, id: &str) -> PlayStats {
    stats.get(&(provider, id.to_owned())).copied().unwrap_or(PlayStats::LEGACY)
}

/// Трек наверх списка без повторов (трек определяют сервис и id), список не длиннее `HISTORY_MAX`.
/// Счётчик трека растёт на единицу, время ставится `now`; статистика вытесненных треков удаляется.
fn push_front(items: &mut Vec<Track>, stats: &mut HashMap<StatsKey, PlayStats>, track: Track, now: u64) {
    let key = (track.provider, track.id.clone());
    let plays = stats_for(stats, track.provider, &track.id).plays;
    let known = items.iter().any(|t| t.id == track.id && t.provider == track.provider);
    items.retain(|t| !(t.id == track.id && t.provider == track.provider));
    items.insert(0, track);
    // Трека не было в истории: первое прослушивание, а не «старый счёт плюс один» от значения по умолчанию.
    let plays = if known { plays.saturating_add(1) } else { 1 };
    stats.insert(key, PlayStats { plays, last_played: now });
    for dropped in items.drain(HISTORY_MAX.min(items.len())..) {
        stats.remove(&(dropped.provider, dropped.id));
    }
}

/// Строка трека, дополненная пустыми полями до семи, и восьмое поле со статистикой.
fn encode_line(track: &Track, stats: PlayStats) -> String {
    let mut line = encode_track(track);
    // Табуляции внутри текста экранированы, поэтому настоящие разделители считаются однозначно.
    let fields = line.matches('\t').count() + 1;
    line.push_str(&"\t".repeat(TRACK_FIELDS - fields));
    format!("{line}\t{},{}", stats.plays, stats.last_played)
}

fn serialize(items: &[Track], stats: &HashMap<StatsKey, PlayStats>) -> String {
    items.iter().map(|t| encode_line(t, stats_for(stats, t.provider, &t.id)) + "\n").collect()
}

/// Разбирает строку: трек и его статистика. Строка без восьмого поля старого формата даёт `LEGACY`.
fn decode_line(line: &str) -> Option<(Track, PlayStats)> {
    if line.matches('\t').count() + 1 > TRACK_FIELDS {
        let (track_part, stats_part) = line.rsplit_once('\t')?;
        let stats = decode_stats(stats_part)?;
        return decode_track(track_part).map(|track| (track, stats));
    }
    decode_track(line).map(|track| (track, PlayStats::LEGACY))
}

/// `число,время`; `None`, если не разобралось (строка считается повреждённой целиком).
fn decode_stats(text: &str) -> Option<PlayStats> {
    let (plays, last_played) = text.split_once(',')?;
    let plays: u32 = plays.parse().ok()?;
    Some(PlayStats { plays: plays.max(1), last_played: last_played.parse().ok()? })
}

fn parse(text: &str) -> (Vec<Track>, HashMap<StatsKey, PlayStats>) {
    let mut items: Vec<Track> = Vec::new();
    let mut stats: HashMap<StatsKey, PlayStats> = HashMap::new();
    for (track, line_stats) in text.lines().filter_map(decode_line).take(HISTORY_MAX) {
        // Повтор трека в файле (файл правили вручную): первая, то есть самая свежая, запись главнее.
        if let std::collections::hash_map::Entry::Vacant(slot) = stats.entry((track.provider, track.id.clone())) {
            slot.insert(line_stats);
            items.push(track);
        }
    }
    (items, stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderKind;
    use crate::track_codec::tests::{cleanup, temp_file as codec_temp_file, track};

    fn temp_file(name: &str) -> PathBuf {
        codec_temp_file("history", name)
    }

    /// Пустая история в памяти и запись прослушиваний «в моменты» 1, 2, 3...
    fn played(plays: &[(&str, ProviderKind)]) -> History {
        let mut h = History::open(None);
        for (i, (id, provider)) in plays.iter().enumerate() {
            h.push_at(track(id, *provider), 100 + i as u64);
        }
        h
    }

    fn ids(h: &History) -> Vec<&str> {
        h.items().iter().map(|t| t.id.as_str()).collect()
    }

    #[test]
    fn puts_latest_first_without_duplicates() {
        let h = played(&[("a", ProviderKind::Local), ("b", ProviderKind::Local), ("a", ProviderKind::Local)]);
        assert_eq!(ids(&h), ["a", "b"]); // «a» сыгран снова: поднялся наверх
    }

    #[test]
    fn same_id_from_different_services_are_different_tracks() {
        let h = played(&[("1", ProviderKind::Local), ("1", ProviderKind::SoundCloud)]);
        assert_eq!(h.items().len(), 2);
    }

    #[test]
    fn is_capped_at_the_limit() {
        let mut h = History::open(None);
        for i in 0..HISTORY_MAX + 50 {
            h.push_at(track(&i.to_string(), ProviderKind::Local), i as u64);
        }
        assert_eq!(h.items().len(), HISTORY_MAX);
        assert_eq!(h.items()[0].id, (HISTORY_MAX + 49).to_string()); // свежие остались, старые ушли
        assert_eq!(h.stats.len(), HISTORY_MAX, "статистика вытесненных треков не копится");
        assert_eq!(h.stats_of(ProviderKind::Local, "0"), None);
    }

    #[test]
    fn counts_plays_and_remembers_last_time() {
        let h = played(&[("a", ProviderKind::Local), ("b", ProviderKind::Local), ("a", ProviderKind::Local)]);
        assert_eq!(h.stats_of(ProviderKind::Local, "a"), Some(PlayStats { plays: 2, last_played: 102 }));
        assert_eq!(h.stats_of(ProviderKind::Local, "b"), Some(PlayStats { plays: 1, last_played: 101 }));
        assert_eq!(h.stats_of(ProviderKind::Local, "нет"), None);
        let entries: Vec<_> = h.entries().map(|(t, s)| (t.id.as_str(), s.plays)).collect();
        assert_eq!(entries, [("a", 2), ("b", 1)]);
    }

    #[test]
    fn survives_restart_with_statistics() {
        let path = temp_file("restart");
        let mut h = History::open(Some(path.clone()));
        h.push_at(track("1", ProviderKind::SoundCloud), 500);
        h.push_at(track("2", ProviderKind::Local), 600);
        h.push_at(track("1", ProviderKind::SoundCloud), 700);
        let reopened = History::open(Some(path.clone()));
        assert_eq!(ids(&reopened), ["1", "2"]);
        assert_eq!(reopened.items()[0].provider, ProviderKind::SoundCloud);
        assert_eq!(reopened.items()[0].artists, ["А", "Б"]);
        assert_eq!(reopened.items()[0].duration_secs, 200);
        assert_eq!(reopened.stats_of(ProviderKind::SoundCloud, "1"), Some(PlayStats { plays: 2, last_played: 700 }));
        assert_eq!(reopened.stats_of(ProviderKind::Local, "2"), Some(PlayStats { plays: 1, last_played: 600 }));
        cleanup(&path);
    }

    #[test]
    fn track_with_cover_and_meta_keeps_them_next_to_statistics() {
        let mut t = track("9", ProviderKind::SoundCloud);
        t.cover_url = Some("https://example.com/a.jpg".into());
        t.genres = vec!["Rock".into()];
        let mut h = History::open(None);
        h.push_at(t, 42);
        let (items, stats) = parse(&serialize(&h.items, &h.stats));
        assert_eq!(items[0].cover_url.as_deref(), Some("https://example.com/a.jpg"));
        assert_eq!(items[0].genres, ["Rock"]);
        assert_eq!(stats[&(ProviderKind::SoundCloud, "9".to_owned())].last_played, 42);
    }

    #[test]
    fn old_files_without_statistics_are_read_as_one_play_unknown_time() {
        // Строки старого формата: пять полей, шесть (с обложкой) и семь (со сведениями).
        let old = [
            crate::track_codec::encode_track(&track("a", ProviderKind::Local)),
            crate::track_codec::encode_track(&Track { cover_url: Some("https://e.com/c.png".into()), ..track("b", ProviderKind::Local) }),
            crate::track_codec::encode_track(&Track { genres: vec!["Jazz".into()], ..track("c", ProviderKind::Local) }),
        ]
        .join("\n");
        let (items, stats) = parse(&old);
        assert_eq!(items.len(), 3);
        assert_eq!(items[2].genres, ["Jazz"]);
        assert!(stats.values().all(|s| *s == PlayStats::LEGACY));
        // После первого же прослушивания трек получает честное время и счёт «старый плюс один».
        let mut h = History { items, stats, path: None };
        h.push_at(track("a", ProviderKind::Local), 900);
        assert_eq!(h.stats_of(ProviderKind::Local, "a"), Some(PlayStats { plays: 2, last_played: 900 }));
        assert_eq!(h.stats_of(ProviderKind::Local, "b"), Some(PlayStats::LEGACY));
    }

    #[test]
    fn broken_lines_are_skipped_not_fatal() {
        let mut stats = HashMap::new();
        stats.insert((ProviderKind::Local, "ok".to_owned()), PlayStats { plays: 3, last_played: 5 });
        let good = serialize(&[track("ok", ProviderKind::Local)], &stats);
        let text = format!("мусор\nlocal\tне число\tx\ty\t\n{good}vk\t1\t\tпустой id\t\nlocal\t1\tz\tt\t\t\t\t\tне,статистика\n");
        let (items, stats) = parse(&text);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "ok");
        assert_eq!(stats[&(ProviderKind::Local, "ok".to_owned())].plays, 3);
    }

    #[test]
    fn duplicate_lines_keep_the_freshest() {
        let mut first = HashMap::new();
        first.insert((ProviderKind::Local, "a".to_owned()), PlayStats { plays: 7, last_played: 9 });
        let line = serialize(&[track("a", ProviderKind::Local)], &first);
        let (items, stats) = parse(&format!("{line}{}", serialize(&[track("a", ProviderKind::Local)], &HashMap::new())));
        assert_eq!(items.len(), 1);
        assert_eq!(stats[&(ProviderKind::Local, "a".to_owned())].plays, 7);
    }

    #[test]
    fn no_file_means_empty_history() {
        assert!(History::open(Some(temp_file("missing"))).items().is_empty());
        assert!(History::open(None).items().is_empty());
    }
}
