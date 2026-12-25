//! Плейлисты в левой панели Liquid Glass. В широкой панели: подпись секции с кнопкой «+» и список строк
//! (обложка, название, число треков). В узкой: кнопка «+» и столбик обложек, название во всплывающей подсказке.
//! В широкой панели выбранный плейлист выделяется только акцентным цветом и полужирным шрифтом названия, без подложки
//! и без пилюли, как выбранный раздел («Главная», «Библиотека»). У обложки подписи нет, поэтому её выбор
//! показывает акцентное кольцо.

use egui::{Align2, CursorIcon, FontId, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, scroll_area::ScrollBarVisibility, vec2};
use mcrate_core::Playlist;

use super::autoscroll;
use super::playlists::{PlaylistDialog, tracks_count_text};
use super::ripple;
use super::widgets::{COMPACT_ITEM_DIAMETER, IconButton, collage_sample, elided, icon_button, playlist_cover, press_content, press_layout, press_rect};
use crate::app::{McrateApp, View};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::{Theme, glass};

/// Зазор над подписью секции: отделяет список плейлистов от разделов навигации, px.
const SECTION_GAP: f32 = 14.0;
/// Высота строки с подписью секции, px.
const CAPTION_HEIGHT: f32 = 28.0;
/// Отступ подписи от левого края: ровняет её с иконками разделов, px.
const CAPTION_INSET: f32 = 16.0;
/// Размер капслока подписи секции, px.
const CAPTION_SIZE: f32 = 11.0;
/// Диаметр круглой кнопки «+», px.
const ADD_DIAMETER: f32 = 28.0;
/// Размер плюса внутри кнопки, px.
const ADD_GLYPH: f32 = 20.0;

/// Высота строки плейлиста, px.
const ROW_HEIGHT: f32 = 56.0;
/// Зазор между строками, px.
const ROW_GAP: f32 = 2.0;
/// Отступ обложки от края строки, px.
const ROW_INSET: f32 = 8.0;
/// Скругление строки. Концентрично обложке: внешний радиус = внутренний + отступ (как у рейки и пунктов).
const ROW_RADIUS: f32 = crate::theme::radius::LARGE_INCREASED as f32;
/// Сторона обложки: строка минус отступ сверху и снизу, px.
const COVER_SIZE: f32 = ROW_HEIGHT - ROW_INSET * 2.0;
/// Скругление обложки.
const COVER_RADIUS: f32 = ROW_RADIUS - ROW_INSET;
/// Расстояние от обложки до текста, px.
const TEXT_GAP: f32 = 12.0;
/// Размер названия и подписи под ним, px.
const TITLE_SIZE: f32 = 14.0;
const NOTE_SIZE: f32 = 12.0;
/// Просвет между названием и подписью, px.
const TEXT_LINE_GAP: f32 = 2.0;
/// За сколько секунд проявляется подсветка под курсором (как у пунктов навигации).
const HOVER_SECS: f32 = 0.16;
/// Высота надписи «Пока нет плейлистов», px.
const EMPTY_HEIGHT: f32 = 48.0;

/// Высота строки в узкой панели: как у пункта навигации, чтобы обложки встали в один столбец с иконками разделов, px.
const COMPACT_ROW_HEIGHT: f32 = 48.0;
/// Зазор между кольцом выбора и краем обложки в узкой панели, px.
const RING_GAP: f32 = 3.0;
/// Толщина кольца выбора, px.
const RING_STROKE: f32 = 2.0;

/// Какой плейлист открыт, если открыт именно он. «Сейчас играет» не раздел: пока он на экране,
/// выделен плейлист, с которого его открыли (так же работает `rail_view` для разделов).
fn selected_playlist(nav_view: View, open: Option<u64>) -> Option<u64> {
    if nav_view == View::CollectionPlaylist { open } else { None }
}

impl McrateApp {
    /// Открытый плейлист для подсветки в панели. Пока он выделен, «Библиотека» не выделяется.
    pub(crate) fn rail_selected_playlist(&self) -> Option<u64> {
        let nav_view = if self.view == View::NowPlaying { self.view_before_np } else { self.view };
        selected_playlist(nav_view, self.open_playlist)
    }

