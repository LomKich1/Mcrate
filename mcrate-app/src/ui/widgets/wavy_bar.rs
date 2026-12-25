//! Прогрессбар мини-плеера в Material 3 Expressive: пройденная часть идёт волной, дальше ровная дорожка.
//!
//! Волна бежит от палочки к началу трека с постоянной скоростью: длина трека на неё не влияет. Она плавно
//! выравнивается на паузе, при перетаскивании и к концу трека. Размеры и скорость сняты с видео.

use super::slider::{SliderPaint, paint_m3_handle, smooth_rect};
use crate::theme::Theme;
use egui::{Color32, Id, Painter, Rect, Shape, Stroke, Ui, pos2};
use std::f64::consts::TAU;
use std::time::Duration;

/// Толщина пройденной части и дорожки, px.
const THICKNESS: f32 = 4.0;
/// Наибольшее отклонение середины линии от оси, px.
const AMPLITUDE: f32 = 3.0;
/// Длина одной волны, px.
const WAVELENGTH: f32 = 40.0;
/// Скорость бега волны, px/с.
const SPEED: f64 = 23.7;
/// Просвет между краем палочки и концом линии с обеих сторон, px.
pub(super) const GAP: f32 = 2.5;
/// Высота палочки, px.
const HANDLE_H: f32 = 18.0;
/// Доля трека в конце, на которой волна сходит на нет.
const END_FADE: f32 = 0.1;
/// Постоянная времени выравнивания и разгона волны, с: за треть секунды проходит около 95 % пути.
const FLATTEN_TAU: f32 = 0.1;
/// Шаг точек ломаной волны, px.
const POINT_STEP: f32 = 1.5;
/// Ближе этого к цели размах считается установившимся.
const SETTLED: f32 = 0.002;
/// Пауза между кадрами, пока волна бежит.
const FRAME: Duration = Duration::from_millis(16);

/// Размах волны к концу трека: 1 почти весь трек, на последних `END_FADE` плавно спадает до 0.
fn end_fade(frac: f32) -> f32 {
    let t = ((1.0 - frac) / END_FADE).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Насколько волна «включена» (0..1): идёт к цели по экспоненте, поэтому смена цели на полпути не даёт скачка.
/// `still` («меньше движения»): переключается сразу.
fn strength(ui: &Ui, id: Id, target: f32, still: bool) -> f32 {
    let stored = ui.ctx().data(|data| data.get_temp::<f32>(id));
    let mut value = stored.unwrap_or(target);
    let dt = ui.input(|input| input.stable_dt).min(0.05);
    value += (target - value) * (1.0 - (-dt / FLATTEN_TAU).exp());
    if still || (target - value).abs() < SETTLED {
        value = target;
    } else {
        ui.ctx().request_repaint();
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, value));
    value
}

/// Пройденная часть от `from` до `to` (видимые края) с круглыми концами. `phase`: сдвиг волны в радианах.
fn paint_wave(painter: &Painter, (from, to, cy): (f32, f32, f32), (amplitude, phase): (f32, f32), color: Color32) {
    let radius = THICKNESS * 0.5;
    let (start, end) = (from + radius, to - radius);
    if end < start {
        return;
    }
    let count = ((end - start) / POINT_STEP).ceil().max(1.0) as usize;
    let points: Vec<_> = (0..=count)
        .map(|i| {
            let x = start + (end - start) * i as f32 / count as f32;
            let angle = (x - from) / WAVELENGTH * std::f32::consts::TAU + phase;
            pos2(x, cy + amplitude * angle.sin())
        })
        .collect();
    // У линий egui нет круглых концов: ставим кружки.
    for cap in [points[0], points[count]] {
        painter.circle_filled(cap, radius, color);
    }
    painter.add(Shape::line(points, Stroke::new(THICKNESS, color)));
}

/// Рисует прогрессбар. `playing`: звук сейчас идёт.
pub(super) fn paint(ui: &Ui, theme: &Theme, s: SliderPaint<'_>, playing: bool) {
    let SliderPaint { resp, left, right, cy, x, track_bg, fg, .. } = s;
    let still = theme.settings.reduce_motion;
    let waving = playing && !resp.is_pointer_button_down_on();
    let on = strength(ui, resp.id.with("wave"), if waving { 1.0 } else { 0.0 }, still);
    let amplitude = AMPLITUDE * on * end_fade((x - left) / (right - left).max(1.0));
    // Фаза растёт со временем, поэтому гребни бегут влево, от палочки к началу.
    let phase = if still { 0.0 } else { (ui.input(|input| input.time) * SPEED / f64::from(WAVELENGTH)).fract() * TAU };
    if !still && playing && amplitude > 0.0 {
        ui.ctx().request_repaint_after(FRAME);
    }

    // Палочка при нажатии сужается, а просветы считаются от её краёв, поэтому сначала она.
    let half_handle = paint_m3_handle(ui, theme, resp, (pos2(x, cy), HANDLE_H), fg) * 0.5;
    paint_wave(ui.painter(), (left, x - half_handle - GAP, cy), (amplitude, phase as f32), fg);
    let rest = x + half_handle + GAP;
    if rest < right {
        let track = Rect::from_min_max(pos2(rest, cy - THICKNESS * 0.5), pos2(right, cy + THICKNESS * 0.5));
        ui.painter().add(smooth_rect(track, THICKNESS * 0.5, track_bg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_is_full_until_the_end_and_flat_at_the_end() {
        assert_eq!(end_fade(0.0), 1.0);
        assert_eq!(end_fade(1.0 - END_FADE), 1.0);
        assert_eq!(end_fade(1.0), 0.0);
        assert!(end_fade(0.96) > end_fade(0.98));
    }
}
