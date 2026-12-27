//! Записи левой панели «Моя медиатека»: что в ней показывать, как фильтровать и сортировать.
//!
//! Модель без egui: из данных приложения собирается список записей (свои коллекции, плейлисты, подписки), а панель
//! только рисует то, что осталось после фильтров (`visible`). Поэтому правила покрыты тестами отдельно от рисования.

/// Вид записи: по нему работают плашки-фильтры («Плейлисты», «Исполнители»).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryKind {
    /// Свои списки приложения: «Понравившиеся», «Скачанные», «Локальная коллекция». Для фильтров это тоже плейлисты.
    Collection,
    Playlist,
    Artist,
}

/// Куда ведёт запись.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    Liked,
    Downloaded,
    Local,
    /// Плейлист по его id.
    Playlist(u64),
    /// Автор по номеру в списке подписок.
    Artist(usize),
}

/// Одна строка панели.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub target: Target,
    pub kind: EntryKind,
    pub title: String,
    pub subtitle: String,
    /// Закреплена вверху списка при любой сортировке (свои коллекции).
    pub pinned: bool,
}

/// Плашка-фильтр над списком. Не выбрана ни одна: видны все записи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chip {
    Playlists,
    Artists,
}

impl Chip {
    pub(crate) const ALL: [Chip; 2] = [Chip::Playlists, Chip::Artists];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Chip::Playlists => "Плейлисты",
            Chip::Artists => "Исполнители",
        }
    }

    fn matches(self, kind: EntryKind) -> bool {
        match self {
            Chip::Playlists => matches!(kind, EntryKind::Collection | EntryKind::Playlist),
            Chip::Artists => kind == EntryKind::Artist,
        }
    }
}

/// Порядок записей под закреплёнными.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sort {
    /// Как хранятся: новые плейлисты и подписки выше.
    #[default]
    Recent,
    /// По названию.
    Alphabet,
}

impl Sort {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Sort::Recent => "Недавно",
            Sort::Alphabet => "По алфавиту",
        }
    }

    /// Следующий порядок по кругу (щелчок по подписи).
    pub(crate) fn next(self) -> Self {
        match self {
            Sort::Recent => Sort::Alphabet,
            Sort::Alphabet => Sort::Recent,
        }
    }
}

/// Состояние панели, которое живёт только в интерфейсе.
#[derive(Clone, Debug, Default)]
pub(crate) struct PanelState {
    pub chip: Option<Chip>,
    pub query: String,
    /// Открыто ли поле поиска по медиатеке.
    pub search_open: bool,
    pub sort: Sort,
}

impl PanelState {
    /// Щелчок по плашке: выбранная выключается, другая включается (одновременно активна одна).
    pub(crate) fn toggle_chip(&mut self, chip: Chip) {
        self.chip = if self.chip == Some(chip) { None } else { Some(chip) };
    }
}

/// Записи, которые видны при данных фильтре, запросе и сортировке. Закреплённые идут первыми в исходном порядке,
/// остальные в выбранном. Запрос ищется в названии без учёта регистра.
pub(crate) fn visible<'a>(entries: &'a [Entry], state: &PanelState) -> Vec<&'a Entry> {
    let query = state.query.trim().to_lowercase();
    let mut shown: Vec<&Entry> = entries
        .iter()
        .filter(|entry| state.chip.is_none_or(|chip| chip.matches(entry.kind)))
        .filter(|entry| query.is_empty() || entry.title.to_lowercase().contains(&query))
        .collect();
    // Стабильная сортировка: закреплённые вверх, дальше либо исходный порядок, либо алфавит.
    shown.sort_by(|a, b| {
        b.pinned.cmp(&a.pinned).then_with(|| match (a.pinned, state.sort) {
            (false, Sort::Alphabet) => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            _ => std::cmp::Ordering::Equal,
        })
    });
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(target: Target, kind: EntryKind, title: &str, pinned: bool) -> Entry {
        Entry { target, kind, title: title.into(), subtitle: String::new(), pinned }
    }

    fn sample() -> Vec<Entry> {
        vec![
            entry(Target::Liked, EntryKind::Collection, "Понравившиеся", true),
            entry(Target::Local, EntryKind::Collection, "Локальная коллекция", true),
            entry(Target::Playlist(2), EntryKind::Playlist, "Ночной драйв", false),
            entry(Target::Playlist(1), EntryKind::Playlist, "Альфа", false),
            entry(Target::Artist(0), EntryKind::Artist, "МУПП", false),
            entry(Target::Artist(1), EntryKind::Artist, "Беззвучие", false),
        ]
    }

    fn targets(entries: &[&Entry]) -> Vec<Target> {
        entries.iter().map(|e| e.target).collect()
    }

    #[test]
    fn without_filters_everything_is_shown_in_stored_order() {
        let entries = sample();
        let shown = visible(&entries, &PanelState::default());
        assert_eq!(shown.len(), 6);
        assert_eq!(targets(&shown)[..2], [Target::Liked, Target::Local]);
        assert_eq!(targets(&shown)[2..], [Target::Playlist(2), Target::Playlist(1), Target::Artist(0), Target::Artist(1)]);
    }

    #[test]
    fn playlist_chip_keeps_collections_and_playlists_but_not_artists() {
        let entries = sample();
        let state = PanelState { chip: Some(Chip::Playlists), ..Default::default() };
        let shown = visible(&entries, &state);
        assert!(shown.iter().all(|e| e.kind != EntryKind::Artist));
        assert_eq!(shown.len(), 4);
    }

    #[test]
    fn artist_chip_shows_only_artists() {
        let entries = sample();
        let state = PanelState { chip: Some(Chip::Artists), ..Default::default() };
        assert_eq!(targets(&visible(&entries, &state)), [Target::Artist(0), Target::Artist(1)]);
    }

    #[test]
    fn query_matches_title_ignoring_case_and_padding() {
        let entries = sample();
        let state = PanelState { query: "  НОЧНОЙ ".into(), ..Default::default() };
        assert_eq!(targets(&visible(&entries, &state)), [Target::Playlist(2)]);
    }

    #[test]
    fn alphabet_sorts_the_rest_but_keeps_pinned_on_top() {
        let entries = sample();
        let state = PanelState { sort: Sort::Alphabet, ..Default::default() };
        let shown = visible(&entries, &state);
        assert_eq!(targets(&shown)[..2], [Target::Liked, Target::Local], "закреплённые остаются сверху в своём порядке");
        let rest: Vec<&str> = shown[2..].iter().map(|e| e.title.as_str()).collect();
        assert_eq!(rest, ["Альфа", "Беззвучие", "МУПП", "Ночной драйв"]);
    }

    #[test]
    fn chip_toggles_off_when_pressed_again_and_switches_to_the_other() {
        let mut state = PanelState::default();
        state.toggle_chip(Chip::Artists);
        assert_eq!(state.chip, Some(Chip::Artists));
        state.toggle_chip(Chip::Playlists);
        assert_eq!(state.chip, Some(Chip::Playlists));
        state.toggle_chip(Chip::Playlists);
        assert_eq!(state.chip, None);
    }

    #[test]
    fn sort_cycles_between_both_orders() {
        assert_eq!(Sort::Recent.next(), Sort::Alphabet);
        assert_eq!(Sort::Alphabet.next(), Sort::Recent);
    }
}
