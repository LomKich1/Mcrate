//! «Вдавливание» при нажатии: один вид для всех элементов приложения (такой же, как в ScheduleApp, M3 Expressive).
//!
//! Элемент уменьшается целиком вокруг центра: крупный (строка, карточка) до `WIDE_SCALE`, мелкий (кнопка-значок,
//! аватар) сильнее, до `COMPACT_SCALE`. Движением управляет пружина: вжимается быстро, а после отпускания
//! возвращается с лёгким отскоком. Даже очень быстрый щелчок сначала доходит до вжатого состояния.
//! Содержимое строк при нажатии уменьшается вместе с плашкой: `press_content.rs`.

use egui::{Id, Rect, Response, Ui, Vec2};

/// Масштаб крупного элемента при полном нажатии.
const WIDE_SCALE: f32 = 0.98;
/// Масштаб мелкого элемента: вжатие мягкое (8 %), чтобы кнопки не «проваливались».
const COMPACT_SCALE: f32 = 0.92;
/// Элемент, обе стороны которого не больше этой, считается мелким, px.
const COMPACT_MAX_SIDE: f32 = 64.0;
/// Жёсткость и коэффициент затухания пружины (1.0: без отскока) при вжатии.
const PRESS_SPRING: (f32, f32) = (1400.0, 0.9);
/// То же при возврате: мягче и с заметным отскоком.
const RELEASE_SPRING: (f32, f32) = (700.0, 0.55);
/// С такого прогресса вжатие считается завершённым и быстрый щелчок можно отпускать.
const PRESS_REACHED: f32 = 0.99;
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
        if self.value >= PRESS_REACHED {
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
fn pressed_scale(side: f32) -> f32 {
    if side <= COMPACT_MAX_SIDE { COMPACT_SCALE } else { WIDE_SCALE }
}

/// Нажатие любого элемента: прямоугольник, уменьшенный вокруг центра. Клик по-прежнему ловится по
/// исходному `rect`, поэтому края не дрожат под курсором.
pub(in crate::ui) fn press_rect(ui: &Ui, id: Id, resp: &Response, rect: Rect) -> Rect {
    let scale = 1.0 - (1.0 - pressed_scale(rect.size().max_elem())) * progress(ui, id, resp);
    Rect::from_center_size(rect.center(), Vec2::new(rect.width() * scale, rect.height() * scale))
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
pub(in crate::ui) fn press_progress(scale: f32, side: f32) -> f32 {
    ((1.0 - scale) / (1.0 - pressed_scale(side))).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    #[test]
    fn small_elements_shrink_more_than_wide_ones() {
        assert_eq!(pressed_scale(40.0), COMPACT_SCALE);
        assert_eq!(pressed_scale(700.0), WIDE_SCALE);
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
        assert!(lowest < -0.05, "отскок должен быть виден: {lowest}");
        assert!(!moving && spring.value == 0.0);
    }

    #[test]
    fn progress_runs_from_zero_to_one() {
        assert_eq!(press_progress(1.0, 40.0), 0.0);
        assert!((press_progress(COMPACT_SCALE, 40.0) - 1.0).abs() < 1e-5);
        assert_eq!(press_progress(1.02, 40.0), 0.0, "отскок не считается нажатием");
    }
}
