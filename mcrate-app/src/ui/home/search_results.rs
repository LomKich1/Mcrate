//! Результаты поиска: что происходит с источниками и общий список треков.
//! Сам поиск, порядок результатов и состояния источников ведёт `mcrate_providers::UnifiedSearch`.

use egui::{Align, Layout, Rect, RichText, Ui, UiBuilder, Vec2};
use mcrate_core::ProviderKind;
use mcrate_providers::{SearchScope, SourceStatus};

use crate::app::McrateApp;
use crate::controller::provider_label;
use crate::icons::Icon;
use crate::theme::Theme;
use crate::ui::components::{badged_track_list, empty_state, same_track_as};
use crate::ui::format::tracks_word;
use crate::ui::layout::{TRACK_LIST_MAX_WIDTH, centered_column, rows_in_view};
use crate::ui::widgets::{apply_list_gap, error_banner, loading_indicator};

/// Сторона индикатора загрузки по середине окна содержимого, px.
const SEARCH_INDICATOR_SIZE: f32 = 96.0;
/// Отступ над пустым состоянием «ничего не найдено», px.
const EMPTY_TOP_SPACE: f32 = 24.0;
/// Отступ после строки состояния, px.
const NOTE_GAP: f32 = 8.0;

/// Вкладки выбора сервиса: подпись и область поиска, в порядке показа.
pub(crate) const SCOPE_TABS: [(&str, SearchScope); 6] = [
    ("Все", SearchScope::All),
    ("SoundCloud", SearchScope::Only(ProviderKind::SoundCloud)),
    ("YouTube Music", SearchScope::Only(ProviderKind::YoutubeMusic)),
    ("Deezer", SearchScope::Only(ProviderKind::Deezer)),
    ("Яндекс Музыка", SearchScope::Only(ProviderKind::Yandex)),
    ("VK Музыка", SearchScope::Only(ProviderKind::Vk)),
];

/// Вкладки «Понравившихся»: те же, что в поиске, и ещё «Локальные» (лайки своих файлов). В поиск «Локальные» не входят:
/// свои файлы там ищутся вместе со всем остальным во вкладке «Все».
pub(crate) const LIKED_SCOPE_TABS: [(&str, SearchScope); 7] = [
    SCOPE_TABS[0], SCOPE_TABS[1], SCOPE_TABS[2], SCOPE_TABS[3], SCOPE_TABS[4], SCOPE_TABS[5],
    ("Локальные", SearchScope::Only(ProviderKind::Local)),
];

/// Строка над списком про один источник.
#[derive(Debug, PartialEq)]
enum Note {
    Error(String),
    Info(String),
}

