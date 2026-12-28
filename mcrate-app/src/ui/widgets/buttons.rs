//! Кнопки: иконочные и «пилюли» в Material 3 и Liquid Glass.

use super::play_pause;
use super::press::{press_button, press_progress};
use super::press_content::{PressShift, press_content};
use super::skip;
use crate::icons::{self, Icon};
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};
use crate::ui::ripple;
use egui::{Color32, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonKind {
    Plain,    // только иконка без постоянной подложки
    Outlined, // контурная кнопка
    Tonal,    // приглушённая заливка
    Filled,   // главный акцент (кнопка «играть»)
}

/// Что нарисовать в круглой кнопке с иконкой (`icon_button`, `glass_icon_button`).
#[derive(Clone, Copy)]
pub(crate) struct IconButton<'a> {
    pub icon: Icon,
    /// Диаметр кнопки в px.
    pub diameter: f32,
    pub kind: ButtonKind,
    /// Включённое состояние (переключатель): у `Plain` даёт тонированный фон.
    pub active: bool,
    /// Включённое состояние меняет только цвет значка, без подложки за ним (см. `like_button`).
    pub tint_only: bool,
    /// В мини-плеере растёт значок, у Play/Pause — вместе с кругом.
    player: bool,
    /// Подсказка при наведении.
    pub tip: &'a str,
    /// Заливка выключенной кнопки вместо положенной по `kind` (только `icon_button`).
    pub idle_fill: Option<Color32>,
}

impl<'a> IconButton<'a> {
    /// Простая (`Plain`) неактивная кнопка.
    pub(crate) fn new(icon: Icon, diameter: f32, tip: &'a str) -> Self {
        Self { icon, diameter, kind: ButtonKind::Plain, active: false, tint_only: false, player: false, tip, idle_fill: None }
    }

    pub(in crate::ui) fn player(mut self) -> Self {
        self.player = true;
        self.tint_only |= matches!(self.icon, Icon::Lyrics | Icon::Shuffle | Icon::Repeat | Icon::RepeatOne);
        self
    }

    pub(crate) fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }

    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Своя заливка, пока кнопка выключена: чтобы она совпадала с соседним элементом.
    pub(crate) fn idle_fill(mut self, fill: Color32) -> Self {
        self.idle_fill = Some(fill);
        self
    }

    /// Включённое состояние только красит значок: подложку у `Plain` в Liquid Glass не рисуем.
    pub(crate) fn tint_only(mut self, tint_only: bool) -> Self {
        self.tint_only = tint_only;
        self
    }
}

/// Отдельная круглая кнопка в контентном слое: в Liquid Glass используется реальный
/// GPU-материал GlassButton, а не имитация прозрачности. Не использовать внутри PlayerBar
/// или Rail — там уже есть общая стеклянная поверхность и нужны плоские дочерние контроли.
pub(crate) fn glass_icon_button(ui: &mut Ui, theme: &Theme, spec: IconButton) -> Response {
    if !theme.glass_active() {
        return icon_button(ui, theme, spec);
    }
    let IconButton { icon, diameter, kind, active, tip, .. } = spec;

    let p = &theme.palette;
    let prominent = kind == ButtonKind::Filled;
    // Стеклянная поверхность сжимается через `show_with`, как и значок: тот рисуется уже по сжатому прямоугольнику.
    let (response, visual_rect) = egui_glass::GlassButton::new("")
        .style(crate::theme::glass::control_style(theme, prominent, diameter.max(44.0) * 0.5))
        .icon()
        .min_size(Vec2::splat(diameter.max(44.0)))
        .accessible_name(tip)
        .show_with(ui, |ui, resp, rect| press_button(ui, resp.id, resp, rect).0);
    if response.hovered() {
        ui.painter().add(ripple::hover_light(ui.ctx(), theme, visual_rect, visual_rect.height() * 0.5, 0.75));
    }
    let foreground = if prominent {
        p.on_primary
    } else if active {
        p.primary
    } else {
        p.on_surface
    };
    let scale = visual_rect.width() / response.rect.width().max(1.0);
    paint_button_glyph(ui, theme, &response, (icon, diameter, active), (visual_rect.center(), scale), foreground);
    crate::ui::tooltip::tip(response, theme, tip).on_hover_cursor(CursorIcon::PointingHand)
}

