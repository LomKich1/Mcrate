//! «Вдавливание» при нажатии: одна глубина в пикселях для всех элементов приложения.
//!
//! Раньше у каждого элемента была своя доля размера (6 %, 16 %, 1,2 % и так далее), поэтому широкая строка
//! проваливалась на десятки пикселей, а маленькая кнопка на несколько, и нажатия ощущались по-разному.
//! Теперь элемент теряет по каждой оси ровно `PRESS_DEPTH` px (по полпикселя-пикселю с каждой стороны), какого бы он
//! ни был размера. Это ровно то, что давала круглая стрелка полки 40 px при прежних 16 %: образец для остальных.

use crate::ui::anim::{PRESS, cubic_bezier};
use egui::emath::TSTransform;
use egui::{Id, Pos2, Rect, Response, Ui, layers::ShapeIdx, vec2};

/// На сколько пикселей элемент уменьшается по каждой оси при полном нажатии (с обеих сторон вместе).
pub(in crate::ui) const PRESS_DEPTH: f32 = 6.4;
/// Но не больше этой доли своего размера: иначе совсем мелкий элемент почти исчез бы под пальцем.
const PRESS_MAX_SHARE: f32 = 0.3;
/// За сколько секунд элемент вдавливается и возвращается (кривая с перелётом, см. `anim::PRESS`).
const PRESS_SECS: f32 = 0.18;
/// Масштаб ближе к единице этого значения не стоит пересчитывать: глазом он не виден.
const PRESS_VISIBLE: f32 = 0.999;

/// Сколько пикселей элемент размером `size` теряет по одной оси при полном нажатии.
fn press_extent(size: f32) -> f32 {
    PRESS_DEPTH.min(size.max(0.0) * PRESS_MAX_SHARE)
}

/// Плавное «сжатие» прямоугольника вокруг его центра на `sx`/`sy` (доли) с перелётом при нажатии и отпускании.
/// Не вызывается снаружи напрямую: размер сжатия задаёт только `press_rect`, чтобы он был везде одинаков.
fn squish(ui: &Ui, id: Id, resp: &Response, rect: Rect, (sx, sy): (f32, f32)) -> Rect {
    let t = ui.ctx().animate_bool_with_time(id.with("press"), resp.is_pointer_button_down_on(), PRESS_SECS);
    let k = cubic_bezier(PRESS, t);
    Rect::from_center_size(rect.center(), vec2(rect.width() * (1.0 - sx * k), rect.height() * (1.0 - sy * k)))
}

/// Нажатие любого элемента: прямоугольник, сжатый на `PRESS_DEPTH` px по каждой оси. Клик по-прежнему ловится по
/// исходному `rect`, поэтому края не дрожат под курсором.
pub(in crate::ui) fn press_rect(ui: &Ui, id: Id, resp: &Response, rect: Rect) -> Rect {
    let (w, h) = (rect.width().max(1.0), rect.height().max(1.0));
    squish(ui, id, resp, rect, (press_extent(w) / w, press_extent(h) / h))
}

/// Нажатие кнопки: сжатый прямоугольник и общий масштаб содержимого (1.0 в покое, у круга 40 px около 0.84 при полном
/// нажатии). Масштабом умножают всё, что рисуется внутри: размер значка и текста, отступы, радиусы. Иначе подложка
/// уменьшится, а содержимое нет. У вытянутой кнопки масштаб берётся по короткой стороне: по ней сжатие сильнее.
pub(in crate::ui) fn press_button(ui: &Ui, id: Id, resp: &Response, rect: Rect) -> (Rect, f32) {
    let shown = press_rect(ui, id, resp, rect);
    (shown, press_scale(rect, shown))
}

/// Во сколько раз сжат `shown` относительно `rect`: по той оси, где он сжат сильнее.
pub(in crate::ui) fn press_scale(rect: Rect, shown: Rect) -> f32 {
    (shown.width() / rect.width().max(1.0)).min(shown.height() / rect.height().max(1.0))
}

