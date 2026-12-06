//! Закреплённая шапка главной: заголовок («Моя волна» или «Поиск») и поле поиска в одной строке.
//! Рисуется поверх прокрутки без фона; вокруг поля лежит тень (`paint_search_shadow`).

use egui::{Align, FontId, Key, Layout, Rect, Ui, UiBuilder, pos2, vec2};

use crate::app::McrateApp;
use crate::theme::{TextRole, Theme};
use crate::ui::components::screen_title;
use crate::ui::layout::TRACK_LIST_MAX_WIDTH;
use crate::ui::widgets::{SearchField, SearchSpec, paint_search_shadow, search_bar_fixed};

/// Заголовок обычной главной. По его ширине держится колонка заголовка и во время поиска.
const WAVE_TITLE: &str = "Моя волна";
/// Заголовок, пока показаны результаты поиска.
const SEARCH_TITLE: &str = "Поиск";
/// Высота строки шапки, px: по высоте поля поиска Material 3.
pub(super) const HOME_HEADER_H: f32 = 56.0;
/// Зазор между шапкой и содержимым под ней, px.
pub(super) const HEADER_GAP: f32 = 18.0;
/// Зазор между заголовком и полем поиска, px.
const TITLE_GAP: f32 = 16.0;
/// Подсказка в пустом поле поиска.
const SEARCH_HINT: &str = "Поиск по названию и исполнителю";
/// Самая узкая ширина поля поиска, px.
const SEARCH_MIN_WIDTH: f32 = 160.0;

impl McrateApp {
    /// Заголовок и поиск в одной строке. `ui` — дочерний `Ui` на месте шапки (`draw_header_in`): строки стоят по её прямоугольнику.
    pub(super) fn home_header(&mut self, ui: &mut Ui, theme: &Theme) {
        let title = if self.ctl.find.query().is_empty() { WAVE_TITLE } else { SEARCH_TITLE };
        let row = ui.available_rect_before_wrap();
        let title_w = (row.width() * 0.45).min(360.0);
        // Не уже обычного заголовка: поле поиска не прыгает, когда заголовки меняются.
        let min_w = title_width(ui, theme, WAVE_TITLE).min(title_w);
        let shown_w = title_width(ui, theme, title).clamp(min_w, title_w);
        let title_rect = Rect::from_min_size(row.min, vec2(shown_w, row.height()));
        ui.scope_builder(UiBuilder::new().max_rect(title_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            screen_title(ui, theme, title);
        });

        // Поле стоит ровно в колонке списка треков (её рисует `home_search_results` по тем же правилам).
        let column_w = row.width().min(TRACK_LIST_MAX_WIDTH);
        let (column_left, column_right) = (row.center().x - column_w / 2.0, row.center().x + column_w / 2.0);
        // На узком окне колонка начинается левее конца заголовка: тогда поле идёт сразу за ним.
        let spacing = ui.spacing().item_spacing.x;
        let start = row.left() + shown_w + spacing + TITLE_GAP + spacing;
        let left = column_left.max(start);
        let width = (column_right - left).max(SEARCH_MIN_WIDTH);
        let search_rect = Rect::from_min_size(pos2(left, row.top()), vec2(width, row.height()));
        // Шапка без фона лежит поверх уходящего под неё содержимого: тень отделяет поле от него.
        paint_search_shadow(ui, theme, search_rect);
        let search = ui
            .scope_builder(UiBuilder::new().max_rect(search_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
                search_bar_fixed(ui, theme, &mut self.home_query, SearchSpec::new(SEARCH_HINT, SearchField::Home), width)
            })
            .inner;
        self.home_search_keys(ui, &search);
    }

    /// Enter в поле: не ждать паузы в наборе. Во втором проходе Liquid Glass нажатий клавиш нет.
    /// Esc в поле: закрыть поиск, как в браузере. egui снимает фокус с поля по Esc сам, а `InputGuard`
    /// (ui/shortcuts.rs) не даёт тому же Esc уйти ещё и «назад» по истории.
    /// В Liquid Glass поле лежит поверх страницы, и этот метод зовёт `search_glass_overlays`, а не шапка.
    pub(crate) fn home_search_keys(&mut self, ui: &Ui, search: &egui::Response) {
        if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.ctl.find.submit(&self.home_query);
        }
        if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.close_home_search();
        }
    }
}

/// Ширина заголовка в том размере, в каком его рисует `screen_title`.
fn title_width(ui: &Ui, theme: &Theme, title: &str) -> f32 {
    let font = FontId::proportional(theme.text_size(TextRole::DisplaySmall));
    ui.painter().layout_no_wrap(title.to_owned(), font, theme.palette.on_surface).size().x
}
