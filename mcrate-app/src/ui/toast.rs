//! Всплывающее сообщение над мини-плеером (toast): ошибки и итоги действий видны на любом экране.
//! Появляется из-под плеера (выезд + fade) и так же уходит. Порядок слоёв не меняется: сообщение лежит в своей
//! области поверх окна, а «из-под плеера» получается обрезкой по верхнему краю плеера.

use egui::text::LayoutJob;
use egui::{
    Align2, Area, Color32, Context, CornerRadius, CursorIcon, FontId, Frame, Galley, Id, Margin, Order, Rect, Sense, Shape,
    Stroke, TextFormat, Ui, pos2, vec2,
};
use std::sync::Arc;

use super::anim::{EMPHASIZED_DECELERATE, cubic_bezier};
use super::ripple;
use super::widgets::press_button;
use crate::app::McrateApp;
use crate::icons::{self, Icon};
use crate::theme::{TextRole, Theme, glass};

/// Наибольшая ширина сообщения.
const MAX_WIDTH: f32 = 520.0;
/// Насколько сообщение уже плеера с каждой стороны: линия обрезки не должна попадать на скругления плеера.
const BAR_SIDE_MARGIN: f32 = 40.0;
/// Зазор между сообщением и плеером в конечном положении.
const GAP: f32 = 10.0;
/// Скругление карточки.
const RADIUS: u8 = 20;
/// Внутренние отступы карточки по горизонтали и вертикали.
const PAD: (i8, i8) = (14, 12);
/// Диаметр значка слева.
const BADGE: f32 = 34.0;
/// Диаметр кнопки «Закрыть».
const CLOSE: f32 = 32.0;
/// Зазор между значком, текстом и кнопкой.
const SPACING: f32 = 12.0;
/// Зазор между заголовком и подробностями.
const LINE_GAP: f32 = 2.0;
/// Сколько строк подробностей показываем; полный текст виден при наведении.
const DETAIL_ROWS: usize = 3;
/// Длительность появления и ухода, секунды.
const ENTER_SECS: f32 = 0.36;
const EXIT_SECS: f32 = 0.22;
/// Самый длинный шаг анимации за кадр: после простоя окна она не должна «перепрыгнуть» в конец.
const MAX_STEP: f32 = 1.0 / 30.0;
/// Сколько секунд висят итог действия и ошибка (пока курсор над сообщением, время не идёт).
const INFO_SECS: f64 = 5.0;
const ERROR_SECS: f64 = 10.0;
/// Так начинаются сообщения об успехе; всё остальное в `status` это ошибки.
const INFO_PREFIXES: [&str; 2] = ["Добавлено", "Ничего не добавлено"];

/// Из какого поля контроллера взято сообщение (его и очищаем при закрытии).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Source {
    Status,
    Download,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Message {
    source: Source,
    text: String,
}

impl Message {
    fn is_error(&self) -> bool {
        !INFO_PREFIXES.iter().any(|p| self.text.starts_with(p))
    }

    fn lifetime(&self) -> f64 {
        if self.is_error() { ERROR_SECS } else { INFO_SECS }
    }

    /// Заголовок и подробности: у ошибки «Что не вышло: причина» делится по первому двоеточию.
    fn parts(&self) -> (&str, Option<&str>) {
        match self.text.split_once(": ") {
            Some((title, detail)) if self.is_error() => (title, Some(detail)),
            _ => (&self.text, None),
        }
    }
}

/// Что сейчас на экране и на какой стадии анимации.
#[derive(Default)]
pub(crate) struct ToastState {
    shown: Option<Message>,
    /// 0 = спрятано под плеером, 1 = на месте.
    progress: f32,
    /// Когда убрать сообщение само (время egui, секунды).
    deadline: f64,
    /// Высота карточки в прошлом кадре: на столько она прячется под плеер.
    height: f32,
}

