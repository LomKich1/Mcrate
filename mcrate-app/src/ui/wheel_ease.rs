//! Плавная прокрутка колесом мыши так, как её делает Chromium (на нём построен и десктопный Spotify: CEF).
//!
//! Алгоритм перенесён из `cc/animation/scroll_offset_animation_curve.cc` (Chromium, BSD):
//! - один щелчок колеса сдвигает цель на `NOTCH_PX` (100 пт);
//! - к цели страница идёт по кривой `cubic-bezier(0.42, 0, 0.58, 1)` (ease-in-out: плавный старт и плавное торможение);
//! - длительность зависит от расстояния до цели: 200 мс для коротких (до 120 пт) и 100 мс для длинных (от 480 пт),
//!   между ними линейно. Так медленная прокрутка остаётся плавной, а быстрое вращение колеса не «тянется»;
//! - если щелчок пришёл во время движения, цель сдвигается, а новый отрезок стартует с текущей позиции и с той же
//!   скоростью, что была (`retarget`). Поэтому серия щелчков сливается в одно движение без рывков и остановок.
//!
//! Модуль не знает про egui-виджеты: только числа и время (в секундах), поэтому он проверяется тестами.

use egui::MouseWheelUnit;

/// Сколько точек (пт) даёт один щелчок колеса. В Chromium на Windows это 100 при системной настройке «3 строки».
pub(crate) const NOTCH_PX: f32 = 100.0;

/// Chromium задаёт длительности в «кадрах по 1/60 с»; делитель переводит их в секунды.
const DURATION_DIVISOR: f64 = 60.0;
/// Расстояние (пт), до которого длительность максимальна, и от которого начинает убывать.
const RAMP_START_PX: f64 = 120.0;
/// Расстояние (пт), от которого длительность минимальна.
const RAMP_END_PX: f64 = 480.0;
/// Минимальная и максимальная длительность в «кадрах по 1/60 с» (то есть 100 и 200 мс).
const MIN_UNITS: f64 = 6.0;
const MAX_UNITS: f64 = 12.0;
/// Меньше этого (пт или секунд) считаем, что цель достигнута.
const EPSILON: f64 = 0.01;
/// Потолок начальной скорости новой кривой: защита от вырожденных значений.
const VELOCITY_LIMIT: f64 = 1000.0;
/// Запас в оценке времени до цели на текущей скорости (учитывает замедление в конце кривой).
const BOUND_FUDGE: f64 = 2.5;
/// Опорные точки стандартной кривой ease-in-out по X; по Y вторая точка всегда 1.
const X1: f64 = 0.42;
const X2: f64 = 0.58;

/// Длительность отрезка движения на `delta` пт, секунды (чем дальше цель, тем короче: быстрые «пролёты» резче).
fn segment_duration(delta: f64) -> f64 {
    let slope = (MIN_UNITS - MAX_UNITS) / (RAMP_END_PX - RAMP_START_PX);
    let offset = MAX_UNITS - RAMP_START_PX * slope;
    (offset + delta.abs() * slope).clamp(MIN_UNITS, MAX_UNITS) / DURATION_DIVISOR
}

/// Кубическая кривая Безье `(X1, y1, X2, 1)`: время (0..1) в долю пути (0..1).
/// `y1 = скорость * X1` даёт начальную скорость `скорость` (0 — обычный ease-in-out).
#[derive(Clone, Copy, Debug)]
struct Bezier {
    ax: f64,
    bx: f64,
    cx: f64,
    ay: f64,
    by: f64,
    cy: f64,
}

impl Bezier {
    fn with_initial_velocity(velocity: f64) -> Self {
        let y1 = velocity.clamp(-VELOCITY_LIMIT, VELOCITY_LIMIT) * X1;
        let (cx, cy) = (3.0 * X1, 3.0 * y1);
        let (bx, by) = (3.0 * (X2 - X1) - cx, 3.0 * (1.0 - y1) - cy);
        Self { ax: 1.0 - cx - bx, bx, cx, ay: 1.0 - cy - by, by, cy }
    }

