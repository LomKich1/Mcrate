//! Группы настроек Liquid Glass. Содержимое строк общее с Material 3 (`controls.rs`).
//! У линзы переключателя раздельные пружины нажатия и перемещения: при удержании она
//! поднимается над дорожкой, но само значение меняется только по клику.

use egui::{Align2, Color32, CursorIcon, FontId, Id, Rect, Response, RichText, Sense, Shadow, Stroke, Ui, pos2, vec2};

use super::controls::{Choice, Row, Trailing, paint_symbol};
use crate::theme::{TextRole, Theme, glass, with_alpha, with_alpha_over};
use crate::ui::anim::{SpringToken, spring_to};
use crate::ui::widgets::smooth_rect;

/// Радиус плашки группы строк, px.
pub(super) const GROUP_RADIUS: f32 = 26.0;
/// Минимальная высота сохраняет воздух над увеличенной линзой переключателя.
const ROW_MIN_H: f32 = 58.0;
/// Горизонтальные поля группы.
const ROW_PAD_X: f32 = 18.0;
/// Вертикальные поля многострочного содержимого.
const ROW_PAD_Y: f32 = 14.0;
/// Размер монохромного значка в строке.
const ICON_SIZE: f32 = 22.0;
/// Зазор между значком и текстом.
const ICON_GAP: f32 = 14.0;
/// Поле заголовка: чуть ближе к краю, чем текст внутри группы.
const HEADING_INSET: f32 = 8.0;
/// Воздух перед новой группой.
const HEADING_TOP: f32 = 16.0;
/// Зазор между названием и сегментированным выбором под ним.
const CHOICE_GAP: f32 = 12.0;
/// Высота сегментированного выбора.
const SEGMENT_H: f32 = 40.0;
/// Радиус дорожки и бегунка сегментированного выбора.
const SEGMENT_RADIUS: f32 = SEGMENT_H * 0.5;
/// Дорожка переключателя, px.
const SWITCH_SIZE: (f32, f32) = (58.0, 30.0);
/// Ширина ручки в покое.
const KNOB_WIDTH: f32 = 34.0;
/// Отступ белой ручки от края дорожки.
const KNOB_INSET: f32 = 3.0;
/// Насколько линза выступает за контуры дорожки при нажатии, px с каждой стороны.
const LENS_OVERHANG: f32 = 5.0;
/// Быстрый подъём с небольшим отскоком; продольный ход чуть мягче.
const LIFT_SPRING: SpringToken = SpringToken { stiffness: 860.0, ratio: 0.65 };
/// Бегунок тормозит уже у края, чтобы при быстром развороте сохранить импульс.
const SLIDE_SPRING: SpringToken = SpringToken { stiffness: 530.0, ratio: 0.68 };
/// Погрешность пружин в долях полного хода.
const SWITCH_REST: f32 = 0.001;
/// Выключенная дорожка смешивается с фоном до преломления, чтобы шейдер видел тот же цвет.
const OFF_TINT: f32 = 0.22;
/// Тень приподнимает белую ручку над дорожкой даже на светлой теме.
const KNOB_SHADOW: Shadow = Shadow { offset: [0, 2], blur: 5, spread: 0, color: Color32::from_black_alpha(54) };
/// Слой нажатия поверх строки: альфа цвета текста.
const PRESS_ALPHA: u8 = 18;
/// Мягкая подсветка интерактивной строки при наведении.
const HOVER_ALPHA: u8 = 9;

/// Цвет плашки группы: на тёмной теме чуть светлее окна, на светлой белая.
pub(super) fn group_fill(theme: &Theme) -> Color32 {
    let p = &theme.palette;
    if p.dark { p.surface_container_high } else { p.surface_container_lowest }
}

