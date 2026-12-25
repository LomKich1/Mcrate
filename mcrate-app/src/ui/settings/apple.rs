//! Вид настроек в Liquid Glass: обычное «яблочное» меню (как «Настройки» в iOS и macOS), без стекла.
//!
//! Строки описываются теми же `Row` и `Trailing`, что и в Material 3 (`controls.rs`), поэтому содержимое
//! разделов пишется один раз, а тема решает только, как его нарисовать. Здесь это сгруппированные списки:
//! строки на одной скруглённой плашке, между ними тонкие разделители, переключатель в стиле iOS,
//! сегментированный выбор вместо чипов. Стекло в самом меню намеренно не используется: оно нужно навигации
//! и плееру, а в окне настроек читаемость важнее.

use egui::{Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Rect, Response, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};

use super::controls::{Choice, Row, Trailing, paint_symbol};
use crate::theme::{TextRole, Theme, with_alpha};

/// Радиус плашки группы строк, px.
const GROUP_RADIUS: f32 = 12.0;
/// Наименьшая высота строки (минимум для удобного нажатия по рекомендациям Apple), px.
const ROW_MIN_H: f32 = 44.0;
/// Отступ содержимого строки от краёв плашки по горизонтали, px.
const ROW_PAD_X: f32 = 16.0;
/// Вертикальный отступ содержимого строки, px.
const ROW_PAD_Y: f32 = 11.0;
/// Сторона цветной плитки с иконкой слева, px.
const ICON_TILE: f32 = 29.0;
/// Радиус плитки с иконкой: у iOS это «суперэллипс», здесь близкое к нему скругление.
const ICON_TILE_RADIUS: f32 = 7.0;
/// Зазор между плиткой с иконкой и текстом, px.
const ICON_GAP: f32 = 12.0;
/// Зазор между названием и сегментированным выбором под ним, px.
const CHOICE_GAP: f32 = 10.0;
/// Высота сегментированного выбора, px.
const SEGMENT_H: f32 = 32.0;
/// Радиус дорожки и бегунка сегментированного выбора, px.
const SEGMENT_RADIUS: f32 = 9.0;
/// Размеры переключателя iOS, px.
const SWITCH_SIZE: (f32, f32) = (51.0, 31.0);
/// Радиус круглого бегунка переключателя, px.
const SWITCH_KNOB_RADIUS: f32 = 13.5;
/// Длительность переключения, с.
const SWITCH_SECS: f32 = 0.18;
/// Слой нажатия поверх строки: альфа цвета текста.
const PRESS_ALPHA: u8 = 18;
/// Системные цвета iOS для плиток с иконками: ряд по кругу, чтобы строки одного блока различались.
const TILE_COLORS: [Color32; 7] = [
    Color32::from_rgb(10, 132, 255),
    Color32::from_rgb(48, 209, 88),
    Color32::from_rgb(255, 159, 10),
    Color32::from_rgb(255, 69, 58),
    Color32::from_rgb(191, 90, 242),
    Color32::from_rgb(90, 200, 250),
    Color32::from_rgb(255, 55, 95),
];

/// Цвет плашки группы: на тёмной теме чуть светлее окна, на светлой белая.
pub(super) fn group_fill(theme: &Theme) -> Color32 {
    let p = &theme.palette;
    if p.dark { p.surface_container_high } else { p.surface_container_lowest }
}

/// Цвет плитки с иконкой для строки или раздела с номером `index`.
pub(super) fn tile_color(index: usize) -> Color32 {
    TILE_COLORS[index % TILE_COLORS.len()]
}

/// Цветная плитка с белой иконкой по центру `center`, как значки разделов в «Настройках» iOS.
pub(super) fn paint_tile(ui: &Ui, center: egui::Pos2, side: f32, color: Color32, icon: egui_material_icons::MaterialIcon) {
    let rect = Rect::from_center_size(center, vec2(side, side));
    ui.painter().rect_filled(rect, side * ICON_TILE_RADIUS / ICON_TILE, color);
    paint_symbol(ui.painter(), icon, center, side * 0.62, Color32::WHITE);
}

/// Подпись над группой строк: мелкие заглавные, как в списках iOS.
pub(super) fn group_label(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add_space(22.0);
    ui.horizontal(|ui| {
        ui.add_space(ROW_PAD_X);
        ui.label(RichText::new(text.to_uppercase()).size(12.0).color(with_alpha(theme.palette.on_surface_variant, 230)));
    });
    ui.add_space(6.0);
}