/// Насколько элемент диаметром или высотой `size` вдавлен (0..1) при масштабе `scale`: для теней и слоёв состояния,
/// которые должны нарастать вместе с нажатием.
pub(in crate::ui) fn press_progress(scale: f32, size: f32) -> f32 {
    let full = press_extent(size);
    if full <= 0.0 { 0.0 } else { ((1.0 - scale) * size / full).clamp(0.0, 1.0) }
}

/// Преобразование «масштаб `k` вокруг точки `anchor`»: сама `anchor` остаётся на месте.
fn scale_about(anchor: Pos2, k: f32) -> TSTransform {
    TSTransform::new(anchor.to_vec2() * (1.0 - k), k)
}

/// Рисует то, что делает `paint`, и затем уменьшает всё нарисованное им в `k` раз вокруг `anchor`. Так сжимается
/// содержимое элемента (текст, обложка, значки) вместе с его подложкой, без переписывания его раскладки.
/// Область отсечения фигур не трогаем: иначе строка у края прокрутки обрезалась бы не там, где обрезаны соседи.
/// Кнопки внутри `paint` сохраняют свои области нажатия: сжимается только картинка. Не вызывать, если `paint` резервирует
/// слоты (`glide_begin`) и заполняет их позже: заполненное после выхода сжато не будет.
pub(in crate::ui) fn press_content<R>(ui: &mut Ui, k: f32, anchor: Pos2, paint: impl FnOnce(&mut Ui) -> R) -> R {
    if k >= PRESS_VISIBLE {
        return paint(ui);
    }
    let layer = ui.layer_id();
    let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx().0);
    let out = paint(ui);
    let transform = scale_about(anchor, k);
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        for i in start..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(i), |clipped| clipped.shape.transform(transform));
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn depth_is_the_same_for_small_and_large_elements() {
        // Кнопка 40 px, строка 56 px и широкая плашка 700 px теряют по оси одинаково.
        assert_eq!(press_extent(40.0), PRESS_DEPTH);
        assert_eq!(press_extent(56.0), PRESS_DEPTH);
        assert_eq!(press_extent(700.0), PRESS_DEPTH);
    }

    #[test]
    fn tiny_elements_do_not_collapse() {
        assert!((press_extent(10.0) - 3.0).abs() < 1e-5, "не больше {PRESS_MAX_SHARE} размера");
        assert_eq!(press_extent(0.0), 0.0);
        assert_eq!(press_extent(-5.0), 0.0, "отрицательный размер не даёт отрицательной глубины");
    }

    #[test]
    fn arrow_button_keeps_its_old_look() {
        // Круг 40 px при прежних 16 % терял 6,4 px: образец, под который выбрана глубина.
        assert!((1.0 - PRESS_DEPTH / 40.0 - 0.84).abs() < 1e-5);
    }

    #[test]
    fn progress_runs_from_zero_to_one() {
        assert_eq!(press_progress(1.0, 40.0), 0.0);
        let full = 1.0 - PRESS_DEPTH / 40.0;
        assert!((press_progress(full, 40.0) - 1.0).abs() < 1e-5);
        assert_eq!(press_progress(0.5, 40.0), 1.0, "больше полного нажатия не бывает");
        assert_eq!(press_progress(0.9, 0.0), 0.0, "нулевой размер не делит на ноль");
    }

    #[test]
    fn scale_is_taken_from_the_more_pressed_axis() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 56.0));
        let shown = Rect::from_center_size(rect.center(), vec2(700.0 - PRESS_DEPTH, 56.0 - PRESS_DEPTH));
        let scale = press_scale(rect, shown);
        assert!((scale - (56.0 - PRESS_DEPTH) / 56.0).abs() < 1e-5, "по высоте сжатие сильнее");
        assert_eq!(press_scale(rect, rect), 1.0);
    }

    #[test]
    fn anchor_stays_in_place_when_scaling() {
        let anchor = pos2(120.0, 48.0);
        let t = scale_about(anchor, 0.84);
        let moved = t * anchor;
        assert!((moved.x - anchor.x).abs() < 1e-4 && (moved.y - anchor.y).abs() < 1e-4);
        // Точка в 10 px от якоря оказывается в 8,4 px.
        let p = t * pos2(130.0, 48.0);
        assert!((p.x - (anchor.x + 8.4)).abs() < 1e-4);
    }
}
