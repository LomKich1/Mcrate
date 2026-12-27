//! Поиск в верхней панели открывает меню. Единственный редактор живёт в самом меню.
use crate::icons::{self, Icon};
use crate::theme::{Theme, glass};
use egui::{Align2, CursorIcon, FontId, Rect, Response, Sense, TextStyle, Ui, pos2, vec2};

pub(super) fn text_lift(ui: &Ui) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap("xo".to_owned(), font, egui::Color32::WHITE);
    (galley.mesh_bounds.center().y - galley.rect.center().y).max(0.0)
}

pub(in crate::ui) fn search_height(theme: &Theme) -> f32 {
    if theme.glass_active() { 52.0 } else { 56.0 }
}

const HINT: &str = "Что хочешь включить?";

pub(in crate::ui) fn search_bar_fixed(ui: &mut Ui, theme: &Theme, width: f32, moving: bool) -> Response {
    let height = search_height(theme);
    let (rect, resp) = ui.allocate_exact_size(vec2(width.min(ui.available_width()), height), Sense::click());
    let hot = !moving && !resp.clicked() && (resp.hovered() || resp.has_focus());
    let hover = if theme.glass_active() && !theme.settings.reduce_motion {
        ui.ctx().animate_bool_with_time(resp.id.with("search_light"), hot, 0.20)
    } else {
        f32::from(hot)
    };
    if moving || resp.clicked() {
        return resp;
    }
    let p = &theme.palette;
    if theme.glass_active() {
        ui.painter().add(glass::clear_glass(ui, theme, rect, height * 0.5));
    } else {
        ui.painter().rect_filled(rect, height * 0.5, p.surface_container_high);
    }
    if hover > 0.0 {
        ui.painter().add(crate::ui::ripple::hover_light(ui.ctx(), theme, rect, height * 0.5, hover * hover * (3.0 - 2.0 * hover)));
    }
    search_hint(ui, theme, rect);
    resp.on_hover_cursor(CursorIcon::Text).accessible_name(HINT)
}

pub(in crate::ui) fn search_hint(ui: &Ui, theme: &Theme, rect: Rect) {
    let height = rect.height();
    let p = &theme.palette;
    let center = pos2(rect.left() + height * 0.5, rect.center().y);
    icons::paint_centered(theme, ui.painter(), Icon::Search, center, 22.0, p.on_surface_variant);
    let text = Rect::from_min_max(pos2(rect.left() + height, rect.top()), rect.right_bottom());
    let font = if theme.glass_active() { FontId::new(15.0, crate::fonts::semibold()) } else { FontId::proportional(15.0) };
    ui.painter().with_clip_rect(text.intersect(ui.clip_rect())).text(
        text.left_center(),
        Align2::LEFT_CENTER,
        HINT,
        font,
        p.on_surface_variant,
    );
}
