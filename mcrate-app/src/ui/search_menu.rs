//! Поиск поверх текущей страницы. Ввод и выбор источника не зависят от текущего экрана.
mod rows;

use std::time::Instant;

use egui::{Align, Align2, Color32, Context, Frame, Id, Layout, Modal, Rect, RichText, ScrollArea, Ui, UiBuilder, pos2, vec2};
use mcrate_core::{AlbumRef, ArtistRef};
use mcrate_providers::SearchScope;

use super::artist_swap::{ArtistSwap, Frame as SwapFrame, Layer, Pose};
use super::components::{badged_track_list, same_track_as};
use super::layout::wheel_scroll_area;
use super::search_filters::Category;
use super::search_source::source_picker;
use super::widgets::{IconButton, animated_edit, apply_list_gap, icon_button};
use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::theme::Theme;

#[derive(Default)]
pub(crate) struct SearchMenu {
    pub(crate) visible: bool,
    pub(super) origin: Option<Rect>,
    progress: f32,
    pending_clear: bool,
    last_time: Option<f64>,
    focus: bool,
    query: String,
    recent: Vec<String>,
    category: Category,
    swap: ArtistSwap,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// Сначала поле меняет позицию и ширину, затем из него вырастает нижняя часть меню.
fn morph(origin: Rect, target: Rect, progress: f32) -> (Rect, Rect) {
    let travel = smooth(progress / 0.72);
    let unfold = smooth((progress - 0.20) / 0.80);
    let head = Rect::from_min_max(origin.min.lerp(target.min, travel), origin.max.lerp(pos2(target.right(), target.top() + 68.0), travel));
    let surface = head.with_max_y(egui::lerp(head.bottom()..=target.bottom(), unfold));
    (head, surface)
}

impl SearchMenu {
    pub(crate) fn on_screen(&self) -> bool {
        self.visible || self.progress > 0.0
    }

    pub(crate) fn advance(&mut self, ctx: &Context, reduced: bool) -> f32 {
        let now = ctx.input(|i| i.time);
        let dt = (now - self.last_time.replace(now).unwrap_or(now)).clamp(0.0, 0.05) as f32;
        let goal = if self.visible { 1.0 } else { 0.0 };
        self.progress = if reduced {
            goal
        } else if self.visible {
            (self.progress + dt / 0.38).min(1.0)
        } else {
            (self.progress - dt / 0.28).max(0.0)
        };
        if self.progress != goal {
            ctx.request_repaint();
        }
        smooth(self.progress)
    }

    pub(super) fn open(&mut self) {
        self.visible = true;
        self.focus = true;
    }

    fn remember(&mut self) {
        let text = self.query.trim();
        if text.is_empty() {
            return;
        }
        let key = text.to_lowercase();
        self.recent.retain(|old| old.to_lowercase() != key);
        self.recent.insert(0, text.to_owned());
        self.recent.truncate(5);
    }
}

impl McrateApp {
    pub(crate) fn close_home_search(&mut self) -> bool {
        if !self.search_menu.visible {
            return false;
        }
        self.search_menu.remember();
        self.search_menu.visible = false;
        self.search_menu.focus = false;
        self.search_menu.pending_clear = true;
        true
    }

    pub(crate) fn reset_home_search(&mut self) {
        self.search_menu = SearchMenu::default();
        self.ctl.find.set_query("", Instant::now());
        self.ctl.find.set_scope(SearchScope::All);
    }

