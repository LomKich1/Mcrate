//! Журнал «когда трек добавлен» к коллекции: время в секундах Unix по паре «сервис, id».
//!
//! Живёт рядом со списком треков, а не внутри строки трека: формат строки (`track_codec`) общий для истории,
//! лайков и плейлистов, и менять его ради одной коллекции нельзя. Каждая запись это отдельная служебная строка
//! `@added<TAB>сервис<TAB>секунды<TAB>id`. Сборка, которая о журнале не знает, прочтёт её как битую строку трека
//! и пропустит, поэтому старые версии файл не ломают. У треков, добавленных до появления журнала, даты нет.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ProviderKind;
use crate::track_codec::{escape, unescape};

/// Начало служебной строки журнала.
pub(crate) const ADDED_TAG: &str = "@added";

/// Журнал дат добавления: трек определяют сервис и id (у разных сервисов id могут совпасть).
#[derive(Debug, Default)]
pub(crate) struct AddedLog {
    at: HashMap<(ProviderKind, String), u64>,
}

impl AddedLog {
    /// Когда трек добавлен; `None`, если дату не записали (добавлен до журнала или пришёл при первой сверке).
    pub(crate) fn get(&self, provider: ProviderKind, id: &str) -> Option<u64> {
        self.at.get(&(provider, id.to_owned())).copied()
    }

    /// Записывает, что трек добавлен в момент `secs`.
    pub(crate) fn mark(&mut self, provider: ProviderKind, id: &str, secs: u64) {
        self.at.insert((provider, id.to_owned()), secs);
    }

    /// Забывает дату трека, который убрали из коллекции: при следующем добавлении она будет новой.
    pub(crate) fn forget(&mut self, provider: ProviderKind, id: &str) {
        self.at.remove(&(provider, id.to_owned()));
    }

    /// Разбирает служебную строку журнала. `false`, если строка не из журнала или повреждена.
    pub(crate) fn read_line(&mut self, line: &str) -> bool {
        let Some(rest) = line.strip_prefix(ADDED_TAG).and_then(|r| r.strip_prefix('\t')) else { return false };
        let mut fields = rest.splitn(3, '\t');
        let (Some(provider), Some(secs), Some(id)) = (fields.next(), fields.next(), fields.next()) else { return true };
        if let (Some(provider), Ok(secs)) = (ProviderKind::from_key(provider), secs.parse::<u64>()) {
            self.mark(provider, &unescape(id), secs);
        }
        true // строка журнальная, пусть и битая: как трек её читать не нужно
    }

    /// Строки журнала для записи в файл (порядок стабилен: файл не «дрожит» между сохранениями).
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut entries: Vec<_> = self.at.iter().collect();
        entries.sort_by(|a, b| (a.0.0.key(), &a.0.1).cmp(&(b.0.0.key(), &b.0.1)));
        entries.into_iter().map(|((provider, id), secs)| format!("{ADDED_TAG}\t{}\t{secs}\t{}\n", provider.key(), escape(id))).collect()
    }
}

/// Текущее время в секундах Unix (0, если часы стоят до 1970 года).
pub(crate) fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_lines_read_back_with_tabs_in_ids() {
        let mut log = AddedLog::default();
        log.mark(ProviderKind::SoundCloud, "a\tb", 1_700_000_000);
        log.mark(ProviderKind::Local, "x", 5);
        let mut back = AddedLog::default();
        for line in log.lines().iter().flat_map(|text| text.lines()) {
            assert!(back.read_line(line));
        }
        assert_eq!(back.get(ProviderKind::SoundCloud, "a\tb"), Some(1_700_000_000));
        assert_eq!(back.get(ProviderKind::Local, "x"), Some(5));
        assert_eq!(back.get(ProviderKind::Local, "a\tb"), None);
    }

    #[test]
    fn foreign_and_broken_lines_do_not_add_entries() {
        let mut log = AddedLog::default();
        assert!(!log.read_line("local\t10\tid\tтрек\tА")); // обычная строка трека
        assert!(log.read_line("@added\tneizvestno\t10\tid")); // журнальная, но сервис неизвестен
        assert!(log.read_line("@added\tlocal\tне число\tid"));
        assert!(log.read_line("@added\tlocal"));
        assert_eq!(log.get(ProviderKind::Local, "id"), None);
    }

    #[test]
    fn forgotten_track_has_no_date() {
        let mut log = AddedLog::default();
        log.mark(ProviderKind::Local, "a", 1);
        log.forget(ProviderKind::Local, "a");
        assert_eq!(log.get(ProviderKind::Local, "a"), None);
    }
}
