//! Ползунок для перемотки и громкости. Прогрессбар мини-плеера в Material 3 рисует `wavy_bar.rs`.

use super::wavy_bar;
use crate::settings::Design;
use crate::theme::{Theme, with_alpha};
use egui::Shape;
use egui::epaint::RectShape;
use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// Результат ползунка: `value` = Some(доля 0..1), пока пользователь тянет или кликает.
pub(crate) struct BarOutput {
    pub response: Response,
    pub value: Option<f32>,
}

/// Ползунок для перемотки и громкости. M3 Expressive: ручка-палочка и дорожка с зазором,
/// Liquid Glass сохраняет своё стеклянное оформление.
pub(crate) fn slider_bar(ui: &mut Ui, theme: &Theme, width: f32, frac: f32, enabled: bool, label: &str) -> BarOutput {
    bar(ui, theme, BarSpec { width, frac, enabled, label, wave: None })
}

/// Те же жесты и оформление, что у громкости, с переводом доли в диапазон настройки.
pub(crate) fn setting_bar(ui: &mut Ui, theme: &Theme, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) {
    let width = (ui.available_width() * 0.35).clamp(90.0, 190.0);
    let frac = egui::remap_clamp(*value, range.clone(), 0.0..=1.0);
    let enabled = ui.is_enabled();
    if let Some(t) = slider_bar(ui, theme, width, frac, enabled, label).value.filter(|_| enabled) {
        *value = egui::lerp(range, t);
    }
}

#[test]
fn glass_settings_map_pointer_to_signed_range_and_respect_disabled_state() {
    use egui::{Event, Modifiers, PointerButton, RawInput};
    let theme = Theme::new(&crate::settings::GraphicsSettings { design: Design::LiquidGlass, ..Default::default() });
    for enabled in [false, true] {
        let ctx = egui::Context::default();
        let mut value = -0.5;
        let mut point = Pos2::ZERO;
        for frame in 0..3 {
            let mut input = RawInput::default();
            if frame > 0 {
                input.events.push(Event::PointerMoved(point));
                input.events.push(Event::PointerButton { pos: point, button: PointerButton::Primary, pressed: frame == 1, modifiers: Modifiers::NONE });
            }
            let mut output = ctx.run_ui(input, |ui| {
                ui.set_width(400.0);
                ui.add_enabled_ui(enabled, |ui| {
                    point = ui.cursor().min + vec2(70.0, 12.0);
                    setting_bar(ui, &theme, "Яркость", &mut value, -0.5..=0.5);
                });
            });
            output.textures_delta.clear();
        }
        assert!((value - if enabled { 0.0 } else { -0.5 }).abs() < 0.01, "{enabled}: {value}");
    }
}

/// Прогрессбар мини-плеера: в Material 3 волнистый, в Liquid Glass обычный ползунок. `playing`: звук сейчас идёт.
pub(crate) fn seek_bar(ui: &mut Ui, theme: &Theme, width: f32, (frac, enabled, playing): (f32, bool, bool)) -> BarOutput {
    bar(ui, theme, BarSpec { width, frac, enabled, label: "Перемотка", wave: Some(playing) })
}

/// Что за ползунок нужен.
struct BarSpec<'a> {
    width: f32,
    frac: f32,
    enabled: bool,
    label: &'a str,
    /// `Some`: это прогрессбар трека, значение говорит, идёт ли звук.
    wave: Option<bool>,
}