/// Серая поясняющая строка под группой.
pub(super) fn hint_text(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(ROW_PAD_X);
        ui.add(
            egui::Label::new(
                RichText::new(text).size(theme.text_size(TextRole::BodySmall)).color(with_alpha(theme.palette.on_surface_variant, 220)),
            )
            .wrap(),
        );
    });
}

/// Итог одной строки: её прямоугольник и «нажали на действие».
struct RowOutcome {
    rect: Rect,
    activated: bool,
    /// У строки слева плитка с иконкой: разделитель начинается правее неё.
    has_icon: bool,
}

/// Блок строк на одной плашке. Возвращает номер строки, на которую нажали (переключатели и сегменты сами меняют своё
/// значение и сюда не попадают). `id` отличает блоки друг от друга.
pub(super) fn apple_group(ui: &mut Ui, theme: &Theme, id: &str, rows: Vec<Row<'_>>) -> Option<usize> {
    let count = rows.len();
    let width = ui.available_width();
    let mut clicked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Плашка рисуется под строками: место под неё занимаем сейчас, заливаем, когда известна высота блока.
        let slot = ui.painter().add(Shape::Noop);
        let start = ui.cursor().min;
        for (index, row) in rows.into_iter().enumerate() {
            let out = apple_row(ui, theme, (id, index, count), row, width);
            if index > 0 {
                paint_separator(ui, theme, out.rect, out.has_icon);
            }
            if out.activated {
                clicked = Some(index);
            }
        }
        let group = Rect::from_min_max(start, pos2(start.x + width, ui.cursor().min.y));
        ui.painter().set(slot, Shape::rect_filled(group, GROUP_RADIUS, group_fill(theme)));
    });
    clicked
}

/// Тонкий разделитель по верхнему краю строки, с отступом слева как у списков iOS (у строки с иконкой правее плитки).
fn paint_separator(ui: &Ui, theme: &Theme, row: Rect, has_icon: bool) {
    let y = row.top();
    let inset = ROW_PAD_X + if has_icon { ICON_TILE + ICON_GAP } else { 0.0 };
    let color = with_alpha(theme.palette.outline_variant, 150);
    ui.painter().line_segment([pos2(row.left() + inset, y), pos2(row.right(), y)], Stroke::new(1.0, color));
}

/// Скругление строки по её месту в группе: у первой сверху, у последней снизу (нужно слою нажатия).
fn row_corners(index: usize, count: usize) -> CornerRadius {
    let r = GROUP_RADIUS as u8;
    CornerRadius {
        nw: if index == 0 { r } else { 0 },
        ne: if index == 0 { r } else { 0 },
        sw: if index + 1 == count { r } else { 0 },
        se: if index + 1 == count { r } else { 0 },
    }
}

/// Размеры строки, посчитанные заранее: от высоты подписей зависит высота строки.
struct Measure {
    title: Option<std::sync::Arc<egui::Galley>>,
    subtitle: Option<std::sync::Arc<egui::Galley>>,
    /// Отступ текста от левого края строки.
    text_x: f32,
    /// Высота блока из названия и пояснения.
    block_h: f32,
    height: f32,
    is_choice: bool,
}

fn measure(ui: &Ui, theme: &Theme, row: &Row<'_>, width: f32) -> Measure {
    let p = &theme.palette;
    let text_x = ROW_PAD_X + if row.icon.is_some() { ICON_TILE + ICON_GAP } else { 0.0 };
    let value_font = FontId::proportional(theme.text_size(TextRole::BodyMedium));
    // Справа от текста держим место под значение, шеврон или переключатель.
    let reserve = match &row.trailing {
        Trailing::Switch(_) => SWITCH_SIZE.0 + 12.0,
        Trailing::Chevron => 24.0,
        Trailing::Value(v) => 24.0 + ui.painter().layout_no_wrap(v.clone(), value_font.clone(), p.on_surface_variant).size().x + 8.0,
        Trailing::Label(v) => ui.painter().layout_no_wrap(v.clone(), value_font, p.on_surface_variant).size().x + 12.0,
        Trailing::Action | Trailing::Choice(_) => 0.0,
    };
    let text_w = (width - text_x - ROW_PAD_X - reserve).max(60.0);
    let title_font = FontId::proportional(theme.text_size(TextRole::BodyLarge));
    let sub_font = FontId::proportional(theme.text_size(TextRole::BodySmall));
    let title = (!row.title.is_empty()).then(|| ui.painter().layout(row.title.to_string(), title_font, p.on_surface, text_w));
    let subtitle = row.subtitle.map(|t| ui.painter().layout(t.to_string(), sub_font, p.on_surface_variant, text_w));
    let title_h = title.as_ref().map_or(0.0, |g| g.size().y);
    let sub_h = subtitle.as_ref().map_or(0.0, |g| g.size().y);
    let block_h = title_h + if title_h > 0.0 && sub_h > 0.0 { 2.0 } else { 0.0 } + sub_h;
    let is_choice = matches!(row.trailing, Trailing::Choice(_));
    let height = if is_choice {
        let gap = if block_h > 0.0 { CHOICE_GAP } else { 0.0 };
        block_h + gap + SEGMENT_H + ROW_PAD_Y * 2.0
    } else {
        (block_h + ROW_PAD_Y * 2.0).max(ROW_MIN_H)
    };
    Measure { title, subtitle, text_x, block_h, height, is_choice }
}

