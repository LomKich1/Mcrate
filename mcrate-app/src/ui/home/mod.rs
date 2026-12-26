//! Главная. Material 3: лента рекомендаций (`feed.rs`). Liquid Glass: волна и полки.
//! Пока в поле поиска есть текст, вместо волны и полок показаны результаты (`search_results.rs`); смену слоёв и сброс поиска
//! при уходе с главной ведёт `search_host.rs`, закреплённую шапку с поиском рисует `header.rs`, а вкладки
//! сервисов в ней — `search_results.rs`.
//! Liquid Glass сохраняет прежние горизонтальные полки со стрелками и список ниже.
//! В настройках волну можно заменить «звуковой топографией» (`ui/topography.rs`): линии высот на всём фоне главной.
//! Волна (`wave_block.rs`, расчёт в `ui/wave.rs`) живёт всегда (в паузе медленно дрейфует), реагирует на воспроизведение,
//! смену трека, прогресс, курсор и клики. В настройках доступно уменьшение движения. Высота, яркость и скорость лент
//! следуют за настоящим спектром из аудиодвижка (`Controller::visualizer`, 128 полос); на паузе спектр игнорируется.

mod carousel;
mod dashboard;
mod feed;
mod header;
mod media_card;
mod search_host;
mod search_results;
mod search_swap;
pub(super) mod shade;
mod shelf;
mod shelves;
mod wave_block;

use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::settings::HomeVisual;
use crate::theme::{TextRole, Theme};
use crate::ui::components::{bleed_under_header, draw_header_in, reserve_header};
use crate::ui::layout::{pane_scroll, scroll_end_padding};
use crate::ui::library::page_edge_fades;
use crate::ui::widgets::{ButtonKind, pill_button};
use egui::{Rect, RichText, ScrollArea, Ui, vec2};

use header::{HEADER_GAP, HOME_HEADER_H};

pub(crate) use media_card::{MediaCard, MediaCardInteraction, QUICK_CARD_HEIGHT, QUICK_CARD_WIDTH, media_card};
pub(crate) use search_results::{LIKED_SCOPE_TABS, SCOPE_TABS};
pub(crate) use search_swap::SearchSwap;

impl McrateApp {
    pub(crate) fn home_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let bleed = self.bleed;
        // «Звуковая топография» вместо волны: линии на всей области страницы, под содержимым.
        let topography = theme.settings.home_visual == HomeVisual::Topography;
        // Окно содержимого целиком: вместе с вылетом до краёв.
        let pane = bleed.expand(ui.available_rect_before_wrap());
        if topography {
            self.home_topography(ui, theme, pane);
        }
        // Заголовок и поиск закреплены: место под них занято, сами они рисуются ПОСЛЕ прокрутки, чтобы лежать поверх неё.
        // Содержимое уходит под них до верха панели (фона у шапки нет, у поля поиска тень).
        // Вкладки поиска стоят в строке заголовка; в узком окне строкой ниже, тогда шапка выше.
        let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), HOME_HEADER_H));
        let tabs = self.home_tabs_rect(ui, theme, row);
        let searching = !self.ctl.find.query().is_empty();
        let height = if searching { (tabs.bottom() - row.top()).max(HOME_HEADER_H) } else { HOME_HEADER_H };
        // Один шаг на кадр до прокрутки: тело и закреплённые вкладки берут одно и то же положение смены.
        let swap = self.home_swap_step(theme);
        // Шапка есть только у поиска: на обычной главной места под неё нет, при смене оно растёт плавно.
        let shown = swap.search_alpha();
        let header = if shown > 0.0 {
            let header = reserve_header(ui, height * shown);
            ui.add_space(HEADER_GAP * shown);
            header
        } else {
            Rect::from_min_size(row.min, vec2(row.width(), 0.0))
        };
        // Прокрутка растянута до краёв панели: полоса прокрутки лежит на самом краю, а карточки
        // и заголовки уходят под край, а не режутся в отступе от него (см. `pane_scroll`).
        let scroll_bleed = bleed_under_header(ui, theme, bleed, header);
        pane_scroll(ui, scroll_bleed, ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
            area.show(ui, |ui| {
                crate::ui::autoscroll::apply_to_area(ui);
                self.home_body(ui, theme, swap);
                scroll_end_padding(ui, self.bottom_inset);
            })
        });
        // Под топографией затемнения нет: оно закрасило бы линии, а их вид не меняем.
        if theme.page_blur_active() || !topography {
            let panel_top = header.top() - bleed.top;
            page_edge_fades(ui, theme, bleed, (panel_top, header.bottom()), self.bottom_inset);
        }
        if shown > 0.0 {
            draw_header_in(ui, row, |ui| {
                ui.multiply_opacity(shown);
                self.home_header(ui, theme);
            });
        }
        self.home_scope_pinned(ui, theme, tabs, swap.search_alpha());
        // Последним: появление и пропажа индикатора не сдвигают автоматические id остальных виджетов.
        self.home_search_loading(ui, theme, pane, swap.search_alpha());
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