/// Общая часть ползунков: место, мышь и клавиатура.
fn bar(ui: &mut Ui, theme: &Theme, spec: BarSpec) -> BarOutput {
    let BarSpec { width, frac, enabled, label, wave } = spec;
    let p = &theme.palette;
    let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), sense);
    let pad = 10.0;
    let (left, right) = (rect.left() + pad, rect.right() - pad);
    let cy = rect.center().y;
    // Зажатая кнопка уже управляет ползунком: `dragged()` у egui включается только после сдвига на несколько
    // пикселей, и ручка отзывалась с задержкой.
    let held = resp.is_pointer_button_down_on();
    let active = resp.hovered() || held;
    let frac = frac.clamp(0.0, 1.0);
    let x = left + (right - left) * frac;

    let track_bg = with_alpha(p.on_surface, if p.dark { 50 } else { 40 });
    let fg = if enabled { p.primary } else { with_alpha(p.on_surface_variant, 120) };

    let paint = SliderPaint { resp: &resp, rect, left, right, cy, x, active, track_bg, fg };
    match (theme.design(), wave) {
        (Design::Material3, Some(playing)) => wavy_bar::paint(ui, theme, paint, playing),
        (Design::Material3, None) => paint_m3_slider(ui, theme, paint),
        (Design::LiquidGlass, _) => paint_glass_slider(ui, theme, paint),
    }

    let pointer_value = if held || resp.clicked() || resp.drag_stopped() {
        resp.interact_pointer_pos().map(|pos| ((pos.x - left) / (right - left)).clamp(0.0, 1.0))
    } else {
        None
    };
    // Клавиатурное управление делает прогресс и громкость доступнее: стрелки меняют
    // значение на 1%, Shift + стрелка — на 10%, Home/End переходят к границам.
    let keyboard_value = if enabled && resp.has_focus() { keyboard_slider_value(ui, frac) } else { None };
    let value = pointer_value.or(keyboard_value);
    resp.widget_info(|| egui::WidgetInfo::slider(enabled, value.unwrap_or(frac) as f64, label));
    BarOutput { response: resp, value }
}

/// Геометрия и состояние ползунка, общие для обеих отрисовок.
#[derive(Clone, Copy)]
pub(super) struct SliderPaint<'a> {
    pub(super) resp: &'a Response,
    /// Весь прямоугольник ползунка.
    pub(super) rect: Rect,
    /// Левый и правый края дорожки (с учётом отступов под ручку).
    pub(super) left: f32,
    pub(super) right: f32,
    /// Вертикальный центр дорожки.
    pub(super) cy: f32,
    /// Положение ручки по x.
    pub(super) x: f32,
    /// Курсор над ползунком или идёт перетаскивание.
    pub(super) active: bool,
    pub(super) track_bg: Color32,
    pub(super) fg: Color32,
}

/// Material 3 Expressive: рисует дорожку из двух частей и ручку-палочку.
fn paint_m3_slider(ui: &Ui, theme: &Theme, s: SliderPaint<'_>) {
    let SliderPaint { resp, rect, left, right, cy, x, track_bg, fg, .. } = s;
    let painter = ui.painter();
    // M3 Expressive Slider (спецификация 2024): ручка — вертикальная палочка
    // (4dp, при перетаскивании сужается до 2dp), дорожка разрезана на две части
    // с тем же просветом вокруг ручки, что у прогрессбара, у концов, обращённых к ручке, углы 2dp.
    const TRACK_H: f32 = 6.0;
    const INNER_R: u8 = 2; // скругление «внутренних» углов дорожки
    let outer_r = (TRACK_H / 2.0) as u8;

    // Палочка при нажатии сужается, а зазоры считаются от её краёв, поэтому сначала она.
    let hw = paint_m3_handle(ui, theme, resp, (pos2(x, cy), (rect.height() - 4.0).max(HANDLE_W)), fg);
    let active_end = x - hw / 2.0 - wavy_bar::GAP;
    let inactive_start = x + hw / 2.0 + wavy_bar::GAP;

    // Активная часть (слева от ручки). Если ручка у левого края, её нет.
    if active_end > left {
        painter.add(smooth_rect(
            Rect::from_min_max(pos2(left, cy - TRACK_H / 2.0), pos2(active_end, cy + TRACK_H / 2.0)),
            CornerRadius { nw: outer_r, sw: outer_r, ne: INNER_R, se: INNER_R },
            fg,
        ));
    }
    // Неактивная часть (справа от ручки).
    if inactive_start < right {
        painter.add(smooth_rect(
            Rect::from_min_max(pos2(inactive_start, cy - TRACK_H / 2.0), pos2(right, cy + TRACK_H / 2.0)),
            CornerRadius { nw: INNER_R, sw: INNER_R, ne: outer_r, se: outer_r },
            track_bg,
        ));
    }
}

/// Ширина ручки-палочки Material 3, в покое и под нажатием, px.
const HANDLE_W: f32 = 4.0;
const HANDLE_W_PRESSED: f32 = 2.0;