/// Одна строка блока.
fn apple_row(ui: &mut Ui, theme: &Theme, (group, index, count): (&str, usize, usize), mut row: Row<'_>, width: f32) -> RowOutcome {
    let p = &theme.palette;
    let m = measure(ui, theme, &row, width);
    let row_id = ui.make_persistent_id(("apple_row", group, index));
    let sense = if m.is_choice { Sense::hover() } else { Sense::click() };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, m.height), sense);
    let painter = ui.painter();

    if resp.is_pointer_button_down_on() && !m.is_choice {
        painter.rect_filled(rect, row_corners(index, count), with_alpha(p.on_surface, PRESS_ALPHA));
    }

    // Название и пояснение: у обычной строки по центру по вертикали, у строки с выбором сверху.
    let top = if m.is_choice { rect.top() + ROW_PAD_Y } else { rect.center().y - m.block_h * 0.5 };
    let text_x = rect.left() + m.text_x;
    let mut y = top;
    if let Some(g) = &m.title {
        painter.galley(pos2(text_x, y), g.clone(), p.on_surface);
        y += g.size().y + 2.0;
    }
    if let Some(g) = &m.subtitle {
        painter.galley(pos2(text_x, y), g.clone(), p.on_surface_variant);
    }
    if let Some(icon) = row.icon {
        let cy = if m.is_choice { rect.top() + ROW_PAD_Y + (m.block_h * 0.5).max(ICON_TILE * 0.5) } else { rect.center().y };
        paint_tile(ui, pos2(rect.left() + ROW_PAD_X + ICON_TILE * 0.5, cy), ICON_TILE, tile_color(index), icon);
    }

    let has_icon = row.icon.is_some();
    let activated = paint_trailing(ui, theme, row_id, rect, &mut row, &resp);
    if !m.is_choice {
        let _ = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    RowOutcome { rect, activated, has_icon }
}

/// Правая часть строки. Возвращает «нажали на действие»: у переключателя и выбора `false`, они сами обработали нажатие.
fn paint_trailing(ui: &Ui, theme: &Theme, row_id: Id, rect: Rect, row: &mut Row<'_>, resp: &Response) -> bool {
    let p = &theme.palette;
    let painter = ui.painter();
    let right = rect.right() - ROW_PAD_X;
    let cy = rect.center().y;
    let value_font = FontId::proportional(theme.text_size(TextRole::BodyMedium));
    let mut activated = resp.clicked();
    match &mut row.trailing {
        Trailing::Chevron => paint_chevron(ui, theme, pos2(right - 4.0, cy)),
        Trailing::Value(value) => {
            paint_chevron(ui, theme, pos2(right - 4.0, cy));
            painter.text(pos2(right - 20.0, cy), Align2::RIGHT_CENTER, value.as_str(), value_font, p.on_surface_variant);
        }
        Trailing::Label(value) => {
            painter.text(pos2(right, cy), Align2::RIGHT_CENTER, value.as_str(), value_font, p.on_surface_variant);
        }
        Trailing::Action => {}
        Trailing::Switch(on) => {
            if activated {
                **on = !**on;
                activated = false; // переключатель сам обработал нажатие
            }
            paint_switch(ui, theme, row_id, pos2(right - SWITCH_SIZE.0 * 0.5, cy), **on);
            let (label, on_now) = (row.title.to_string(), **on);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on_now, label.clone()));
        }
        Trailing::Choice(choice) => {
            let top = rect.bottom() - ROW_PAD_Y - SEGMENT_H;
            let area = Rect::from_min_max(pos2(rect.left() + ROW_PAD_X, top), pos2(right, top + SEGMENT_H));
            paint_segments(ui, theme, row_id, area, choice);
        }
    }
    activated
}

