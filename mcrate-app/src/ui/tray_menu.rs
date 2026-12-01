//! Меню иконки в трее в цветах приложения.
//!
//! Системное меню Windows перекрасить нельзя, поэтому по правому клику по иконке (`TrayCommand::OpenMenu`) приложение
//! открывает своё маленькое окно без рамки: тот же вид, что у меню трека (Material 3 или Liquid Glass), цвета и тёмная
//! или светлая тема текущие. Окно не показывается в панели задач, лежит поверх остальных и закрывается, как обычное
//! меню: выбором пункта, Esc или щелчком вне него (потеря фокуса).
//!
//! Главное окно при этом может быть скрыто. eframe не вызывает `App::ui` у скрытого окна, а окно меню объявляется
//! оттуда, поэтому, пока меню открыто, `background.rs` просит `RequestPaintWhileHidden`. Как только окно меню
//! появилось, eframe сам продолжает гонять `ui` ради видимого дочернего окна.
//!
//! Окно меню обязано быть отложенным (`show_viewport_deferred`), а не немедленным (`show_viewport_immediate`).
//! В eframe 0.37 кадр скрытого окна, запущенный по таймеру (`new_events`), идёт без доступа к циклу событий:
//! немедленное окно тогда не создаётся, и egui паникует («the user callback was never called»), приложение
//! закрывается. Отложенное окно eframe создаёт сам в начале следующего кадра. Оно рисуется отдельно от приложения,
//! поэтому выбор пользователя передаётся через общую ячейку `Feedback`, после чего будим главное окно.
//!
//! Положение: правый край меню у курсора в момент клика; меню над ним, если панель задач внизу, и под ним, если
//! вверху; от краёв экрана отступ. Координаты клика приходят в физических пикселях, окну нужны точки egui: делим на `pixels_per_point`
//! (масштаб экрана Windows, умноженный на «Размер текста» из настроек). Тем же числом eframe умножает обратно.
//!
//! Вид и появление как у меню трея Telegram Desktop (`Ui::PopupMenu`, lib_ui): компактные пункты, меню растёт из угла
//! у курсора за 500 мс (`panel_reveal.rs`; в Telegram 200). Окно создаётся сразу полного размера в конечном месте
//! (`place.pos`, та же позиция подтверждается каждый кадр показа) и за показ не двигается и не меняет размер. Растёт только видимая область внутри него: egui рисует скруглённую
//! рамку нужного размера, а содержимое обрезается по ней и открывается как под шторкой. Окно прозрачное, поэтому
//! `McrateApp::clear_color` обязан быть полностью прозрачным.
//!
//! Окно создаётся скрытым и показывается из главного окна уже на месте и с отключёнными системными переходами
//! (`dwm::disable_transitions`): иначе Windows проигрывает анимацию появления окна (из прозрачности и со сдвигом), и
//! полноразмерное окно «вылетает» к своему месту поверх нашей анимации.
//!
//! Ни рамки, ни тени, ни разделителей между пунктами у меню нет. Скругление рисует egui: окно прозрачное, а фон
//! карточки скруглённый (`POPUP_CORNER_RADIUS`) и растёт вместе с видимой областью.
//!
//! Откуда брались системная рамка и тень: `egui-winit` для каждого окна без декораций просит у `winit` «тень
//! безрамочного окна». Тогда `winit` оставляет окну стили `WS_CAPTION | WS_BORDER` и сдвигает клиентскую область на
//! 1 пиксель (`WM_NCCALCSIZE`), чтобы DWM (оконный менеджер Windows) нарисовал тень и обводку Windows 11. Мы отказываемся
//! от этого через `with_has_shadow(false)`; настройку читает наша копия `egui-winit` (`vendor/egui-winit/MCRATE.md`).
//! Так же устроено меню трея Telegram: безрамочное окно без системной тени (`Qt::NoDropShadowWindowHint`). Заодно
//! `dwm::disable_transitions` гасит обводку и системное скругление (запас на случай, если DWM их всё же рисует).
//! Закрывается меню сразу: плавного исчезновения у окна нет (в Telegram оно есть).

