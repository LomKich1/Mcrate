//! Список «Мои треки» главной Liquid Glass.

use crate::app::{McrateApp, View};
use crate::theme::{TextRole, Theme};
use crate::ui::components::track_list;
use crate::ui::layout::{TRACK_LIST_MAX_WIDTH, centered_column};
use crate::ui::widgets::{ButtonKind, apply_list_gap, pill_button};
use egui::{RichText, Ui};

const CHART_COUNT: usize = 10; // строк в списке «Мои треки»

impl McrateApp {
    /// Список «Мои треки» (Liquid Glass): первые `CHART_COUNT` треков библиотеки.
    pub(super) fn home_chart(&mut self, ui: &mut Ui, theme: &Theme) {
        centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| self.home_chart_contents(ui, theme));
    }

    fn home_chart_contents(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Мои треки").size(theme.text_size(TextRole::TitleLarge)).family(crate::fonts::bold()).strong());
            ui.add_space(8.0);
            if pill_button(ui, theme, "Показать всё", None, ButtonKind::Tonal).clicked() {
                self.view = View::Library;
            }
        });
        ui.add_space(10.0);
        ui.spacing_mut().item_spacing.y = 4.0;

        apply_list_gap(ui, theme);
        let rows = self.ctl.library.iter().enumerate().take(CHART_COUNT);
        let total = self.ctl.library.len().min(CHART_COUNT);
        let current_id = self.ctl.now.as_ref().map(|t| t.id.as_str());
        let playing = self.ctl.is_playing();
        let play_index = track_list(ui, theme, rows, total, |track| current_id == Some(track.id.as_str()), playing);
        if let Some(i) = play_index {
            self.play_library_from(i);
        }
    }

    /// Включает всю библиотеку по порядку, начиная с трека `index`. Копия очереди делается только по клику.
    pub(super) fn play_library_from(&mut self, index: usize) {
        let items = self.ctl.library.clone();
        self.ctl.play_list(items, index);
    }
}