impl McrateApp {
    /// Состояние источников и список найденных треков в меню поиска.
    pub(crate) fn home_search_results(&mut self, ui: &mut Ui, theme: &Theme) {
        centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| {
            // У сервиса без источника искать нечем: говорим об этом прямо, а не «ничего не найдено».
            if let SearchScope::Only(kind) = self.ctl.find.scope()
                && !self.ctl.find.has_source(kind)
            {
                let text = format!("{} пока нельзя искать: сервис ещё не подключён", provider_label(kind));
                empty_state(ui, theme, EMPTY_TOP_SPACE, Icon::Search, "Сервис не подключён", &text);
                return;
            }
            if let SearchScope::Only(kind) = self.ctl.find.scope()
                && let Some((_, SourceStatus::Unavailable(reason))) = self.ctl.find.statuses().find(|(k, _)| *k == kind)
            {
                empty_state(ui, theme, EMPTY_TOP_SPACE, Icon::Search, provider_label(kind), reason);
                return;
            }
            self.search_notes(ui, theme);
            if !self.ctl.find.results().is_empty() {
                self.search_list(ui, theme);
            } else if !self.ctl.find.is_busy() {
                let broken = self.ctl.find.statuses().any(|(_, s)| matches!(s, SourceStatus::Failed(_) | SourceStatus::Unavailable(_)));
                let text = empty_text(self.ctl.find.query(), broken, self.ctl.find.scope());
                empty_state(ui, theme, EMPTY_TOP_SPACE, Icon::Search, "Ничего не найдено", &text);
            }
        });
    }

    /// Индикатор поиска по середине окна содержимого `pane`, пока показывать ещё нечего. Рисуется вне прокрутки,
    /// поэтому стоит на месте. Наличие результатов в выбранной категории проверяет меню поиска.
    /// `alpha`: прозрачность слоя результатов.
    pub(crate) fn home_search_loading(&self, ui: &mut Ui, theme: &Theme, pane: Rect, alpha: f32) {
        if alpha < 1.0 / 255.0 || !self.ctl.find.is_busy() {
            return;
        }
        // На вкладке неподключённого сервиса по середине стоит пояснение: индикатор лёг бы на него.
        if let SearchScope::Only(kind) = self.ctl.find.scope()
            && !self.ctl.find.has_source(kind)
        {
            return;
        }
        let area = Rect::from_center_size(pane.center(), Vec2::splat(SEARCH_INDICATOR_SIZE));
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.multiply_opacity(alpha);
            loading_indicator(ui, theme, SEARCH_INDICATOR_SIZE);
        });
    }

    /// Строки об ошибках и пустых источниках и ошибка воспроизведения.
    fn search_notes(&self, ui: &mut Ui, theme: &Theme) {
        let has_results = !self.ctl.find.results().is_empty();
        for (kind, status) in self.ctl.find.statuses() {
            // Неподключённые аккаунты не должны закрывать выдачу остальных источников двумя баннерами.
            if self.ctl.find.scope() == SearchScope::All
                && matches!(kind, ProviderKind::Yandex | ProviderKind::Vk)
                && matches!(status, SourceStatus::Unavailable(_))
            {
                continue;
            }
            let Some(note) = source_note(kind, status, has_results) else { continue };
            match note {
                Note::Error(text) => error_banner(ui, theme, &text),
                Note::Info(text) => {
                    ui.label(RichText::new(text).size(13.0).color(theme.palette.on_surface_variant));
                }
            }
            ui.add_space(NOTE_GAP);
        }
        if let Some(err) = &self.ctl.play_error {
            error_banner(ui, theme, err);
            ui.add_space(NOTE_GAP);
        }
    }

    /// Заголовок со счётчиком и список. Клик ставит в очередь всё показанное, начиная с выбранного.
    fn search_list(&mut self, ui: &mut Ui, theme: &Theme) {
        let results = self.ctl.find.results();
        let count = results.len();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Треки").size(15.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let total = format!("{count} {}", tracks_word(count));
                ui.label(RichText::new(total).size(13.0).color(theme.palette.on_surface_variant));
            });
        });
        ui.add_space(6.0);

        let current = self.ctl.now.as_ref().map(|t| (t.id.clone(), t.provider));
        let playing = self.ctl.is_playing();
        apply_list_gap(ui, theme);
        // Своих файлов может найтись тысячи: рисуем только видимые строки.
        let clicked = rows_in_view(ui, count, theme.list_item_height(2), |ui, range| {
            let rows = range.map(|index| (index, &results[index]));
            badged_track_list(ui, theme, rows, count, |track| same_track_as(current.as_ref(), track), playing)
        });
        if let Some(index) = clicked {
            self.ctl.play_list(results.to_vec(), index);
        }
    }
}