    fn sample_x(&self, t: f64) -> f64 {
        ((self.ax * t + self.bx) * t + self.cx) * t
    }

    fn sample_y(&self, t: f64) -> f64 {
        ((self.ay * t + self.by) * t + self.cy) * t
    }

    fn derivative_x(&self, t: f64) -> f64 {
        (3.0 * self.ax * t + 2.0 * self.bx) * t + self.cx
    }

    fn derivative_y(&self, t: f64) -> f64 {
        (3.0 * self.ay * t + 2.0 * self.by) * t + self.cy
    }

    /// Параметр кривой `t`, при котором её X равен `x` (метод Ньютона, при неудаче деление пополам).
    fn solve_x(&self, x: f64) -> f64 {
        let mut t = x;
        for _ in 0..8 {
            let error = self.sample_x(t) - x;
            if error.abs() < 1e-7 {
                return t;
            }
            let slope = self.derivative_x(t);
            if slope.abs() < 1e-6 {
                break;
            }
            t -= error / slope;
        }
        let (mut low, mut high) = (0.0, 1.0);
        t = x.clamp(0.0, 1.0);
        for _ in 0..40 {
            let value = self.sample_x(t);
            if (value - x).abs() < 1e-7 {
                break;
            }
            if x > value {
                low = t;
            } else {
                high = t;
            }
            t = (low + high) / 2.0;
        }
        t
    }

    /// Доля пути в момент `x` (0..1).
    fn value(&self, x: f64) -> f64 {
        self.sample_y(self.solve_x(x))
    }

    /// Скорость кривой (доля пути на долю времени) в момент `x`.
    fn velocity(&self, x: f64) -> f64 {
        let t = self.solve_x(x);
        self.derivative_y(t) / self.derivative_x(t)
    }
}

/// Оценка, за сколько секунд страница дойдёт до новой цели на нынешней скорости (с запасом на торможение).
/// `INFINITY`: оценки нет (стоим, или новая цель позади). Нужна, чтобы маленький сдвиг цели при высокой скорости
/// не давал «резинового» заезда за цель.
fn velocity_bound(old_delta: f64, old_velocity: f64, old_duration: f64, new_delta: f64) -> f64 {
    if new_delta.abs() < EPSILON {
        return 0.0;
    }
    if old_delta.abs() < EPSILON || old_velocity.abs() < EPSILON {
        return f64::INFINITY;
    }
    let true_velocity = old_velocity * old_delta / old_duration;
    let bound = new_delta / true_velocity * BOUND_FUDGE;
    if bound < 0.0 { f64::INFINITY } else { bound }
}

/// Одно движение прокрутки колесом: от `initial` к `target`. Время `now` везде в секундах (`egui::InputState::time`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct WheelEase {
    initial: f64,
    target: f64,
    /// Когда начался нынешний отрезок (первый щелчок или последний перенос цели).
    last_retarget: f64,
    /// Когда нынешний отрезок заканчивается.
    end: f64,
    curve: Bezier,
}

impl WheelEase {
    /// Новое движение из `from` к `to`, начатое в момент `now`.
    pub(crate) fn start(now: f64, from: f64, to: f64) -> Self {
        Self {
            initial: from,
            target: to,
            last_retarget: now,
            end: now + segment_duration(to - from),
            curve: Bezier::with_initial_velocity(0.0),
        }
    }

    /// Куда движение придёт в конце.
    pub(crate) fn target(&self) -> f64 {
        self.target
    }

    /// Закончено ли движение: с этого момента `value` всегда равно `target`.
    pub(crate) fn is_done(&self, now: f64) -> bool {
        now >= self.end
    }

    /// Смещение в момент `now`.
    pub(crate) fn value(&self, now: f64) -> f64 {
        let duration = self.end - self.last_retarget;
        if duration <= 0.0 || now >= self.end {
            return self.target;
        }
        if now <= self.last_retarget {
            return self.initial;
        }
        let progress = self.curve.value((now - self.last_retarget) / duration);
        self.initial + (self.target - self.initial) * progress
    }

