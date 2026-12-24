//! «Вдавливание» при нажатии: один вид для всех элементов приложения (такой же, как в ScheduleApp, M3 Expressive).
//!
//! Элемент уменьшается вокруг центра: крупный (строка, карточка) до `WIDE_SCALE`, но каждый край уходит не дальше
//! `PRESS_INSET_MAX` px во всех темах, поэтому от ширины окна сдвиг краёв не зависит. Мелкий (кнопка-значок, аватар) сжимается сильнее,
//! до `COMPACT_SCALE`. У Liquid Glass крупные сжимаются слабее (`Theme::classic_press`). Движением управляет пружина: вжимается быстро, а после отпускания
//! возвращается с лёгким отскоком. Даже очень быстрый щелчок сначала доходит до вжатого состояния.
//! Содержимое строк при нажатии уменьшается вместе с плашкой: `press_content.rs`.

use crate::theme::{Theme, classic_press_id};
use egui::{Id, Rect, Response, Ui, Vec2};

/// Масштаб крупного элемента при полном нажатии (и его содержимого).
const WIDE_SCALE: f32 = 0.96;
/// Дальше этого край крупного элемента внутрь не уходит, px.
const PRESS_INSET_MAX: f32 = 4.0;
/// Масштаб крупного элемента в прежнем виде нажатия.
const CLASSIC_WIDE_SCALE: f32 = 0.98;
/// Масштаб мелкого элемента: вжатие мягкое (8 %), чтобы кнопки не «проваливались».
const COMPACT_SCALE: f32 = 0.92;
/// Элемент, обе стороны которого не больше этой, считается мелким, px.
const COMPACT_MAX_SIDE: f32 = 64.0;
/// Жёсткость и коэффициент затухания пружины (1.0: без отскока). M3 Expressive fast spatial: на ней списки меняют
/// форму под нажатием. Быстрый ход, заметный перелёт и возврат. Без отскока, как у кнопок: (1600.0, 1.0).
const PRESS_SPRING: (f32, f32) = (800.0, 0.6);
/// То же при отпускании.
const RELEASE_SPRING: (f32, f32) = (800.0, 0.6);
/// Вжатие закончено, и быстрый щелчок можно отпускать: прогресс не меньше этого и пружина почти стоит.
/// Как в ScheduleApp (`PressSquish.kt`), где отпускание ждёт конца анимации вжатия.
const PRESS_REACHED: f32 = 0.99;
const PRESS_SETTLED_VELOCITY: f32 = 0.2;
/// Самый длинный шаг расчёта пружины, с: на более длинных она теряет точность.
const SPRING_STEP: f32 = 1.0 / 240.0;
/// Больше этого за кадр не просчитываем (окно «спало»), с.
const MAX_FRAME: f32 = 1.0 / 20.0;
/// Ближе этого к цели (по положению и по скорости) пружина остановилась.
const REST_VALUE: f32 = 0.001;
const REST_VELOCITY: f32 = 0.02;

/// Состояние пружины одного элемента между кадрами.
#[derive(Clone, Copy, Default)]
struct Spring {
    /// 0 покой, 1 вжато; при отскоке уходит чуть ниже нуля.
    value: f32,
    velocity: f32,
    /// Щелчок уже был, а вжатие ещё не дошло до конца.
    pending: bool,
    /// Время кадра последнего шага: второй вызов в том же кадре пружину не двигает.
    time: f64,
}

impl Spring {
    /// Один кадр длиной `dt`. `down`: кнопка мыши держит элемент, `clicked`: по нему щёлкнули в этом кадре.
    /// Возвращает `true`, пока пружина движется.
    fn advance(&mut self, (down, clicked): (bool, bool), dt: f32) -> bool {
        self.pending |= down || clicked;
        let target = if down || self.pending { 1.0 } else { 0.0 };
        let (stiffness, ratio) = if target > 0.0 { PRESS_SPRING } else { RELEASE_SPRING };
        let damping = 2.0 * ratio * stiffness.sqrt();
        let frame = dt.clamp(0.0, MAX_FRAME);
        let steps = (frame / SPRING_STEP).ceil().max(1.0);
        for _ in 0..steps as u32 {
            let step = frame / steps;
            self.velocity += (-stiffness * (self.value - target) - damping * self.velocity) * step;
            self.value += self.velocity * step;
        }
        if self.value >= PRESS_REACHED && self.velocity.abs() < PRESS_SETTLED_VELOCITY {
            self.pending = false;
        }
        let rest = !self.pending && (self.value - target).abs() < REST_VALUE && self.velocity.abs() < REST_VELOCITY;
        if rest {
            (self.value, self.velocity) = (target, 0.0);
        }
        !rest
    }
}

/// Насколько элемент `id` сейчас вжат (0..1, при отскоке чуть меньше нуля).
fn progress(ui: &Ui, id: Id, resp: &Response) -> f32 {
    let key = id.with("press");
    let input = (resp.is_pointer_button_down_on(), resp.clicked());
    let stored = ui.ctx().data(|data| data.get_temp::<Spring>(key));
    if stored.is_none() && input == (false, false) {
        return 0.0; // в покое ничего не храним
    }
    let (now, dt) = ui.input(|i| (i.time, i.stable_dt));
    if let Some(spring) = stored.filter(|spring| spring.time == now) {
        return spring.value;
    }
    let mut spring = stored.unwrap_or_default();
    spring.time = now;
    let moving = spring.advance(input, dt);
    if moving {
        ui.ctx().request_repaint();
    }
    if !moving && spring.value == 0.0 {
        ui.ctx().data_mut(|data| data.remove_temp::<Spring>(key));
    } else {
        ui.ctx().data_mut(|data| data.insert_temp(key, spring));
    }
    spring.value
}

