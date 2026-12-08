//! Общая математика анимаций: кубическая кривая Безье (CSS `cubic-bezier`) и физическая пружина.
//! Здесь только вычисления, без рисования; экраны и виджеты берут отсюда кривые и шаг пружины.

/// Кривые Material (cubic-bezier x1, y1, x2, y2).
pub(super) const STANDARD: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
pub(super) const STANDARD_ACCELERATE: [f32; 4] = [0.3, 0.0, 1.0, 1.0];
pub(super) const EMPHASIZED_DECELERATE: [f32; 4] = [0.05, 0.7, 0.1, 1.0];
/// Кривая вдавливания: мягко стартует и мягко останавливается, без перелёта. Прежняя (`cubic-bezier(.3, 1.6, .5, 1)`) за
/// первые 18 мс проходила почти половину глубины, перелетала за 1 на 11 %, а при отпускании, идя по времени назад,
/// сперва вдавливала элемент ещё глубже; это и ощущалось резким.
pub(super) const PRESS: [f32; 4] = [0.25, 0.0, 0.15, 1.0];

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

    /// Вдавливание идёт без перелёта: иначе при отпускании (кривая читается по времени назад) элемент сперва уходил бы глубже.
    #[test]
    fn press_curve_never_overshoots_and_lands_on_one() {
        let mut prev = 0.0;
        for i in 0..=100 {
            let y = cubic_bezier(PRESS, i as f32 / 100.0);
            assert!((0.0..=1.0 + 1e-4).contains(&y) && y + 1e-4 >= prev, "кривая нажатия идёт ровно от 0 к 1, шаг {i}: {y}");
            prev = y;
        }
        assert_eq!(cubic_bezier(PRESS, 1.0), 1.0);
        // Старт мягкий: за первую десятую времени проходит не больше 10 % глубины.
        assert!(cubic_bezier(PRESS, 0.1) < 0.1);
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
