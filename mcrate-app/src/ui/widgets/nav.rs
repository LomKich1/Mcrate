//! Пункт левой навигации.

use super::press::press_rect;
use super::press_content::{press_content, press_layout};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::settings::Design;
use crate::theme::{TextRole, Theme, glass, with_alpha};
use crate::ui::ripple;
use egui::{Align2, Color32, CursorIcon, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// Интерполяция sRGBA для плавного изменения цвета текста навигации.
fn mix_color(from: Color32, to: Color32, t: f32) -> Color32 {
    let a = from.to_array();
    let b = to.to_array();
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
        (a[3] as f32 + (b[3] as f32 - a[3] as f32) * t).round() as u8,
    )
}

/// Описание пункта навигации.
#[derive(Clone, Copy)]
pub(crate) struct NavItem<'a> {
    pub icon: Icon,
    pub label: &'a str,
    pub selected: bool,
    /// Недоступный пункт бледный и не нажимается.
    pub enabled: bool,
    /// Мелкая подпись у правого края («бета», «скоро»).
    pub trailing: Option<&'a str>,
}

/// Диаметр круга пункта в узкой панели: как у кнопки настроек и круга выбора (`rail.rs`). Нажимается, подсвечивается
/// и вдавливается именно он, а не весь прямоугольник пункта.
pub(crate) const COMPACT_ITEM_DIAMETER: f32 = 40.0;

/// Высота пункта навигации, px.
const ITEM_HEIGHT: f32 = 48.0;

/// Liquid Glass: иконка лежит на квадратной плитке с тенью. Сторона плитки, её скругление, отступ плитки
/// от края пункта и размер иконки на ней, px.
const TILE_SIZE: f32 = 36.0;
const TILE_RADIUS: f32 = crate::theme::radius::MEDIUM as f32;
const TILE_INSET: f32 = 6.0;
const TILE_ICON: f32 = 20.0;
/// Расстояние от плитки до подписи, px.
const TILE_LABEL_GAP: f32 = 12.0;
/// Скругление пункта Liquid Glass. Концентрично плитке: внешний радиус = радиус плитки + отступ до края.
const GLASS_ITEM_RADIUS: f32 = TILE_RADIUS + TILE_INSET;

/// Пункт навигации (ширина = вся доступная, высота 48, форма «таблетка»).
/// `compact`: только иконка по центру (узкая панель), подпись показывается во всплывающей подсказке. В этом виде
/// место в колонке то же (вся ширина, 48 px), но откликается только круг `COMPACT_ITEM_DIAMETER` по центру.
pub(crate) fn nav_item(ui: &mut Ui, theme: &Theme, item: &NavItem, compact: bool) -> Response {
    let NavItem { label, selected, enabled, .. } = *item;
    let size = vec2(ui.available_width(), ITEM_HEIGHT);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (base, resp) = if compact { compact_hit(ui, label, size, sense) } else { ui.allocate_exact_size(size, sense) };
    let id = resp.id;
    // Вдавливание при нажатии: общий для приложения вид (`widgets/press.rs`).
    let rect = if enabled { press_rect(ui, id, &resp, base) } else { base };
    // Скругление подсветки: у круга половина диаметра, у «таблетки» 24.
    let corner = if compact {
        rect.height() * 0.5
    } else if theme.glass_active() {
        GLASS_ITEM_RADIUS
    } else {
        24.0
    };
    paint_nav_highlight(ui, theme, &resp, (rect, corner), (enabled, selected));
    let fg = nav_foreground(ui, theme, &resp, (enabled, selected));
    let (area, shift) = press_layout(theme, base, rect);
    press_content(ui, shift, |ui| paint_nav_content(ui, theme, item, (area, base.width()), fg, compact));
    let resp = if compact { crate::ui::tooltip::tip(resp, theme, label) } else { resp };
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label));
    resp
}

/// Место пункта узкой панели и его отклик. В колонке пункт занимает `size` (раскладка и положение круга выбора те же,
/// что у обычной панели), а нажатие ловится только в круге `COMPACT_ITEM_DIAMETER` по центру: так область нажатия
/// совпадает с кругом выбора, как у кнопки настроек. Возвращает круг и отклик на него.
fn compact_hit(ui: &mut Ui, label: &str, size: Vec2, sense: Sense) -> (Rect, Response) {
    let (slot, _) = ui.allocate_exact_size(size, Sense::hover());
    let circle = Rect::from_center_size(slot.center(), Vec2::splat(COMPACT_ITEM_DIAMETER));
    let id = ui.scope_id().with(("compact_nav_item", label));
    (circle, ui.interact(circle, id, sense))
}

/// Подсветка пункта: у Liquid Glass лёгкое посветление, у Material 3 слой состояния; плюс рамка при фокусе с клавиатуры.
fn paint_nav_highlight(ui: &Ui, theme: &Theme, resp: &Response, (rect, corner): (Rect, f32), (enabled, selected): (bool, bool)) {
    let p = &theme.palette;
    let id = resp.id;
    let painter = ui.painter();
    // Выбранную капсулу рисует rail.rs. Для остальных пунктов Liquid Glass добавляет
    // лишь лёгкое посветление, чтобы не наслаивать вторую стеклянную поверхность.
    if theme.glass_active() && enabled && !selected {
        let t = ui.ctx().animate_bool_with_time(id.with("glass_hover"), resp.hovered() || resp.is_pointer_button_down_on(), 0.16);
        if t > 0.01 {
            let strength = if resp.is_pointer_button_down_on() { 1.0 } else { 0.7 };
            painter.rect_filled(rect.shrink(1.0), corner - 1.0, theme.hover_lift(t * strength));
        }
    }
    if enabled {
        // Ripple и у выбранного пункта: тап сразу делает его выбранным, иначе эффект оборвётся.
        ripple::state_layer(ui, theme, painter, resp, rect, corner);
    }
    if resp.has_focus() {
        painter.rect_stroke(
            rect.shrink(2.0),
            corner - 2.0,
            Stroke::new(if theme.glass_active() { 1.5 } else { 2.0 }, p.primary),
            StrokeKind::Inside,
        );
    }
}

