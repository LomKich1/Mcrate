//! Общая верхняя панель окна: меню слева, по центру «Главная» с поиском, справа аватар профиля.
//!
//! Одна на все экраны, поэтому живёт отдельно и рисуется раскладкой окна (`app.rs`), а не экранами. Поиск общий: текст
//! попадает в `home_query`, а результаты показывает главная, на которую поиск уводит с любого экрана.

use egui::{Align, Color32, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use super::settings::controls::paint_avatar;
use super::settings::{SettingsSection, local_user_name};
use super::widgets::{ButtonKind, IconButton, PressShift, icon_button, press_content, press_rect, search_bar_fixed, search_height};
use super::window_layout::EDGE;
use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::theme::Theme;

/// Подсказка в пустом поле поиска.
const SEARCH_HINT: &str = "Что хочешь включить?";
/// Диаметр кнопки меню, px.
const NAV_BUTTON: f32 = 40.0;
/// Размер буквы имени в аватаре без картинки, доля его диаметра.
const AVATAR_INITIAL_SHARE: f32 = 0.42;
/// Насколько аватар светлеет под курсором (альфа белого).
const AVATAR_HOVER_ALPHA: u8 = 18;
/// Зазор между кнопкой «Главная» и полем поиска, px.
const HOME_SEARCH_GAP: f32 = 8.0;
/// Наибольшая ширина поля поиска, px.
const SEARCH_MAX_WIDTH: f32 = 480.0;
/// Какую долю ширины окна занимает поле поиска (до наибольшей ширины), и его наименьшая ширина, px.
const SEARCH_WINDOW_SHARE: f32 = 0.34;
const SEARCH_MIN_WIDTH: f32 = 240.0;
/// Сколько места слева занимает кнопка меню вместе с отступом от края окна, px.
const LEFT_CLUSTER_WIDTH: f32 = EDGE + NAV_BUTTON;

/// Ширина поля поиска в окне шириной `window_width`.
fn search_width(window_width: f32) -> f32 {
    (window_width * SEARCH_WINDOW_SHARE).clamp(SEARCH_MIN_WIDTH, SEARCH_MAX_WIDTH)
}

/// Прямоугольник центральной группы («Главная» диаметром `home` и поиск): по центру окна, но не заходит на кнопку
/// меню слева.
fn center_cluster(bar: Rect, home: f32) -> Rect {
    let width = home + HOME_SEARCH_GAP + search_width(bar.width());
    let left = (bar.center().x - width / 2.0).max(bar.left() + LEFT_CLUSTER_WIDTH + EDGE);
    Rect::from_min_size(pos2(left, bar.top()), vec2(width, bar.height()))
}

impl McrateApp {
    /// Рисует верхнюю панель в `bar` (полоса на всю ширину окна над панелями).
    pub(crate) fn top_bar(&mut self, ui: &mut Ui, theme: &Theme, bar: Rect) {
        // «Сейчас играет» не раздел: пока он открыт, подсвечен экран, с которого его открыли.
        let nav_view = if self.view == View::NowPlaying { self.view_before_np } else { self.view };
        self.top_bar_left(ui, theme, bar);
        // Диаметр «Главной» и аватара равен высоте поля поиска, а она у тем разная.
        let round = search_height(theme);
        self.top_bar_center(ui, theme, center_cluster(bar, round), nav_view);
        self.top_bar_profile(ui, theme, bar);
    }

    /// Кнопка меню настроек.
    fn top_bar_left(&mut self, ui: &mut Ui, theme: &Theme, bar: Rect) {
        // Пока меню открыто, кнопка подсвечена.
        let menu_open = self.settings_menu.is_some();
        let area = Rect::from_min_size(pos2(bar.left() + EDGE, bar.top()), vec2(LEFT_CLUSTER_WIDTH - EDGE, bar.height()));
        ui.scope_builder(UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center)), |ui| {
            if icon_button(ui, theme, IconButton::new(Icon::Settings, NAV_BUTTON, "Настройки").active(menu_open)).clicked() {
                self.open_settings(SettingsSection::General);
            }
        });
    }

    /// «Главная» и общий поиск. Набор текста на любом экране уводит на главную, где показаны результаты.
    fn top_bar_center(&mut self, ui: &mut Ui, theme: &Theme, area: Rect, nav_view: View) {
        let width = search_width(ui.max_rect().width());
        ui.scope_builder(UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = HOME_SEARCH_GAP;
            let on_home = nav_view == View::Home;
            let icon = if on_home { Icon::Home } else { Icon::HomeOutline };
            // Не на главной фон как у поля поиска рядом; в Liquid Glass поле без заливки, значит и кнопка тоже.
            let idle = if theme.glass_active() { Color32::TRANSPARENT } else { theme.palette.surface_container_high };
            let home = IconButton::new(icon, search_height(theme), "Главная").kind(ButtonKind::Tonal).active(on_home).idle_fill(idle);
            if icon_button(ui, theme, home).clicked() {
                // Клик по «Главная» на самой главной закрывает открытый поиск (как Esc в поле); с других экранов просто ведёт на главную.
                if !self.close_home_search() {
                    self.view = View::Home;
                }
            }
            let before = self.home_query.clone();
            let search = search_bar_fixed(ui, theme, &mut self.home_query, SEARCH_HINT, width);
            self.home_search_keys(ui, &search);
            if self.home_query != before && !self.home_query.trim().is_empty() && nav_view != View::Home {
                self.view = View::Home;
            }
        });
    }

    /// Аватар профиля справа: открывает настройки профиля. При нажатии вдавливается, как остальные элементы.
    fn top_bar_profile(&mut self, ui: &mut Ui, theme: &Theme, bar: Rect) {
        let size = search_height(theme);
        let rect = Rect::from_center_size(pos2(bar.right() - EDGE - size / 2.0, bar.center().y), vec2(size, size));
        let response = ui.interact(rect, ui.scope_id().with("top_bar_profile"), Sense::click());
        // Сжимается только рисунок, вместе с буквой имени: клик ловится по исходному `rect`.
        let shift = PressShift::new(rect, press_rect(ui, response.id, &response, rect));
        let name = self.ctl.profile.display_name(local_user_name()).to_string();
        press_content(ui, shift, |ui| {
            paint_avatar(ui, theme, rect.center(), size / 2.0, size * AVATAR_INITIAL_SHARE, &name, self.ctl.avatar());
            if response.hovered() {
                ui.painter().circle_filled(rect.center(), size / 2.0, Color32::from_white_alpha(AVATAR_HOVER_ALPHA));
            }
        });
        if crate::ui::tooltip::tip(response, theme, "Профиль").clicked() {
            self.open_settings(SettingsSection::Profile);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_width_follows_the_window_within_limits() {
        assert_eq!(search_width(400.0), SEARCH_MIN_WIDTH);
        assert_eq!(search_width(5000.0), SEARCH_MAX_WIDTH);
        assert!((search_width(1200.0) - 1200.0 * SEARCH_WINDOW_SHARE).abs() < 1e-3);
    }

    /// Высоты поля поиска в обеих темах: от них зависит ширина центральной группы.
    const HOME_SIZES: [f32; 2] = [52.0, 56.0];

    #[test]
    fn center_cluster_never_overlaps_the_left_buttons() {
        for (width, round) in [900.0_f32, 1100.0, 1400.0, 2000.0].into_iter().flat_map(|w| HOME_SIZES.map(|s| (w, s))) {
            let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 64.0));
            let cluster = center_cluster(bar, round);
            assert!(cluster.left() >= LEFT_CLUSTER_WIDTH, "ширина окна {width}: группа заходит на кнопки слева");
            assert!(cluster.right() <= bar.right() - EDGE - round, "ширина окна {width}: группа заходит на аватар");
        }
    }

    #[test]
    fn center_cluster_is_centered_in_a_wide_window() {
        let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 64.0));
        assert!((center_cluster(bar, HOME_SIZES[0]).center().x - 800.0).abs() < 1e-3);
    }
}