impl ToastState {
    /// Шаг анимации. Другое сообщение показывается только после того, как уехало прежнее.
    /// `true`: ещё движется, нужен следующий кадр.
    fn step(&mut self, wanted: Option<Message>, now: f64, dt: f32, reduce_motion: bool) -> bool {
        if self.progress <= 0.0 && self.shown != wanted {
            self.deadline = now + wanted.as_ref().map_or(0.0, Message::lifetime);
            self.shown = wanted.clone();
        }
        if self.shown.is_none() {
            return false;
        }
        let target = if self.shown == wanted { 1.0 } else { 0.0 };
        let dt = dt.min(MAX_STEP);
        self.progress = match (reduce_motion, target > 0.5) {
            (true, _) => target,
            (false, true) => (self.progress + dt / ENTER_SECS).min(1.0),
            (false, false) => (self.progress - dt / EXIT_SECS).max(0.0),
        };
        self.progress != target || self.shown != wanted
    }
}

impl McrateApp {
    /// Сообщение над мини-плеером `bar`. Зовётся из основного прохода кадра (не из страницы стекла).
    pub(crate) fn show_toast(&mut self, ctx: &Context, theme: &Theme, bar: Rect) {
        let wanted = self.wanted_toast();
        let (now, dt) = ctx.input(|i| (i.time, i.stable_dt));
        if self.toast.step(wanted, now, dt, theme.settings.reduce_motion) {
            ctx.request_repaint();
        }
        let Some(message) = self.toast.shown.clone() else { return };
        let eased = cubic_bezier(EMPHASIZED_DECELERATE, self.toast.progress);
        let slide = (1.0 - eased) * (self.toast.height + GAP);
        let width = (bar.width() - BAR_SIDE_MARGIN * 2.0).min(MAX_WIDTH);

        let area = Area::new(Id::unique("app_toast"))
            .order(Order::Middle)
            .fade_in(false)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(bar.center().x, bar.top() - GAP + slide))
            .show(ctx, |ui| {
                // Всё ниже верхнего края плеера отрезаем: так карточка выезжает из-под него.
                let mut clip = ctx.content_rect();
                clip.max.y = bar.top();
                ui.set_clip_rect(clip);
                ui.set_opacity(eased.clamp(0.0, 1.0));
                toast_card(ui, theme, &message, width)
            });
        self.toast.height = area.response.rect.height();
        self.expire_toast(ctx, &message, area.inner, area.response.contains_pointer(), now);
    }

    /// Какое сообщение должно быть на экране: сначала про загрузку, затем общее.
    fn wanted_toast(&self) -> Option<Message> {
        let download = self.ctl.download_status.clone().map(|text| Message { source: Source::Download, text });
        download.or_else(|| self.ctl.status.clone().map(|text| Message { source: Source::Status, text }))
    }

    /// Убирает сообщение по кнопке или по истечении времени.
    fn expire_toast(&mut self, ctx: &Context, message: &Message, closed: bool, hovered: bool, now: f64) {
        if hovered {
            self.toast.deadline = now + message.lifetime();
        }
        let field = match message.source {
            Source::Status => &mut self.ctl.status,
            Source::Download => &mut self.ctl.download_status,
        };
        // Поле уже сменилось: сообщение уезжает, очищать новое нельзя.
        if field.as_deref() != Some(message.text.as_str()) {
            return;
        }
        if closed || now >= self.toast.deadline {
            *field = None;
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(self.toast.deadline - now));
        }
    }
}

/// Карточка сообщения: значок, заголовок с подробностями и кнопка «Закрыть». `true`: нажали «Закрыть».
fn toast_card(ui: &mut Ui, theme: &Theme, message: &Message, width: f32) -> bool {
    let p = &theme.palette;
    let glassy = theme.glass_active();
    let slot = ui.painter().add(Shape::Noop);
    let frame = Frame::new().corner_radius(CornerRadius::same(RADIUS)).inner_margin(Margin::symmetric(PAD.0, PAD.1));
    let frame = if glassy {
        frame
    } else {
        frame.fill(p.surface_container_high).stroke(Stroke::new(1.0, p.on_surface.gamma_multiply(0.10))).shadow(ui.visuals().popup_shadow)
    };
    let shown = frame.show(ui, |ui| {
        let inner_w = width - f32::from(PAD.0) * 2.0;
        let text_w = inner_w - BADGE - CLOSE - SPACING * 2.0;
        let (title, detail) = message.parts();
        let title = wrapped(ui, title, FontId::proportional(theme.text_size(TextRole::BodyMedium)), p.on_surface, text_w);
        let small = FontId::proportional(theme.text_size(TextRole::BodySmall));
        let detail = detail.map(|d| wrapped(ui, d, small, p.on_surface_variant, text_w));
        let text_h = title.size().y + detail.as_ref().map_or(0.0, |d| LINE_GAP + d.size().y);
        let (rect, response) = ui.allocate_exact_size(vec2(inner_w, text_h.max(BADGE)), Sense::hover());

        paint_badge(ui, theme, pos2(rect.left() + BADGE / 2.0, rect.center().y), message.is_error());
        let x = rect.left() + BADGE + SPACING;
        let y = rect.center().y - text_h / 2.0;
        let title_h = title.size().y;
        ui.painter().galley(pos2(x, y), title, p.on_surface);
        if let Some(detail) = detail {
            ui.painter().galley(pos2(x, y + title_h + LINE_GAP), detail, p.on_surface_variant);
        }
        response.on_hover_text(&message.text);
        let close = Rect::from_center_size(pos2(rect.right() - CLOSE / 2.0, rect.center().y), vec2(CLOSE, CLOSE));
        close_button(ui, theme, close)
    });
    if glassy {
        glass::paint_floating(ui, theme, slot, shown.response.rect, f32::from(RADIUS));
    }
    shown.inner
}