use std::sync::{Arc, Mutex, PoisonError};

use egui::{
    CentralPanel, Color32, Context, CornerRadius, Frame, Key, Pos2, Rect, Shadow, Stroke, Ui, UiBuilder, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId, vec2,
};

use crate::app::McrateApp;
use crate::icons::Icon;
use crate::theme::Theme;
use crate::tray::TrayCommand;
use crate::ui::panel_reveal::{self, Origin, Reveal};
use crate::ui::track_menu::{ItemSize, MENU_PADDING, glass_frame, m3_frame, menu_item_sized};
use crate::theme::TextRole;

/// Ширина меню (в Telegram от 156 до 300 по тексту; здесь одна, под самую длинную подпись).
const ITEM_WIDTH: f32 = 208.0;
/// Высота пункта: у Telegram отступы 8 и 7 плюс строка 13 px, около 32.
const ITEM_HEIGHT: f32 = 32.0;
/// Размер значка пункта и его отступ от левого края.
const ITEM_ICON_SIZE: f32 = 18.0;
const ITEM_ICON_INSET: f32 = 14.0;
/// Отступ окна от края экрана и от курсора, пт.
const SCREEN_MARGIN: f32 = 8.0;
const CURSOR_GAP: f32 = 12.0;
/// Скругление углов меню, точки (как у системных меню Windows 11, 8 px).
const POPUP_CORNER_RADIUS: u8 = 8;
/// Заголовок окна меню (на экране не виден): по нему находится окно (`dwm::disable_transitions`), поэтому он не как у главного.
const MENU_TITLE: &str = "Mcrate: меню трея";
/// Сколько секунд ждать, пока меню получит фокус. Не получило: закрываем само, иначе щелчок вне него не заметить.
const FOCUS_TIMEOUT_SECS: f64 = 2.0;
/// Сколько секунд ждать окно меню, чтобы отключить ему системные переходы. Не нашли: показываем как есть, иначе
/// скрытое окно так и осталось бы скрытым.
const WINDOW_WAIT_SECS: f64 = 0.3;

/// Открытое меню трея.
pub(crate) struct OpenTrayMenu {
    /// Левый верхний угол окна, когда оно раскрыто целиком, логические точки экрана.
    pos: Pos2,
    /// Угол, из которого меню растёт: ближайший к курсору, он при показе не двигается.
    origin: Origin,
    /// Когда открыли (время egui, с).
    opened_at: f64,
    /// Что сообщило окно меню.
    feedback: Arc<Mutex<Feedback>>,
}

/// Что произошло в окне меню: оно пишет сюда, главное окно читает.
#[derive(Clone, Copy, Default)]
struct Feedback {
    /// Окно уже получало фокус (после этого его потеря значит «щёлкнули вне меню»).
    had_focus: bool,
    /// Время egui (с) первого кадра окна: с него идёт показ.
    shown_at: Option<f64>,
    /// Окно показано на экране (до этого оно скрыто, см. `show_window_when_ready`).
    window_shown: bool,
    /// Меню пора закрыть.
    done: bool,
    /// Выбранный пункт.
    chosen: Option<TrayCommand>,
}

impl Feedback {
    /// Учесть кадр окна меню. `dismissed`: нажали Esc или Windows просит закрыть окно.
    fn record(&mut self, chosen: Option<TrayCommand>, focused: Option<bool>, dismissed: bool) {
        self.had_focus |= focused == Some(true);
        let lost_focus = self.had_focus && focused == Some(false);
        self.chosen = self.chosen.or(chosen);
        self.done |= self.chosen.is_some() || dismissed || lost_focus;
    }
}

/// Один пункт меню.
struct Entry {
    command: TrayCommand,
    icon: Icon,
    label: &'static str,
}

