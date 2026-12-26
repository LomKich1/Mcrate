//! Анимированный синхронный текст: общий для экрана «Сейчас играет» и правой панели.
//!
//! Строки разложены в «неактивном» размере, текущая
//! увеличивается вокруг своего центра и стоит на месте `anchor`, спетые гаснут, следующие тускнеют.
//! Набирается каждая строка крупным шрифтом один раз и уменьшается масштабированием: так размер
//! меняется плавно, а переносы строк не скачут.

use std::sync::Arc;

use egui::emath::TSTransform;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, FontId, Galley, Id, Rect, Shape, Ui, pos2, vec2};
use mcrate_lyrics::TimedLyricLine;

use super::anim::cubic_bezier;
use crate::fonts;
use crate::theme::Theme;

/// Длительность прокрутки к следующей строке, с.
const SCROLL_SECS: f32 = 0.73;
/// Кривая прокрутки (контрольные точки Безье).
const SCROLL_CURVE: [f32; 4] = [0.44, 0.25, 0.25, 0.93];
/// Постоянная времени смены размера и яркости, с: за 0,11 с проходит 95% пути.
const HIGHLIGHT_TAU: f32 = 0.037;
/// Размер текущей строки на экране «Сейчас играет» и её отступ сверху.
const MAIN_FONT_SIZE: f32 = 17.0;
const MAIN_ANCHOR: f32 = 40.0;
/// Следующие строки одинакового размера в обеих областях.
const INACTIVE_FONT_SIZE: f32 = 15.0;
/// Шаг между фразами без переносов.
const LINE_PITCH: f32 = 38.0;
/// Яркость от текущей строки до самых дальних.
const ALPHA_BY_DISTANCE: [f32; 6] = [1.0, 0.46, 0.31, 0.20, 0.11, 0.07];
/// Ширина переноса активной строки в долях ширины области.
const WRAP_RATIO: f32 = 0.9;
/// Скачок на большее число строк (перемотка) показывается без прокрутки.
const MAX_ANIMATED_STEP: isize = 3;
/// Если текст не рисовали дольше этого, прошлое положение устарело, с.
const STALE_SECS: f64 = 0.5;

/// Что и где рисовать.
pub(super) struct LyricsScroll<'a> {
    /// Свой для каждого места и трека.
    pub(super) id: Id,
    pub(super) lines: &'a [TimedLyricLine],
    pub(super) position_ms: u64,
    /// Размер шрифта активной строки.
    pub(super) font_size: f32,
    /// Отступ верха текущей фразы от верха области.
    pub(super) anchor: f32,
}

impl<'a> LyricsScroll<'a> {
    /// Синхронный текст для экрана «Сейчас играет».
    pub(super) fn main(id: Id, lines: &'a [TimedLyricLine], position_ms: u64) -> Self {
        Self { id, lines, position_ms, font_size: MAIN_FONT_SIZE, anchor: MAIN_ANCHOR }
    }
}

/// Состояние прокрутки между кадрами.
#[derive(Debug, Clone, Copy)]
struct Motion {
    /// Номер текущей строки; -1 до первой метки.
    current: isize,
    previous: isize,
    since: f64,
    from: f32,
    seen: f64,
}

impl Motion {
    fn resting(active: isize, now: f64) -> Self {
        Self { current: active, previous: active, since: f64::NEG_INFINITY, from: 0.0, seen: now }
    }

    /// Смещение прокрутки; `tops`: верх каждой фразы.
    fn scroll(&self, tops: &[f32], now: f64) -> f32 {
        let target = tops.get(self.current.max(0) as usize).copied().unwrap_or(0.0);
        let t = ((now - self.since) as f32 / SCROLL_SECS).clamp(0.0, 1.0);
        if t >= 1.0 {
            return target;
        }
        self.from + (target - self.from) * cubic_bezier(SCROLL_CURVE, t)
    }

    fn advance(&mut self, active: isize, tops: &[f32], now: f64, animate: bool) {
        let stale = now - self.seen > STALE_SECS;
        if !animate || stale || (active - self.current).abs() > MAX_ANIMATED_STEP {
            *self = Self::resting(active, now);
        } else if active != self.current {
            // Новая прокрутка начинается там, где застала старую.
            self.from = self.scroll(tops, now);
            self.previous = self.current;
            self.current = active;
            self.since = now;
        }
        self.seen = now;
    }

    /// Яркость и масштаб строки с плавным переходом от прошлого положения.
    fn style(&self, index: isize, now: f64, inactive_scale: f32) -> (f32, f32) {
        let mix = 1.0 - (-((now - self.since) as f32) / HIGHLIGHT_TAU).exp();
        let (old_alpha, old_scale) = line_style(index - self.previous, inactive_scale);
        let (alpha, scale) = line_style(index - self.current, inactive_scale);
        (old_alpha + (alpha - old_alpha) * mix, old_scale + (scale - old_scale) * mix)
    }

    fn moving(&self, now: f64) -> bool {
        now - self.since < f64::from(SCROLL_SECS)
    }
}