/// Шеврон «>» из двух отрезков: от шрифта иконок не зависит.
fn paint_chevron(ui: &Ui, theme: &Theme, center: egui::Pos2) {
    let color = with_alpha(theme.palette.on_surface_variant, 170);
    let stroke = Stroke::new(1.8, color);
    let (dx, dy) = (3.0, 5.5);
    ui.painter().line_segment([pos2(center.x - dx, center.y - dy), pos2(center.x + dx, center.y)], stroke);
    ui.painter().line_segment([pos2(center.x + dx, center.y), pos2(center.x - dx, center.y + dy)], stroke);
}

/// Переключатель iOS: дорожка цвета акцента и белый круглый бегунок с мягкой тенью. `center` это центр дорожки.
fn paint_switch(ui: &Ui, theme: &Theme, id: Id, center: egui::Pos2, on: bool) {
    let p = &theme.palette;
    let secs = if theme.settings.reduce_motion { 0.0 } else { SWITCH_SECS };
    let t = ui.ctx().animate_bool_with_time(id.with("apple_switch"), on, secs);
    let track = Rect::from_center_size(center, vec2(SWITCH_SIZE.0, SWITCH_SIZE.1));
    let off = with_alpha(p.on_surface, 46);
    ui.painter().rect_filled(track, SWITCH_SIZE.1 * 0.5, off.lerp_to_gamma(p.primary, t));
    let travel = SWITCH_SIZE.0 - SWITCH_SIZE.1;
    let knob = pos2(track.left() + SWITCH_SIZE.1 * 0.5 + travel * t, center.y);
    ui.painter().circle_filled(knob + vec2(0.0, 1.5), SWITCH_KNOB_RADIUS, Color32::from_black_alpha(46));
    ui.painter().circle_filled(knob, SWITCH_KNOB_RADIUS, Color32::WHITE);
}

/// Сегментированный выбор iOS: общая дорожка, выбранный сегмент приподнят. Недоступный сегмент с замком.
fn paint_segments(ui: &Ui, theme: &Theme, row_id: Id, area: Rect, choice: &mut Choice<'_>) {
    let p = &theme.palette;
    let count = choice.chips.len().max(1);
    let seg_w = area.width() / count as f32;
    ui.painter().rect_filled(area, SEGMENT_RADIUS, with_alpha(p.on_surface, 26));
    let font = FontId::proportional(theme.text_size(TextRole::LabelLarge));
    for (i, chip) in choice.chips.iter().enumerate() {
        let seg = Rect::from_min_size(pos2(area.left() + seg_w * i as f32, area.top()), vec2(seg_w, SEGMENT_H));
        let sense = if chip.locked { Sense::hover() } else { Sense::click() };
        let resp = ui.interact(seg, row_id.with(("segment", i)), sense);
        let selected = *choice.selected == i;
        if selected {
            let knob = seg.shrink(2.0);
            let fill = if p.dark { with_alpha(p.on_surface, 52) } else { Color32::WHITE };
            ui.painter().rect_filled(knob, SEGMENT_RADIUS - 2.0, fill);
            if !p.dark {
                ui.painter().rect_stroke(
                    knob,
                    SEGMENT_RADIUS - 2.0,
                    Stroke::new(1.0, with_alpha(p.on_surface, 22)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        let color = if chip.locked { with_alpha(p.on_surface_variant, 120) } else { p.on_surface };
        let clip = ui.painter().with_clip_rect(seg.shrink2(vec2(4.0, 0.0)));
        if chip.locked {
            let text_w = clip.layout_no_wrap(chip.label.to_string(), font.clone(), color).size().x;
            let start = seg.center().x - (text_w + 18.0) * 0.5;
            paint_symbol(&clip, egui_material_icons::icons::ICON_LOCK, pos2(start + 6.0, seg.center().y), 13.0, color);
            clip.text(pos2(start + 18.0, seg.center().y), Align2::LEFT_CENTER, chip.label, font.clone(), color);
        } else {
            clip.text(seg.center(), Align2::CENTER_CENTER, chip.label, font.clone(), color);
        }
        let (label, locked) = (chip.label.to_string(), chip.locked);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, !locked, selected, label.clone()));
        let cursor = if chip.locked { CursorIcon::NotAllowed } else { CursorIcon::PointingHand };
        if resp.on_hover_cursor(cursor).clicked() && !chip.locked {
            *choice.selected = i;
        }
    }
}
