//! Результаты поиска главной: что происходит с источниками и общий список треков.
//! Сам поиск, порядок результатов и состояния источников ведёт `mcrate_providers::UnifiedSearch`.

use egui::{Align, Layout, RichText, Ui};
use mcrate_core::ProviderKind;
use mcrate_providers::SourceStatus;

use crate::app::McrateApp;
use crate::controller::provider_label;
use crate::icons::Icon;
use crate::theme::Theme;
use crate::ui::components::{badged_track_list, empty_state, same_track_as};
use crate::ui::format::tracks_word;
use crate::ui::layout::{TRACK_LIST_MAX_WIDTH, centered_column, rows_in_view};
use crate::ui::widgets::{apply_list_gap, error_banner, loading_indicator};

/// Сторона индикатора загрузки в строке источника, px.
const SOURCE_INDICATOR_SIZE: f32 = 28.0;
/// Отступ над пустым состоянием «ничего не найдено», px.
const EMPTY_TOP_SPACE: f32 = 24.0;
/// Отступ после строки состояния, px.
const NOTE_GAP: f32 = 8.0;

/// Строка над списком про один источник.
#[derive(Debug, PartialEq)]
enum Note {
    Loading(String),
    Error(String),
    Info(String),
}

impl McrateApp {
    /// Всё под шапкой главной, пока идёт или показан поиск.
    pub(super) fn home_search_results(&mut self, ui: &mut Ui, theme: &Theme) {
        centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| {
            self.search_notes(ui, theme);
            if !self.ctl.find.results().is_empty() {
                self.search_list(ui, theme);
            } else if !self.ctl.find.is_busy() {
                let broken = self.ctl.find.statuses().any(|(_, s)| matches!(s, SourceStatus::Failed(_) | SourceStatus::Unavailable(_)));
                let text = empty_text(self.ctl.find.query(), broken);
                empty_state(ui, theme, EMPTY_TOP_SPACE, Icon::Search, "Ничего не найдено", &text);
            }
        });
    }

    /// Строки состояния источников и ошибка воспроизведения.
    fn search_notes(&self, ui: &mut Ui, theme: &Theme) {
        let has_results = !self.ctl.find.results().is_empty();
        for (kind, status) in self.ctl.find.statuses() {
            let Some(note) = source_note(kind, status, has_results) else { continue };
            match note {
                Note::Loading(text) => {
                    ui.horizontal(|ui| {
                        loading_indicator(ui, theme, SOURCE_INDICATOR_SIZE);
                        ui.label(RichText::new(text).size(13.0).color(theme.palette.on_surface_variant));
                    });
                }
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
            ui.label(RichText::new(format!("Результаты по «{}»", self.ctl.find.query())).size(18.0).strong());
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
            let items = results.to_vec();
            self.ctl.play_list(items, index);
        }
    }
}

/// Что написать про источник `kind`. `None`: сказать нечего (ответил и что-то нашёл, или молчать уместнее).
fn source_note(kind: ProviderKind, status: &SourceStatus, has_results: bool) -> Option<Note> {
    let name = provider_label(kind);
    match status {
        SourceStatus::Waiting | SourceStatus::Searching => Some(Note::Loading(format!("{name}: ищем…"))),
        SourceStatus::Failed(e) => Some(Note::Error(format!("{name}: поиск не удался: {e} (повторить: Enter в поле поиска)"))),
        SourceStatus::Unavailable(reason) => Some(Note::Error(format!("{name} недоступен: {reason}"))),
        // Когда не нашлось вообще ничего, об этом говорит пустое состояние.
        SourceStatus::Done(0) if has_results && kind != ProviderKind::Local => {
            // SoundCloud показывает только полные треки: 30-секундные превью провайдер отбрасывает.
            let what = if kind == ProviderKind::SoundCloud { "полных треков" } else { "треков" };
            Some(Note::Info(format!("{name}: {what} не нашлось")))
        }
        SourceStatus::Done(_) | SourceStatus::Idle => None,
    }
}

/// Пояснение пустого состояния. `broken`: хотя бы один источник не ответил, поэтому за него не ручаемся.
fn empty_text(query: &str, broken: bool) -> String {
    if broken {
        format!("В ответивших источниках по запросу «{query}» ничего нет")
    } else {
        format!("По запросу «{query}» нет своих файлов и полных треков")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_and_broken_sources_are_reported() {
        let sc = ProviderKind::SoundCloud;
        assert!(matches!(source_note(sc, &SourceStatus::Waiting, true), Some(Note::Loading(_))));
        assert!(matches!(source_note(sc, &SourceStatus::Searching, false), Some(Note::Loading(_))));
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
    }

    #[test]
    fn empty_text_does_not_speak_for_broken_sources() {
        assert!(empty_text("q", false).contains("полных треков"));
        assert!(!empty_text("q", true).contains("полных треков"));
    }
}