/// Содержимое и размер pill-кнопки, уже посчитанные `pill_button`.
struct PillContent<'a> {
    label: &'a str,
    icon: Option<Icon>,
    kind: ButtonKind,
    /// Подпись, разложенная в строку (по ней считался `size`).
    galley: std::sync::Arc<egui::Galley>,
    size: Vec2,
}

/// Pill-кнопка с настоящим Liquid Glass backdrop callback. Иконка и подпись остаются
/// отдельными глифами, поэтому сохраняют разный размер/шрифт и корректную доступность.
fn glass_pill_button(ui: &mut Ui, theme: &Theme, pill: PillContent) -> Response {
    let PillContent { label, icon, kind, galley, size } = pill;
    let p = &theme.palette;
    let (response, visual_rect) = egui_glass::GlassButton::new("")
        .style(crate::theme::glass::control_style(theme, kind == ButtonKind::Filled, f32::INFINITY))
        .icon()
        .min_size(size.max(vec2(GLASS_PILL_MIN_H, GLASS_PILL_MIN_H)))
        .accessible_name(label)
        .show_with(ui, |ui, resp, rect| press_button(ui, resp.id, resp, rect).0);
    if response.hovered() {
        ui.painter().add(ripple::hover_light(ui.ctx(), theme, visual_rect, visual_rect.height() * 0.5, 0.75));
    }
    let foreground = if kind == ButtonKind::Filled { p.on_primary } else { p.on_surface };
    let scale = visual_rect.width() / response.rect.width().max(1.0);
    let icon_width = if icon.is_some() { PILL_ICON_W } else { 0.0 };
    let width = galley.size().x + icon_width + 2.0 * PILL_PAD_X;
    let content = Rect::from_center_size(response.rect.center(), vec2(width, PILL_H));
    press_content(ui, PressShift::uniform(response.rect.center(), scale), |ui| {
        paint_pill_content(ui.painter(), theme, (label, icon, foreground), content);
    });
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Круглая кнопка с иконкой. Внутри уже стеклянного PlayerBar используется плоский контрол,
/// чтобы не создавать второй оптический слой поверх стекла.
pub(crate) fn icon_button(ui: &mut Ui, theme: &Theme, spec: IconButton) -> Response {
    let IconButton { icon, diameter, kind, active, tint_only, player, tip, idle_fill } = spec;
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    // Маленькая кнопка выглядит как раньше, а нажимается не меньше чем в `HIT_MIN`: раскладка не меняется.
    if diameter < HIT_MIN {
        let area = rect.expand((HIT_MIN - diameter) * 0.5);
        resp = ui.interact(area, resp.id.with("hit"), Sense::click());
    }
    let glass = theme.glass_active();
    let (mut visual_rect, mut scale) = press_button(ui, resp.id, &resp, rect);
    if player {
        let secs = if theme.settings.reduce_motion { 0.0 } else { 0.16 };
        let t = ui.ctx().animate_bool_with_time(resp.id.with("player_hover"), resp.hovered(), secs);
        if matches!(icon, Icon::Play | Icon::Pause) {
            let zoom = 1.0 + 0.10 * t;
            visual_rect = Rect::from_center_size(visual_rect.center(), visual_rect.size() * zoom);
            scale *= zoom;
        } else {
            scale *= 0.88 + 0.17 * t;
        }
    }
    let kind = if glass && player && matches!(icon, Icon::Play | Icon::Pause) { ButtonKind::Plain } else { kind };
    let idle_fill = idle_fill.filter(|_| !active);
    // На чужой заливке цвет тональной пары не годится: берём обычный цвет текста.
    let fg = if idle_fill.is_some() { theme.palette.on_surface } else { icon_button_foreground(theme, kind, active, glass) };
    let background = (kind, active && !tint_only, idle_fill);
    if glass {
        icon_button_glass(ui, theme, &resp, visual_rect, background, player);
    } else {
        icon_button_m3(ui, theme, &resp, visual_rect, background);
    }

    paint_button_glyph(ui, theme, &resp, (icon, diameter, active), (visual_rect.center(), scale), fg);
    let resp = crate::ui::tooltip::tip(resp, theme, tip).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, tip));
    resp
}

