//! Анимированный текст поля поиска (общий для Material 3 и Liquid Glass).
//!
//! `TextEdit` отвечает за ввод, выделение и прокрутку, но свой текст, каретку и выделение рисует прозрачными:
//! анимировать отдельные буквы он не умеет, поэтому всё видимое рисуется здесь по его же раскладке (`galley`).
//! Новые буквы проявляются, удалённые падают и гаснут, каретка и края выделения скользят.

use super::search::text_lift;
use crate::theme::Theme;
use egui::text::LayoutJob;
use egui::text_edit::TextEditOutput;
use egui::{
    Align, Align2, Color32, FontId, Frame, Galley, Id, Layout, Margin, Painter, Pos2, Rect, Response, TextStyle, Ui, UiBuilder, pos2, vec2,
};
use std::sync::Arc;

/// За сколько секунд проявляется новая буква.
const APPEAR_SECS: f64 = 0.1;
/// За сколько секунд удалённая буква падает и гаснет.
const FALL_SECS: f64 = 0.2;
/// На сколько px падает удалённая буква.
const FALL_PX: f32 = 18.0;
/// Степень разгона падения: сначала медленно, потом быстрее.
const FALL_EASE: f32 = 1.7;
/// Постоянная времени скольжения каретки, с: около 70 % пути за кадр при 30 кадрах в секунду.
const GLIDE_TAU: f32 = 0.03;
/// Ближе этого к цели (px) каретка считается доехавшей.
const GLIDE_REST: f32 = 0.3;
/// За сколько секунд светлая вспышка выделения становится обычной заливкой.
const FLASH_SECS: f64 = 0.17;
/// Непрозрачность обычной заливки выделения.
const SELECTION_ALPHA: f32 = 0.42;
/// Период пульсации каретки, с: вспыхивает целиком и плавно бледнеет.
const PULSE_SECS: f64 = 0.345;
/// Насколько каретка бледнеет к концу периода.
const PULSE_DEPTH: f32 = 0.45;
/// Шаг перерисовки ради пульсации, с.
const PULSE_FRAME_SECS: f64 = 1.0 / 30.0;
/// Ширина каретки, px.
const CARET_WIDTH: f32 = 2.0;
/// Высота каретки в долях кегля.
const CARET_HEIGHT: f32 = 1.1;
/// Больше стольких падающих букв разом не держим (удаление длинной вставки).
const MAX_GHOSTS: usize = 80;

/// Удалённая буква, которая ещё падает. `x`: место в координатах текста (без прокрутки поля).
#[derive(Clone)]
struct Ghost {
    ch: char,
    x: f32,
    since: f64,
}

/// Что поле помнит между кадрами.
#[derive(Clone, Default)]
struct TextAnim {
    chars: Vec<char>,
    /// Левые края букв прошлого кадра: оттуда падают удалённые.
    xs: Vec<f32>,
    /// Когда появилась каждая буква; `None`: уже проявлена.
    born: Vec<Option<f64>>,
    ghosts: Vec<Ghost>,
    caret: f32,
    anchor: f32,
    selected_since: Option<f64>,
    /// Последнее изменение текста или курсора: от него считается пульсация.
    touched: f64,
    pass: u64,
}

impl TextAnim {
    /// Сравнивает с прошлым текстом: общие начало и конец остаются, середина заменена.
    fn retext(&mut self, chars: Vec<char>, xs: Vec<f32>, now: f64) {
        if chars != self.chars {
            let head = self.chars.iter().zip(&chars).take_while(|(a, b)| a == b).count();
            let tail = self.chars[head..].iter().rev().zip(chars[head..].iter().rev()).take_while(|(a, b)| a == b).count();
            let old_end = self.chars.len() - tail;
            for i in head..old_end {
                self.ghosts.push(Ghost { ch: self.chars[i], x: self.xs.get(i).copied().unwrap_or_default(), since: now });
            }
            let added = chars.len() - tail - head;
            self.born.splice(head..old_end, std::iter::repeat_n(Some(now), added));
            self.chars = chars;
            self.touched = now;
        }
        self.xs = xs;
        self.born.iter_mut().for_each(|b| *b = b.filter(|since| now - *since < APPEAR_SECS));
        self.ghosts.retain(|g| now - g.since < FALL_SECS);
        let extra = self.ghosts.len().saturating_sub(MAX_GHOSTS);
        self.ghosts.drain(..extra);
    }