/// Ручка-палочка высотой `height` с центром в `center` и кольцо фокуса. Возвращает её ширину в этом кадре.
pub(super) fn paint_m3_handle(ui: &Ui, theme: &Theme, resp: &Response, (center, height): (Pos2, f32), color: Color32) -> f32 {
    let p = &theme.palette;
    // Ширина ручки меняется плавно (0.1 с), как в M3.
    let target = if resp.is_pointer_button_down_on() {
        HANDLE_W_PRESSED
    } else if resp.hovered() && resp.enabled() {
        8.0
    } else {
        HANDLE_W
    };
    let secs = if theme.settings.reduce_motion { 0.0 } else { 0.12 };
    let width = ui.ctx().animate_value_with_time(resp.id.with("handle_w"), target, secs);
    let handle = Rect::from_center_size(center, vec2(width, height));
    ui.painter().add(smooth_rect(handle, width / 2.0, color));
    if resp.has_focus() {
        ui.painter().rect_stroke(handle.expand(3.0), 4.0, Stroke::new(2.0, p.primary), StrokeKind::Outside);
    }
    width
}

/// Прямоугольник без привязки к пикселям: иначе ручка и заполнение двигались бы скачками по пикселю.
pub(in crate::ui) fn smooth_rect(rect: Rect, radius: impl Into<CornerRadius>, color: Color32) -> Shape {
    Shape::Rect(RectShape::filled(rect, radius, color).with_round_to_pixels(false))
}

/// Liquid Glass: тонкая дорожка и белая ручка, под курсором ручка растёт.
fn paint_glass_slider(ui: &Ui, theme: &Theme, s: SliderPaint<'_>) {
    let p = &theme.palette;
    let SliderPaint { resp, left, right, cy, x, active, track_bg, fg, .. } = s;
    let painter = ui.painter();
    let secs = if theme.settings.reduce_motion { 0.0 } else { 0.12 };
    let track_height = ui.ctx().animate_value_with_time(resp.id.with("glass_track_height"), if active { 7.0 } else { 5.0 }, secs);
    let track_rect = Rect::from_min_max(pos2(left, cy - track_height / 2.0), pos2(right, cy + track_height / 2.0));
    painter.rect_filled(track_rect, track_height / 2.0, track_bg);
    if x > left {
        painter.add(smooth_rect(
            Rect::from_min_max(pos2(left, cy - track_height / 2.0), pos2(x, cy + track_height / 2.0)),
            track_height / 2.0,
            fg,
        ));
    }
    let thumb_r = ui.ctx().animate_value_with_time(resp.id.with("glass_thumb_radius"), if active { 9.5 } else { 7.5 }, secs);
    // При захвате рефракция учитывает и живой фон, и геометрию дорожки.
    let held = ui.ctx().animate_bool_with_time(resp.id.with("glass_grip"), resp.is_pointer_button_down_on(), secs);
    let width = (2.0 * thumb_r + 6.0 + 13.0 * held).min(right - left + 18.0);
    let lens = Rect::from_center_size(pos2(x, cy), vec2(width, 2.0 * thumb_r + 4.0 * held));
    let radius = lens.height() * 0.5;
    painter.add(smooth_rect(lens.translate(vec2(0.0, 1.3)), radius, Color32::from_black_alpha(42)));
    painter.add(smooth_rect(lens, radius, Color32::from_white_alpha(245)));
    crate::theme::glass::track_lens(ui, theme, lens, track_rect, (fg, track_bg), held);
    if resp.has_focus() {
        painter.rect_stroke(lens.expand(3.0), radius + 3.0, Stroke::new(1.6, p.primary), StrokeKind::Outside);
    }
}

/// Клавиатурное управление: стрелки меняют значение на 1%, Shift + стрелка на 10%, Home/End переходят к границам.
fn keyboard_slider_value(ui: &Ui, frac: f32) -> Option<f32> {
    ui.input(|input| {
        let step = if input.modifiers.shift { 0.10 } else { 0.01 };
        if input.key_pressed(egui::Key::ArrowLeft) || input.key_pressed(egui::Key::ArrowDown) {
            Some((frac - step).clamp(0.0, 1.0))
        } else if input.key_pressed(egui::Key::ArrowRight) || input.key_pressed(egui::Key::ArrowUp) {
            Some((frac + step).clamp(0.0, 1.0))
        } else if input.key_pressed(egui::Key::Home) {
            Some(0.0)
        } else if input.key_pressed(egui::Key::End) {
            Some(1.0)
        } else {
            None
        }
    })
}