/// Заголовок группы сохраняет регистр и читается отдельно от второстепенных пояснений.
pub(super) fn group_label(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add_space(HEADING_TOP);
    ui.horizontal(|ui| {
        ui.add_space(HEADING_INSET);
        ui.label(
            RichText::new(text).family(crate::fonts::bold()).size(theme.text_size(TextRole::BodyLarge)).color(theme.palette.on_surface),
        );
    });
    ui.add_space(HEADING_INSET);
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

/// У выбора без подписи уже есть собственная дорожка: не помещаем капсулу в ещё одну карточку.
pub(super) fn apple_group(ui: &mut Ui, theme: &Theme, id: &str, mut rows: Vec<Row<'_>>) -> Option<usize> {
    if let [Row { title: "", subtitle: None, icon: None, trailing: Trailing::Choice(choice) }] = rows.as_mut_slice() {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), SEGMENT_H), Sense::hover());
        paint_segments(ui, theme, ui.make_persistent_id(("apple_row", id, 0_usize)), area, choice);
        return None;
    }
    let mut clicked = None;
    egui::Frame::new().fill(group_fill(theme)).corner_radius(GROUP_RADIUS).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, row) in rows.into_iter().enumerate() {
            let row_id = ui.make_persistent_id(("apple_row", id, index));
            if apple_row(ui, theme, row_id, row) {
                clicked = Some(index);
            }
        }
    });
    clicked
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
    let text_x = ROW_PAD_X + if row.icon.is_some() { ICON_SIZE + ICON_GAP } else { 0.0 };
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
    let title_font = FontId::new(theme.text_size(TextRole::BodyLarge), crate::fonts::semibold());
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
fn apple_row(ui: &mut Ui, theme: &Theme, row_id: Id, mut row: Row<'_>) -> bool {
    let width = ui.available_width();
    let p = &theme.palette;
    let m = measure(ui, theme, &row, width);
    let interactive = !matches!(row.trailing, Trailing::Choice(_) | Trailing::Label(_));
    let sense = if matches!(row.trailing, Trailing::Switch(_)) {
        Sense::click_and_drag()
    } else if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, m.height), sense);
    let painter = ui.painter();

    if interactive && (resp.hovered() || resp.is_pointer_button_down_on() || resp.has_focus()) {
        let alpha = if resp.is_pointer_button_down_on() { PRESS_ALPHA } else { HOVER_ALPHA };
        if resp.has_focus() && !resp.hovered() {
            painter.rect_filled(rect, GROUP_RADIUS, with_alpha(p.on_surface, alpha));
        } else {
            painter.add(crate::ui::ripple::hover_light(ui.ctx(), theme, rect, GROUP_RADIUS, alpha as f32 / PRESS_ALPHA as f32));
        }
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
        let cy = if m.is_choice { rect.top() + ROW_PAD_Y + (m.block_h * 0.5).max(ICON_SIZE * 0.5) } else { rect.center().y };
        paint_symbol(painter, icon, pos2(rect.left() + ROW_PAD_X + ICON_SIZE * 0.5, cy), ICON_SIZE, p.on_surface_variant);
    }

    let activated = paint_trailing(ui, theme, row_id, rect, &mut row, &resp);
    if interactive {
        let _ = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    activated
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
            let center = pos2(right - SWITCH_SIZE.0 * 0.5, cy);
            let travel = SWITCH_SIZE.0 - KNOB_WIDTH - 2.0 * KNOB_INSET;
            let drag = resp
                .interact_pointer_pos()
                .filter(|_| resp.dragged_by(egui::PointerButton::Primary) || resp.drag_stopped_by(egui::PointerButton::Primary));
            let preview = drag.filter(|p| rect.expand(10.0).contains(*p)).map(|p| (0.5 + (p.x - center.x) / travel).clamp(0.0, 1.0));
            if activated {
                **on = !**on;
            } else if resp.drag_stopped()
                && let Some(position) = preview
            {
                **on = position >= 0.5;
            }
            activated = false;
            paint_switch(ui, theme, row_id, center, preview.unwrap_or(f32::from(**on)), resp.is_pointer_button_down_on());
            let (label, on_now) = (row.title.to_string(), **on);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on_now, label.clone()));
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

/// Положение и размер в координатах дорожки. При коротком клике ручка тоже раскрывается
/// на середине хода, даже если указатель уже отпущен.
fn switch_lens(track: Rect, position: f32, lift: f32) -> (Rect, f32) {
    let t = position.clamp(0.0, 1.0);
    let travel = track.width() - KNOB_WIDTH - KNOB_INSET * 2.0;
    let center = track.center() + vec2(travel * (position - 0.5), 0.0);
    let moving = 4.0 * t * (1.0 - t);
    let amount = lift.max(0.0) + (1.0 - lift.clamp(0.0, 1.0)) * moving;
    let growth = (KNOB_INSET + LENS_OVERHANG) * 2.0 * amount;
    let size = vec2(KNOB_WIDTH, track.height() - KNOB_INSET * 2.0) + vec2(growth, growth);
    (Rect::from_center_size(center, size), amount.min(1.0))
}