/// Размер значка обычной круглой кнопки и эталонная сторона для пропорций фигур, px.
const BUTTON_ICON: f32 = 24.0;
/// В маленьких круглых кнопках и рядом с подписью значок компактнее, px.
const SMALL_ICON: f32 = 20.0;
/// Высота паузы в эталонном значке, px.
const PAUSE_HEIGHT: f32 = 14.0;
/// Высота полоски перемотки в эталонном значке, px.
const SKIP_HEIGHT: f32 = 12.0;

/// В обеих темах фигуры и глифы рисуются в размере покоя. Масштабируем готовый рисунок, чтобы при нажатии
/// и наведении шрифт не округлялся каждый кадр до другого пикселя.
fn paint_button_glyph(
    ui: &mut Ui,
    theme: &Theme,
    resp: &Response,
    (icon, diameter, active): (Icon, f32, bool),
    (center, scale): (Pos2, f32),
    color: Color32,
) {
    let size = if diameter >= HIT_MIN { BUTTON_ICON } else { SMALL_ICON };
    let still = theme.settings.reduce_motion;
    press_content(ui, PressShift::uniform(center, scale), |ui| match icon {
        Icon::Play | Icon::Pause => {
            play_pause::paint(ui, resp.id, (center, size * PAUSE_HEIGHT / BUTTON_ICON), (icon == Icon::Play, still), color);
        }
        Icon::Lyrics => {
            let target = if active { 1.0 } else { 0.0 };
            let t = if still { target } else { ui.ctx().animate_value_with_time(resp.id.with("record"), target, 0.17) };
            let p = crate::ui::anim::cubic_bezier(crate::ui::anim::STANDARD, t);
            paint_text_record(ui.painter(), center, size, color, p);
        }
        Icon::Heart | Icon::HeartOutline => paint_heart(ui.painter(), center, size, color, icon == Icon::Heart),
        Icon::Next | Icon::Prev => {
            let state = (icon == Icon::Next, resp.clicked(), still);
            skip::paint(ui, resp.id, (center, size * SKIP_HEIGHT / BUTTON_ICON), state, color);
        }
        _ => icons::paint(theme, ui.painter(), icon, center, size, color),
    });
}

