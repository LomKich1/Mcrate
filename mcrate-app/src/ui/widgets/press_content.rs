//! Содержимое элемента при нажатии уменьшается вместе с плашкой (`press::press_rect`).
//!
//! Всё, что нарисовано внутри (текст, обложка, значки), масштабируется вокруг центра элемента той же долей, что и
//! плашка, будто это одна картинка. Масштабируются готовые фигуры, поэтому шрифт заново не растеризуется и не дрожит.
//!
//! Анимацию здесь не считаем: масштаб берётся из `press_rect`, и плашка с содержимым двигаются строго синхронно.

use crate::theme::Theme;
use egui::emath::TSTransform;
use egui::{Pos2, Rect, Ui, Vec2, layers::ShapeIdx, vec2};

/// Отличие масштаба от единицы меньше этого не видно глазом.
const SCALE_VISIBLE: f32 = 0.001;

/// Как сжата плашка элемента относительно покоя (всё по 1.0 в покое): `axes` сдвигает места фигур вслед за краями,
/// `scale` меняет их размер. У широкой строки края уходят на постоянное число px, поэтому `axes.x` ближе к 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct PressShift {
    center: Pos2,
    axes: Vec2,
    scale: f32,
}

impl PressShift {
    /// По двум прямоугольникам: `rest` в покое и `shown` (результат `press_rect`) сейчас.
    pub(in crate::ui) fn new(rest: Rect, shown: Rect) -> Self {
        let axes = vec2(shown.width() / rest.width().max(1.0), shown.height() / rest.height().max(1.0));
        Self { center: rest.center(), axes, scale: axes.min_elem() }
    }

    /// Всё содержимое сжимается одинаково вокруг `center`: для кнопок, где подпись должна остаться по центру.
    pub(in crate::ui) fn uniform(center: Pos2, scale: f32) -> Self {
        Self { center, axes: Vec2::splat(scale), scale }
    }

    /// Элемент в покое (отскок выше 1.0 покоем не считается: его тоже надо нарисовать).
    fn is_rest(self) -> bool {
        (self.axes - Vec2::splat(1.0)).abs().max_elem() < SCALE_VISIBLE
    }

    /// Преобразование фигуры с левой серединой `anchor`: место идёт за краями плашки, размер уменьшается вокруг
    /// `anchor`, поэтому левые края строк текста не расходятся.
    fn transform(self, anchor: Pos2) -> TSTransform {
        let offset = anchor - self.center;
        let moved = self.center + vec2(offset.x * self.axes.x, offset.y * self.axes.y);
        TSTransform::new(moved.to_vec2() - anchor.to_vec2() * self.scale, self.scale)
    }
}

/// Где раскладывать содержимое и как его сдвигать. Прежний вид нажатия раскладывает по сжатой плашке без
/// масштаба, новый по плашке в покое и уменьшает нарисованное.
pub(in crate::ui) fn press_layout(theme: &Theme, rest: Rect, shown: Rect) -> (Rect, PressShift) {
    if theme.classic_press() { (shown, PressShift::new(rest, rest)) } else { (rest, PressShift::new(rest, shown)) }
}

/// Рисует то, что делает `paint`, и затем масштабирует нарисованные им фигуры (см. модуль). Область отсечения не
/// трогаем: строка у края прокрутки обрезается там же, где соседи. Кнопки внутри `paint` сохраняют свои области
/// нажатия: меняется только картинка. Не вызывать, если `paint` резервирует слоты (`glide_begin`) и заполняет их
/// позже: заполненное после выхода масштабировано не будет.
pub(in crate::ui) fn press_content<R>(ui: &mut Ui, shift: PressShift, paint: impl FnOnce(&mut Ui) -> R) -> R {
    if shift.is_rest() {
        return paint(ui);
    }
    let layer = ui.layer_id();
    let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx().0);
    let out = paint(ui);
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        for i in start..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(i), |clipped| {
                // Значки нарисованы крупнее и уменьшаются после тесселяции: границы берём там, где их видно.
                let bounds = clipped.transform_after_tessellation.mul_rect(clipped.shape.visual_bounding_rect());
                if bounds.is_finite() {
                    // Фигура сначала тесселируется на своём месте в покое и только потом сдвигается: пиксельное
                    // округление текста и скруглений не меняется от кадра к кадру, и ступенек нет.
                    let transform = shift.transform(bounds.left_center());
                    clipped.transform_after_tessellation = transform * clipped.transform_after_tessellation;
                }
            });
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn content_scales_around_the_center_with_the_plate() {
        let rest = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 50.0));
        let shown = Rect::from_center_size(rest.center(), rest.size() * 0.9);
        let shift = PressShift::new(rest, shown);
        assert!((shift.transform(rest.center()) * rest.center() - rest.center()).length() < 1e-3);
        let left = rest.left_center();
        assert!((shift.transform(left) * left - shown.left_center()).length() < 1e-3);
    }

    #[test]
    fn rest_state_is_left_alone() {
        let rest = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 50.0));
        assert!(PressShift::new(rest, rest).is_rest());
    }
}
