//! Карусель Material 3: крупные карточки и узкая «подглядывающая» с краю. При листании карточки не просто едут:
//! соседняя вырастает в крупную, а крайняя уезжает. По краям затемнение и кнопки, которые проявляются при наведении.

use std::cell::Cell;

use egui::{Color32, CursorIcon, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};

use super::shade;

use crate::icons::{self, Icon};
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};
use crate::ui::anim::{EMPHASIZED_DECELERATE, cubic_bezier};
use crate::ui::ripple;
use crate::ui::widgets::{PressShift, press_button, press_content};
use crate::ui::{autoscroll, axis_lock};

/// Зазор между карточками.
const GAP: f32 = 8.0;
/// Ширина подглядывающей карточки.
const PEEK: f32 = 56.0;
/// Длительность перелистывания, с.
const SLIDE_SECS: f64 = 0.55;
/// Появление кнопок при наведении, с.
const BUTTON_FADE_SECS: f32 = 0.18;
const BUTTON_R: f32 = 20.0;
const ICON_SIZE: f32 = 24.0;
const BUTTON_INSET: f32 = 8.0;
/// Ширина и сила затемнения краёв.
const SHADE_W: f32 = 56.0;
const SHADE_ALPHA: u8 = 170;

/// Что за карусель.
#[derive(Clone, Copy)]
pub(super) struct CarouselSpec<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub count: usize,
    /// Стабильные ключи «Недавно слушали»: при смене первого трека сдвигается только затронутая часть ряда.
    pub keys: Option<&'a [egui::Id]>,
    /// Желаемая ширина крупной карточки: по ней выбирается, сколько их помещается.
    pub target_w: f32,
    pub height: f32,
}

/// Одна видимая карточка.
pub(super) struct Item {
    /// Постоянный id карточки.
    pub id: egui::Id,
    pub index: usize,
    /// Видимая часть: по ней обрезается и нажимается карточка.
    pub rect: Rect,
    /// Левый край карточки до обрезки: к нему привязан текст, чтобы он уезжал вместе с ней.
    pub anchor_x: f32,
    /// Насколько карточка крупная: 0 подглядывает, 1 полная. С этим проявляется текст.
    pub full: f32,
    /// Во сколько раз карточка сжата нажатием: затемнение краёв сжимается вместе с ней.
    pub scale: Cell<f32>,
    /// Фигура карточки в покое и радиус её углов: затемнение краёв повторяет именно их (у артистов это круг).
    pub shape: Cell<(Rect, f32)>,
}

#[derive(Clone, Copy, Default)]
struct State {
    /// Номер первой крупной карточки, дробный во время движения.
    pos: f32,
    /// Куда двигали в последний раз (-1 или 1): туда и доезжаем до целой карточки.
    dir: f32,
    /// Перелистывание: откуда, куда, когда началось.
    anim: Option<(f32, f32, f64)>,
}

#[derive(Clone, Default)]
struct RecentInsert {
    keys: Vec<egui::Id>,
    start: f64,
    moved: usize,
}

impl RecentInsert {
    fn step(&mut self, keys: &[egui::Id], now: f64, reduced: bool) -> (usize, f32) {
        if self.keys != keys {
            self.moved = if keys.len() == 1 {
                1
            } else if !self.keys.is_empty() && self.keys.first() != keys.first() {
                self.keys.iter().position(|key| Some(key) == keys.first()).unwrap_or(keys.len()).min(keys.len().saturating_sub(1))
            } else {
                0
            };
            self.keys = keys.to_vec();
            self.start = now;
        }
        let t = ((now - self.start) / 0.42).clamp(0.0, 1.0) as f32;
        if reduced || t >= 1.0 {
            self.moved = 0;
        }
        (self.moved, if self.moved == 0 { 0.0 } else { 1.0 - cubic_bezier(EMPHASIZED_DECELERATE, t) })
    }
}

/// Размеры: сколько крупных помещается.
#[derive(Clone, Copy)]
struct Layout {
    visible: usize,
    large: f32,
    max: f32,
}