/// Пункты по порядку. Подпись и значок паузы зависят от того, играет ли музыка.
fn entries(playing: bool) -> [Entry; 5] {
    let (pause_icon, pause_label) = if playing { (Icon::Pause, "Пауза") } else { (Icon::Play, "Играть") };
    [
        Entry { command: TrayCommand::Show, icon: Icon::Home, label: "Открыть Mcrate" },
        Entry { command: TrayCommand::TogglePause, icon: pause_icon, label: pause_label },
        Entry { command: TrayCommand::Previous, icon: Icon::Prev, label: "Предыдущий трек" },
        Entry { command: TrayCommand::Next, icon: Icon::Next, label: "Следующий трек" },
        Entry { command: TrayCommand::Quit, icon: Icon::Close, label: "Выход" },
    ]
}

/// Размер пункта в меню трея; подпись как основной текст средней величины темы.
fn item_size(theme: &Theme) -> ItemSize {
    ItemSize {
        width: ITEM_WIDTH,
        height: ITEM_HEIGHT,
        icon: ITEM_ICON_SIZE,
        inset: ITEM_ICON_INSET,
        text: Some(theme.text_size(TextRole::BodyMedium)),
    }
}

/// Размер раскрытого окна меню: пункты и отступы карточки.
fn menu_size(entries: &[Entry]) -> Vec2 {
    let height = entries.len() as f32 * ITEM_HEIGHT + 2.0 * f32::from(MENU_PADDING);
    vec2(ITEM_WIDTH, height)
}

/// Где поставить окно меню (левый верхний угол в точках egui). `cursor`: физические пиксели, `scale`: пикселей в
/// одной точке, `monitor`: размер экрана в точках, если известен.
fn menu_origin(cursor: (i32, i32), scale: f32, monitor: Option<Vec2>, size: Vec2) -> Pos2 {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let at = Pos2::new(cursor.0 as f32 / scale, cursor.1 as f32 / scale);
    let (screen_w, screen_h) = monitor.map_or((f32::INFINITY, f32::INFINITY), |m| (m.x, m.y));
    let x = (at.x - size.x).clamp(SCREEN_MARGIN, (screen_w - size.x - SCREEN_MARGIN).max(SCREEN_MARGIN));
    // Панель задач чаще внизу: меню над курсором. Курсор в верхней половине экрана: панель вверху, меню под ним.
    let taskbar_at_top = screen_h.is_finite() && at.y < screen_h / 2.0;
    let y = if taskbar_at_top {
        (at.y + CURSOR_GAP).min((screen_h - size.y - SCREEN_MARGIN).max(SCREEN_MARGIN))
    } else {
        (at.y - size.y - CURSOR_GAP).max(SCREEN_MARGIN)
    };
    Pos2::new(x, y)
}

/// Из какого угла растёт меню: из ближайшего к курсору. `pos`: итог `menu_origin`, `size`: размер раскрытого окна.
/// Меню над курсором (панель задач внизу): растёт от нижнего края; правый край у курсора: от правого.
fn reveal_origin(cursor: (i32, i32), scale: f32, pos: Pos2, size: Vec2) -> Origin {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (at_x, at_y) = (cursor.0 as f32 / scale, cursor.1 as f32 / scale);
    // Полпикселя запаса на округление.
    Origin { right: pos.x + size.x <= at_x + 0.5, bottom: pos.y + size.y <= at_y + 0.5 }
}

impl McrateApp {
    /// Открывает меню у курсора (правый клик по иконке). Если меню уже открыто, переносит его.
    pub(crate) fn open_tray_menu(&mut self, ctx: &Context, cursor: (i32, i32)) {
        let scale = ctx.pixels_per_point(); // учитывает и масштаб Windows, и zoom_factor («Размер текста»)
        let monitor = ctx.input(|i| i.viewport().monitor_size);
        let size = menu_size(&entries(self.ctl.is_playing()));
        let pos = menu_origin(cursor, scale, monitor, size);
        let origin = reveal_origin(cursor, scale, pos, size);
        self.tray_menu = Some(OpenTrayMenu { pos, origin, opened_at: ctx.input(|i| i.time), feedback: Arc::default() });
        ctx.request_repaint();
    }

