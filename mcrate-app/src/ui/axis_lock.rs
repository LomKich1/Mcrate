//! Блокировка оси над горизонтальными каруселями: пока листают вбок, страница не едет вверх-вниз, и наоборот.
//!
//! Карусели каждый кадр сообщают свои области, а разбор ввода в начале следующего кадра (до прокручиваемых
//! областей) решает, какая ось у жеста. Зажатое колесо проверяется в `autoscroll.rs`, обычное здесь.

use egui::{Context, Event, Id, Pos2, Rect, Vec2};

/// Через сколько секунд без событий колеса жест считается законченным. Дольше хвоста сглаживания egui.
const GESTURE_END_SECS: f64 = 0.25;

#[derive(Clone, Default)]
struct Areas {
    pass: u64,
    rects: Vec<Rect>,
}

/// Идущий жест колеса над каруселью.
#[derive(Clone, Copy)]
struct Gesture {
    sideways: bool,
    last: f64,
}

fn areas_id() -> Id {
    Id::unique("axis_lock_areas")
}

/// Карусель сообщает свою область (раз за кадр).
pub(crate) fn register(ctx: &Context, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let areas: &mut Areas = d.get_temp_mut_or_default(areas_id());
        if areas.pass != pass {
            (areas.pass, areas.rects) = (pass, Vec::new());
        }
        areas.rects.push(rect);
    });
}

/// Лежит ли точка над каруселью прошлого кадра.
pub(crate) fn over_carousel(ctx: &Context, pos: Pos2) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Areas>(areas_id())).is_some_and(|a| a.pass + 1 >= pass && a.rects.iter().any(|r| r.contains(pos)))
}

/// Горизонтальный ли жест: решает первое движение.
fn is_sideways(delta: Vec2) -> bool {
    delta.x.abs() > delta.y.abs()
}

/// Убирает у колеса и тачпада лишнюю ось, пока курсор над каруселью. Звать до отрисовки прокручиваемых областей.
pub(crate) fn filter_wheel(ctx: &Context) {
    let (pointer, now, first) = ctx.input(|i| {
        let first = i.events.iter().find_map(|e| match e {
            // Shift+колесо egui сам переводит в горизонталь.
            Event::MouseWheel { delta, modifiers, .. } if !modifiers.any() && *delta != Vec2::ZERO => Some(*delta),
            _ => None,
        });
        (i.pointer.latest_pos(), i.time, first)
    });
    let id = Id::unique("axis_lock_gesture");
    let running = ctx.data(|d| d.get_temp::<Gesture>(id)).filter(|g| now - g.last < GESTURE_END_SECS);
    let gesture = match (running, first) {
        (Some(g), Some(_)) => Some(Gesture { last: now, ..g }),
        (None, Some(delta)) if pointer.is_some_and(|p| over_carousel(ctx, p)) => Some(Gesture { sideways: is_sideways(delta), last: now }),
        (running, _) => running,
    };
    let Some(gesture) = gesture else { return };
    ctx.data_mut(|d| d.insert_temp(id, gesture));
    let drop = |v: &mut Vec2| {
        if gesture.sideways { v.y = 0.0 } else { v.x = 0.0 }
    };
    ctx.input_mut(|i| {
        drop(&mut i.smooth_scroll_delta);
        for event in &mut i.events {
            if let Event::MouseWheel { delta, modifiers, .. } = event
                && !modifiers.any()
            {
                drop(delta);
            }
        }
    });
}
