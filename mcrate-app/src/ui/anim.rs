//! Общая математика анимаций: кубическая кривая Безье (CSS `cubic-bezier`) и физическая пружина.
//! Здесь только вычисления, без рисования; экраны и виджеты берут отсюда кривые и шаг пружины.

/// Токен пружины M3: жёсткость и коэффициент затухания (1.0: без отскока), масса 1.
#[derive(Clone, Copy)]
pub(super) struct SpringToken {
    pub(super) stiffness: f32,
    pub(super) ratio: f32,
}

/// M3 Expressive, default spatial: перемещение и размер, мягко, с едва заметным отскоком.
pub(super) const DEFAULT_SPATIAL: SpringToken = SpringToken { stiffness: 380.0, ratio: 0.8 };

/// Шаг интегрирования `spring_to`, с.
const TOKEN_STEP: f32 = 1.0 / 240.0;

/// Один кадр пружины по токену: новое положение и скорость после `dt` секунд.
fn token_step((mut value, mut velocity): (f32, f32), target: f32, token: SpringToken, dt: f32) -> (f32, f32) {
    let frame = dt.clamp(0.0, 0.1);
    let steps = (frame / TOKEN_STEP).ceil().max(1.0);
    let step = frame / steps;
    let damping = 2.0 * token.ratio * token.stiffness.sqrt();
    for _ in 0..steps as u32 {
        velocity += (-token.stiffness * (value - target) - damping * velocity) * step;
        value += velocity * step;
    }
    (value, velocity)
}

/// Значение, которое пружиной идёт к `target`; в первый кадр и при «уменьшении движения» (`still`) сразу на месте.
/// `rest`: ближе этого (в единицах значения) пружина считается остановившейся.
pub(super) fn spring_to(ctx: &egui::Context, id: egui::Id, target: f32, (token, rest, still): (SpringToken, f32, bool)) -> f32 {
    let dt = ctx.input(|input| input.stable_dt);
    let previous = ctx.data_mut(|data| data.get_temp::<(f32, f32)>(id)).filter(|_| !still);
    let mut state = previous.map_or((target, 0.0), |state| token_step(state, target, token, dt));
    if (state.0 - target).abs() < rest && state.1.abs() < rest * 10.0 {
        state = (target, 0.0);
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|data| data.insert_temp(id, state));
    state.0
}

/// Кривые Material (cubic-bezier x1, y1, x2, y2).
pub(super) const STANDARD: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
pub(super) const STANDARD_ACCELERATE: [f32; 4] = [0.3, 0.0, 1.0, 1.0];
pub(super) const EMPHASIZED_DECELERATE: [f32; 4] = [0.05, 0.7, 0.1, 1.0];
/// Кубическая кривая Безье с концами (0,0) и (1,1): по времени `x` ищем параметр бисекцией,
/// возвращаем `y` (он может выходить за 1: «пружина»). Вне 0..1 `x` обрезается до краёв.
pub(super) fn cubic_bezier([x1, y1, x2, y2]: [f32; 4], x: f32) -> f32 {
    fn bez(t: f32, a: f32, b: f32) -> f32 {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    }
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(mid, x1, x2) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez((lo + hi) / 2.0, y1, y2)
}

/// Параметры физической пружины, как в HTML-демо: F = -k * (x - target) - c * velocity.
const SPRING_STIFFNESS: f32 = 500.0;
const SPRING_DAMPING: f32 = 34.0;
/// Ближе этого к цели (и медленнее этого) пружина считается остановившейся.
const SPRING_EPSILON: f32 = 0.05;

/// Самый длинный шаг интегрирования, секунды. При этих жёсткости и затухании расчёт расходится на шагах
/// длиннее примерно 0,044 с, поэтому долгий кадр делится на части. Кадры от 60 в секунду считаются одним шагом.
const SPRING_MAX_STEP: f32 = 1.0 / 60.0;
/// Больше этого времени за один кадр не просчитываем (окно «спало»): за четверть секунды пружина уже почти на месте.
const SPRING_MAX_FRAME: f32 = 0.25;

/// Один кадр пружины; `true`, пока она ещё движется. Скорость намеренно не обнуляется при смене цели:
/// быстрые перемещения разворачивают текущий импульс, а не начинают анимацию заново.
pub(super) fn spring_step(value: &mut f32, velocity: &mut f32, target: f32, dt: f32) -> bool {
    if dt > 0.0 {
        let frame = dt.min(SPRING_MAX_FRAME);
        // Допуск 0.001: из-за округления ровно 1/60 не должна делиться на два шага.
        let steps = (frame / SPRING_MAX_STEP - 0.001).ceil().max(1.0);
        let step = frame / steps;
        for _ in 0..steps as u32 {
            let force = -SPRING_STIFFNESS * (*value - target) - SPRING_DAMPING * *velocity;
            *velocity += force * step;
            *value += *velocity * step;
        }
    }

    if (*value - target).abs() < SPRING_EPSILON && (*velocity).abs() < SPRING_EPSILON {
        *value = target;
        *velocity = 0.0;
        false
    } else {
        true
    }
}