    /// Открыто ли меню (пока открыто, скрытому главному окну нужно рисовать кадры, см. `background.rs`).
    pub(crate) fn tray_menu_is_open(&self) -> bool {
        self.tray_menu.is_some()
    }

    /// Выполняет выбранное в меню, а пока оно открыто, объявляет его окно. Раз за кадр из `App::ui`.
    pub(crate) fn show_tray_menu(&mut self, ctx: &Context, theme: &Theme) {
        let Some(open) = &self.tray_menu else { return };
        let feedback = *lock(&open.feedback);
        let never_focused = !feedback.had_focus && ctx.input(|i| i.time) - open.opened_at > FOCUS_TIMEOUT_SECS;
        if feedback.done || never_focused {
            self.tray_menu = None; // окно не объявляем: egui закроет его
            ctx.request_repaint();
            if let Some(command) = feedback.chosen {
                self.run_tray_command(ctx, command);
            }
            return;
        }
        let playing = self.ctl.is_playing();
        declare_menu_window(ctx, theme, open, playing);
        show_window_when_ready(ctx, open, menu_size(&entries(playing)));
    }
}

/// Где окно меню стоит раскрытым и из какого угла растёт.
#[derive(Clone, Copy)]
struct Placement {
    pos: Pos2,
    origin: Origin,
}

/// Объявляет отложенное окно меню на этот кадр.
///
/// Окно создаётся сразу полного размера и в конечном месте (`place.pos`), и за показ ни то ни другое не меняется.
/// Позиция при создании одна и та же с конечной: `with_position(place.pos)` её задаёт, а `menu_window` на каждом кадре
/// показа подтверждает командой `OuterPosition(place.pos)`: при создании egui-winit переводит точки в пиксели по
/// масштабу монитора, который лишь угадывает, и окно может встать не там, пока позицию не подтвердят.
fn declare_menu_window(ctx: &Context, theme: &Theme, open: &OpenTrayMenu, playing: bool) {
    let id = ViewportId::from_hash_of("mcrate_tray_menu");
    let place = Placement { pos: open.pos, origin: open.origin };
    let full = menu_size(&entries(playing));
    let builder = ViewportBuilder::default()
        .with_title(MENU_TITLE)
        .with_inner_size(full)
        .with_position(place.pos)
        .with_visible(false) // покажем из `show_window_when_ready`, когда отключим окну системные переходы
        .with_decorations(false)
        .with_has_shadow(false) // без этого egui-winit просит у Windows тень и рамку для окна без декораций
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_active(true);
    let (theme, feedback) = (theme.clone(), Arc::clone(&open.feedback));
    ctx.show_viewport_deferred(id, builder, move |ui, _class| menu_window(ui, &theme, playing, &feedback, place));
    if !lock(&open.feedback).had_focus {
        ctx.request_repaint_of(id); // пока окно не получило фокус, не даём ему застыть пустым
    }
}

/// Показывает скрытое окно меню, когда оно уже создано: сначала отключает ему системные переходы, потом отправляет
/// размер и позицию (те же, что при создании) и только после этого делает видимым. Так окно сразу стоит на месте без
/// анимации Windows. Вызывается из главного окна: скрытое окно меню само не рисуется, пока его не показали.
fn show_window_when_ready(ctx: &Context, open: &OpenTrayMenu, full: Vec2) {
    let waited = ctx.input(|i| i.time) - open.opened_at;
    let mut feedback = lock(&open.feedback);
    if feedback.window_shown {
        return;
    }
    if !dwm::disable_transitions(MENU_TITLE) && waited < WINDOW_WAIT_SECS {
        ctx.request_repaint(); // окна ещё нет: eframe создаёт его в начале следующего кадра
        return;
    }
    feedback.window_shown = true;
    drop(feedback);
    let id = ViewportId::from_hash_of("mcrate_tray_menu");
    ctx.send_viewport_cmd_to(id, ViewportCommand::InnerSize(full));
    ctx.send_viewport_cmd_to(id, ViewportCommand::OuterPosition(open.pos));
    ctx.send_viewport_cmd_to(id, ViewportCommand::Visible(true));
    ctx.request_repaint_of(id);
}

