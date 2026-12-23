//! Сегментированный список Material 3: каждая строка лежит на своей плашке, между плашками маленький зазор.
//! Углы плашек: у первой сверху и у последней снизу крупное скругление, на стыках мелкое; единственная строка
//! скруглена со всех сторон. Только в теме Material 3, Liquid Glass рисует списки по-прежнему.

use super::press::{press_progress, press_scale};
use crate::theme::{ShapeRole, Theme};
use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};

/// Желаемый зазор между плашками соседних строк (логические пиксели). Настоящий зазор всегда целое число физических
/// пикселей (`gap_pixels`): егуи привязывает каждый край прямоугольника к пикселю экрана независимо, и дробный зазор
/// вроде 2,1 после округления выходил то в один пиксель, то в два, то в три в зависимости от позиции строки.
pub(crate) const SEGMENT_GAP: f32 = 2.0;
/// Радиус угла на стыке плашек.
pub(crate) const SEGMENT_INNER_RADIUS: u8 = crate::theme::radius::EXTRA_SMALL;
/// Отрезков в дуге угла движущейся плашки.
const ARC_SEGMENTS: usize = 16;

/// Место строки в списке: номер (с нуля) и сколько всего строк.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SegmentPos {
    pub(crate) index: usize,
    pub(crate) count: usize,
}

/// Углы плашки для строки `pos`: внешний радиус у краёв группы, `SEGMENT_INNER_RADIUS` на стыках.
pub(crate) fn segment_radius(theme: &Theme, pos: SegmentPos) -> CornerRadius {
    radii(theme.shape_radius(ShapeRole::ExtraLarge), pos)
}

fn radii(outer: u8, pos: SegmentPos) -> CornerRadius {
    let top = if pos.index == 0 { outer } else { SEGMENT_INNER_RADIUS };
    let bottom = if pos.index + 1 >= pos.count { outer } else { SEGMENT_INNER_RADIUS };
    CornerRadius { nw: top, ne: top, sw: bottom, se: bottom }
}

/// Углы плашки под нажатием вместе с вжатием `rect` в `shown`: мелкие на стыках растут до внешнего радиуса
/// группы, а внешние уже равны ему и не меняются.
pub(crate) fn pressed_radius(theme: &Theme, radius: CornerRadius, press: (Rect, Rect)) -> CornerRadius {
    let [nw, ne, se, sw] = pressed_radii(theme, radius, press).map(|corner| corner.round() as u8);
    CornerRadius { nw, ne, sw, se }
}

/// То же без округления, по часовой стрелке от левого верхнего угла.
fn pressed_radii(theme: &Theme, radius: CornerRadius, (rect, shown): (Rect, Rect)) -> [f32; 4] {
    let amount = press_progress(theme, press_scale(rect, shown), rect.size().max_elem());
    let outer = f32::from(theme.shape_radius(ShapeRole::ExtraLarge));
    [radius.nw, radius.ne, radius.se, radius.sw].map(|corner| f32::from(corner) + (outer - f32::from(corner)) * amount)
}

/// Контур скруглённого прямоугольника по часовой стрелке (так egui сглаживает край), радиусы дробные.
fn outline(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let limit = rect.width().min(rect.height()) * 0.5;
    let corners = [
        (rect.left_top(), vec2(1.0, 1.0)),
        (rect.right_top(), vec2(-1.0, 1.0)),
        (rect.right_bottom(), vec2(-1.0, -1.0)),
        (rect.left_bottom(), vec2(1.0, -1.0)),
    ];
    let mut points = Vec::with_capacity(4 * (ARC_SEGMENTS + 1));
    for (quarter, ((corner, inward), radius)) in corners.into_iter().zip(radii).enumerate() {
        let radius = radius.min(limit).max(0.5);
        let center = corner + inward * radius;
        for i in 0..=ARC_SEGMENTS {
            // Дуга левого верхнего угла начинается слева (угол π), каждая следующая на четверть оборота дальше.
            let turn = 2.0 + quarter as f32 + i as f32 / ARC_SEGMENTS as f32;
            let angle = turn * std::f32::consts::FRAC_PI_2;
            points.push(center + vec2(angle.cos(), angle.sin()) * radius);
        }
    }
    points
}