    /// Двигает каретку и второй край выделения к целям; `true`, пока что-то ещё анимируется.
    fn glide(&mut self, (caret, anchor): (f32, f32), dt: f32) -> bool {
        let k = 1.0 - (-dt / GLIDE_TAU).exp();
        let step = |value: &mut f32, target: f32| {
            *value += (target - *value) * k;
            if (target - *value).abs() < GLIDE_REST {
                *value = target;
            }
            *value != target
        };
        let moving = step(&mut self.caret, caret) | step(&mut self.anchor, anchor);
        moving || !self.ghosts.is_empty() || self.born.iter().any(Option::is_some)
    }
}

/// Геометрия и цвета одного кадра отрисовки.
struct Canvas {
    painter: Painter,
    /// Левый верхний угол текста на экране (с учётом прокрутки).
    origin: Pos2,
    /// Ось строчных букв: по ней центрируются каретка и выделение.
    axis: f32,
    font: FontId,
    text: Color32,
}

/// Редактор поля поиска в прямоугольнике `rect` с анимированным текстом.
pub(super) fn animated_edit(ui: &mut Ui, theme: &Theme, rect: Rect, edit_id: Id, value: &mut String, hint: &str) -> Response {
    let saved = ui.visuals().clone();
    let text_color = saved.override_text_color.unwrap_or_else(|| saved.widgets.inactive.text_color());
    let visuals = ui.visuals_mut();
    visuals.selection.bg_fill = Color32::TRANSPARENT;
    visuals.selection.stroke.color = Color32::TRANSPARENT;
    visuals.text_cursor.stroke.color = Color32::TRANSPARENT;
    visuals.text_cursor.blink = false;
    let output = ui
        .scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            egui::TextEdit::singleline(value)
                .id(edit_id)
                .frame(Frame::NONE)
                .hint_text(hint)
                .text_color(Color32::TRANSPARENT)
                .desired_width(rect.width())
                .min_size(rect.size())
                .margin(Margin::ZERO)
                .align(Align2::LEFT_CENTER)
                .show(ui)
        })
        .inner;
    *ui.visuals_mut() = saved;
    paint_animated(ui, theme, &output, value, text_color);
    output.response.response
}

/// Обновляет состояние анимации по итогам кадра редактора и рисует выделение, буквы и каретку.
fn paint_animated(ui: &Ui, theme: &Theme, output: &TextEditOutput, value: &str, text_color: Color32) {
    let id = output.response.response.id;
    let galley = &output.galley;
    let (now, dt, pass) = (ui.input(|i| i.time), ui.input(|i| i.stable_dt).min(0.05), ui.ctx().cumulative_pass_nr());
    let focused = ui.memory(|m| m.has_focus(id));
    let range = output.state.cursor.range(galley).filter(|_| focused);
    let x_of = |cursor| galley.pos_from_cursor(cursor).min.x - galley.rect.left();
    let targets = range.map(|r| (x_of(r.primary), x_of(r.secondary)));
    let chars: Vec<char> = value.chars().collect();
    let xs: Vec<f32> =
        galley.rows.first().map_or_else(Vec::new, |row| row.glyphs.iter().map(|g| row.pos.x + g.pos.x - galley.rect.left()).collect());

    // Поле не рисовали в прошлом кадре (другой экран): старое состояние не анимируем.
    let previous = ui.ctx().data_mut(|d| d.get_temp::<TextAnim>(id)).filter(|a| pass.saturating_sub(a.pass) <= 1);
    let fresh = previous.is_none();
    let mut anim = previous.unwrap_or_else(|| TextAnim { chars: chars.clone(), born: vec![None; chars.len()], ..TextAnim::default() });
    anim.pass = pass;
    anim.retext(chars, xs, now);

    let selected = range.is_some_and(|r| !r.is_empty());
    anim.selected_since = selected.then(|| anim.selected_since.unwrap_or(now));
    if output.response.response.changed() || output.response.response.clicked() {
        anim.touched = now;
    }
    // Без фокуса и в первый кадр каретка не едет, а стоит сразу на месте.
    if let Some((caret, anchor)) = targets.filter(|_| fresh) {
        (anim.caret, anim.anchor) = (caret, anchor);
    }
    let moving = anim.glide(targets.unwrap_or((anim.caret, anim.caret)), dt);

    let origin = output.galley_pos;
    let field = output.text_clip_rect;
    // По горизонтали обрезаем как редактор, а вниз оставляем место падающим буквам.
    let clip = Rect::from_x_y_ranges(field.x_range().expand(CARET_WIDTH), field.top()..=field.bottom() + FALL_PX);
    let canvas = Canvas {
        painter: ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())),
        origin,
        axis: origin.y + galley.size().y / 2.0 + text_lift(ui),
        font: TextStyle::Body.resolve(ui.style()),
        text: text_color,
    };
    if focused {
        paint_selection(&canvas, theme, &anim, galley.size().y, now);
    }
    paint_letters(&canvas, galley, &anim, value, now);
    if focused {
        paint_caret(ui, &canvas, &anim, selected, now);
    }
    if moving {
        ui.ctx().request_repaint();
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, anim));
}

