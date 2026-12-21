//! Закреплённая шапка главной: заголовок («Моя волна» или «Поиск»). Само поле поиска общее для всех экранов и стоит в верхней
//! панели окна (`ui/top_bar.rs`); результаты показывает главная.
//! Рисуется поверх прокрутки без фона.

use egui::{Align, Layout, Rect, Ui, UiBuilder, vec2};

use crate::app::McrateApp;
use crate::theme::Theme;
use crate::ui::components::screen_title;

/// Заголовок обычной главной.
const WAVE_TITLE: &str = "Моя волна";
/// Заголовок, пока показаны результаты поиска.
const SEARCH_TITLE: &str = "Поиск";
/// Высота строки шапки, px: по высоте заголовка.
pub(super) const HOME_HEADER_H: f32 = 56.0;
/// Зазор между шапкой и содержимым под ней, px.
pub(super) const HEADER_GAP: f32 = 18.0;

impl McrateApp {
    /// Текст заголовка: по нему же считают, помещаются ли рядом вкладки сервисов.
    pub(super) fn home_title(&self) -> &'static str {
        if self.ctl.find.query().is_empty() { WAVE_TITLE } else { SEARCH_TITLE }
    }

    /// Заголовок главной. `ui` — дочерний `Ui` на месте шапки (`draw_header_in`): строка стоит по её прямоугольнику.
    pub(super) fn home_header(&mut self, ui: &mut Ui, theme: &Theme) {
        let title = self.home_title();
        let row = ui.available_rect_before_wrap();
        let title_rect = Rect::from_min_size(row.min, vec2(row.width(), row.height()));
        ui.scope_builder(UiBuilder::new().max_rect(title_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            screen_title(ui, theme, title);
        });
    }

    /// Enter в поле: не ждать паузы в наборе. Во втором проходе Liquid Glass нажатий клавиш нет.
    /// Esc в поле: закрыть поиск, как в браузере. egui снимает фокус с поля по Esc сам, а `InputGuard`
    /// (ui/shortcuts.rs) не даёт тому же Esc уйти ещё и «назад» по истории.
    /// Поле стоит в верхней панели; в Liquid Glass оно лежит поверх страницы, и этот метод зовёт `search_glass_overlays`.
    pub(crate) fn home_search_keys(&mut self, ui: &Ui, search: &egui::Response) {
        if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            self.ctl.find.submit(&self.home_query);
        }
        if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close_home_search();
        }
    }
}
