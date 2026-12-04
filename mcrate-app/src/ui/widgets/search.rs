//! Поисковая строка, общая для всех экранов.

use super::press::press_button;
use crate::icons::{self, Icon};
use crate::theme::glass::SEARCH_RADIUS;
use crate::theme::{ShapeRole, Theme, with_alpha};
use crate::ui::layout::Breakpoint;
use crate::ui::ripple;
use egui::{Align, Align2, CursorIcon, FontId, Frame, Layout, Margin, Rect, Response, Sense, Stroke, StrokeKind, TextStyle, Ui, UiBuilder, pos2, vec2};

/// На сколько px поднять поле ввода, чтобы середина видимых букв стояла на одной оси с лупой.
/// Шрифт сажает буквы ниже середины строки, а на сколько, зависит от шрифта (Segoe UI в Windows, встроенный egui в других ОС),
/// поэтому считаем по самому тексту, а не берём число с потолка. (`margin` здесь не работает: при `Frame::NONE` он игнорируется.)
fn text_lift(ui: &Ui, hint: &str) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(hint.to_owned(), FontId::new(font.size, font.family), egui::Color32::WHITE);
    (galley.mesh_bounds.center().y - galley.rect.center().y).max(0.0)
}

/// Вся область поля отзывается на нажатие: редактор занимает только часть (без лупы и отступов), а кликнуть
/// хочется куда угодно внутри. Область регистрируется ДО редактора и крестика: они лежат выше и забирают свои нажатия себе.
/// Фокус при нажатии запрашивает `press_focus` ПОСЛЕ редактора: сам редактор, не найдя курсор над собой, отдаёт фокус,
/// и запрос, сделанный раньше, он бы тут же отменил (поле снимало выделение при клике по лупе и отступам).
fn press_area(ui: &Ui, rect: Rect, edit_id: egui::Id) -> Response {
    ui.interact(rect, edit_id.with("area"), Sense::click()).on_hover_cursor(CursorIcon::Text)
}

/// Вторая половина `press_area`: вызывается после того, как редактор уже добавлен в этом кадре.
fn press_focus(ui: &Ui, area: &Response, edit_id: egui::Id) {
    // И при нажатии, и при отпускании: в зависимости от настройки egui редактор отдаёт фокус на одном из двух.
    if area.clicked() || (area.hovered() && ui.input(|i| i.pointer.primary_pressed())) {
        ui.memory_mut(|m| m.request_focus(edit_id));
        ui.request_repaint();
    }
}

/// Высота поля поиска Material 3, px.
const M3_SEARCH_HEIGHT: f32 = 56.0;
/// Высота поля поиска Liquid Glass, px.
const GLASS_SEARCH_HEIGHT: f32 = 52.0;
/// Размытие тени вокруг поиска, px.
const SEARCH_SHADOW_BLUR: u8 = 22;
/// Сдвиг тени вниз, px: свет падает сверху, поэтому снизу тень гуще.
const SEARCH_SHADOW_DROP: i8 = 4;

/// Мягкая тень вокруг поиска, который лежит поверх прокручиваемого списка: отделяет поле от строк, уходящих под него.
/// Рисуется ДО поля. `slot`: место поля (левый край и ширина те же, что у `search_bar_fixed`; по вертикали поле стоит по центру).
pub(crate) fn paint_search_shadow(ui: &Ui, theme: &Theme, slot: Rect) {
    let p = &theme.palette;
    let glass = theme.glass_active();
    let height = if glass { GLASS_SEARCH_HEIGHT } else { M3_SEARCH_HEIGHT };
    let rect = Rect::from_center_size(slot.center(), vec2(slot.width(), height));
    // Поле стекла полупрозрачное: тень под ним просвечивала бы, поэтому там она слабее.
    let alpha = match (p.dark, glass) {
        (true, false) => 120,
        (true, true) => 70,
        (false, false) => 56,
        (false, true) => 34,
    };
    let shadow = egui::Shadow { offset: [0, SEARCH_SHADOW_DROP], blur: SEARCH_SHADOW_BLUR, spread: 0, color: egui::Color32::from_black_alpha(alpha) };
    let radius = if glass { egui::CornerRadius::from(SEARCH_RADIUS) } else { egui::CornerRadius::from(theme.shape_radius(ShapeRole::Full)) };
    ui.painter().add(shadow.as_shape(rect, radius));
}