/// Цвет иконки и текста пункта: у недоступного бледный, у выбранного и наведённого плавно переходит к основному.
fn nav_foreground(ui: &Ui, theme: &Theme, resp: &Response, (enabled, selected): (bool, bool)) -> Color32 {
    let p = &theme.palette;
    if !enabled {
        with_alpha(p.on_surface_variant, 120)
    } else {
        // Как в CSS-примере: активный и наведённый пункты плавно переходят
        // от приглушённого текста к основному цвету за 0.3 секунды.
        // Liquid Glass: фона у выбранного пункта нет, его выдают цвет акцента и полужирный шрифт (см. `paint_glass_nav_content`).
        let selected_fg = match theme.design() {
            Design::Material3 => theme.on_tonal(),
            Design::LiquidGlass => p.primary,
        };
        let emphasized = selected || resp.hovered();
        let emphasized_fg = if selected { selected_fg } else { p.on_surface };
        let t = ui.ctx().animate_bool_with_time(resp.id.with("emphasis"), emphasized, 0.3);
        mix_color(p.on_surface_variant, emphasized_fg, t)
    }
}

/// Иконка, подпись и мелкая надпись справа. `size_x`: полная ширина пункта до вдавливания (от неё масштаб глифов).
fn paint_nav_content(ui: &Ui, theme: &Theme, item: &NavItem, (rect, size_x): (Rect, f32), fg: Color32, compact: bool) {
    // Фон выбранного пункта Material 3 рисует rail.rs (пилюля, которая плавно скользит между пунктами).
    // У Liquid Glass фона нет вовсе.
    let glyph_scale = if item.enabled { (rect.width() / size_x).clamp(0.8, 1.0) } else { 1.0 };
    // Широкий пункт Liquid Glass при нажатии не масштабирует плитку и подпись, а только сдвигает их вместе с краями
    // (как строка плейлиста): масштаб шрифта на лету давал заметное «плавание» текста.
    let glyph_scale = if !compact && theme.glass_active() { 1.0 } else { glyph_scale };    if compact {
        icons::paint_scaled(theme, ui.painter(), item.icon, rect.center(), (24.0, glyph_scale), fg);
    } else if theme.glass_active() {
        paint_glass_nav_content(ui, theme, item, (rect, glyph_scale), fg);
    } else {
        paint_m3_nav_content(ui, theme, item, (rect, size_x, glyph_scale), fg);
    }
}

/// Material 3: иконка слева, подпись правее, надпись справа.
fn paint_m3_nav_content(ui: &Ui, theme: &Theme, item: &NavItem, (rect, size_x, glyph_scale): (Rect, f32, f32), fg: Color32) {
    let NavItem { icon, label, trailing, .. } = *item;
    let painter = ui.painter();
    let icon_center = rect.center() + vec2((28.0 - size_x * 0.5) * glyph_scale, 0.0);
    icons::paint_scaled(theme, painter, icon, icon_center, (24.0, glyph_scale), fg);
    painter.text(
        pos2(rect.left() + 52.0 * glyph_scale, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(theme.text_size(TextRole::LabelLarge) * glyph_scale),
        fg,
    );
    paint_trailing(painter, rect, trailing, fg, glyph_scale);
}

/// Liquid Glass: иконка на плитке с тенью, подпись правее. Выбранный пункт отличается только цветом и полужирным
/// шрифтом: ни пилюли, ни подложки у него нет. Плитка и подпись сжимаются вместе с пунктом при нажатии.
fn paint_glass_nav_content(ui: &Ui, theme: &Theme, item: &NavItem, (rect, glyph_scale): (Rect, f32), fg: Color32) {
    let NavItem { icon, label, selected, trailing, .. } = *item;
    let painter = ui.painter();
    let side = TILE_SIZE * glyph_scale;
    let tile = Rect::from_min_size(pos2(rect.left() + TILE_INSET * glyph_scale, rect.center().y - side * 0.5), Vec2::splat(side));
    glass::paint_icon_tile(theme, painter, tile, TILE_RADIUS * glyph_scale);
    icons::paint_scaled(theme, painter, icon, tile.center(), (TILE_ICON, glyph_scale), fg);
    let size = theme.text_size(TextRole::LabelLarge).max(15.0) * glyph_scale;
    let font = if selected { FontId::new(size, fonts::semibold()) } else { FontId::proportional(size) };
    painter.text(pos2(tile.right() + TILE_LABEL_GAP * glyph_scale, rect.center().y), Align2::LEFT_CENTER, label, font, fg);
    paint_trailing(painter, rect, trailing, fg, glyph_scale);
}

/// Мелкая подпись у правого края пункта («бета», «скоро»).
fn paint_trailing(painter: &egui::Painter, rect: Rect, trailing: Option<&str>, fg: Color32, glyph_scale: f32) {
    if let Some(t) = trailing {
        painter.text(pos2(rect.right() - 14.0 * glyph_scale, rect.center().y), Align2::RIGHT_CENTER, t, FontId::proportional((12.0 * glyph_scale).max(12.0)), fg);
    }
}
