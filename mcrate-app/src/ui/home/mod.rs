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
use egui::{Align, Color32, Layout, RichText, ScrollArea, Sense, Stroke, Ui, Vec2, vec2};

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

    /// У обеих тем одна лента. В Glass остаются визуализация и локальная подборка.
    fn home_content(&mut self, ui: &mut Ui, theme: &Theme) {
        if theme.glass_active() && theme.settings.home_visual == HomeVisual::Wave {
            self.home_wave(ui, theme);
            ui.add_space(24.0);
        }
        self.home_feed_view(ui, theme);
    }

    /// Пустая библиотека: вместо безликого сообщения показываем короткую презентацию продукта.
    /// Карточки остаются обычными egui-виджетами, поэтому сохраняют hover-анимации темы.
    fn home_empty(&mut self, ui: &mut Ui, theme: &Theme) {
        const HERO_HEIGHT: f32 = 250.0;
        const CARD_HEIGHT: f32 = 128.0;
        let p = &theme.palette;
        let time = ui.input(|input| input.time) as f32;
        let pulse = (time * 1.25).sin() * 0.5 + 0.5;
        let available = ui.available_width();
        let content_width = available.min(980.0);

        ui.allocate_ui_with_layout(vec2(available, HERO_HEIGHT), Layout::top_down(Align::Center), |ui| {
            let hero = ui.max_rect();
            let center = hero.center_top() + vec2(0.0, 102.0);
            ui.painter().circle_filled(center, 106.0 + pulse * 8.0, Color32::from_rgba_unmultiplied(p.primary.r(), p.primary.g(), p.primary.b(), 12));
            ui.painter().circle_filled(center, 78.0, Color32::from_rgba_unmultiplied(p.primary.r(), p.primary.g(), p.primary.b(), 28));
            ui.painter().circle_stroke(center, 52.0 + pulse * 3.0, Stroke::new(1.5, Color32::from_rgba_unmultiplied(p.primary.r(), p.primary.g(), p.primary.b(), 130)));
            crate::icons::paint_scaled(theme, ui.painter(), Icon::Note, center, (38.0, 1.0), p.on_primary_container);
            ui.add_space(24.0);
            ui.label(RichText::new("Музыка, которая звучит как ты").size(theme.text_size(TextRole::DisplaySmall)).strong().color(p.on_surface));
            ui.add_space(8.0);
            ui.label(RichText::new("Собери свою волну — всё нужное уже готово к старту").size(theme.text_size(TextRole::BodyLarge)).color(p.on_surface_variant));
        });

        ui.allocate_ui_with_layout(vec2(content_width, CARD_HEIGHT), Layout::left_to_right(Align::Center), |ui| {
            let gap = 12.0;
            let card_width = ((ui.available_width() - gap * 2.0) / 3.0).max(160.0);
            let cards = [
                (Icon::Folder, "Твоя библиотека", "Локальные треки в одном месте"),
                (Icon::Download, "Офлайн-коллекция", "Слушай без интернета"),
                (Icon::Queue, "Умная очередь", "Плеер подстраивается под тебя"),
            ];
            for (index, (icon, title, subtitle)) in cards.into_iter().enumerate() {
                if index > 0 { ui.add_space(gap); }
                feature_card(ui, theme, card_width, CARD_HEIGHT, icon, title, subtitle);
            }
        });
        ui.add_space(22.0);
        ui.vertical_centered(|ui| {
            if pill_button(ui, theme, "Добавить музыку", Some(Icon::Plus), ButtonKind::Filled).clicked() {
                self.view = View::Library;
            }
            ui.add_space(10.0);
            ui.label(RichText::new("Импортируй папку или отдельные файлы — поддержка сервисов появится здесь").size(theme.text_size(TextRole::BodySmall)).color(p.on_surface_variant));
        });
        ui.ctx().request_repaint();
    }
}

/// Компактная карточка возможности на пустом экране. Hover-слой берётся из общей палитры.
fn feature_card(ui: &mut Ui, theme: &Theme, width: f32, height: f32, icon: Icon, title: &str, subtitle: &str) {
    let p = &theme.palette;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let hover = ui.ctx().animate_bool_with_time(response.id.with("feature_hover"), response.hovered(), 0.18);
    let fill = Color32::from_rgba_unmultiplied(p.surface_container.r(), p.surface_container.g(), p.surface_container.b(), if p.dark { 150 } else { 190 });
    ui.painter().rect_filled(rect, theme.shape_radius(crate::theme::ShapeRole::Large), fill);
    if hover > 0.0 {
        ui.painter().rect_filled(rect, theme.shape_radius(crate::theme::ShapeRole::Large), theme.hover_lift(hover));
    }
    let icon_rect = egui::Rect::from_min_size(rect.min + vec2(16.0, 16.0), vec2(40.0, 40.0));
    ui.painter().circle_filled(icon_rect.center(), 20.0, p.primary_container);
    crate::icons::paint_scaled(theme, ui.painter(), icon, icon_rect.center(), (21.0, 1.0), p.on_primary_container);
    ui.painter().text(rect.left_top() + vec2(16.0, 68.0), egui::Align2::LEFT_TOP, title, egui::FontId::proportional(theme.text_size(TextRole::TitleMedium)), p.on_surface);
    ui.painter().text(rect.left_top() + vec2(16.0, 94.0), egui::Align2::LEFT_TOP, subtitle, egui::FontId::proportional(theme.text_size(TextRole::BodySmall)), p.on_surface_variant);
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
}