/// Максимальная ширина поиска Material 3 в зависимости от размера окна.
const M3_SEARCH_MAX_WIDTH: f32 = 760.0;

/// Общая поисковая строка для всех экранов. Геометрия одинакова,
/// а экран задаёт собственную подсказку и обработку Enter.
pub(crate) fn search_bar(ui: &mut Ui, theme: &Theme, value: &mut String, hint: &str) -> Response {
    let max_width = match Breakpoint::from_width(ui.ctx().viewport_rect().width()) {
        Breakpoint::Compact => 560.0,
        Breakpoint::Medium => M3_SEARCH_MAX_WIDTH,
        Breakpoint::Expanded => 1120.0,
    };
    search_bar_with_max_width(ui, theme, value, hint, max_width)
}

/// Поле поиска ровно заданной ширины, прижатое к левому краю свободного места (а не растянутое до правого).
/// Так шапка главной ставит его в одну колонку со списком треков под ним.
pub(crate) fn search_bar_fixed(ui: &mut Ui, theme: &Theme, value: &mut String, hint: &str, width: f32) -> Response {
    if theme.glass_active() {
        search_bar_glass(ui, theme, value, hint, width.min(ui.available_width()))
    } else {
        search_bar_m3(ui, theme, value, hint, (width, true))
    }
}

fn search_bar_with_max_width(ui: &mut Ui, theme: &Theme, value: &mut String, hint: &str, max_width: f32) -> Response {
    if theme.glass_active() {
        search_bar_glass(ui, theme, value, hint, ui.available_width())
    } else {
        search_bar_m3(ui, theme, value, hint, (max_width, false))
    }
}

/// Liquid Glass: inline-поле внутри контентного слоя. Используем спокойную стандартную
/// поверхность (не отдельную стеклянную капсулу) и точную общую ось выравнивания.
fn search_bar_glass(ui: &mut Ui, theme: &Theme, value: &mut String, hint: &str, width: f32) -> Response {
    let p = &theme.palette;

    let (rect, _) = ui.allocate_exact_size(vec2(width, 52.0), Sense::hover());
    let edit_id = ui.make_persistent_id(("mcrate_search_field", hint));
    let focused_before = ui.memory(|memory| memory.has_focus(edit_id));
    // Не `Response::hovered`: редактор и крестик лежат поверх поля и забирали бы наведение себе.
    let hovered = ui.rect_contains_pointer(rect);
    paint_glass_search_surface(ui, theme, rect, hovered);
    let area = press_area(ui, rect, edit_id);
    let lift = text_lift(ui, hint);

    // Фиксированная геометрия: одинаковый вертикальный центр у лупы, текста и clear-кнопки.
    let response = ui
        .scope_builder(UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (icon_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            icons::paint(theme, ui.painter(), Icon::Search, icon_rect.center(), 20.0, p.on_surface_variant);
            ui.add_space(12.0);

            let show_clear = !value.is_empty();
            let clear_width = if show_clear { 28.0 } else { 0.0 };
            let field_width = (ui.available_width() - clear_width - if show_clear { 8.0 } else { 0.0 }).max(40.0);
            let (slot, _) = ui.allocate_exact_size(vec2(field_width, 36.0), Sense::hover());
            let edit = ui.put(
                slot.translate(vec2(0.0, -lift)),
                egui::TextEdit::singleline(value)
                    .id(edit_id)
                    .frame(Frame::NONE)
                    .hint_text(hint)
                    .desired_width(field_width)
                    .margin(Margin::ZERO)
                    .align(Align2::LEFT_CENTER),
            );

            if show_clear {
                glass_clear_button(ui, theme, value);
            }
            edit
        })
        .inner;
    press_focus(ui, &area, edit_id);

    // Обводка только как знак фокуса.
    if focused_before || response.has_focus() {
        let ring = Stroke::new(1.4, with_alpha(p.primary, if p.dark { 150 } else { 135 }));
        ui.painter().rect_stroke(rect, SEARCH_RADIUS, ring, StrokeKind::Inside);
    }
    response.accessible_name(hint)
}