/// Заливка между краями выделения: появляется светлой вспышкой и остывает; после снятия сжимается вместе с краями.
fn paint_selection(canvas: &Canvas, theme: &Theme, anim: &TextAnim, height: f32, now: f64) {
    if (anim.anchor - anim.caret).abs() < 1.0 {
        return;
    }
    let p = &theme.palette;
    let settled = p.on_surface_variant.gamma_multiply(SELECTION_ALPHA);
    let t = anim.selected_since.map_or(1.0, |since| ((now - since) / FLASH_SECS).clamp(0.0, 1.0) as f32);
    let left = canvas.origin.x + anim.anchor.min(anim.caret);
    let width = (anim.anchor - anim.caret).abs();
    let rect = Rect::from_min_size(pos2(left, canvas.axis - height / 2.0), vec2(width, height));
    canvas.painter.rect_filled(rect, 0.0, p.on_surface.lerp_to_gamma(settled, t));
    if t < 1.0 {
        canvas.painter.ctx().request_repaint();
    }
}

/// Текст с проявляющимися буквами и буквы, которые ещё падают.
fn paint_letters(canvas: &Canvas, galley: &Arc<Galley>, anim: &TextAnim, value: &str, now: f64) {
    let mut job: LayoutJob = (*galley.job).clone();
    let Some(mut format) = job.sections.first().map(|s| s.format.clone()) else {
        return paint_ghosts(canvas, anim, now);
    };
    job.sections.clear();
    job.text.clear();
    for (ch, born) in value.chars().zip(&anim.born) {
        let alpha = born.map_or(1.0, |since| ((now - since) / APPEAR_SECS).clamp(0.0, 1.0) as f32);
        format.color = canvas.text.gamma_multiply(alpha);
        job.append(ch.encode_utf8(&mut [0; 4]), 0.0, format.clone());
    }
    let letters = canvas.painter.layout_job(job);
    canvas.painter.galley(canvas.origin - vec2(letters.rect.left(), 0.0), letters, canvas.text);
    paint_ghosts(canvas, anim, now);
}

/// Удалённые буквы: падают с разгоном и гаснут ближе к концу пути.
fn paint_ghosts(canvas: &Canvas, anim: &TextAnim, now: f64) {
    for ghost in &anim.ghosts {
        let t = ((now - ghost.since) / FALL_SECS).clamp(0.0, 1.0) as f32;
        let color = canvas.text.gamma_multiply(1.0 - t * t * t);
        let letter = canvas.painter.layout_no_wrap(ghost.ch.to_string(), canvas.font.clone(), color);
        let pos = canvas.origin + vec2(ghost.x, FALL_PX * t.powf(FALL_EASE));
        canvas.painter.galley(pos, letter, color);
    }
}

/// Каретка: при выделении скрыта, в покое пульсирует.
fn paint_caret(ui: &Ui, canvas: &Canvas, anim: &TextAnim, selected: bool, now: f64) {
    if selected || !ui.input(|i| i.focused) {
        return;
    }
    let phase = ((now - anim.touched).max(0.0) % PULSE_SECS / PULSE_SECS) as f32;
    let color = canvas.text.gamma_multiply(1.0 - PULSE_DEPTH * phase);
    let center = pos2(canvas.origin.x + anim.caret + CARET_WIDTH / 2.0, canvas.axis);
    let rect = Rect::from_center_size(center, vec2(CARET_WIDTH, canvas.font.size * CARET_HEIGHT));
    canvas.painter.rect_filled(rect, CARET_WIDTH / 2.0, color);
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(PULSE_FRAME_SECS));
}