/// Масштаб полного нажатия для элемента с наибольшей стороной `side`.
fn pressed_scale(side: f32, classic: bool) -> f32 {
    match (side <= COMPACT_MAX_SIDE, classic) {
        (true, _) => COMPACT_SCALE,
        (false, true) => CLASSIC_WIDE_SCALE,
        (false, false) => WIDE_SCALE,
    }
}

/// Прямоугольник `rect`, вжатый на долю `amount` (0 покой, 1 полное нажатие, при отскоке чуть меньше нуля).
fn shrunk(rect: Rect, amount: f32, classic: bool) -> Rect {
    let side = rect.size().max_elem();
    let relative = (1.0 - pressed_scale(side, classic)) * 0.5;
    let limit = if side <= COMPACT_MAX_SIDE { f32::INFINITY } else { PRESS_INSET_MAX };
    let inset = |length: f32| (length * relative).min(limit) * amount;
    rect.shrink2(Vec2::new(inset(rect.width()), inset(rect.height())))
}

/// Нажатие любого элемента: прямоугольник, уменьшенный вокруг центра. Клик по-прежнему ловится по
/// исходному `rect`, поэтому края не дрожат под курсором.
pub(in crate::ui) fn press_rect(ui: &Ui, id: Id, resp: &Response, rect: Rect) -> Rect {
    let classic = ui.ctx().data(|data| data.get_temp::<bool>(classic_press_id())).unwrap_or(false);
    shrunk(rect, progress(ui, id, resp), classic)
}

/// Нажатие кнопки: сжатый прямоугольник и общий масштаб содержимого (1.0 в покое). Масштабом умножают всё, что
/// рисуется внутри: размер значка и текста, отступы, радиусы. Иначе подложка уменьшится, а содержимое нет.
pub(in crate::ui) fn press_button(ui: &Ui, id: Id, resp: &Response, rect: Rect) -> (Rect, f32) {
    let shown = press_rect(ui, id, resp, rect);
    (shown, press_scale(rect, shown))
}

/// Во сколько раз сжат `shown` относительно `rect`.
pub(in crate::ui) fn press_scale(rect: Rect, shown: Rect) -> f32 {
    (shown.width() / rect.width().max(1.0)).min(shown.height() / rect.height().max(1.0))
}

/// Насколько элемент с наибольшей стороной `side` вдавлен (0..1) при масштабе `scale`: для теней, формы углов и
/// слоёв состояния, которые должны нарастать вместе с нажатием.
pub(in crate::ui) fn press_progress(theme: &Theme, scale: f32, side: f32) -> f32 {
    ((1.0 - scale) / (1.0 - pressed_scale(side, theme.classic_press()))).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    #[test]
    fn small_elements_shrink_more_than_wide_ones() {
        assert_eq!(pressed_scale(40.0, false), COMPACT_SCALE);
        assert_eq!(pressed_scale(700.0, false), WIDE_SCALE);
        assert_eq!(pressed_scale(700.0, true), CLASSIC_WIDE_SCALE);
    }

    #[test]
    fn wide_rows_press_in_by_the_same_pixels_at_any_width() {
        for (width, classic) in [500.0_f32, 900.0, 2400.0].into_iter().flat_map(|w| [(w, false), (w, true)]) {
            let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 72.0));
            let shown = shrunk(rect, 1.0, classic);
            assert!((shown.left() - PRESS_INSET_MAX).abs() < 1e-3, "ширина {width}");
            let scale = pressed_scale(width, classic);
            assert!((press_scale(rect, shown) - scale).abs() < 1e-4, "содержимое от ширины не зависит");
        }
    }
    #[test]
    fn quick_click_still_reaches_the_pressed_state() {
        let mut spring = Spring::default();
        spring.advance((false, true), FRAME);
        let peak = (0..60).map(|_| {
            spring.advance((false, false), FRAME);
            spring.value
        });
        assert!(peak.fold(0.0_f32, f32::max) >= PRESS_REACHED);
    }

    #[test]
    fn release_bounces_and_comes_to_rest() {
        let mut spring = Spring { value: 1.0, ..Spring::default() };
        let mut lowest = 0.0_f32;
        let mut moving = true;
        for _ in 0..120 {
            moving = spring.advance((false, false), FRAME);
            lowest = lowest.min(spring.value);
        }
        assert!(lowest < -0.005, "лёгкий отскок есть: {lowest}");
        assert!(!moving && spring.value == 0.0);
    }

    #[test]
    fn progress_runs_from_zero_to_one() {
        let theme = Theme::new(&crate::settings::GraphicsSettings::default());
        assert_eq!(press_progress(&theme, 1.0, 40.0), 0.0);
        assert!((press_progress(&theme, COMPACT_SCALE, 40.0) - 1.0).abs() < 1e-5);
        assert_eq!(press_progress(&theme, 1.02, 40.0), 0.0, "отскок не считается нажатием");
    }
}