    pub(crate) fn show_search_menu(&mut self, ctx: &Context, theme: &Theme) {
        if !self.search_menu.on_screen() {
            // Пока меню сворачивается, оставляем на экране прежнюю выдачу.
            if std::mem::take(&mut self.search_menu.pending_clear) {
                self.search_menu.query.clear();
                self.search_menu.category = Category::Tracks;
                self.search_menu.swap = ArtistSwap::default();
                self.ctl.find.set_query("", Instant::now());
            }
            return;
        }
        let window = ctx.content_rect();
        let width = (window.width() - 56.0).clamp(260.0, 608.0);
        let top = super::window_layout::TOP_BAR_H;
        let height = (window.height() - top - 166.0).clamp(170.0, 840.0);
        let id = Id::unique("global_search_menu");
        let target =
            Rect::from_min_size(pos2(window.center().x - width * 0.5 - 15.0, window.top() + top), vec2(width + 30.0, height + 30.0));
        let origin = self.search_menu.origin.unwrap_or(target.with_max_y(target.top() + 68.0));
        let t = if theme.settings.reduce_motion { 1.0 } else { self.search_menu.progress };
        let (head, surface) = morph(origin, target, t);
        let reveal = smooth((t - 0.18) / 0.5);
        let area = Modal::default_area(id).anchor(Align2::LEFT_TOP, surface.min - window.min).fade_in(false).constrain(false);
        let nested = self.track_menu.is_some() || self.playlist_dialog.is_some() || self.share.is_some();
        let escape = !nested && !egui::Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let dim = Color32::from_black_alpha((148.0 * smooth(t)) as u8);
        let modal = Modal::new(id).area(area).frame(Frame::NONE).backdrop_color(dim).show(ctx, |ui| {
            ui.set_min_size(surface.size());
            let p = &theme.palette;
            if theme.glass_active() {
                let radius = egui::lerp(origin.height() * 0.5..=34.0, smooth(t));
                ui.painter().add(crate::theme::glass::search_surface(ui, theme, surface, radius, reveal));
            } else {
                let radius = egui::lerp(origin.height() * 0.5..=18.0, smooth(t));
                ui.painter().rect_filled(surface, radius, p.surface_container_high.lerp_to_gamma(p.surface_container, reveal));
            }
            if reveal < 1.0 {
                let mut hint = ui.new_child(UiBuilder::new().max_rect(head));
                hint.multiply_opacity(1.0 - reveal);
                super::widgets::search_hint(&hint, theme, head);
            }
            // Постоянная ширина верстки исключает переносы и скачки списка по мере раскрытия.
            let content = Rect::from_center_size(head.center(), vec2(width, 38.0)).with_max_y(head.center().y - 19.0 + height);
            let mut inner = ui.new_child(UiBuilder::new().id_salt("search_content").max_rect(content).layout(Layout::top_down(Align::Min)));
            let ui = &mut inner;
            ui.shrink_clip_rect(surface.shrink(6.0));
            if !self.search_menu.visible {
                let opacity = ui.opacity();
                ui.disable();
                ui.set_opacity(opacity);
            }
            ui.multiply_opacity(reveal);
            let close = self.search_input(ui, theme);
            if t <= 0.25 {
                return close;
            }
            ui.multiply_opacity(smooth((t - 0.25) / 0.52));
            ui.add_space(12.0);
            let index = self.search_menu.category.picker(ui, theme);
            ui.add_space(12.0);
            let pane = ui.available_rect_before_wrap();
            let provider = match self.ctl.find.scope() {
                SearchScope::All => None,
                SearchScope::Only(kind) => Some(kind),
            };
            let scope = ui.make_persistent_id((&self.search_menu.query, provider)).value();
            let frame = self.search_menu.swap.step(scope, index, self.frame_time, !theme.settings.reduce_motion);
            let active = match frame {
                SwapFrame::Still(index) => {
                    ui.skip_ahead_auto_ids(1);
                    Layer { index, pose: Pose::REST }
                }
                SwapFrame::Swapping { out, inc } => {
                    ui.request_repaint();
                    self.search_layer(ui, theme, pane, out, false);
                    inc
                }
            };
            let has_results = self.search_layer(ui, theme, pane, active, true);
            if !has_results && !self.search_menu.query.trim().is_empty() {
                self.home_search_loading(ui, theme, pane, active.pose.alpha);
            }
            close
        });
        if modal.inner || escape || (!nested && modal.should_close()) {
            self.close_home_search();
            ctx.request_repaint();
        }
    }