/// Фон поля поиска в Liquid Glass: заливка, при наведении чуть светлее.
fn paint_glass_search_surface(ui: &Ui, theme: &Theme, rect: Rect, hovered: bool) {
    let p = &theme.palette;
    let bg = with_alpha(p.surface_container_high, if p.dark { 96 } else { 128 });
    ui.painter().rect_filled(rect, SEARCH_RADIUS, bg);
    let t = ui.ctx().animate_bool_with_time(ui.make_persistent_id("search_hover"), hovered, 0.14);
    ui.painter().rect_filled(rect, SEARCH_RADIUS, theme.hover_lift(t * 0.5));
}

/// Кнопка очистки справа в поле поиска Liquid Glass (круглая подсветка при наведении и нажатии).
fn glass_clear_button(ui: &mut Ui, theme: &Theme, value: &mut String) {
    let p = &theme.palette;
    ui.add_space(8.0);
    let (clear_base, clear_resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let (clear_rect, scale) = press_button(ui, clear_resp.id, &clear_resp, clear_base);
    let color = if clear_resp.hovered() { p.on_surface } else { p.on_surface_variant };
    if clear_resp.hovered() && !clear_resp.is_pointer_button_down_on() {
        ui.painter().circle_filled(clear_rect.center(), 12.0 * scale, theme.hover_lift(1.0));
    }
    ripple::state_layer(ui, theme, ui.painter(), &clear_resp, clear_rect, 14.0 * scale);
    icons::paint(theme, ui.painter(), Icon::Close, clear_rect.center(), 16.0 * scale, color);
    if clear_resp.clicked() {
        value.clear();
    }
}

/// Material 3: SearchBar собственной геометрии (поле 56 px, общая ось у лупы и редактора).
/// `(max_width, exact)`: `exact = false` растягивает поле на всё свободное место и центрирует; `true` кладёт ровно `max_width` слева.
fn search_bar_m3(ui: &mut Ui, theme: &Theme, value: &mut String, hint: &str, (max_width, exact): (f32, bool)) -> Response {
    let p = &theme.palette;

    // Поле фиксированной высоты 56 px, общая ось у лупы и редактора, заметная обводка при фокусе
    // и кнопка очистки.
    let available_width = ui.available_width();
    let width = available_width.min(max_width);
    let (layout_rect, _) = ui.allocate_exact_size(vec2(if exact { width } else { available_width }, 56.0), Sense::hover());
    let rect = Rect::from_center_size(layout_rect.center(), vec2(width, 56.0));
    let radius = theme.shape_radius(ShapeRole::Full);
    let edit_id = ui.make_persistent_id(("mcrate_search_field", hint));
    let focused_before = ui.memory(|memory| memory.has_focus(edit_id));
    // Не `Response::hovered`: редактор и крестик лежат поверх поля и забирали бы наведение себе.
    let hovered = ui.rect_contains_pointer(rect);
    ui.painter().rect_filled(rect, radius, p.surface_container_high);
    let area = press_area(ui, rect, edit_id);

    // Лупа по середине своего рисунка, текст по середине своих букв: обе на оси поля.
    let icon_center = pos2(rect.left() + 32.0, rect.center().y);
    icons::paint_centered(theme, ui.painter(), Icon::Search, icon_center, 24.0, p.on_surface_variant);

    let show_clear = !value.is_empty();
    let clear_space = if show_clear { 40.0 } else { 0.0 };
    let field_left = rect.left() + 56.0;
    let field_right = (rect.right() - 20.0 - clear_space).max(field_left + 32.0);
    // Редактор центрируем по геометрии поля (без скрытого смещения); оптическая ось считается в `text_lift`.
    let field_rect = Rect::from_min_size(
        pos2(field_left, rect.center().y - 18.0 - text_lift(ui, hint)),
        vec2((field_right - field_left).max(32.0), 36.0),
    );
    let response = ui
        .scope_builder(UiBuilder::new().max_rect(field_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.add_sized(
                field_rect.size(),
                egui::TextEdit::singleline(value)
                    .id(edit_id)
                    .frame(Frame::NONE)
                    .hint_text(hint)
                    .desired_width(field_rect.width())
                    .margin(Margin::ZERO)
                    .align(Align2::LEFT_CENTER),
            )
        })
        .inner
        .accessible_name(hint);
    press_focus(ui, &area, edit_id);

    if show_clear {
        m3_clear_button(ui, theme, rect, hint, value);
    }

    let focused = focused_before || response.has_focus();
    paint_m3_search_border(ui, theme, (rect, radius), (focused, hovered));
    response
}

/// Кнопка очистки (крестик) справа в поле поиска Material 3. `rect`: всё поле поиска.
fn m3_clear_button(ui: &mut Ui, theme: &Theme, rect: Rect, hint: &str, value: &mut String) {
    let p = &theme.palette;
    let clear_rect = Rect::from_center_size(pos2(rect.right() - 32.0, rect.center().y), vec2(28.0, 28.0));
    let clear_resp = ui.interact(clear_rect, ui.make_persistent_id(("mcrate_search_clear", hint)), Sense::click());
    let (clear_rect, scale) = press_button(ui, clear_resp.id, &clear_resp, clear_rect);
    let color = if clear_resp.hovered() { p.on_surface } else { p.on_surface_variant };
    ripple::state_layer(ui, theme, ui.painter(), &clear_resp, clear_rect, 14.0 * scale);
    let c = clear_rect.center();
    let d = 4.0 * scale;
    ui.painter().line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], Stroke::new(1.6, color));
    ui.painter().line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], Stroke::new(1.6, color));
    if clear_resp.clicked() {
        value.clear();
    }
    clear_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Очистить поиск"));
    clear_resp.on_hover_text("Очистить поиск");
}