/// Плашка `plate` строки, нажатой из `press.0` в `press.1`; `radius`: её углы в покое. Пока она движется, рисуется
/// контуром с дробными координатами и радиусами: у прямоугольника egui радиус целый, а края липнут к пикселям,
/// отчего нажатие шло ступеньками.
pub(crate) fn plate_shape(theme: &Theme, plate: Rect, radius: CornerRadius, press: (Rect, Rect), fill: Color32) -> Shape {
    let moving = (press.0.size() - press.1.size()).abs().max_elem() > 0.01;
    if moving && !theme.classic_press() {
        Shape::convex_polygon(outline(plate, pressed_radii(theme, radius, press)), fill, Stroke::NONE)
    } else {
        segment_shape(plate, pressed_radius(theme, radius, press), fill)
    }
}

/// Плашка строки.
pub(crate) fn segment_shape(rect: Rect, radius: CornerRadius, fill: Color32) -> Shape {
    Shape::rect_filled(rect, radius, fill)
}

/// Зазор между плашками в целых физических пикселях при `ppp` пикселей на логический (не меньше одного).
fn gap_pixels(ppp: f32) -> f32 {
    (SEGMENT_GAP * ppp).round().max(1.0)
}

/// Зазор между плашками для списков, где строки лежат одна под другой с отступом `item_spacing` (настройки,
/// плейлисты): логический размер, который на экране занимает ровно целое число пикселей. Края строк при этом
/// округляются каждый к ближайшему пикселю, и зазор остаётся одинаковым между любой парой соседей.
pub(crate) fn segment_gap(ui: &Ui) -> f32 {
    let ppp = ui.ctx().pixels_per_point();
    gap_pixels(ppp) / ppp
}

/// Сдвиг перед округлением к пикселю, в физических пикселях. Край ровно на полпикселе (при масштабе вроде 1,1 так
/// бывает у каждого десятого) из-за шума дробных чисел у двух соседних строк округлился бы в разные стороны, и зазор
/// между ними стал бы на пиксель больше или меньше. Со сдвигом такие края всегда округляются вниз одинаково.
const TIE_BIAS: f32 = 0.001;

/// Ближайший пиксель экрана для края на `px` физических пикселях, полупиксель округляется вниз.
fn snap_px(px: f32) -> f32 {
    (px - TIE_BIAS).round()
}

/// Верх и низ плашки строки с краями `top`/`bottom` при `ppp`: каждый отступает от края строки на половину зазора и
/// ложится на пиксель экрана. Стык двух строк общий, поэтому зазор между их плашками всегда ровно `gap_pixels`
/// (сдвиг на половину зазора в обе стороны от одной точки после округления даёт целую разность при любой позиции).
fn plate_edges(top: f32, bottom: f32, ppp: f32) -> (f32, f32) {
    let half = gap_pixels(ppp) / 2.0;
    (snap_px(top * ppp + half) / ppp, snap_px(bottom * ppp - half) / ppp)
}

/// Плашка строки, лежащей в списке с отступом `item_spacing = segment_gap`: верх и низ ложатся на пиксели экрана.
/// Отступ целое число пикселей, поэтому зазор между плашками соседей остаётся одинаковым.
pub(crate) fn snap_plate(ui: &Ui, rect: Rect) -> Rect {
    let ppp = ui.ctx().pixels_per_point();
    let (top, bottom) = (snap_px(rect.top() * ppp) / ppp, snap_px(rect.bottom() * ppp) / ppp);
    Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), bottom.max(top)))
}

/// Плашка строки трека внутри её прямоугольника: уже по высоте на зазор, поровну сверху и снизу. Зазор между
/// плашками так заложен в саму строку и не зависит от отступа между элементами `ui`, который в разных местах разный.
pub(crate) fn track_plate(ui: &Ui, rect: Rect) -> Rect {
    let (top, bottom) = plate_edges(rect.top(), rect.bottom(), ui.ctx().pixels_per_point());
    Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), bottom.max(top)))
}

/// Плашка `plate` под нажатием: каждый край сдвинут так же, как у `rest` → `shown`. К пикселям не привязываем,
/// иначе края двигались бы ступеньками.
pub(crate) fn pressed_plate(plate: Rect, (rest, shown): (Rect, Rect)) -> Rect {
    Rect::from_min_max(plate.min + (shown.min - rest.min), plate.max + (shown.max - rest.max))
}