    /// Сдвигает цель в `new_target` посреди движения. Новый отрезок начинается с текущей позиции и со скоростью,
    /// с которой страница ехала в этот момент, поэтому серия щелчков не рвёт движение.
    pub(crate) fn retarget(&mut self, now: f64, new_target: f64) {
        if (self.target - new_target).abs() < EPSILON {
            self.target = new_target;
            return;
        }
        let now = now.max(self.last_retarget);
        let current = self.value(now);
        let old_delta = self.target - self.initial;
        let new_delta = new_target - current;
        let old_duration = self.end - self.last_retarget;

        // Прошлый отрезок уже закончен или нулевой длины: просто начинаем новый с места.
        if old_duration <= 0.0 || now >= self.end {
            *self = Self::start(now, current, new_target);
            return;
        }
        let old_velocity = self.curve.velocity((now - self.last_retarget) / old_duration);
        let new_duration = segment_duration(new_delta).min(velocity_bound(old_delta, old_velocity, old_duration, new_delta));
        if new_duration < EPSILON {
            // Уже у новой цели (или очень близко): останавливаемся там.
            self.target = new_target;
            self.end = now;
            return;
        }
        // Скорость кривой считается в «доле пути за долю времени»: пересчитываем её под новые расстояние и время,
        // чтобы в пикселях в секунду она осталась прежней.
        let new_velocity = old_velocity * (new_duration / old_duration) * (old_delta / new_delta);
        self.initial = current;
        self.target = new_target;
        self.last_retarget = now;
        self.end = now + new_duration;
        self.curve = Bezier::with_initial_velocity(new_velocity);
    }
}

/// Что принесло колесо за кадр, в пт. Знак: положительное смещает содержимое вниз (прокрутка вверх).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct WheelInput {
    /// Целые щелчки обычного колеса: идут через `WheelEase`.
    pub notch: f32,
    /// Дробные шаги (тачпад, колесо с плавным вращением) и пиксельные дельты: двигают страницу сразу, 1:1.
    /// Они и так приходят мелкими частыми шагами, анимация только добавила бы запаздывание (так и в Chromium).
    pub precise: f32,
}

