//! Главная. Material 3: лента рекомендаций (`feed.rs`). Liquid Glass: волна и полки.
//! В настройках волну можно заменить «звуковой топографией» (`ui/topography.rs`): линии высот на всём фоне главной.
//! Волна (`wave_block.rs`, расчёт в `ui/wave.rs`) живёт всегда (в паузе медленно дрейфует), реагирует на воспроизведение,
//! смену трека, прогресс, курсор и клики. В настройках доступно уменьшение движения. Высота, яркость и скорость лент
//! следуют за настоящим спектром из аудиодвижка (`Controller::visualizer`, 128 полос); на паузе спектр игнорируется.

mod carousel;
mod dashboard;
mod feed;
mod media_card;
mod search_results;
pub(super) mod shade;
mod shelf;
mod shelves;
mod wave_block;

use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::settings::HomeVisual;
use crate::theme::{TextRole, Theme};
use crate::ui::layout::{pane_scroll, scroll_end_padding};
use crate::ui::library::{edge_fade_color, page_edge_fades};
use crate::ui::widgets::{ButtonKind, pill_button};
use egui::{RichText, ScrollArea, Ui};

pub(crate) use media_card::{MediaCard, MediaCardInteraction, QUICK_CARD_HEIGHT, QUICK_CARD_WIDTH, media_card};
pub(crate) use search_results::{LIKED_SCOPE_TABS, SCOPE_TABS};

impl McrateApp {
    /// Главная с прокруткой поверх фона страницы.
    pub(crate) fn home_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let bleed = self.bleed;
        // «Звуковая топография» вместо волны: линии на всей области страницы, под содержимым.
        let topography = theme.settings.home_visual == HomeVisual::Topography;
        // Окно содержимого целиком: вместе с вылетом до краёв.
        let content = ui.available_rect_before_wrap();
        let pane = bleed.expand(content);
        if topography {
            self.home_topography(ui, theme, pane);
        }
        // Без размытия и непрозрачного фона прокрутка не заходит в верхний отступ.
        let scroll_bleed = if theme.page_blur_active() || edge_fade_color(theme).is_some() { bleed } else { bleed.below_header() };
        pane_scroll(ui, scroll_bleed, ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
            area.show(ui, |ui| {
                self.home_content(ui, theme);
                scroll_end_padding(ui, self.bottom_inset);
            })
        });
        // Под топографией затемнения нет: оно закрасило бы линии, а их вид не меняем.
        if theme.page_blur_active() || !topography {
            page_edge_fades(ui, theme, bleed, (pane.top(), content.top()), self.bottom_inset);
        }
    }

    /// Обычное содержимое главной: в Material 3 лента рекомендаций, в Liquid Glass прежние волна и полки.
    fn home_content(&mut self, ui: &mut Ui, theme: &Theme) {
        if !theme.glass_active() {
            self.home_feed_view(ui, theme);
            return;
        }
        // При «звуковой топографии» волны нет: линии уже нарисованы фоном в `home_view`.
        if theme.settings.home_visual == HomeVisual::Wave {
            self.home_wave(ui, theme);
        }

        if self.ctl.library.is_empty() {
            ui.add_space(24.0);
            self.home_empty(ui, theme);
        } else {
            ui.add_space(28.0);
            self.home_quick(ui, theme);
            ui.add_space(28.0);
            self.home_artists(ui, theme);
            ui.add_space(28.0);
            self.home_chart(ui, theme);
        }
    }

    /// Пустая библиотека: заголовок и кнопка вместо полок.
    fn home_empty(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.label(RichText::new("Здесь пока пусто").size(theme.text_size(TextRole::TitleLarge)).strong());
        ui.add_space(12.0);
        if pill_button(ui, theme, "Добавить музыку", Some(Icon::Plus), ButtonKind::Filled).clicked() {
            self.view = View::Library;
        }
    }
}