/// Настраивает отступ между строками списка треков. Вызывать один раз для `ui` списка и до `rows_in_view`: он считает
/// шаг строк по этому значению.
///
/// * Material 3: отступа нет, зазор уже внутри строки (`track_plate`), шаг равен высоте строки.
/// * Liquid Glass: отступ меньше заданного на 10 px (строки чуть заходят друг на друга, как и выглядели раньше).
pub(crate) fn apply_list_gap(ui: &mut Ui, theme: &Theme) {
    let gap = &mut ui.spacing_mut().item_spacing.y;
    if theme.glass_active() {
        *gap -= 10.0;
    } else {
        *gap = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTER: u8 = 28;

    fn at(index: usize, count: usize) -> CornerRadius {
        radii(OUTER, SegmentPos { index, count })
    }

    #[test]
    fn single_row_is_rounded_everywhere() {
        assert_eq!(at(0, 1), CornerRadius::same(OUTER));
    }

    #[test]
    fn group_edges_are_big_and_joints_are_small() {
        let (first, middle, last) = (at(0, 3), at(1, 3), at(2, 3));
        assert_eq!((first.nw, first.ne, first.sw, first.se), (OUTER, OUTER, SEGMENT_INNER_RADIUS, SEGMENT_INNER_RADIUS));
        assert_eq!(middle, CornerRadius::same(SEGMENT_INNER_RADIUS));
        assert_eq!((last.nw, last.ne, last.sw, last.se), (SEGMENT_INNER_RADIUS, SEGMENT_INNER_RADIUS, OUTER, OUTER));
    }

    const SCALES: [f32; 8] = [1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0];

    #[test]
    fn gap_is_a_whole_number_of_screen_pixels() {
        for ppp in SCALES {
            let pixels = gap_pixels(ppp);
            assert_eq!(pixels, pixels.round(), "ppp {ppp}");
            assert!(pixels >= 1.0, "зазор не должен исчезать при ppp {ppp}");
        }
        assert_eq!(gap_pixels(1.0), 2.0);
    }

    #[test]
    fn track_plates_leave_the_same_gap_wherever_the_row_is() {
        // Строки высотой 56 на любой дробной позиции прокрутки и при любом масштабе: зазор между плашками один и тот же.
        for ppp in SCALES {
            let want = gap_pixels(ppp);
            for start in 0..40 {
                let y0 = start as f32 * 0.37 + 13.0;
                for row in 0..30 {
                    let seam = y0 + 56.0 * row as f32 + 56.0;
                    let (_, bottom) = plate_edges(seam - 56.0, seam, ppp);
                    let (next_top, _) = plate_edges(seam, seam + 56.0, ppp);
                    let gap = (next_top - bottom) * ppp;
                    assert!((gap - want).abs() < 1e-2, "ppp {ppp}, y0 {y0}, строка {row}: зазор {gap} px вместо {want}");
                }
            }
        }
    }

    #[test]
    fn spaced_rows_leave_the_same_gap_wherever_the_row_is() {
        // Строки с отступом `item_spacing` (настройки): egui округляет каждый край к пикселю сам, зазор остаётся целым.
        for ppp in SCALES {
            let spacing = gap_pixels(ppp) / ppp;
            for start in 0..40 {
                let y0 = start as f32 * 0.37 + 13.0;
                for row in 0..30 {
                    let bottom = y0 + (56.0 + spacing) * row as f32 + 56.0;
                    let next_top = bottom + spacing;
                    let gap = snap_px(next_top * ppp) - snap_px(bottom * ppp);
                    assert!((gap - gap_pixels(ppp)).abs() < 1e-3, "ppp {ppp}, y0 {y0}, строка {row}: зазор {gap}");
                }
            }
        }
    }

    #[test]
    fn half_pixel_edges_round_the_same_way_despite_float_noise() {
        // Край ровно на полпикселе и тот же край с шумом в последнем знаке округляются одинаково.
        for noise in [-1e-5_f32, 0.0, 1e-5] {
            assert_eq!(snap_px(139.5 + noise), 139.0);
        }
        assert_eq!(snap_px(140.0), 140.0);
        assert_eq!(snap_px(140.6), 141.0);
    }

    #[test]
    fn plate_never_turns_inside_out() {
        let (top, bottom) = plate_edges(10.0, 10.5, 1.0);
        assert!(bottom.max(top) >= top);
    }
}