/// Одна и та же дорожка в обычном рисунке и под линзой. Белая капсула остаётся
/// запасным вариантом при отключённом преломлении или недоступном GPU-эффекте.
fn paint_switch(ui: &Ui, theme: &Theme, id: Id, center: egui::Pos2, target: f32, held: bool) {
    let still = theme.settings.reduce_motion;
    let position = spring_to(ui.ctx(), id.with("position"), target, (SLIDE_SPRING, SWITCH_REST, still));
    let lift = spring_to(ui.ctx(), id.with("lift"), f32::from(held), (LIFT_SPRING, SWITCH_REST, still));
    let track = Rect::from_center_size(center, vec2(SWITCH_SIZE.0, SWITCH_SIZE.1));
    let (lens, amount) = switch_lens(track, position, lift);
    let p = &theme.palette;
    let off = with_alpha_over(group_fill(theme), p.on_surface, OFF_TINT);
    let color = off.lerp_to_gamma(p.primary, position.clamp(0.0, 1.0));
    let radius = lens.height() * 0.5;
    ui.painter().add(smooth_rect(track, track.height() * 0.5, color));
    ui.painter().add(KNOB_SHADOW.as_shape(lens, radius));
    ui.painter().add(smooth_rect(lens, radius, Color32::WHITE));
    glass::track_lens(ui, theme, lens, track, (color, color), amount);
}

/// Сегментированный выбор iOS: общая дорожка, выбранный сегмент приподнят. Недоступный сегмент с замком.
fn paint_segments(ui: &Ui, theme: &Theme, row_id: Id, area: Rect, choice: &mut Choice<'_>) {
    let p = &theme.palette;
    let count = choice.chips.len().max(1);
    let seg_w = area.width() / count as f32;
    ui.painter().rect_filled(area, SEGMENT_RADIUS, with_alpha(p.on_surface, 26));
    let font_size = theme.text_size(TextRole::LabelLarge);
    let segments: Vec<_> =
        (0..count).map(|i| Rect::from_min_size(pos2(area.left() + seg_w * i as f32, area.top()), vec2(seg_w, SEGMENT_H))).collect();
    if choice.chips.is_empty() {
        return;
    }
    if let Some(index) = crate::ui::liquid_selector::selector(ui, theme, row_id.with("choice"), &segments, *choice.selected, |i| {
        let chip = &choice.chips[i];
        (!chip.locked).then_some(chip.label)
    }) {
        *choice.selected = index;
    }
    for (i, (chip, seg)) in choice.chips.iter().zip(segments).enumerate() {
        let font = if i == *choice.selected { FontId::new(font_size, crate::fonts::bold()) } else { FontId::proportional(font_size) };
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
        if chip.locked && ui.rect_contains_pointer(seg) {
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_hold_refracts_before_release_and_respects_reduced_transparency() {
        use crate::settings::{Design, GraphicsSettings};
        use egui::{Event, Modifiers, PointerButton, RawInput};

        for quiet in [false, true] {
            let theme = Theme::new(&GraphicsSettings {
                design: Design::LiquidGlass,
                glass_reduce_transparency: quiet,
                reduce_motion: true,
                ..Default::default()
            });
            let ctx = egui::Context::default();
            let mut enabled = false;
            let pos = pos2(40.0, 30.0);
            for frame in 0..6 {
                let mut input = RawInput::default();
                input.events.push(Event::PointerMoved(pos));
                if matches!(frame, 2 | 4) {
                    input.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut output = ctx.run_ui(input, |ui| {
                    ui.set_width(320.0);
                    let row = Row::plain("Test", Trailing::Switch(&mut enabled));
                    assert_eq!(apple_group(ui, &theme, "test", vec![row]), None);
                });
                output.textures_delta.clear();
                let refracting = output.shapes.iter().any(|shape| matches!(shape.shape, egui::Shape::Callback(_)));
                assert_eq!(refracting, !quiet && (2..4).contains(&frame));
                assert_eq!(enabled, frame >= 4);
            }
        }
    }

    #[test]
    fn switch_lens_expands_while_held_and_during_travel() {
        let track = Rect::from_center_size(pos2(90.0, 50.0), vec2(SWITCH_SIZE.0, SWITCH_SIZE.1));
        for position in [0.0, 1.0] {
            let (idle, amount) = switch_lens(track, position, 0.0);
            assert_eq!(amount, 0.0);
            assert!(track.contains_rect(idle));
            assert_eq!(idle.left() - track.left() == KNOB_INSET, position == 0.0);
            let (pressed, amount) = switch_lens(track, position, 1.0);
            assert_eq!(pressed.center(), idle.center());
            assert!(pressed.width() > idle.width() && pressed.height() > track.height());
            assert_eq!(amount, 1.0);
        }
        let (moving, amount) = switch_lens(track, 0.5, 0.0);
        assert_eq!(moving.center(), track.center());
        assert_eq!(amount, 1.0);
        assert!(moving.height() > track.height());
    }
}
