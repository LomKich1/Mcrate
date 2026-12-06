//! Смещение содержимого элемента при нажатии: то же, что делает с плашкой `press::press_rect`.
//!
//! Плашка при нажатии теряет по каждой оси `PRESS_DEPTH` px, то есть каждый её край уходит внутрь на полглубины.
//! Содержимое (текст, обложка, значки) должно уйти внутрь так же, иначе оно «не доезжает» до плашки или уезжает
//! дальше неё. Поэтому здесь нет масштаба: каждая нарисованная фигура сдвигается к центру элемента пропорционально
//! своему расстоянию от него (у самого края ровно на столько, на сколько сдвинулся край плашки), а её размер не
//! меняется. Так сделаны и пункты списков (`nav_list`: текст идёт от сжатого края), поэтому нажатие везде одинаково.
//!
//! Анимацию (мягкая кривая без перелёта) здесь не считаем: смещение берётся из `press_rect`, который уже анимирует плашку,
//! и потому плашка и содержимое двигаются строго синхронно.

use egui::emath::TSTransform;
use egui::{Pos2, Rect, Ui, Vec2, layers::ShapeIdx, vec2};

/// Доля размера ближе к единице этого значения не стоит пересчитывать: глазом сдвиг не виден.
const SHIFT_VISIBLE: f32 = 0.999;

/// Как сжата плашка элемента: центр и доля её ширины и высоты относительно покоя (1.0 в покое).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct PressShift {
    center: Pos2,
    kx: f32,
    ky: f32,
}

impl PressShift {
    /// Сдвиг по двум прямоугольникам: `rest` в покое и `shown` (результат `press_rect`) сейчас.
    pub(in crate::ui) fn new(rest: Rect, shown: Rect) -> Self {
        Self {
            center: rest.center(),
            kx: shown.width() / rest.width().max(1.0),
            ky: shown.height() / rest.height().max(1.0),
        }
    }

    /// Элемент не нажат (или нажат так слабо, что сдвиг не виден).
    fn is_rest(self) -> bool {
        self.kx >= SHIFT_VISIBLE && self.ky >= SHIFT_VISIBLE
    }

    /// На сколько сдвинуть фигуру, стоящую в точке `at`: к центру элемента, по каждой оси со своей долей.
    fn delta(self, at: Pos2) -> Vec2 {
        vec2((at.x - self.center.x) * (self.kx - 1.0), (at.y - self.center.y) * (self.ky - 1.0))
    }
}

/// Рисует то, что делает `paint`, и затем сдвигает каждую нарисованную им фигуру к центру элемента (см. модуль).
/// Размер фигур и область отсечения не трогаем: строка у края прокрутки обрезается там же, где соседи. Кнопки внутри
/// `paint` сохраняют свои области нажатия: двигается только картинка. Не вызывать, если `paint` резервирует слоты
/// (`glide_begin`) и заполняет их позже: заполненное после выхода сдвинуто не будет.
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
                let at = clipped.shape.visual_bounding_rect().center();
                // Пустая фигура (`Shape::Noop`) центра не имеет: двигать нечего.
                if at.x.is_finite() && at.y.is_finite() {
                    clipped.shape.transform(TSTransform::from_translation(shift.delta(at)));
                }
            });
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::widgets::press::PRESS_DEPTH;
    use egui::pos2;

    fn row() -> (Rect, Rect) {
        let rest = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 56.0));
        let shown = Rect::from_center_size(rest.center(), vec2(700.0 - PRESS_DEPTH, 56.0 - PRESS_DEPTH));
        (rest, shown)
    }

    #[test]
    fn content_at_the_edge_moves_as_far_as_the_plate_edge() {
        let (rest, shown) = row();
        let shift = PressShift::new(rest, shown);
        let d = shift.delta(pos2(rest.left(), rest.center().y));
        assert!((d.x - (shown.left() - rest.left())).abs() < 1e-4, "левый край: {d:?}");
        let d = shift.delta(pos2(rest.center().x, rest.top()));
        assert!((d.y - (shown.top() - rest.top())).abs() < 1e-4, "верхний край: {d:?}");
    }

    #[test]
    fn content_in_the_middle_stays_and_far_content_does_not_fly_away() {
        let (rest, shown) = row();
        let shift = PressShift::new(rest, shown);
        assert_eq!(shift.delta(rest.center()), Vec2::ZERO);
        // Раньше равномерный масштаб по короткой стороне уводил край длинной строки на десятки px.
        assert!(shift.delta(pos2(rest.left(), rest.center().y)).length() <= PRESS_DEPTH, "не дальше глубины");
    }

    #[test]
    fn rest_state_does_not_shift() {
        let (rest, _) = row();
        assert!(PressShift::new(rest, rest).is_rest());
    }
}