impl WheelInput {
    /// Добавляет одно событие колеса. `page` — высота страницы для единицы «страница».
    pub(crate) fn add(&mut self, unit: MouseWheelUnit, dy: f32, page: f32) {
        match unit {
            // Колесо Windows отдаёт целые «строки» (120/120 = 1.0). Дробное значение значит «точное» вращение.
            MouseWheelUnit::Line if (dy.abs() - dy.abs().round()).abs() < 0.01 && dy.abs() >= 0.99 => self.notch += dy * NOTCH_PX,
            MouseWheelUnit::Line => self.precise += dy * NOTCH_PX,
            MouseWheelUnit::Page => self.notch += dy * page,
            MouseWheelUnit::Point => self.precise += dy,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 60.0;

    #[test]
    fn duration_matches_chromium_ramp() {
        assert!((segment_duration(10.0) - 0.2).abs() < 1e-9);
        assert!((segment_duration(100.0) - 0.2).abs() < 1e-9);
        assert!((segment_duration(300.0) - 0.15).abs() < 1e-9); // середина спуска: 9/60
        assert!((segment_duration(480.0) - 0.1).abs() < 1e-9);
        assert!((segment_duration(5000.0) - 0.1).abs() < 1e-9);
        assert!((segment_duration(-100.0) - segment_duration(100.0)).abs() < 1e-12, "знак расстояния не важен");
    }

    #[test]
    fn standard_curve_is_symmetric_ease_in_out() {
        let curve = Bezier::with_initial_velocity(0.0);
        assert!(curve.value(0.0).abs() < 1e-6);
        assert!((curve.value(1.0) - 1.0).abs() < 1e-6);
        assert!((curve.value(0.5) - 0.5).abs() < 1e-6);
        // Плавный старт: в начале путь меньше, чем у линейного движения, в конце больше.
        assert!(curve.value(0.1) < 0.1);
        assert!(curve.value(0.9) > 0.9);
        assert!(curve.velocity(0.0).abs() < 1e-6, "ease-in-out стартует с нулевой скоростью");
    }

    #[test]
    fn single_notch_glides_from_start_to_target_without_overshoot() {
        let ease = WheelEase::start(10.0, 500.0, 600.0);
        assert_eq!(ease.value(10.0), 500.0);
        assert_eq!(ease.value(9.0), 500.0);
        let mut previous = 500.0;
        let mut now = 10.0;
        while !ease.is_done(now) {
            let value = ease.value(now);
            assert!(value >= previous - 1e-9 && value <= 600.0 + 1e-9, "движение монотонно и не заезжает за цель");
            previous = value;
            now += FRAME / 4.0;
        }
        assert_eq!(ease.value(now), 600.0);
        assert!((now - 10.2).abs() < FRAME, "100 пт идут около 200 мс");
    }

    #[test]
    fn retarget_keeps_position_and_speed() {
        let mut ease = WheelEase::start(0.0, 0.0, 100.0);
        let t = 0.1;
        let h = 1e-5;
        let before = ease.value(t);
        let speed_before = (ease.value(t) - ease.value(t - h)) / h;
        ease.retarget(t, 200.0);
        let after = ease.value(t);
        let speed_after = (ease.value(t + h) - ease.value(t)) / h;
        assert!((before - after).abs() < 1e-6, "позиция не прыгает");
        assert!((speed_before - speed_after).abs() / speed_before < 0.02, "скорость не рвётся: {speed_before} против {speed_after}");
        assert_eq!(ease.target(), 200.0);
    }

    #[test]
    fn stacked_notches_merge_into_one_motion_that_reaches_the_final_target() {
        let mut ease = WheelEase::start(0.0, 0.0, 100.0);
        let mut target = 100.0;
        let mut now = 0.0;
        let mut previous = 0.0;
        // Три щелчка подряд с интервалом 50 мс, как при быстром вращении.
        for _ in 0..3 {
            now += 0.05;
            let value = ease.value(now);
            assert!(value >= previous - 1e-6, "движение не откатывается назад при новом щелчке");
            previous = value;
            target += 100.0;
            ease.retarget(now, target);
        }
        while !ease.is_done(now) {
            now += FRAME / 4.0;
            let value = ease.value(now);
            assert!(value >= previous - 1e-3, "серия щелчков едет без откатов");
            previous = value;
        }
        assert_eq!(ease.value(now), 400.0);
    }

    #[test]
    fn reversing_direction_turns_around_and_reaches_new_target() {
        let mut ease = WheelEase::start(0.0, 0.0, 100.0);
        ease.retarget(0.1, -50.0);
        assert_eq!(ease.target(), -50.0);
        let end = ease.value(5.0);
        assert_eq!(end, -50.0);
    }

    #[test]
    fn retarget_to_same_target_changes_nothing() {
        let mut ease = WheelEase::start(0.0, 0.0, 100.0);
        let before = ease.value(0.1);
        ease.retarget(0.1, 100.0);
        assert_eq!(ease.value(0.1), before);
    }

    #[test]
    fn retarget_after_finish_starts_fresh_from_current_position() {
        let mut ease = WheelEase::start(0.0, 0.0, 100.0);
        ease.retarget(1.0, 250.0);
        assert_eq!(ease.value(1.0), 100.0);
        assert_eq!(ease.value(5.0), 250.0);
    }

    #[test]
    fn whole_line_deltas_are_notches_and_fractions_are_precise() {
        let mut input = WheelInput::default();
        input.add(MouseWheelUnit::Line, 1.0, 800.0);
        input.add(MouseWheelUnit::Line, -2.0, 800.0);
        assert_eq!(input, WheelInput { notch: -NOTCH_PX, precise: 0.0 });

        let mut input = WheelInput::default();
        input.add(MouseWheelUnit::Line, 0.25, 800.0);
        input.add(MouseWheelUnit::Point, 7.0, 800.0);
        assert_eq!(input, WheelInput { notch: 0.0, precise: 0.25 * NOTCH_PX + 7.0 });

        let mut input = WheelInput::default();
        input.add(MouseWheelUnit::Page, 1.0, 800.0);
        assert_eq!(input.notch, 800.0);
    }
}