    fn search_input(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 38.0), Layout::left_to_right(Align::Center), |ui| {
            if let Some(scope) = source_picker(ui, theme, self.ctl.find.scope()) {
                self.ctl.find.set_scope(scope);
                self.search_menu.focus = true;
            }
            let id = Id::unique("search_menu_edit");
            let (rect, _) = ui.allocate_exact_size(
                vec2((ui.available_width() - 44.0 - ui.spacing().item_spacing.x).max(40.0), 38.0),
                egui::Sense::hover(),
            );
            let edit = animated_edit(ui, theme, rect, id, &mut self.search_menu.query, "Поиск треков, артистов, альбомов…");
            if self.search_menu.focus {
                edit.request_focus();
                self.search_menu.focus = ui.is_sizing_pass();
                ui.request_repaint();
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.ctl.find.submit(&self.search_menu.query);
                self.search_menu.remember();
                edit.request_focus();
            } else {
                self.ctl.find.set_query(&self.search_menu.query, Instant::now());
            }
            icon_button(ui, theme, IconButton::new(Icon::Close, 36.0, "Закрыть поиск")).clicked()
        })
        .inner
    }

    /// Каждый список уезжает со своей позицией прокрутки. Поле и переключатели стоят на месте.
    fn search_layer(&mut self, ui: &mut Ui, theme: &Theme, pane: Rect, layer: Layer, active: bool) -> bool {
        let category = Category::ALL[layer.index];
        let rect = pane.translate(vec2(layer.pose.slide * pane.width(), 0.0));
        let mut child = ui.new_child(UiBuilder::new().id_salt(("search_layer", category)).max_rect(rect));
        child.shrink_clip_rect(pane);
        if !active {
            child.disable();
            child.set_opacity(ui.opacity());
        }
        child.multiply_opacity(layer.pose.alpha);
        let scroll = ScrollArea::vertical().id_salt(&self.search_menu.query).auto_shrink([false, false]);
        wheel_scroll_area(&mut child, "search_menu_results", scroll, |scroll, ui| {
            scroll.show(ui, |ui| self.search_body(ui, theme, category))
        })
        .inner
    }

    /// Индикатор поверх прокрутки скрываем по результатам текущей категории, а не по любому треку от сервиса.
    fn search_body(&mut self, ui: &mut Ui, theme: &Theme, category: Category) -> bool {
        let scope = self.ctl.find.scope();
        if self.search_menu.query.trim().is_empty() && category == Category::Tracks {
            if !self.search_menu.recent.is_empty() {
                ui.label(RichText::new("Недавние поиски").strong());
                for text in &self.search_menu.recent {
                    if result_button(ui, text, "↗") {
                        self.search_menu.query.clone_from(text);
                        self.search_menu.focus = true;
                        self.ctl.find.submit(text);
                        ui.request_repaint();
                    }
                }
                ui.add_space(12.0);
            }
            let recent: Vec<_> = self.ctl.history.items().iter().filter(|t| scope.includes(t.provider)).take(8).collect();
            if recent.is_empty() {
                ui.label(RichText::new("Введите запрос для поиска").color(theme.palette.on_surface_variant));
                return false;
            }
            ui.label(RichText::new("Недавно прослушано").strong());
            apply_list_gap(ui, theme);
            let current = self.ctl.now.as_ref().map(|t| (t.id.clone(), t.provider));
            if let Some(index) = badged_track_list(
                ui,
                theme,
                recent.iter().copied().enumerate(),
                recent.len(),
                |t| same_track_as(current.as_ref(), t),
                self.ctl.is_playing(),
            ) {
                self.ctl.play_list(recent.into_iter().cloned().collect(), index);
            }
            return true;
        }
        if category == Category::Tracks {
            self.home_search_results(ui, theme);
            return !self.ctl.find.results().is_empty();
        }
        let (has_results, picked) = self.entity_results(ui, theme, category);
        if !has_results && !self.ctl.find.is_busy() {
            ui.label("Ничего не найдено");
        }
        if let Some(dest) = picked {
            self.close_home_search();
            match dest {
                Destination::Playlist(id) => {
                    self.open_playlist = Some(id);
                    self.view = View::CollectionPlaylist;
                }
                Destination::Artist(artist) => self.open_artist(artist),
                Destination::Album(album) => self.open_album(album),
            }
        }
        has_results
    }
}

enum Destination {
    Artist(ArtistRef),
    Album(AlbumRef),
    Playlist(u64),
}

fn result_button(ui: &mut Ui, label: &str, detail: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, 8.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let detail = ui.painter().layout_no_wrap(detail.to_owned(), egui::FontId::proportional(12.0), ui.visuals().weak_text_color());
        let color = ui.visuals().text_color();
        let text = super::widgets::elided(
            ui.painter(),
            label,
            egui::FontId::proportional(15.0),
            color,
            (rect.width() - detail.size().x - 36.0).max(1.0),
        );
        ui.painter().galley(rect.left_center() + vec2(10.0, -text.size().y * 0.5), text, color);
        ui.painter().galley(rect.right_center() - vec2(detail.size().x + 10.0, detail.size().y * 0.5), detail, color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_reaches_header_before_menu_finishes_unfolding() {
        let origin = Rect::from_min_size(pos2(290.0, 8.0), vec2(360.0, 56.0));
        let target = Rect::from_min_size(pos2(181.0, 72.0), vec2(638.0, 630.0));
        assert_eq!(morph(origin, target, 0.0), (origin, origin));
        let (head, full) = morph(origin, target, 1.0);
        assert_eq!(full, target);
        assert_eq!(head.center().y, target.top() + 34.0);
        assert_eq!(morph(origin, target, 0.75).0, head);
        let mut last = origin;
        for step in 1..=100 {
            let (header, panel) = morph(origin, target, step as f32 / 100.0);
            assert_eq!(header.min, panel.min);
            assert!(panel.bottom() >= header.bottom());
            assert!(panel.height() >= last.height() && panel.width() >= last.width());
            last = panel;
        }
    }

    #[test]
    fn recent_queries_are_unique_and_bounded() {
        let mut menu = SearchMenu::default();
        for text in ["a", "b", "c", "d", "e", "f", "  B ", " "] {
            menu.query = text.into();
            menu.remember();
        }
        assert_eq!(menu.recent, ["B", "f", "e", "d", "c"]);
    }
}
