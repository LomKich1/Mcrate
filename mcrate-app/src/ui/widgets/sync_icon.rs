//! Кнопка синхронизации под обложкой коллекции: две скруглённые стрелки по кругу, который не замыкается.
//!
//! Нарисована в том же стиле, что кнопка массовой загрузки (`download_icon`): тот же размер значка, радиус и толщина
//! линии, без подложки. В покое стоит неподвижно. Вращается только пока идёт настоящая синхронизация, а когда она
//! кончилась, доворачивает до целого оборота и останавливается ровно в исходном положении: без рывка назад.

use std::f32::consts::{PI, TAU};

use egui::{Pos2, Rect, Stroke, Ui, vec2};

use super::download_icon::{ARROW_HEAD, BUTTON_ICON_SIZE, BUTTON_RING_RADIUS, paint_polyline_with_caps};
use crate::theme::Theme;

/// Один оборот значка, с.
const LAP_SECS: f64 = 1.1;
/// Дуга каждой из двух стрелок в радианах (140°): между концами остаются просветы по 40°, круг не замкнут.
const ARC_SWEEP: f32 = TAU * 140.0 / 360.0;
/// Угол начала первой дуги в покое, радианы: просветы стоят по диагонали, как у привычного значка обновления.
const ARC_START: f32 = PI * 0.65;
/// На сколько отрезков делим дугу: она должна быть гладкой.
const ARC_SEGMENTS: usize = 28;
/// Раскрытие «усов» наконечника относительно касательной, радианы (45°).
const HEAD_SPREAD: f32 = PI / 4.0;

/// Вращение значка. Хранится в памяти `egui` по `id` кнопки. Только время начала и конца, без накопления по кадрам:
/// страницы Liquid Glass рисуются дважды за кадр, и сдвиг угла «на кадр» удвоил бы скорость.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Spin {
    /// Когда началась синхронизация (секунды `InputState::time`).
    started: f64,
    /// Когда она кончилась; `None`, пока идёт.
    stopped: Option<f64>,
}

impl Spin {
    /// Угол поворота в радианах на момент `now`. `None`: вращение закончилось, значок стоит в покое.
    fn angle(self, now: f64) -> Option<f32> {
        let end = self.stopped.map(|stopped| self.started + ((stopped - self.started) / LAP_SECS).ceil().max(1.0) * LAP_SECS);
        if end.is_some_and(|end| now >= end) {
            return None;
        }
        Some(((now - self.started) / LAP_SECS).fract() as f32 * TAU)
    }
}

/// Рисует значок синхронизации в `rect`. `syncing`: идёт ли синхронизация сейчас.
pub(crate) fn paint_sync_button(ui: &Ui, theme: &Theme, rect: Rect, syncing: bool) {
    let id = ui.id().with(rect.min.x.to_bits()).with(rect.min.y.to_bits()).with("sync_spin");
    let now = ui.input(|i| i.time);
    let turn = if theme.settings.reduce_motion { 0.0 } else { spin_angle(ui, id, syncing, now) };
    let size = BUTTON_ICON_SIZE;
    let stroke = Stroke::new((size * 0.085).max(1.5), theme.palette.on_surface);
    for points in sync_arrows(rect.center(), size, turn) {
        paint_polyline_with_caps(ui, &points.arc, stroke);
        paint_polyline_with_caps(ui, &points.head, stroke);
    }
}

/// Обновляет состояние вращения и возвращает текущий угол. Просит следующий кадр, только пока значок движется.
fn spin_angle(ui: &Ui, id: egui::Id, syncing: bool, now: f64) -> f32 {
    let stored = ui.ctx().data(|data| data.get_temp::<Option<Spin>>(id)).flatten();
    let next = match (stored, syncing) {
        (None, true) => Some(Spin { started: now, stopped: None }),
        (Some(spin), true) if spin.stopped.is_some() => Some(Spin { started: now, stopped: None }), // новая синхронизация
        (Some(spin), false) if spin.stopped.is_none() => Some(Spin { stopped: Some(now), ..spin }),
        (state, _) => state,
    };
    if next != stored {
        ui.ctx().data_mut(|data| data.insert_temp(id, next));
    }
    let Some(angle) = next.and_then(|spin| spin.angle(now)) else {
        if next.is_some() {
            ui.ctx().data_mut(|data| data.insert_temp(id, Option::<Spin>::None));
        }
        return 0.0;
    };
    ui.ctx().request_repaint();
    angle
}

/// Одна стрелка значка: дуга и наконечник.
struct Arrow {
    arc: Vec<Pos2>,
    head: [Pos2; 3],
}

/// Две стрелки напротив друг друга по кругу радиуса `BUTTON_RING_RADIUS`; `turn` поворачивает обе по часовой стрелке.
fn sync_arrows(center: Pos2, size: f32, turn: f32) -> [Arrow; 2] {
    [0.0, PI].map(|offset| {
        let start = ARC_START + offset + turn;
        let at = |angle: f32| center + vec2(angle.cos(), angle.sin()) * (size * BUTTON_RING_RADIUS);
        let arc = (0..=ARC_SEGMENTS).map(|i| at(start + ARC_SWEEP * i as f32 / ARC_SEGMENTS as f32)).collect();
        // Ось y смотрит вниз, поэтому растущий угол идёт по часовой стрелке; касательная в конце дуги это (-sin, cos).
        let end = start + ARC_SWEEP;
        let tip = at(end);
        let tangent = vec2(-end.sin(), end.cos());
        let wing = |spread: f32| tip - rotate(tangent, spread) * (size * ARROW_HEAD);
        Arrow { arc, head: [wing(HEAD_SPREAD), tip, wing(-HEAD_SPREAD)] }
    })
}

/// Поворот вектора на `angle` радиан.
fn rotate(v: egui::Vec2, angle: f32) -> egui::Vec2 {
    let (s, c) = angle.sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    const CENTER: Pos2 = pos2(24.0, 24.0);
    const SIZE: f32 = 30.0;

    #[test]
    fn arcs_lie_on_the_button_circle_and_leave_gaps() {
        let [a, b] = sync_arrows(CENTER, SIZE, 0.4);
        for p in a.arc.iter().chain(&b.arc) {
            assert!((p.distance(CENTER) - BUTTON_RING_RADIUS * SIZE).abs() < 0.01);
        }
        // Круг не замкнут: конец одной дуги не доходит до начала другой.
        assert!(a.arc[a.arc.len() - 1].distance(b.arc[0]) > 1.0);
        assert!(b.arc[b.arc.len() - 1].distance(a.arc[0]) > 1.0);
    }

    #[test]
    fn spin_runs_while_syncing_and_finishes_the_lap() {
        let running = Spin { started: 10.0, stopped: None };
        assert!(running.angle(500.0).is_some());
        // Остановили на 0,3 оборота: вращение доходит до целого оборота и только потом кончается.
        let stopped = Spin { started: 10.0, stopped: Some(10.0 + 0.3 * LAP_SECS) };
        assert!(stopped.angle(10.0 + 0.9 * LAP_SECS).is_some());
        assert!(stopped.angle(10.0 + LAP_SECS).is_none());
    }

    #[test]
    fn instant_sync_still_makes_one_visible_lap() {
        let spin = Spin { started: 5.0, stopped: Some(5.0) };
        assert!(spin.angle(5.0 + LAP_SECS * 0.5).is_some());
    }
}
