//! Пункт левой навигации.

use super::press::press_rect;
use crate::icons::{self, Icon};
use crate::settings::Design;
use crate::theme::{TextRole, Theme, with_alpha};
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

/// Пункт навигации (ширина = вся доступная, высота 48, форма «таблетка»).
/// `compact`: только иконка по центру (узкая панель), подпись показывается во всплывающей подсказке. В этом виде
/// место в колонке то же (вся ширина, 48 px), но откликается только круг `COMPACT_ITEM_DIAMETER` по центру.
pub(crate) fn nav_item(ui: &mut Ui, theme: &Theme, item: &NavItem, compact: bool) -> Response {
    let NavItem { label, selected, enabled, .. } = *item;
    let size = vec2(ui.available_width(), ITEM_HEIGHT);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (base, resp) = if compact { compact_hit(ui, label, size, sense) } else { ui.allocate_exact_size(size, sense) };
    let id = resp.id;
    // Вдавливание равномерное: те же px по ширине и высоте, что у всех элементов (`widgets/press.rs`).
    let rect = if enabled { press_rect(ui, id, &resp, base) } else { base };
    // Скругление подсветки: у круга половина диаметра, у «таблетки» 24.
    let corner = if compact { rect.height() * 0.5 } else { 24.0 };
    paint_nav_highlight(ui, theme, &resp, (rect, corner), (enabled, selected));
    let fg = nav_foreground(ui, theme, &resp, (enabled, selected));
    paint_nav_content(ui, theme, item, (rect, base.width()), fg, compact);
    let resp = if compact { resp.on_hover_text(label) } else { resp };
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
        let selected_fg = match theme.design() {
            Design::Material3 => theme.on_tonal(),
            Design::LiquidGlass => p.on_surface,
        };
        let emphasized = selected || resp.hovered();
        let emphasized_fg = if selected { selected_fg } else { p.on_surface };
        let t = ui.ctx().animate_bool_with_time(resp.id.with("emphasis"), emphasized, 0.3);
        mix_color(p.on_surface_variant, emphasized_fg, t)
    }
}

/// Иконка, подпись и мелкая надпись справа. `size_x`: полная ширина пункта до вдавливания (от неё масштаб глифов).
fn paint_nav_content(ui: &Ui, theme: &Theme, item: &NavItem, (rect, size_x): (Rect, f32), fg: Color32, compact: bool) {
    let NavItem { icon, label, enabled, trailing, .. } = *item;
    let painter = ui.painter();
    // Фон выбранного пункта рисует rail.rs: пилюля, которая плавно скользит между пунктами.
    let glyph_scale = if enabled { (rect.width() / size_x).clamp(0.8, 1.0) } else { 1.0 };
    if compact {
        icons::paint(theme, painter, icon, rect.center(), 24.0 * glyph_scale, fg);
    } else {
        let icon_center = rect.center() + vec2((28.0 - size_x * 0.5) * glyph_scale, 0.0);
        icons::paint(theme, painter, icon, icon_center, 24.0 * glyph_scale, fg);
        let label_size = if theme.glass_active() { 15.0 } else { theme.text_size(TextRole::LabelLarge) };
        painter.text(
            pos2(rect.left() + 52.0 * glyph_scale, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(label_size * glyph_scale),
            fg,
        );
        if let Some(t) = trailing {
            painter.text(
                pos2(rect.right() - 14.0 * glyph_scale, rect.center().y),
                Align2::RIGHT_CENTER,
                t,
                FontId::proportional(11.0 * glyph_scale),
                fg,
            );
        }
    }
}