fn layout(width: f32, spec: &CarouselSpec) -> Layout {
    let room = width - PEEK;
    let visible = ((room / (spec.target_w + GAP)).floor() as usize).max(1);
    Layout { visible, large: (room / visible as f32 - GAP).max(PEEK), max: spec.count.saturating_sub(visible) as f32 }
}

/// Левый край и ширина карточки, стоящей на `d` мест правее первой крупной (дробное во время движения).
/// Обычно узкая карточка справа; в самом конце (`end` от 0 до 1) она переезжает налево.
fn slot(d: f32, end: f32, l: Layout) -> (f32, f32) {
    let step = l.large + GAP;
    let n = l.visible as f32;
    let normal = if d <= n - 1.0 {
        (d * step, l.large)
    } else if d <= n {
        (d * step, egui::lerp(l.large..=PEEK, d - (n - 1.0)))
    } else {
        (n * step + (d - n) * (PEEK + GAP), PEEK)
    };
    if end <= 0.0 {
        return normal;
    }
    let at_end =
        if d < 0.0 { ((d + 1.0) * (PEEK + GAP), egui::lerp(PEEK..=l.large, (d + 1.0).max(0.0))) } else { (PEEK + GAP + d * step, l.large) };
    (egui::lerp(normal.0..=at_end.0, end), egui::lerp(normal.1..=at_end.1, end))
}

/// Радиус углов обычной карточки. Тот же предел, что у обложек (`track_cover`): иначе у узкой радиусы разойдутся.
pub(super) fn corner(theme: &Theme, rect: Rect) -> f32 {
    f32::from(theme.shape_radius(ShapeRole::Large)).min(rect.width() / 2.0 - 1.0).max(0.0)
}

/// Карусель с заголовком. `paint` рисует и обслуживает одну карточку.
pub(super) fn carousel(ui: &mut Ui, theme: &Theme, spec: &CarouselSpec, mut paint: impl FnMut(&mut Ui, &Item)) {
    ui.label(RichText::new(spec.title).size(theme.text_size(TextRole::TitleLarge)).family(crate::fonts::bold()).strong());
    ui.add_space(12.0);
    let width = ui.available_width();
    let (area, _) = ui.allocate_exact_size(vec2(width, spec.height), Sense::hover());
    let id = ui.scope_id().with(("carousel", spec.id));
    axis_lock::register(ui.ctx(), area);
    let l = layout(width, spec);
    let mut state: State = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
    drive(ui, theme, &mut state, l, area);

    let clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(area.expand2(vec2(0.0, 2.0))));
    let end = if l.max > 0.0 { (state.pos - (l.max - 1.0)).clamp(0.0, 1.0) } else { 0.0 };
    let (moved, shift) = if let Some(keys) = spec.keys {
        let key = id.with("insert");
        let now = ui.input(|i| i.time);
        let frame =
            ui.ctx().data_mut(|data| data.get_temp_mut_or_default::<RecentInsert>(key).step(keys, now, theme.settings.reduce_motion));
        if frame.1 > 0.0 {
            ui.request_repaint();
        }
        frame
    } else {
        (0, 0.0)
    };
    for index in 0..spec.count {
        let d = index as f32 - state.pos;
        let (mut x, mut w) = slot(d, end, l);
        if index <= moved && shift > 0.0 {
            let (prev_x, prev_w) = slot(d - 1.0, end, l);
            x = egui::lerp(x..=prev_x, shift);
            w = egui::lerp(w..=prev_w, shift);
        }
        let left = area.left() + x;
        let rect = Rect::from_min_max(pos2(left.max(area.left()), area.top()), pos2((left + w).min(area.right()), area.bottom()));
        if rect.width() < 2.0 || !ui.is_rect_visible(rect) {
            continue;
        }
        let full = ((w - PEEK) / (l.large - PEEK).max(1.0)).clamp(0.0, 1.0);
        let item = Item {
            id: spec.keys.map_or_else(|| id.with(index), |keys| keys[index]),
            index,
            rect,
            anchor_x: left,
            full,
            scale: Cell::new(1.0),
            shape: Cell::new((rect, corner(theme, rect))),
        };
        paint(ui, &item);
        let shift = PressShift::uniform(rect.center(), item.scale.get());
        press_content(ui, shift, |ui| dim_card(ui, l, (area, state.pos), theme, item.shape.get()));
    }
    ui.set_clip_rect(clip);
    edges(ui, theme, &mut state, l, (area, id));
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
}