/// Геометрия Android PlayerTextToggle: лист становится пластинкой, строки замыкаются в кольцо.
fn paint_text_record(painter: &Painter, center: Pos2, size: f32, color: Color32, p: f32) {
    let scale = size / BUTTON_ICON;
    let stroke = Stroke::new(2.0 * scale, color);
    let at = |x, y| center + vec2(x, y) * scale;
    let radius = 3.0 + 6.0 * p;
    let mut outline = Vec::with_capacity(36);
    for (i, (x, y)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        for j in 0..=8 {
            let angle = (i as f32 + j as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
            outline.push(at(x * (9.0 - radius) + radius * angle.cos(), y * (9.0 - radius) + radius * angle.sin()));
        }
    }
    painter.add(egui::Shape::closed_line(outline, stroke));
    let edge = 4.0 * (1.0 - p);
    let bend = 4.0 - 0.5 * p;
    let right = 5.0 - 1.5 * p;
    for sign in [-1.0, 1.0] {
        let end = if sign < 0.0 { right } else { egui::lerp(1.0..=right, p) };
        let mut points = Vec::with_capacity(17);
        for j in -8..=8 {
            let t = (j as f32 / 8.0).abs();
            let x = if j < 0 { -right } else { end };
            points.push(at(x * t * (2.0 - t), sign * egui::lerp(bend..=edge, t * t)));
        }
        for &point in [points[0], points[16]].iter() {
            painter.circle_filled(point, scale, color);
        }
        painter.add(egui::Shape::line(points, stroke));
    }
    let middle = 5.0 * (1.0 - p);
    painter.line_segment([at(-middle, 0.0), at(middle, 0.0)], stroke);
    for x in [-middle, middle] {
        painter.circle_filled(at(x, 0.0), scale, color);
    }
}

/// Один симметричный контур для обоих состояний лайка, без обрезки по границам глифа.
fn heart_points(center: Pos2, size: f32) -> Vec<Pos2> {
    // Правая половина в координатах значка 24×24: от выемки через долю к нижнему острию.
    let curves = [
        [vec2(0.0, -5.0), vec2(3.5, -10.0), vec2(9.0, -8.0), vec2(9.0, -3.5)],
        [vec2(9.0, -3.5), vec2(9.0, 0.0), vec2(5.5, 3.5), vec2(0.0, 8.0)],
    ];
    const STEPS: usize = 10;
    let mut points = Vec::with_capacity(2 * curves.len() * STEPS);
    for [a, b, c, d] in curves {
        for i in 0..STEPS {
            let t = i as f32 / STEPS as f32;
            let s = 1.0 - t;
            let offset = a * (s * s * s) + b * (3.0 * s * s * t) + c * (3.0 * s * t * t) + d * (t * t * t);
            points.push(center + offset * (size / 24.0));
        }
    }
    points.push(center + curves[1][3] * (size / 24.0));
    for i in (1..points.len() - 1).rev() {
        let p = points[i];
        points.push(pos2(2.0 * center.x - p.x, p.y));
    }
    points
}

fn paint_heart(painter: &Painter, center: Pos2, size: f32, color: Color32, filled: bool) {
    let points = heart_points(center, size);
    if filled {
        // Веер из центра заполняет обе доли, не перекрывая выемку сверху.
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(center, color);
        for &point in &points {
            mesh.colored_vertex(point, color);
        }
        let n = points.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, i + 1, (i + 1) % n + 1);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
    painter.add(egui::Shape::closed_line(points, Stroke::new(size / 12.0, color)));
}

#[test]
fn heart_is_symmetric_and_fits_the_button_glyph() {
    let center = pos2(315.25, 42.5);
    for size in [20.0, 24.0] {
        let points = heart_points(center, size);
        for (i, point) in points.iter().enumerate() {
            let mirror = points[(points.len() - i) % points.len()];
            assert!((point.x + mirror.x - 2.0 * center.x).abs() < 0.001);
            assert_eq!(point.y, mirror.y);
            assert!((*point - center).abs().max_elem() + size / 24.0 < size / 2.0);
        }
    }
}

/// Самая маленькая область нажатия.
const HIT_MIN: f32 = 40.0;

/// Цвет иконки круглой кнопки.
fn icon_button_foreground(theme: &Theme, kind: ButtonKind, active: bool, glass: bool) -> Color32 {
    let p = &theme.palette;
    match kind {
        ButtonKind::Filled => p.on_primary,
        ButtonKind::Tonal => {
            if glass {
                p.on_surface
            } else {
                theme.on_tonal()
            }
        }
        ButtonKind::Outlined => p.primary,
        ButtonKind::Plain => {
            if active {
                p.primary
            } else {
                p.on_surface
            }
        }
    }
}

/// Круглая кнопка в Liquid Glass: заливка только у главной и включённой, без обводок и нарисованных
/// бликов (на стекле элементы плоские). Наведение и нажатие светлят кнопку; кольцо фокуса с клавиатуры остаётся.
fn icon_button_glass(
    ui: &Ui,
    theme: &Theme,
    resp: &Response,
    visual_rect: Rect,
    (kind, active, idle_fill): (ButtonKind, bool, Option<Color32>),
    player: bool,
) {
    let p = &theme.palette;
    let painter = ui.painter();
    let center = visual_rect.center();
    let r = visual_rect.width() / 2.0;
    let hot = !player && (resp.hovered() || resp.is_pointer_button_down_on());
    let hover_t = ui.ctx().animate_bool_with_time(resp.id.with("glass_hover"), hot, 0.14);
    let fill = match kind {
        ButtonKind::Filled => Some(with_alpha(p.primary, if p.dark { 224 } else { 218 })),
        ButtonKind::Tonal | ButtonKind::Outlined => Some(with_alpha(p.surface_container_high, 82)),
        ButtonKind::Plain => active.then(|| with_alpha(p.primary, 54)),
    };
    if let Some(fill) = idle_fill.or(fill) {
        if player {
            painter.circle_filled(center, r, fill);
        } else {
            crate::theme::glass::relief(ui, theme, visual_rect, r, fill);
        }
    }
    if hover_t > 0.0 {
        painter.add(ripple::hover_light(ui.ctx(), theme, visual_rect, r, hover_t));
    }
    if resp.has_focus() {
        painter.circle_stroke(center, r + 2.0, Stroke::new(1.6, with_alpha(p.primary, 220)));
    }
}

/// Круглая кнопка в Material 3: заливка по виду, слой состояния и контур.
fn icon_button_m3(
    ui: &Ui,
    theme: &Theme,
    resp: &Response,
    visual_rect: Rect,
    (kind, active, idle_fill): (ButtonKind, bool, Option<Color32>),
) {
    let p = &theme.palette;
    let painter = ui.painter();
    let r = visual_rect.width() / 2.0;
    let (bg, _) = match kind {
        ButtonKind::Filled => (Some(p.primary), p.on_primary),
        ButtonKind::Tonal => (Some(theme.tonal_fill()), theme.on_tonal()),
        ButtonKind::Outlined => (None, p.primary),
        ButtonKind::Plain => (if active { Some(with_alpha(p.primary, if p.dark { 42 } else { 34 })) } else { None }, p.on_surface),
    };
    if let Some(bg) = idle_fill.or(bg) {
        painter.circle_filled(visual_rect.center(), r, bg);
    }
    // Слой состояния: кружок от курсора (ripple.rs). Для круглой кнопки форма обрезки это сам круг.
    let circle = Rect::from_center_size(visual_rect.center(), Vec2::splat(r * 2.0));
    ripple::state_layer(ui, theme, painter, resp, circle, r);
    if kind == ButtonKind::Outlined {
        painter.circle_stroke(visual_rect.center(), r - 0.5, Stroke::new(1.0, p.outline));
    }
    if resp.has_focus() {
        painter.circle_stroke(visual_rect.center(), r + 1.5, Stroke::new(2.0, p.primary));
    }
}

/// Поставить виджет ровно в центр `center`. Размер области = размер кнопки, поэтому
/// кнопки разного диаметра оказываются на одной горизонтальной оси.
pub(crate) fn place_at<R>(ui: &mut Ui, center: Pos2, size: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    ui.scope_builder(UiBuilder::new().max_rect(rect), add).inner
}

/// Кнопка-сердечко «Нравится»: пустое сердце, если лайка нет, и залитое, если он стоит. Одна и та же в плеере
/// и в «Сейчас играет». В Liquid Glass лайк дополнительно выделяется цветом, без подложки.
pub(crate) fn like_button(ui: &mut Ui, theme: &Theme, liked: bool, diameter: f32) -> Response {
    icon_button(ui, theme, IconButton::like(theme, liked, diameter))
}

impl IconButton<'static> {
    pub(in crate::ui) fn like(theme: &Theme, liked: bool, diameter: f32) -> Self {
        let tip = if liked { "Убрать из понравившихся" } else { "Нравится" };
        let icon = if liked { Icon::Heart } else { Icon::HeartOutline };
        Self::new(icon, diameter, tip).active(liked && theme.glass_active()).tint_only(true)
    }
}