    /// Секция «Плейлисты»: подпись с кнопкой «+» и прокручиваемый список под ней.
    pub(crate) fn rail_playlists(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.add_space(SECTION_GAP);
        if section_caption(ui, theme, "Плейлисты") {
            self.playlist_dialog = Some(PlaylistDialog::Create { text: String::new(), then_add: None });
        }
        let selected = self.rail_selected_playlist();
        let playlists = self.ctl.playlists.list();
        if playlists.is_empty() {
            empty_hint(ui, theme);
            return;
        }
        let mut clicked = None;
        ui.scope(|ui| {
            // `show_rows` прибавляет к высоте строки вертикальный зазор из стиля: задаём его заранее.
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            // Кадр СКМ применяется внутри замыкания области: список рисуется напрямую, а не через `pane_scroll`.
            let mut area = ScrollArea::vertical()
                .id_salt("rail_playlists")
                .max_height(ui.available_height())
                .auto_shrink([false, false])
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            area.show_rows(ui, ROW_HEIGHT, playlists.len(), |ui, range| {
                autoscroll::apply_to_area(ui);
                for playlist in &playlists[range] {
                    if playlist_item(ui, theme, playlist, selected == Some(playlist.id)) {
                        clicked = Some(playlist.id);
                    }
                }
            });
        });
        if let Some(id) = clicked {
            self.open_playlist = Some(id);
            self.view = View::CollectionPlaylist;
        }
    }
}

impl McrateApp {
    /// Узкая панель: кнопка «+» и под ней столбик обложек. Подписей нет: название видно в подсказке.
    pub(crate) fn rail_playlists_compact(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.add_space(SECTION_GAP);
        let add = ui.vertical_centered(|ui| icon_button(ui, theme, IconButton::new(Icon::Plus, COMPACT_ITEM_DIAMETER, "Новый плейлист")).clicked()).inner;
        if add {
            self.playlist_dialog = Some(PlaylistDialog::Create { text: String::new(), then_add: None });
        }
        ui.add_space(ROW_GAP);
        let selected = self.rail_selected_playlist();
        let playlists = self.ctl.playlists.list();
        let mut clicked = None;
        ui.scope(|ui| {
            // `show_rows` прибавляет к высоте строки вертикальный зазор из стиля: задаём его заранее.
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            let mut area = ScrollArea::vertical()
                .id_salt("rail_playlists_compact")
                .max_height(ui.available_height())
                .auto_shrink([false, false])
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            area.show_rows(ui, COMPACT_ROW_HEIGHT, playlists.len(), |ui, range| {
                autoscroll::apply_to_area(ui);
                for playlist in &playlists[range] {
                    if compact_playlist_item(ui, theme, playlist, selected == Some(playlist.id)) {
                        clicked = Some(playlist.id);
                    }
                }
            });
        });
        if let Some(id) = clicked {
            self.open_playlist = Some(id);
            self.view = View::CollectionPlaylist;
        }
    }
}

/// Подпись секции капсом и круглая кнопка «+» справа. Возвращает true, если «+» нажали.
fn section_caption(ui: &mut Ui, theme: &Theme, label: &str) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), CAPTION_HEIGHT), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + CAPTION_INSET, rect.center().y),
        Align2::LEFT_CENTER,
        label.to_uppercase(),
        FontId::proportional(CAPTION_SIZE),
        theme.palette.on_surface_variant,
    );
    let button = Rect::from_center_size(pos2(rect.right() - ADD_DIAMETER * 0.5, rect.center().y), Vec2::splat(ADD_DIAMETER));
    let id = ui.scope_id().with("rail_playlist_add");
    // Кружок 28 px, а нажимается 40.
    let resp = ui.interact(button.expand((40.0 - ADD_DIAMETER) * 0.5), id, Sense::click());
    let t = ui.ctx().animate_bool_with_time(id.with("hover"), resp.hovered(), HOVER_SECS);
    ui.painter().circle_filled(button.center(), ADD_DIAMETER * 0.5, theme.hover_lift(t));
    icons::paint(theme, ui.painter(), Icon::Plus, button.center(), ADD_GLYPH, theme.palette.on_surface);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Новый плейлист"));
    crate::ui::tooltip::tip(resp, theme, "Новый плейлист").on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Подсказка, пока плейлистов нет: пустая секция выглядела бы сломанной.
fn empty_hint(ui: &mut Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), EMPTY_HEIGHT), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + CAPTION_INSET, rect.center().y),
        Align2::LEFT_CENTER,
        "Пока нет плейлистов",
        FontId::proportional(NOTE_SIZE),
        theme.palette.on_surface_variant,
    );
}

