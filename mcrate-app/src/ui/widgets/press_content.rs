//! Содержимое элемента при нажатии уменьшается вместе с плашкой (`press::press_rect`).
//!
//! Всё, что нарисовано внутри (текст, обложка, значки), масштабируется вокруг центра элемента той же долей, что и
//! плашка, будто это одна картинка. Масштабируются готовые фигуры, поэтому шрифт заново не растеризуется и не дрожит.
//!
//! Анимацию здесь не считаем: масштаб берётся из `press_rect`, и плашка с содержимым двигаются строго синхронно.

use egui::emath::TSTransform;
use egui::{Pos2, Rect, Ui, layers::ShapeIdx};

/// Отличие масштаба от единицы меньше этого не видно глазом.
const SCALE_VISIBLE: f32 = 0.001;

/// Как сжата плашка элемента: центр и масштаб относительно покоя (1.0 в покое).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct PressShift {
    center: Pos2,
    scale: f32,
}

impl PressShift {
    /// По двум прямоугольникам: `rest` в покое и `shown` (результат `press_rect`) сейчас.
    pub(in crate::ui) fn new(rest: Rect, shown: Rect) -> Self {
        let scale = (shown.width() / rest.width().max(1.0)).min(shown.height() / rest.height().max(1.0));
        Self { center: rest.center(), scale }
    }

    /// Элемент в покое (отскок выше 1.0 покоем не считается: его тоже надо нарисовать).
    fn is_rest(self) -> bool {
        (self.scale - 1.0).abs() < SCALE_VISIBLE
    }

    /// Масштабирование вокруг центра элемента.
    fn transform(self) -> TSTransform {
        TSTransform::new(self.center.to_vec2() * (1.0 - self.scale), self.scale)
    }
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
    let transform = shift.transform();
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
    use egui::{pos2, vec2};

    #[test]
    fn content_scales_around_the_center_with_the_plate() {
        let rest = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 50.0));
        let shown = Rect::from_center_size(rest.center(), rest.size() * 0.9);
        let transform = PressShift::new(rest, shown).transform();
        assert!((transform * rest.center() - rest.center()).length() < 1e-3);
        assert!((transform * rest.min - shown.min).length() < 1e-3);
    }

    #[test]
    fn rest_state_is_left_alone() {
        let rest = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 50.0));
        assert!(PressShift::new(rest, rest).is_rest());
    }
}