/// Боковой отступ содержимого плоской «таблетки».
const PILL_PAD_X: f32 = 18.0;
/// Скругление нажатой «таблетки» Material 3, px.
const PILL_PRESSED_RADIUS: f32 = crate::theme::radius::MEDIUM as f32;
/// Высота «таблетки» в Material 3.
const PILL_H: f32 = 40.0;
/// Наименьшая высота стеклянной «таблетки».
const GLASS_PILL_MIN_H: f32 = 44.0;

/// Место под значок в «таблетке»: сам значок (20) и просвет до подписи (8).
const PILL_ICON_W: f32 = SMALL_ICON + 8.0;

/// Кнопка-«таблетка» с текстом и необязательной иконкой.
pub(crate) fn pill_button(ui: &mut Ui, theme: &Theme, label: &str, icon: Option<Icon>, kind: ButtonKind) -> Response {
    pill_button_width(ui, theme, label, icon, (kind, None))
}

/// Та же «таблетка», но с заданной шириной (`None`: по содержимому). Значок и подпись остаются по центру кнопки:
/// так две кнопки в ряд можно растянуть ровно на ширину обложки над ними. `style`: вид кнопки и её ширина.
pub(crate) fn pill_button_width(ui: &mut Ui, theme: &Theme, label: &str, icon: Option<Icon>, style: (ButtonKind, Option<f32>)) -> Response {
    let (kind, width) = style;
    let p = &theme.palette;
    let glass = theme.glass_active();
    let fg = match kind {
        ButtonKind::Filled => p.on_primary,
        ButtonKind::Tonal if glass => p.on_surface,
        ButtonKind::Tonal => theme.on_tonal(),
        ButtonKind::Outlined => p.primary,
        ButtonKind::Plain => p.on_surface,
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), button_font(theme), fg);
    let icon_w = if icon.is_some() { PILL_ICON_W } else { 0.0 };
    let natural = vec2(galley.size().x + icon_w + 2.0 * PILL_PAD_X, PILL_H);
    let size = vec2(width.unwrap_or(natural.x), natural.y);
    if glass {
        return glass_pill_button(ui, theme, PillContent { label, icon, kind, galley, size });
    }
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let (visual_rect, scale) = press_button(ui, resp.id, &resp, rect);
    // Под нажатием «таблетка» переходит в скруглённый прямоугольник (M3 Expressive).
    let full_radius = (theme.shape_radius(ShapeRole::Full) as f32).min(visual_rect.height() * 0.5);
    let pressed = press_progress(theme, scale, rect.size().max_elem());
    let pill_radius = full_radius + (PILL_PRESSED_RADIUS.min(full_radius) - full_radius) * pressed;
    let painter = ui.painter();

    let bg = match kind {
        ButtonKind::Filled => p.primary,
        ButtonKind::Tonal => theme.tonal_fill(),
        ButtonKind::Outlined | ButtonKind::Plain => Color32::TRANSPARENT,
    };
    painter.rect_filled(visual_rect, pill_radius, bg);
    ripple::state_layer(ui, theme, painter, &resp, visual_rect, pill_radius);
    if kind == ButtonKind::Outlined {
        painter.rect_stroke(visual_rect, pill_radius, Stroke::new(1.0, p.outline), StrokeKind::Inside);
    }
    if resp.has_focus() {
        painter.rect_stroke(visual_rect.expand(2.0), pill_radius + 2.0, Stroke::new(2.0, p.primary), StrokeKind::Outside);
    }

    // Содержимое рисуется как в покое и сжимается вместе с подложкой вокруг центра.
    let content = Rect::from_center_size(rect.center(), natural);
    press_content(ui, PressShift::uniform(rect.center(), scale), |ui| {
        paint_pill_content(ui.painter(), theme, (label, icon, fg), content);
    });
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    resp
}