/// Системное оформление окна меню (Windows): переходы, обводка, скругление.
#[cfg(windows)]
#[allow(unsafe_code)]
mod dwm {
    use std::ffi::c_void;

    /// `DWMWA_TRANSITIONS_FORCEDISABLED`: не проигрывать анимацию показа и скрытия окна.
    const TRANSITIONS_FORCEDISABLED: u32 = 3;
    /// `DWMWA_WINDOW_CORNER_PREFERENCE` со значением `DWMWCP_DONOTROUND`: системное скругление не нужно, углы рисует egui.
    const WINDOW_CORNER_PREFERENCE: u32 = 33;
    const CORNER_DO_NOT_ROUND: u32 = 1;
    /// `DWMWA_BORDER_COLOR` со значением `DWMWA_COLOR_NONE`: обводку Windows 11 не рисовать.
    const BORDER_COLOR: u32 = 34;
    const COLOR_NONE: u32 = 0xFFFF_FFFE;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class_name: *const u16, window_name: *const u16) -> *mut c_void;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: *mut c_void, attribute: u32, value: *const c_void, size: u32) -> i32;
    }

    /// Оформляет окно с таким заголовком: без системных переходов, обводки и скругления. `false`: окна ещё нет.
    /// Атрибуты, которых нет в этой Windows (до 11), DWM просто отклоняет, ошибку пропускаем.
    pub(super) fn disable_transitions(title: &str) -> bool {
        let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` оканчивается нулём и живёт до конца вызова; найденный дескриптор только передаётся в DWM,
        // а значения атрибутов (4 байта) живут до конца каждого вызова.
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
            if hwnd.is_null() {
                return false;
            }
            for (attribute, value) in [
                (TRANSITIONS_FORCEDISABLED, 1u32),
                (WINDOW_CORNER_PREFERENCE, CORNER_DO_NOT_ROUND),
                (BORDER_COLOR, COLOR_NONE),
            ] {
                DwmSetWindowAttribute(hwnd, attribute, std::ptr::from_ref(&value).cast(), size_of::<u32>() as u32);
            }
            true
        }
    }
}

/// Не Windows: переходов отключать нечего, окно можно показывать сразу.
#[cfg(not(windows))]
mod dwm {
    pub(super) fn disable_transitions(_title: &str) -> bool {
        true
    }
}

/// Кадр окна меню.
fn menu_window(ui: &mut Ui, theme: &Theme, playing: bool, feedback: &Mutex<Feedback>, place: Placement) {
    if !lock(feedback).had_focus {
        ui.ctx().send_viewport_cmd(ViewportCommand::Focus); // чтобы потеря фокуса означала «щёлкнули вне меню»
    }
    let entries = entries(playing);
    let shown = advance_reveal(ui.ctx(), theme, feedback, menu_size(&entries));
    if !shown.finished {
        // Та же позиция, что при создании и в конце: окно за показ не двигается (размер тоже не трогаем).
        ui.ctx().send_viewport_cmd(ViewportCommand::OuterPosition(place.pos));
    }
    let chosen = draw_menu(ui, theme, &entries, place.origin, shown);
    let (focused, close_requested) = ui.input(|i| (i.viewport().focused, i.viewport().close_requested()));
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    let done = {
        let mut feedback = lock(feedback);
        feedback.record(chosen, focused, escape || close_requested);
        feedback.done
    };
    if done {
        ui.ctx().request_repaint_of(ViewportId::ROOT); // главное окно выполнит выбор и закроет меню
    }
}

/// Показ на этот кадр.
#[derive(Clone, Copy)]
struct Shown {
    /// Размер видимой рамки и прозрачность содержимого.
    reveal: Reveal,
    /// Показ закончен: рамка стала окном целиком.
    finished: bool,
}

/// Ведёт показ: считает рамку на этот момент и просит следующий кадр, пока показ не кончился. Окно не трогает.
fn advance_reveal(ctx: &Context, theme: &Theme, feedback: &Mutex<Feedback>, full: Vec2) -> Shown {
    let now = ctx.input(|i| i.time);
    let shown_at = *lock(feedback).shown_at.get_or_insert(now);
    // «Уменьшить движение»: сразу раскрытое меню.
    let progress = if theme.settings.reduce_motion { 1.0 } else { panel_reveal::progress(now - shown_at) };
    let finished = progress >= 1.0;
    if !finished {
        ctx.request_repaint();
    }
    Shown { reveal: panel_reveal::reveal(progress, full), finished }
}

/// Замок на ячейку; после паники в другом кадре берём значение как есть.
fn lock(feedback: &Mutex<Feedback>) -> std::sync::MutexGuard<'_, Feedback> {
    feedback.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Карточка меню и пункты в ней. Возвращает выбранную команду. Карточка полного размера неподвижна: окно того же
/// размера и стоит там, где меню раскрыто, а видна лишь её часть `shown.reveal.size`, прижатая к углу `origin`.
/// Фон (скруглённый, без рамки и тени) и содержимое обрезаются по этой части, как у Telegram: меню открывается, а не
/// едет. `reveal.opacity`: прозрачность содержимого; сам фон не делаем прозрачным.
fn draw_menu(ui: &mut Ui, theme: &Theme, entries: &[Entry], origin: Origin, shown: Shown) -> Option<TrayCommand> {
    let base = if theme.glass_active() { glass_frame(theme) } else { m3_frame(theme) };
    let fill = base.fill;
    // Фон рисуем сами, поэтому у рамки остаются только отступы: ни заливки, ни углов, ни линии, ни тени.
    let layout = base.fill(Color32::TRANSPARENT).corner_radius(CornerRadius::ZERO).stroke(Stroke::NONE).shadow(Shadow::NONE);
    let item = item_size(theme);
    let full = menu_size(entries);
    CentralPanel::default()
        .frame(Frame::NONE)
        .show(ui, |ui| {
            let card = Rect::from_min_size(ui.max_rect().min, full);
            let visible = panel_reveal::visible_rect(origin, card, shown.reveal.size);
            ui.painter().rect_filled(visible, CornerRadius::same(POPUP_CORNER_RADIUS), fill);
            ui.scope_builder(UiBuilder::new().max_rect(card), |ui| {
                // Пункты вне видимой части не видны и не нажимаются: egui не считает их под курсором за обрезкой.
                ui.set_clip_rect(ui.clip_rect().intersect(visible));
                layout
                    .show(ui, |ui| {
                        ui.set_opacity(shown.reveal.opacity);
                        ui.set_width(item.width);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let mut chosen = None;
                        for entry in entries {
                            if menu_item_sized(ui, theme, entry.icon, entry.label, item) {
                                chosen = Some(entry.command);
                            }
                        }
                        chosen
                    })
                    .inner
            })
            .inner
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Vec2 = vec2(1920.0, 1080.0);

    fn size() -> Vec2 {
        menu_size(&entries(false))
    }

    #[test]
    fn menu_with_taskbar_at_bottom_opens_above_cursor() {
        let s = size();
        let pos = menu_origin((1800, 1060), 1.0, Some(SCREEN), s);
        assert!(pos.y + s.y <= 1060.0, "меню целиком над курсором");
        assert!(pos.y >= SCREEN_MARGIN);
    }

    #[test]
    fn menu_with_taskbar_at_top_opens_below_cursor() {
        let s = size();
        let pos = menu_origin((1800, 20), 1.0, Some(SCREEN), s);
        assert!(pos.y >= 20.0, "меню под курсором");
    }

    #[test]
    fn menu_right_edge_is_at_cursor() {
        let s = size();
        let pos = menu_origin((1500, 1060), 1.0, Some(SCREEN), s);
        assert_eq!(pos.x + s.x, 1500.0);
        assert_eq!(pos.y + s.y, 1060.0 - CURSOR_GAP);
    }

    #[test]
    fn menu_stays_inside_the_screen_horizontally() {
        let s = size();
        let right = menu_origin((1919, 1060), 1.0, Some(SCREEN), s);
        assert!(right.x + s.x <= SCREEN.x - SCREEN_MARGIN + 0.01);
        let left = menu_origin((0, 1060), 1.0, Some(SCREEN), s);
        assert_eq!(left.x, SCREEN_MARGIN);
    }

    #[test]
    fn physical_pixels_are_divided_by_screen_scale() {
        // Экран 3840x2160 при масштабе 2 это 1920x1080 точек; курсор в (3000, 2100) пикселей это (1500, 1050) точек.
        let s = size();
        let pos = menu_origin((3000, 2100), 2.0, Some(SCREEN), s);
        assert!((pos.x + s.x - 1500.0).abs() < 0.01);
        assert!(pos.y + s.y <= 1050.0);
    }

    #[test]
    fn unknown_monitor_still_gives_a_sane_position() {
        let s = size();
        let pos = menu_origin((500, 400), 1.0, None, s);
        assert!(pos.x >= SCREEN_MARGIN && pos.y >= SCREEN_MARGIN);
        assert_eq!(menu_origin((500, 400), 0.0, None, s), pos, "нулевой масштаб считается за 1");
    }

    #[test]
    fn menu_closes_on_focus_loss_only_after_it_had_focus() {
        let mut feedback = Feedback::default();
        feedback.record(None, Some(false), false);
        assert!(!feedback.done, "фокуса ещё не было");
        feedback.record(None, Some(true), false);
        assert!(!feedback.done);
        feedback.record(None, Some(false), false);
        assert!(feedback.done);
    }

    #[test]
    fn chosen_item_is_kept_until_the_main_window_reads_it() {
        let mut feedback = Feedback::default();
        feedback.record(Some(TrayCommand::Quit), Some(true), false);
        feedback.record(None, Some(false), false);
        assert!(feedback.done);
        assert_eq!(feedback.chosen, Some(TrayCommand::Quit));
    }

    #[test]
    fn pause_item_follows_playback_state() {
        assert_eq!(entries(true)[1].label, "Пауза");
        assert_eq!(entries(false)[1].label, "Играть");
        assert!(entries(true).iter().all(|e| e.command != TrayCommand::OpenMenu { x: 0, y: 0 }));
    }

    #[test]
    fn menu_size_counts_items_and_padding() {
        let e = entries(false);
        let expected_h = 5.0 * ITEM_HEIGHT + 2.0 * f32::from(MENU_PADDING);
        assert_eq!(menu_size(&e), vec2(ITEM_WIDTH, expected_h));
    }

    #[test]
    fn menu_grows_from_the_corner_nearest_to_the_cursor() {
        let s = size();
        // Панель задач внизу справа: меню над курсором, правый край у курсора.
        let pos = menu_origin((1800, 1060), 1.0, Some(SCREEN), s);
        assert_eq!(reveal_origin((1800, 1060), 1.0, pos, s), Origin { right: true, bottom: true });
        // Панель вверху: меню под курсором.
        let pos = menu_origin((1800, 20), 1.0, Some(SCREEN), s);
        assert_eq!(reveal_origin((1800, 20), 1.0, pos, s), Origin { right: true, bottom: false });
        // Курсор у левого края: меню сдвинуто вправо, ближайший угол левый.
        let pos = menu_origin((10, 1060), 1.0, Some(SCREEN), s);
        assert_eq!(reveal_origin((10, 1060), 1.0, pos, s), Origin { right: false, bottom: true });
    }

    #[test]
    fn reveal_origin_accounts_for_screen_scale() {
        let s = size();
        let pos = menu_origin((3000, 2100), 2.0, Some(SCREEN), s);
        assert_eq!(reveal_origin((3000, 2100), 2.0, pos, s), Origin { right: true, bottom: true });
    }
}