/// Яркость и масштаб строки на расстоянии `distance` от текущей.
fn line_style(distance: isize, inactive_scale: f32) -> (f32, f32) {
    match distance {
        ..0 => (0.0, inactive_scale),
        0 => (ALPHA_BY_DISTANCE[0], 1.0),
        _ => (ALPHA_BY_DISTANCE[(distance as usize).min(ALPHA_BY_DISTANCE.len() - 1)], inactive_scale),
    }
}

fn layout_line(ui: &Ui, text: &str, size: f32, width: f32) -> Arc<Galley> {
    let format = TextFormat::simple(FontId::new(size, fonts::bold()), Color32::PLACEHOLDER);
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap.max_width = width;
    job.halign = Align::Center;
    ui.painter().layout_job(job)
}

/// Верх каждой фразы в неактивной раскладке.
fn line_tops(heights: impl Iterator<Item = f32>, row: f32, inactive_scale: f32) -> Vec<f32> {
    heights
        .scan(0.0, |top, height| {
            let current = *top;
            *top += LINE_PITCH + (height - row).max(0.0) * inactive_scale;
            Some(current)
        })
        .collect()
}

/// Рисует текст в `rect`, обрезая по его краям.
pub(super) fn lyrics_scroll(ui: &mut Ui, theme: &Theme, rect: Rect, view: LyricsScroll<'_>) {
    let width = rect.width() * WRAP_RATIO;
    let galleys: Vec<_> = view.lines.iter().map(|l| layout_line(ui, &l.text, view.font_size, width)).collect();
    let row = layout_line(ui, "A", view.font_size, width).size().y;
    let inactive_scale = INACTIVE_FONT_SIZE / view.font_size;
    let tops = line_tops(galleys.iter().map(|g| g.size().y), row, inactive_scale);
    let started = view.lines.partition_point(|l| l.timestamp_ms <= view.position_ms);
    let active = started as isize - 1;
    let now = ui.input(|i| i.time);
    let mut motion = ui.ctx().data_mut(|d| d.get_temp::<Motion>(view.id)).unwrap_or_else(|| Motion::resting(active, now));
    motion.advance(active, &tops, now, !theme.settings.reduce_motion);
    ui.ctx().data_mut(|d| d.insert_temp(view.id, motion));

    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let origin = rect.top() + view.anchor - motion.scroll(&tops, now);
    for (index, (galley, top)) in galleys.into_iter().zip(&tops).enumerate() {
        let (alpha, scale) = motion.style(index as isize, now, inactive_scale);
        let size = galley.size();
        let center = vec2(rect.center().x, origin + top + size.y * inactive_scale / 2.0);
        let half = size.y * scale / 2.0;
        if alpha < 0.005 || center.y + half < rect.top() || center.y - half > rect.bottom() {
            continue;
        }
        let color = theme.palette.on_surface.gamma_multiply(alpha);
        let mut shape = Shape::galley(pos2(0.0, 0.0), galley, color);
        shape.transform(TSTransform::new(center - vec2(0.0, half), scale));
        painter.add(shape);
    }
    if motion.moving(now) {
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOPS: [f32; 6] = [0.0, 100.0, 200.0, 300.0, 400.0, 500.0];

    #[test]
    fn scroll_runs_from_old_line_to_new() {
        let mut motion = Motion::resting(0, 1.0);
        motion.advance(1, &TOPS, 1.1, true);
        assert!(motion.scroll(&TOPS, 1.1).abs() < 0.1);
        assert!(motion.moving(1.5));
        assert_eq!(motion.scroll(&TOPS, 2.0), 100.0);
    }

    #[test]
    fn seek_jumps_without_animation() {
        let mut motion = Motion::resting(0, 1.0);
        motion.advance(5, &TOPS, 1.1, true);
        assert_eq!(motion.scroll(&TOPS, 1.1), 500.0);
    }

    #[test]
    fn line_tops_keep_compact_pitch_and_allow_for_wrapping() {
        for (row, scale) in [(20.0, 15.0 / 17.0), (24.0, 15.0 / 20.0)] {
            let heights = [row, row * 2.0, row];
            assert_eq!(line_tops(heights.into_iter(), row, scale), [0.0, 38.0, 76.0 + row * scale]);
        }
    }

    #[test]
    fn sung_lines_disappear_and_next_ones_fade() {
        let view = LyricsScroll::main(Id::unique("main"), &[], 0);
        let scale = INACTIVE_FONT_SIZE / view.font_size;
        assert_eq!(view.anchor, 40.0);
        assert_eq!(line_style(-1, scale).0, 0.0);
        assert_eq!(line_style(0, scale), (1.0, 1.0));
        for distance in 1..ALPHA_BY_DISTANCE.len() as isize {
            let (alpha, size) = line_style(distance, scale);
            assert!(alpha < line_style(distance - 1, scale).0);
            assert_eq!(size, 15.0 / 17.0);
        }
        assert_eq!(line_style(9, scale).0, 0.07);
    }
}