fn button_font(theme: &Theme) -> FontId {
    let size = theme.text_size(TextRole::LabelLarge);
    if theme.glass_active() { FontId::new(size, crate::fonts::semibold()) } else { FontId::proportional(size) }
}

/// Значок и подпись «таблетки» от левого края `rect`. Под нажатием их сжимает `press_content`.
fn paint_pill_content(painter: &Painter, theme: &Theme, (label, icon, fg): (&str, Option<Icon>, Color32), rect: Rect) {
    let mut x = rect.left() + PILL_PAD_X;
    if let Some(icon) = icon {
        icons::paint(theme, painter, icon, pos2(x + SMALL_ICON * 0.5, rect.center().y), SMALL_ICON, fg);
        x += PILL_ICON_W;
    }
    let text_galley = painter.layout_no_wrap(label.to_owned(), button_font(theme), fg);
    painter.galley(pos2(x, rect.center().y - text_galley.size().y / 2.0), text_galley, fg);
}

/// Кнопка-«таблетка» внутри окна. В Liquid Glass окно само стеклянное, поэтому у кнопки локальный рельеф: отдельное стекло
/// преломляло бы страницу под окном и выходило темнее него. В Material 3 это обычная `pill_button`.
pub(crate) fn dialog_button(ui: &mut Ui, theme: &Theme, label: &str, icon: Option<Icon>, kind: ButtonKind) -> Response {
    if !theme.glass_active() {
        return pill_button(ui, theme, label, icon, kind);
    }
    let p = &theme.palette;
    let fg = if kind == ButtonKind::Filled { p.on_primary } else { p.on_surface };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), button_font(theme), fg);
    let icon_w = if icon.is_some() { PILL_ICON_W } else { 0.0 };
    // 44 точки: тот же размер, что был у стеклянной кнопки, раскладка окна не меняется.
    let size = vec2(galley.size().x + icon_w + 2.0 * PILL_PAD_X, 40.0).max(vec2(44.0, 44.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let (visual_rect, scale) = press_button(ui, resp.id, &resp, rect);
    paint_flat_pill(ui, theme, &resp, visual_rect, kind);
    // Содержимое по центру: у кнопки с короткой подписью ширина добрана до минимальной.
    let content = rect.shrink2(vec2((size.x - galley.size().x - icon_w - 2.0 * PILL_PAD_X) * 0.5, 0.0));
    press_content(ui, PressShift::uniform(rect.center(), scale), |ui| {
        paint_pill_content(ui.painter(), theme, (label, icon, fg), content);
    });
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Подложка плоской кнопки окна по тем же правилам, что у круглых кнопок на стекле: у главной цвет темы,
/// у тональной лёгкая плёнка, простая видна только под курсором; кольцо фокуса с клавиатуры.
fn paint_flat_pill(ui: &Ui, theme: &Theme, resp: &Response, rect: Rect, kind: ButtonKind) {
    let p = &theme.palette;
    let painter = ui.painter();
    let radius = rect.height() * 0.5;
    let fill = match kind {
        ButtonKind::Filled => Some(with_alpha(p.primary, if p.dark { 224 } else { 218 })),
        ButtonKind::Tonal | ButtonKind::Outlined => Some(theme.tonal_fill()),
        ButtonKind::Plain => None,
    };
    if let Some(fill) = fill {
        crate::theme::glass::relief(ui, theme, rect, radius, fill);
    }
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    let hover_t = ui.ctx().animate_bool_with_time(resp.id.with("glass_hover"), hot, 0.14);
    if hover_t > 0.0 {
        painter.add(ripple::hover_light(ui.ctx(), theme, rect, radius, hover_t));
    }
    if resp.has_focus() {
        painter.rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(1.6, with_alpha(p.primary, 220)), StrokeKind::Outside);
    }
}