/// Горизонтальное колесо, зажатое колесо (как вертикальная прокрутка СКМ) и идущее перелистывание.
fn drive(ui: &Ui, theme: &Theme, state: &mut State, l: Layout, area: Rect) {
    let now = ui.input(|i| i.time);
    let wheel = if ui.rect_contains_pointer(area) { ui.input(|i| i.smooth_scroll_delta().x) } else { 0.0 };
    let dt = ui.input(|i| i.unstable_dt).clamp(0.0, 0.05);
    let held = autoscroll::current(ui.ctx()).filter(|f| area.contains(f.origin)).map_or(0.0, |f| f.speed_x * dt);
    let moved = (held - wheel) / (l.large + GAP);
    if moved != 0.0 {
        state.anim = None;
        state.pos += moved;
        state.dir = moved.signum();
    } else if state.anim.is_none() && state.pos.fract() != 0.0 {
        // Остановились между карточками: доезжаем в сторону движения, иначе один щелчок колеса отскакивал бы назад.
        state.anim = Some((state.pos, (state.pos + 0.3 * state.dir).round().clamp(0.0, l.max), now));
    }
    if let Some((from, to, start)) = state.anim {
        let t = if theme.settings.reduce_motion { 1.0 } else { ((now - start) / SLIDE_SECS).clamp(0.0, 1.0) as f32 };
        state.pos = egui::lerp(from..=to, cubic_bezier(EMPHASIZED_DECELERATE, t));
        if t >= 1.0 {
            (state.pos, state.anim) = (to, None);
        }
        ui.ctx().request_repaint();
    }
    state.pos = state.pos.clamp(0.0, l.max);
}

/// Сколько ещё можно пролистать в сторону `dir`: от 0 до 1 (меньше карточки: затемнение и кнопка гаснут).
fn room(pos: f32, max: f32, dir: f32) -> f32 {
    if dir < 0.0 { pos } else { max - pos }.clamp(0.0, 1.0)
}

/// Затемняет карточку у тех краёв, где есть куда листать. Только саму карточку и по её скруглению:
/// прямоугольник поверх всей полосы торчал из-за углов.
fn dim_card(ui: &Ui, l: Layout, (area, pos): (Rect, f32), theme: &Theme, (card, radius): (Rect, f32)) {
    let color = if theme.palette.dark { Color32::BLACK } else { theme.palette.surface };
    for dir in [-1.0_f32, 1.0] {
        let strength = f32::from(SHADE_ALPHA) * room(pos, l.max, dir);
        let edge = if dir < 0.0 { area.left() } else { area.right() };
        let inner = edge - dir * SHADE_W;
        let touches = if dir < 0.0 { card.left() < inner } else { card.right() > inner };
        if strength >= 1.0 && touches {
            shade::fill(ui, card, radius, &[inner], |x, _| {
                let near = (1.0 - (x - edge).abs() / SHADE_W).clamp(0.0, 1.0);
                with_alpha(color, (strength * near) as u8)
            });
        }
    }
}

/// Кнопки листания при наведении.
fn edges(ui: &mut Ui, theme: &Theme, state: &mut State, l: Layout, (area, id): (Rect, egui::Id)) {
    let hovered = ui.rect_contains_pointer(area);
    let step = l.visible.saturating_sub(1).max(1) as f32;
    let goal = state.anim.map_or(state.pos, |(_, to, _)| to).round();
    for dir in [-1.0_f32, 1.0] {
        let room = room(state.pos, l.max, dir);
        let edge = if dir < 0.0 { area.left() } else { area.right() };
        let shown = ui.ctx().animate_bool_with_time(id.with(dir > 0.0), hovered && room > 0.0, BUTTON_FADE_SECS);
        if shown <= 0.01 {
            continue;
        }
        let center = pos2(edge - dir * (BUTTON_INSET + BUTTON_R), area.center().y);
        let p = &theme.palette;
        let button = RoundButton {
            id: id.with(("arrow", dir > 0.0)),
            center,
            radius: BUTTON_R,
            fill: p.surface_container_highest,
            color: p.on_surface,
            icon: Icon::ChevronForward,
            mirrored: dir < 0.0,
            alpha: shown,
        };
        if round_button(ui, theme, button) {
            let to = (goal + dir * step).clamp(0.0, l.max);
            state.anim = Some((state.pos, to, ui.input(|i| i.time)));
        }
    }
}