/// Обводка поля поиска Material 3: толще и ярче при фокусе, тонкая при наведении, без обводки в покое.
fn paint_m3_search_border(ui: &Ui, theme: &Theme, (rect, radius): (Rect, u8), (focused, hovered): (bool, bool)) {
    let p = &theme.palette;
    let border = if focused {
        p.primary
    } else if hovered {
        p.outline
    } else {
        with_alpha(p.outline_variant, 0)
    };
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(
            if focused {
                2.0
            } else if hovered {
                1.0
            } else {
                0.0
            },
            border,
        ),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Design, GraphicsSettings};
    use egui::{Event, PointerButton, RawInput};

    /// Нажатие мыши по лупе (вне редактора) ставит фокус в поле, а не снимает его, в обоих оформлениях.
    #[test]
    fn press_on_the_icon_focuses_the_field() {
        for design in [Design::Material3, Design::LiquidGlass] {
            let ctx = egui::Context::default();
            let theme = Theme::new(&GraphicsSettings { design, ..GraphicsSettings::default() });
            let mut text = String::new();
            let mut frame = |events: Vec<Event>| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 300.0))),
                    events,
                    ..RawInput::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    search_bar_fixed(ui, &theme, &mut text, "Поиск", 600.0);
                });
                output.textures_delta.clear(); // egui требует явно отбросить текстуры шрифта
            };
            let icon = pos2(14.0, 30.0); // у самого левого края поля: лупа и отступ, до редактора далеко
            frame(vec![Event::PointerMoved(icon)]);
            frame(vec![Event::PointerButton { pos: icon, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
            frame(vec![]);
            frame(vec![Event::PointerButton { pos: icon, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
            frame(vec![]);
            assert!(ctx.memory(|m| m.focused()).is_some(), "{design:?}: фокус не встал в поле после нажатия по лупе");
        }
    }
}
