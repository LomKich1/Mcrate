//! Анимированный синхронный текст на экране «Сейчас играет».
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
/// Размер следующих строк.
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
    pub(super) words: &'a [(u64, u64, String)],
    /// Размер шрифта активной строки.
    pub(super) font_size: f32,
    /// Отступ верха текущей фразы от верха области.
    pub(super) anchor: f32,
}

impl<'a> LyricsScroll<'a> {
    /// Синхронный текст для экрана «Сейчас играет».
    pub(super) fn main(id: Id, lines: &'a [TimedLyricLine], position_ms: u64) -> Self {
        Self { id, lines, position_ms, words: &[], font_size: MAIN_FONT_SIZE, anchor: MAIN_ANCHOR }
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

#[derive(Clone, Copy)]
struct Browse {
    offset: f32,
    until: f64,
}

impl Browse {
    fn offset_at(self, now: f64, follow: f32, reduced: bool) -> f32 {
        if now < self.until {
            return self.offset;
        }
        if reduced {
            return follow;
        }
        let t = ((now - self.until) / 0.48) as f32;
        egui::lerp(self.offset..=follow, cubic_bezier(SCROLL_CURVE, t))
    }
}

/// Строку не перевёрстываем: двигаем только вершины букв поверх готовой раскладки.
fn lift_words(galley: &mut Arc<Galley>, view: &LyricsScroll<'_>, index: usize, color: Color32, reduced: bool) {
    if view.words.is_empty() { return; }
    let from = view.lines[index].timestamp_ms;
    let mut word = view.words.partition_point(|w| w.0 < from);
    let text = view.lines[index].text.split_whitespace();
    let until = view.lines.get(index + 1).map_or(u64::MAX, |l| l.timestamp_ms);
    if !view.words[word..].iter().take_while(|w| w.0 < until).map(|w| w.2.as_str()).eq(text) { return; }
    let mut inside = false;
    for placed in &mut Arc::make_mut(galley).rows {
        let row = Arc::make_mut(&mut placed.row);
        let mut cursor = row.visuals.glyph_vertex_range.start;
        let mut groups = Vec::new();
        for glyph in &row.glyphs {
            let visible = !glyph.uv_rect.is_nothing();
            if glyph.chr.is_whitespace() {
                if inside { word += 1; }
                inside = false;
            } else {
                if !inside || groups.is_empty() { groups.push((word, cursor..cursor)); }
                inside = true;
                if visible { groups.last_mut().unwrap().1.end = cursor + 4; }
            }
            if visible { cursor += 4; }
        }
        for (number, range) in groups {
            let Some((start, end, _)) = view.words.get(number) else { continue };
            let stop = view.words.get(number + 1).map_or(u64::MAX, |w| w.0);
            let t = word_lift(view.position_ms, *start, *end, stop);
            let light = if reduced { (view.position_ms >= *start) as u8 as f32 } else {
                let x = (view.position_ms.saturating_add(50).saturating_sub(*start) as f32 / 125.0).min(1.0);
                x * x * (3.0 - 2.0 * x)
            };
            if t == 0.0 && light == 1.0 { continue; }
            let Some(vertices) = row.visuals.mesh.vertices.get_mut(range) else { continue };
            if vertices.is_empty() { continue; }
            let mut bounds = Rect::NOTHING;
            for vertex in vertices.iter() { bounds.extend_with(vertex.pos); }
            let center = bounds.center();
            for vertex in vertices {
                vertex.color = color.gamma_multiply(0.38 + 0.62 * light);
                if !reduced {
                    let grow = (5.0 / bounds.width().max(1.0)).min(0.12);
                    vertex.pos += (vertex.pos - center) * (grow * t) - vec2(0.0, view.font_size * 0.16 * t);
                }
            }
        }
    }
}

fn word_lift(ms: u64, start: u64, end: u64, next: u64) -> f32 {
    let finish = end.saturating_add(160).min(next.saturating_add(80));
    let rise = ms.saturating_add(50).saturating_sub(start) as f32 / 125.0;
    let fall = finish.saturating_sub(ms) as f32 / 140.0;
    let t = rise.min(fall).min(1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Только возвращаем таймкод: команду движку отправляет владелец экрана.
pub(super) fn lyrics_scroll(ui: &mut Ui, theme: &Theme, rect: Rect, view: LyricsScroll<'_>) -> Option<u64> {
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
    let key = view.id.with("browse");
    let reduced = theme.settings.reduce_motion;
    let follow = motion.scroll(&tops, now);
    let mut browse = ui.ctx().data(|d| d.get_temp::<Browse>(key));
    let mut offset = browse.map_or(follow, |s| s.offset_at(now, follow, reduced));
    let drag = ui.interact(rect, key.with("drag"), egui::Sense::drag());
    let wheel = if ui.rect_contains_pointer(rect) { ui.input(|i| i.smooth_scroll_delta().y) } else { 0.0 };
    let anchor = view.anchor.min((rect.height() - row).max(0.0) / 2.0);
    if wheel != 0.0 || drag.dragged_by(egui::PointerButton::Primary) {
        let tail = galleys.last().map_or(0.0, |g| (g.size().y + anchor - rect.height()).max(0.0));
        offset = (offset - wheel - drag.drag_delta().y).clamp(0.0, tops.last().copied().unwrap_or_default() + tail);
        browse = Some(Browse { offset, until: now + 4.0 });
        ui.ctx().data_mut(|d| d.insert_temp(key, browse.unwrap()));
    }
    if let Some(state) = browse {
        if now < state.until {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(state.until - now));
        } else if !reduced && now < state.until + 0.48 {
            ui.request_repaint();
        } else {
            ui.ctx().data_mut(|d| d.remove::<Browse>(key));
            browse = None;
        }
    }
    let reading =
        ui.ctx().animate_bool_with_time(key.with("reading"), browse.is_some_and(|s| now < s.until), if reduced { 0.0 } else { 0.22 });
    let origin = rect.top() + anchor - offset;
    let mut seek = None;
    for (index, (galley, top)) in galleys.into_iter().zip(&tops).enumerate() {
        let (alpha, scale) = motion.style(index as isize, now, inactive_scale);
        let size = galley.size();
        let center = vec2(rect.center().x, origin + top + size.y * inactive_scale / 2.0);
        let alpha = egui::lerp(alpha..=alpha.max(0.65), reading);
        let bounds = Rect::from_center_size(center.to_pos2(), vec2((size.x + 32.0).min(rect.width()), size.y * inactive_scale + 12.0))
            .intersect(rect);
        if alpha < 0.005 || !bounds.is_positive() || view.lines[index].text.trim().is_empty() {
            continue;
        }
        let resp = ui.interact(bounds, view.id.with(index), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            seek = Some(view.lines[index].timestamp_ms);
        }
        let hover = ui.ctx().animate_bool_with_time(resp.id.with("lit"), resp.hovered(), if reduced { 0.0 } else { 0.15 });
        let scale = if reduced { scale } else { egui::lerp(scale..=1.03, hover) };
        let half = size.y * scale / 2.0;
        if hover > 0.0 {
            painter.add(super::ripple::hover_light(ui.ctx(), theme, bounds, 12.0, hover));
        }
        let color = theme.palette.on_surface.gamma_multiply(egui::lerp(alpha..=1.0, hover));
        let mut galley = galley;
        if index as isize == active {
            lift_words(&mut galley, &view, index, color, reduced);
        }
        let mut shape = Shape::galley(pos2(0.0, 0.0), galley, color);
        shape.transform(TSTransform::new(center - vec2(0.0, half), scale));
        painter.add(shape);
    }
    if motion.moving(now) {
        ui.ctx().request_repaint();
    }
    if seek.is_some() {
        ui.ctx().data_mut(|d| d.remove::<Browse>(key));
    }
    seek
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_next_line_returns_one_timestamp_but_dragging_does_not() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let theme = Theme::new(&Default::default());
        let lines = [0, 12800, 24000].map(|timestamp_ms| TimedLyricLine { timestamp_ms, text: "test".to_owned() });
        for drag in [false, true] {
            let ctx = egui::Context::default();
            for frame in 0..6 {
                let pos = pos2(160.0, if drag && frame > 2 { 55.0 } else { 88.0 });
                let mut raw = RawInput::default();
                raw.events.push(Event::PointerMoved(pos));
                if matches!(frame, 2 | 5) {
                    raw.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut selected = None;
                let mut output = ctx.run_ui(raw, |ui| {
                    let view = LyricsScroll::main(Id::unique("lyrics_click"), &lines, 0);
                    selected = lyrics_scroll(ui, &theme, Rect::from_min_size(egui::Pos2::ZERO, vec2(320.0, 220.0)), view);
                });
                output.textures_delta.clear();
                assert_eq!(selected, (frame == 5 && !drag).then_some(12800));
            }
        }
    }

    #[test]
    fn browsing_stays_independent_of_playback_then_rejoins_it() {
        let state = Browse { offset: 200.0, until: 4.0 };
        assert_eq!(state.offset_at(3.9, 500.0, false), 200.0);
        assert!((200.0..500.0).contains(&state.offset_at(4.2, 500.0, false)));
        assert_eq!(state.offset_at(4.6, 520.0, false), 520.0);
        assert_eq!(state.offset_at(4.01, 500.0, true), 500.0);
    }

    const TOPS: [f32; 6] = [0.0, 100.0, 200.0, 300.0, 400.0, 500.0];

    #[test]
    fn only_active_word_moves_and_layout_is_unchanged() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let lines = [TimedLyricLine { timestamp_ms: 0, text: "раз два".into() }];
            let words = [(0, 300, "раз".into()), (400, 700, "два".into())];
            let mut view = LyricsScroll::main(Id::unique("words"), &lines, 500);
            view.words = &words;
            let base = layout_line(ui, &lines[0].text, view.font_size, 350.0);
            let mut dimmed = base.clone();
            view.position_ms = 200;
            lift_words(&mut dimmed, &view, 0, Color32::WHITE, false);
            let letters = &dimmed.rows[0].visuals.mesh.vertices;
            assert!(letters[0].color.a() > letters.last().unwrap().color.a());
            view.position_ms = 500;
            let mut lifted = base.clone();
            lift_words(&mut lifted, &view, 0, Color32::RED, false);
            assert_eq!(base.size(), lifted.size());
            let before = &base.rows[0].visuals.mesh.vertices;
            let after = &lifted.rows[0].visuals.mesh.vertices;
            assert_eq!(before[0].pos, after[0].pos);
            assert!(before.last().unwrap().pos.y > after.last().unwrap().pos.y);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn word_lift_follows_the_voice_and_releases_before_a_gap() {
        assert_eq!(word_lift(0, 100, 400, 600), 0.0);
        assert_eq!(word_lift(250, 100, 400, 600), 1.0);
        assert!(word_lift(500, 100, 400, 600) < 0.5);
        assert_eq!(word_lift(600, 100, 400, 600), 0.0);
    }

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