/// Текст с переносом по ширине, не больше `DETAIL_ROWS` строк (дальше многоточие).
fn wrapped(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap.max_width = width;
    job.wrap.max_rows = DETAIL_ROWS;
    ui.painter().layout_job(job)
}

/// Круглый значок: «!» у ошибки, галочка у итога действия.
fn paint_badge(ui: &Ui, theme: &Theme, center: egui::Pos2, error: bool) {
    let p = &theme.palette;
    if error {
        ui.painter().circle_filled(center, BADGE / 2.0, p.error_container);
        ui.painter().text(center, Align2::CENTER_CENTER, "!", FontId::proportional(18.0), p.on_error_container);
    } else {
        ui.painter().circle_filled(center, BADGE / 2.0, p.primary);
        icons::paint_centered(theme, ui.painter(), Icon::Checkmark, center, 18.0, p.on_primary);
    }
}

fn close_button(ui: &mut Ui, theme: &Theme, rect: Rect) -> bool {
    let response = ui.interact(rect, ui.scope_id().with("toast_close"), Sense::click());
    let (rect, scale) = press_button(ui, response.id, &response, rect);
    let color = theme.palette.on_surface_variant;
    let tint = ripple::StateTint { color, alpha: 150 };
    let area = ripple::LayerArea { rect, corner: CLOSE / 2.0 * scale };
    ripple::state_layer_colored(ui, theme, ui.painter(), &response, area, tint);
    icons::paint_centered(theme, ui.painter(), Icon::Close, rect.center(), 18.0 * scale, color);
    response.on_hover_text("Закрыть").on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str) -> Message {
        Message { source: Source::Status, text: text.into() }
    }

    fn run(state: &mut ToastState, wanted: Option<&str>, frames: usize) {
        for _ in 0..frames {
            state.step(wanted.map(message), 0.0, 1.0 / 60.0, false);
        }
    }

    #[test]
    fn errors_are_split_and_successes_are_not() {
        let error = message("Не удалось отправить лайк: код 404: {}");
        assert_eq!(error.parts(), ("Не удалось отправить лайк", Some("код 404: {}")));
        let info = message("Добавлено треков: 5");
        assert!(!info.is_error());
        assert_eq!(info.parts(), ("Добавлено треков: 5", None));
    }

    #[test]
    fn old_message_leaves_before_the_new_one_enters() {
        let mut state = ToastState::default();
        run(&mut state, Some("первое"), 60);
        assert_eq!(state.progress, 1.0);
        run(&mut state, Some("второе"), 1);
        assert_eq!(state.shown, Some(message("первое")), "сначала уезжает прежнее");
        assert!(state.progress < 1.0);
        run(&mut state, Some("второе"), 60);
        assert_eq!((state.shown.clone(), state.progress), (Some(message("второе")), 1.0));
        run(&mut state, None, 60);
        assert_eq!((state.shown.clone(), state.progress), (None, 0.0));
    }

    #[test]
    fn reduced_motion_jumps_to_the_end() {
        let mut state = ToastState::default();
        assert!(!state.step(Some(message("ошибка")), 0.0, 1.0 / 60.0, true));
        assert_eq!(state.progress, 1.0);
    }
}
