//! Значок кнопки синхронизации: готовый глиф из набора темы (`Icon::Sync`), который крутится во время сверки.
//!
//! Каждый оборот идёт по кривой ease-in-out. Когда синхронизация кончилась, значок доворачивает до целого оборота и
//! встаёт в исходное положение. Угол считается только от времени: страницы Liquid Glass рисуются дважды за кадр.

use std::f32::consts::TAU;

use egui::{Id, Rect, Ui};

use crate::icons::{self, Icon};
use crate::theme::Theme;
use crate::ui::anim::{STANDARD, cubic_bezier};

/// Один оборот значка, с.
const LAP_SECS: f64 = 1.1;
/// Размер глифа, px. У глифа есть поля внутри квадрата, поэтому видимый рисунок меньше; 32 уравнивает его
/// с кругом соседней кнопки загрузки.
const GLYPH_SIZE: f32 = 32.0;

/// Вращение значка. Хранится в памяти `egui` по `id` кнопки.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Spin {
    /// Когда началось вращение (секунды `InputState::time`).
    started: f64,
    /// Когда кончилась синхронизация; `None`, пока идёт.
    stopped: Option<f64>,
    /// Когда значок рисовали в последний раз.
    seen: f64,
}

impl Spin {
    /// Угол от 0 до `TAU` на момент `now`. `None`: вращение закончилось, значок стоит в покое.
    fn angle(self, now: f64) -> Option<f32> {
        let end = self.stopped.map(|stopped| self.started + ((stopped - self.started) / LAP_SECS).ceil().max(1.0) * LAP_SECS);
        if end.is_some_and(|end| now >= end) {
            return None;
        }
        Some(cubic_bezier(STANDARD, ((now - self.started) / LAP_SECS).fract() as f32) * TAU)
    }

    /// Состояние на этот кадр по прошлому состоянию и тому, идёт ли синхронизация.
    fn next(stored: Option<Self>, syncing: bool, now: f64) -> Option<Self> {
        // Значок давно не рисовали (уходили с экрана): старое вращение доигрывать незачем.
        let alive = stored.filter(|spin| now - spin.seen < LAP_SECS && spin.angle(now).is_some());
        match (alive, syncing) {
            // Новая сверка во время доворота продолжает тот же оборот, без скачка.
            (Some(spin), true) => Some(Self { stopped: None, seen: now, ..spin }),
            (None, true) => Some(Self { started: now, stopped: None, seen: now }),
            (Some(spin), false) => Some(Self { stopped: spin.stopped.or(Some(now)), seen: now, ..spin }),
            (None, false) => None,
        }
    }
}

/// Рисует значок по центру `rect`. `id` должен не меняться при прокрутке. `syncing`: идёт ли сверка сейчас.
pub(crate) fn paint_sync_button(ui: &Ui, theme: &Theme, (rect, id): (Rect, Id), syncing: bool) {
    let angle = if theme.settings.reduce_motion { 0.0 } else { spin_angle(ui, id.with("sync_spin"), syncing) };
    // Крутим в сторону стрелок глифа: у Fluent они смотрят по часовой, у Material Symbols против.
    let direction = if theme.glass_active() { 1.0 } else { -1.0 };
    icons::paint_rotated(theme, ui.painter(), Icon::Sync, rect.center(), (GLYPH_SIZE, angle * direction), theme.palette.on_surface);
}

/// Обновляет состояние вращения и возвращает угол. Просит следующий кадр, только пока значок движется.
fn spin_angle(ui: &Ui, id: Id, syncing: bool) -> f32 {
    let now = ui.input(|i| i.time);
    let stored = ui.ctx().data(|data| data.get_temp::<Option<Spin>>(id)).flatten();
    let next = Spin::next(stored, syncing, now);
    if next != stored {
        ui.ctx().data_mut(|data| data.insert_temp(id, next));
    }
    let Some(angle) = next.and_then(|spin| spin.angle(now)) else {
        return 0.0;
    };
    ui.ctx().request_repaint();
    angle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spin_finishes_the_lap_after_sync_ends() {
        let running = Spin::next(None, true, 10.0);
        let stopped = Spin::next(running, false, 10.0 + 0.3 * LAP_SECS).unwrap();
        assert!(stopped.angle(10.0 + 0.9 * LAP_SECS).is_some());
        assert!(stopped.angle(10.0 + LAP_SECS).is_none());
    }

    #[test]
    fn restart_during_the_last_lap_keeps_the_phase() {
        let running = Spin::next(None, true, 10.0);
        let stopped = Spin::next(running, false, 10.2);
        assert_eq!(Spin::next(stopped, true, 10.4).unwrap().started, 10.0);
    }

    #[test]
    fn lap_starts_slowly_and_runs_fast_in_the_middle() {
        let spin = Spin::next(None, true, 0.0).unwrap();
        let at = |part: f64| spin.angle(part * LAP_SECS).unwrap();
        assert!(at(0.1) - at(0.0) < at(0.55) - at(0.45));
    }
}