/// Круглая кнопка на карусели.
pub(super) struct RoundButton {
    pub id: egui::Id,
    pub center: egui::Pos2,
    pub radius: f32,
    pub fill: Color32,
    pub color: Color32,
    pub icon: Icon,
    /// Значок отражён по горизонтали: левая стрелка это та же правая.
    pub mirrored: bool,
    pub alpha: f32,
}

/// Рисует кнопку и возвращает, нажали ли её. Значок рисуется всегда одного размера и сжимается готовой картинкой
/// (как в `icon_button`): иначе он заново округляется до пикселей каждый кадр и дрожит.
pub(super) fn round_button(ui: &mut Ui, theme: &Theme, button: RoundButton) -> bool {
    let RoundButton { id, center, radius, fill, color, icon, mirrored, alpha } = button;
    let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    // Почти невидимая кнопка не должна перехватывать клики.
    let sense = if alpha > 0.5 { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rect, id, sense);
    let (shown, scale) = press_button(ui, id, &resp, rect);
    let a = (255.0 * alpha) as u8;
    if theme.glass_active() {
        crate::theme::glass::relief(ui, theme, shown, shown.width() * 0.5, with_alpha(fill, a));
    } else {
        ui.painter().circle_filled(center, shown.width() / 2.0, with_alpha(fill, a));
    }
    press_content(ui, PressShift::uniform(center, scale), |ui| {
        let angle = if mirrored { std::f32::consts::PI } else { 0.0 };
        icons::paint_rotated(theme, ui.painter(), icon, center, (ICON_SIZE, angle), with_alpha(color, a));
    });
    ripple::state_layer(ui, theme, ui.painter(), &resp, shown, shown.width() / 2.0);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_insert_moves_only_the_cards_before_a_replayed_track() {
        let [a, b, c] = [1, 2, 3].map(egui::Id::unique);
        let mut anim = RecentInsert::default();
        assert_eq!(anim.step(&[a, b, c], 0.0, false), (0, 0.0));
        assert_eq!(anim.step(&[b, a, c], 1.0, false), (1, 1.0));
        let (_, shift) = anim.step(&[b, a, c], 1.1, false);
        assert!(shift > 0.0 && shift < 1.0);
        assert_eq!(anim.step(&[b, a, c], 1.5, false), (0, 0.0));
        assert_eq!(anim.step(&[a, b, c], 2.0, true), (0, 0.0));
    }

    fn sample() -> (Layout, f32) {
        let spec = CarouselSpec { id: "t", title: "", count: 8, keys: None, target_w: 180.0, height: 180.0 };
        (layout(900.0, &spec), 900.0)
    }

    #[test]
    fn peek_is_on_the_right_at_start_and_on_the_left_at_end() {
        let (l, width) = sample();
        let (x, w) = slot(l.visible as f32, 0.0, l);
        assert!((w - PEEK).abs() < 0.1 && (x + w - width).abs() < 0.1);
        assert_eq!(slot(-1.0, 1.0, l), (0.0, PEEK));
        let (x, w) = slot(l.visible as f32 - 1.0, 1.0, l);
        assert!((x + w - width).abs() < 0.1);
    }

    #[test]
    fn neighbour_grows_into_a_large_card() {
        let (l, _) = sample();
        let n = l.visible as f32;
        assert_eq!(slot(n - 1.0, 0.0, l).1, l.large);
        let half = slot(n - 0.5, 0.0, l).1;
        assert!(half > PEEK && half < l.large);
    }
}