/// Что написать про источник `kind`. `None`: сказать нечего (ответил и что-то нашёл, или молчать уместнее).
fn source_note(kind: ProviderKind, status: &SourceStatus, has_results: bool) -> Option<Note> {
    let name = provider_label(kind);
    match status {
        SourceStatus::Failed(e) => Some(Note::Error(format!("{name}: поиск не удался: {e} (повторить: Enter в поле поиска)"))),
        SourceStatus::Unavailable(reason) => Some(Note::Error(format!("{name} недоступен: {reason}"))),
        // Когда не нашлось вообще ничего, об этом говорит пустое состояние.
        SourceStatus::Done(0) if has_results && kind != ProviderKind::Local => {
            // SoundCloud показывает только полные треки: 30-секундные превью провайдер отбрасывает.
            let what = if kind == ProviderKind::SoundCloud { "полных треков" } else { "треков" };
            Some(Note::Info(format!("{name}: {what} не нашлось")))
        }
        SourceStatus::Done(1..) if kind == ProviderKind::Deezer => Some(Note::Info("Deezer: только превью до 30 секунд".into())),
        // Идущий поиск показывает общий индикатор (`home_search_loading`), без подписей.
        SourceStatus::Waiting | SourceStatus::Searching | SourceStatus::Done(_) | SourceStatus::Idle => None,
    }
}

/// Пояснение пустого состояния. `broken`: хотя бы один источник не ответил, поэтому за него не ручаемся.
/// В одном сервисе называем его: «свои файлы и полные треки» говорило бы о поиске по всем источникам.
fn empty_text(query: &str, broken: bool, scope: SearchScope) -> String {
    match scope {
        SearchScope::Only(kind) => format!("{}: по запросу «{query}» ничего нет", provider_label(kind)),
        SearchScope::All if broken => format!("В ответивших источниках по запросу «{query}» ничего нет"),
        SearchScope::All => format!("По запросу «{query}» нет своих файлов и полных треков"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_sources_are_reported_and_busy_ones_are_silent() {
        let sc = ProviderKind::SoundCloud;
        assert_eq!(source_note(sc, &SourceStatus::Waiting, true), None);
        assert_eq!(source_note(sc, &SourceStatus::Searching, false), None);
        let failed = SourceStatus::Failed("нет сети".into());
        assert!(matches!(source_note(sc, &failed, true), Some(Note::Error(t)) if t.contains("SoundCloud") && t.contains("нет сети")));
        let off = SourceStatus::Unavailable("нет клиента".into());
        assert!(matches!(source_note(sc, &off, false), Some(Note::Error(t)) if t.contains("недоступен")));
    }

    #[test]
    fn empty_service_is_mentioned_only_next_to_results() {
        let nothing = SourceStatus::Done(0);
        assert!(matches!(source_note(ProviderKind::SoundCloud, &nothing, true), Some(Note::Info(t)) if t.contains("полных")));
        assert_eq!(source_note(ProviderKind::SoundCloud, &nothing, false), None);
        assert_eq!(source_note(ProviderKind::Local, &nothing, true), None);
        assert_eq!(source_note(ProviderKind::SoundCloud, &SourceStatus::Done(3), true), None);
        assert!(matches!(source_note(ProviderKind::Deezer, &SourceStatus::Done(1), true), Some(Note::Info(t)) if t.contains("превью")));
    }

    #[test]
    fn empty_text_does_not_speak_for_broken_sources() {
        let all = SearchScope::All;
        assert!(empty_text("q", false, all).contains("полных треков"));
        assert!(!empty_text("q", true, all).contains("полных треков"));
    }

    #[test]
    fn empty_text_names_the_chosen_service() {
        let text = empty_text("q", false, SearchScope::Only(ProviderKind::SoundCloud));
        assert!(text.starts_with("SoundCloud") && !text.contains("своих файлов"));
    }

    #[test]
    fn scope_tabs_start_with_all_and_cover_each_service_once() {
        assert_eq!(SCOPE_TABS[0].1, SearchScope::All);
        let kinds: Vec<_> = SCOPE_TABS.iter().filter_map(|(_, s)| if let SearchScope::Only(k) = s { Some(*k) } else { None }).collect();
        let unique: std::collections::HashSet<_> = kinds.iter().collect();
        assert_eq!(kinds.len(), unique.len());
        assert!(!kinds.contains(&ProviderKind::Local));
        for kind in [ProviderKind::Deezer, ProviderKind::Yandex, ProviderKind::Vk] {
            assert!(kinds.contains(&kind));
            assert!(LIKED_SCOPE_TABS.contains(&(provider_label(kind), SearchScope::Only(kind))));
        }
    }
}