/// Сколько длится раскрытие всплывающего меню, секунды. После этого значение ровно 1.
pub(super) const OPEN_DURATION: f32 = 0.5;
/// Частота (рад/с) и затухание пружины раскрытия. Затухание ниже 1: размер чуть (около 5 %) перелетает цель и оседает,
/// как в записи эталона (меню на кадрах 4-9 сначала раздувается больше нужного).
const OPEN_OMEGA: f32 = 20.0;
const OPEN_ZETA: f32 = 0.7;

/// Положение пружины раскрытия через `t` секунд после открытия: 0 в начале, около 1.05 в пике, 1 в конце.
/// Это решение уравнения затухающего осциллятора в явном виде, поэтому не зависит от частоты кадров.
pub(super) fn open_spring(t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= OPEN_DURATION {
        return 1.0;
    }
    let damped = OPEN_OMEGA * (1.0 - OPEN_ZETA * OPEN_ZETA).sqrt();
    let decay = (-OPEN_ZETA * OPEN_OMEGA * t).exp();
    1.0 - decay * ((damped * t).cos() + OPEN_ZETA * OPEN_OMEGA / damped * (damped * t).sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_and_end_cleanly() {
        for curve in [STANDARD, STANDARD_ACCELERATE, EMPHASIZED_DECELERATE] {
            assert!(cubic_bezier(curve, 0.0).abs() < 1e-3);
            assert!((cubic_bezier(curve, 1.0) - 1.0).abs() < 1e-3);
            let mut prev = 0.0;
            for i in 0..=100 {
                let y = cubic_bezier(curve, i as f32 / 100.0);
                assert!(y + 1e-4 >= prev, "кривая не должна идти назад");
                prev = y;
            }
        }
    }

    #[test]
    fn spring_overshoots_and_settles() {
        let (mut value, mut velocity, target) = (0.0_f32, 0.0_f32, 100.0_f32);
        let mut overshot = false;
        let mut settled = false;

        for _ in 0..600 {
            let moving = spring_step(&mut value, &mut velocity, target, 1.0 / 60.0);
            assert!(value.is_finite() && velocity.is_finite());
            overshot |= value > target;
            if !moving {
                settled = true;
                break;
            }
        }

        assert!(overshot, "пружина должна слегка перелететь за цель");
        assert!(settled, "пружина должна остановиться у цели");
        assert_eq!(value, target);
        assert_eq!(velocity, 0.0);
    }

    #[test]
    fn spring_stays_stable_on_long_frames() {
        for dt in [1.0 / 30.0, 0.05, 0.064, 0.1, 0.5, 5.0] {
            let (mut value, mut velocity, target) = (0.0_f32, 0.0_f32, 100.0_f32);
            let mut moving = true;
            for _ in 0..600 {
                moving = spring_step(&mut value, &mut velocity, target, dt);
                assert!((-1.0..=130.0).contains(&value), "кадр {dt} с: пружина улетела в {value}");
                if !moving {
                    break;
                }
            }
            assert!(!moving, "кадр {dt} с: пружина должна остановиться");
            assert_eq!(value, target);
        }
    }

    /// Новая цель не сбрасывает скорость. Целимся ровно в текущее положение: если бы скорость
    /// обнулилась, сила была бы нулевой и после шага скорость осталась бы 0, а с сохранённой
    /// инерцией она положительна (затухание лишь частично гасит её).
    #[test]
    fn retargeting_keeps_existing_velocity() {
        let (mut value, mut velocity) = (0.0_f32, 0.0_f32);
        for _ in 0..5 {
            spring_step(&mut value, &mut velocity, 100.0, 1.0 / 60.0);
        }
        assert!(velocity > 0.0);

        let target = value;
        spring_step(&mut value, &mut velocity, target, 1.0 / 60.0);
        assert!(velocity > 0.0, "новая цель не должна сбрасывать инерцию");
    }

    #[test]
    fn open_spring_overshoots_a_little_and_lands_on_one() {
        assert_eq!(open_spring(0.0), 0.0);
        assert_eq!(open_spring(OPEN_DURATION), 1.0);
        let peak = (0..=100).map(|i| open_spring(OPEN_DURATION * i as f32 / 100.0)).fold(0.0_f32, f32::max);
        assert!((1.01..1.08).contains(&peak), "перелёт должен быть небольшим, а он {peak}");
        assert!((open_spring(OPEN_DURATION - 0.001) - 1.0).abs() < 0.01, "к концу пружина уже на месте");
    }
}