/// Строка плейлиста. Возвращает true, если по ней кликнули.
fn playlist_item(ui: &mut Ui, theme: &Theme, playlist: &Playlist, selected: bool) -> bool {
    let (base, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    // Вдавливание при нажатии: общий для приложения вид (`widgets/press.rs`).
    let rect = press_rect(ui, resp.id, &resp, base);
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), HOVER_SECS);
    // Подложка только при наведении: выбранная строка фона не получает.
    ui.painter().rect_filled(rect, ROW_RADIUS, theme.hover_lift(hover));
    ripple::state_layer(ui, theme, ui.painter(), &resp, rect, ROW_RADIUS);

    let (area, shift) = press_layout(theme, base, rect);
    press_content(ui, shift, |ui| {
        let cover = Rect::from_min_size(pos2(area.left() + ROW_INSET, area.center().y - COVER_SIZE * 0.5), Vec2::splat(COVER_SIZE));
        glass::paint_tile_shadow(theme, ui.painter(), cover, COVER_RADIUS);
        playlist_cover(ui, theme, cover, (&playlist.name, &collage_sample(&playlist.tracks)), COVER_RADIUS);
        paint_row_text(ui, theme, playlist, (area, cover.right() + TEXT_GAP), selected);
    });

    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &playlist.name));
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Обложка плейлиста в узкой панели. Возвращает true, если по ней кликнули. Нажимается и вдавливается сама обложка
/// (как круг у пунктов узкой панели); выбранную обводит акцентное кольцо.
fn compact_playlist_item(ui: &mut Ui, theme: &Theme, playlist: &Playlist, selected: bool) -> bool {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), COMPACT_ROW_HEIGHT), Sense::hover());
    let base = Rect::from_center_size(slot.center(), Vec2::splat(COMPACT_ITEM_DIAMETER));
    let id = ui.scope_id().with(("compact_playlist", playlist.id));
    let resp = ui.interact(base, id, Sense::click());
    let rect = press_rect(ui, resp.id, &resp, base);
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), HOVER_SECS);

    glass::paint_tile_shadow(theme, ui.painter(), rect, COVER_RADIUS);
    playlist_cover(ui, theme, rect, (&playlist.name, &collage_sample(&playlist.tracks)), COVER_RADIUS);
    ui.painter().rect_filled(rect, COVER_RADIUS, theme.hover_lift(hover));
    ripple::state_layer(ui, theme, ui.painter(), &resp, rect, COVER_RADIUS);
    if selected {
        let ring = Stroke::new(RING_STROKE, theme.palette.primary);
        ui.painter().rect_stroke(rect.expand(RING_GAP), COVER_RADIUS + RING_GAP, ring, StrokeKind::Inside);
    }

    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &playlist.name));
    crate::ui::tooltip::tip(resp, theme, &playlist.name).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Название (у выбранного акцентным цветом) и число треков под ним, вместе по центру строки.
fn paint_row_text(ui: &Ui, theme: &Theme, playlist: &Playlist, (rect, left): (Rect, f32), selected: bool) {
    let p = &theme.palette;
    let max_w = (rect.right() - ROW_INSET - left).max(0.0);
    let title_color = if selected { p.primary } else { p.on_surface };
    let title_font = if selected { FontId::new(TITLE_SIZE, fonts::semibold()) } else { FontId::proportional(TITLE_SIZE) };
    let title = elided(ui.painter(), &playlist.name, title_font, title_color, max_w);
    let note = elided(ui.painter(), &tracks_count_text(playlist.tracks.len()), FontId::proportional(NOTE_SIZE), p.on_surface_variant, max_w);
    let block = title.size().y + TEXT_LINE_GAP + note.size().y;
    let top = rect.center().y - block * 0.5;
    let note_top = top + title.size().y + TEXT_LINE_GAP;
    ui.painter().galley(pos2(left, top), title, title_color);
    ui.painter().galley(pos2(left, note_top), note, p.on_surface_variant);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_is_selected_only_on_its_own_screen() {
        assert_eq!(selected_playlist(View::CollectionPlaylist, Some(7)), Some(7));
        assert_eq!(selected_playlist(View::Collection, Some(7)), None, "плейлист открыт раньше, но сейчас другой экран");
        assert_eq!(selected_playlist(View::CollectionPlaylist, None), None);
    }

    #[test]
    fn cover_is_concentric_with_the_row() {
        // Внешний радиус строки = радиус обложки + отступ между их краями.
        assert_eq!(COVER_RADIUS + ROW_INSET, ROW_RADIUS);
        assert_eq!(COVER_SIZE + ROW_INSET * 2.0, ROW_HEIGHT);
    }
}
