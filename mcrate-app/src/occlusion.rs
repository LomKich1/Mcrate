//! Перекрыто ли окно другим окном целиком (браузер, видео или игра на весь экран, просто развёрнутое окно).
//!
//! Зачем: Windows не говорит приложению, что его окно перекрыли (winit на Windows не шлёт `Occluded`), а eframe
//! рисует и выводит кадры, пока окно не свёрнуто и не скрыто. Невидимое окно продолжало бы строить интерфейс и
//! гонять шейдеры стекла впустую. Поэтому проверяем сами и применяем ту же логику, что для окна в трее
//! (`background.rs`): `McrateApp::ui` ничего не строит и не просит перерисовку, движок опрашивает `logic`.
//!
//! Как проверяем (Windows): идём по окнам, лежащим выше нашего в порядке наложения (Z-order), и ищем видимое
//! окно, чья рамка целиком накрывает нашу. Не считаются: свёрнутые, скрытые DWM (окна другого виртуального
//! рабочего стола), полупрозрачные, «пропускающие» мышь (оверлеи игр и видеозахвата), служебные (подсказки,
//! панели инструментов). Если окно Mcrate в фокусе, оно не перекрыто: пользователь с ним работает.
//!
//! Чего нет: окно на другом виртуальном рабочем столе пока рисуется как обычно. Окно, перекрытое несколькими
//! окнами по частям, тоже рисуется (целиком его закрывает только одно окно).
//!
//! Остаточная нагрузка: eframe не умеет пропускать вывод кадра у видимого окна, поэтому на каждом проходе
//! (раз в `background::COVERED_TICK`) он выводит пустой кадр без единой команды рисования. Строить интерфейс
//! и считать шейдеры при этом не нужно.
//!
//! Запасной выход: запуск с переменной окружения `MCRATE_NO_OCCLUSION_CHECK=1` отключает проверку целиком.
//!
//! Не Windows: окно всегда считается неперекрытым.

use std::time::{Duration, Instant};

/// Как часто перепроверяем открытое окно. Проверка дешёвая (десяток вызовов Win32), но проходов кадра за
/// секунду бывает до сотни: на каждом из них спрашивать незачем.
const POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Запас в пикселях: окно, не дотянувшее до нашего края на столько, всё равно считается накрывающим
/// (округление координат при масштабе экрана не 100%).
const EDGE_TOLERANCE: i32 = 2;

/// Запас на число окон выше нашего, которые обходим за одну проверку. Окон на экране обычно десятки;
/// предел нужен, чтобы цикл гарантированно закончился, даже если порядок окон поменяется прямо во время обхода.
#[cfg_attr(not(windows), allow(dead_code))]
const MAX_WINDOWS_WALKED: usize = 2048;

/// Прямоугольник в пикселях виртуального рабочего стола (как `RECT` в Windows).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))] // на не-Windows нужен только тестам
pub(crate) struct ScreenRect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl ScreenRect {
    /// Лежит ли `inner` целиком внутри `self` (с запасом `EDGE_TOLERANCE` на каждой стороне).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn covers(self, inner: Self) -> bool {
        self.left <= inner.left + EDGE_TOLERANCE
            && self.top <= inner.top + EDGE_TOLERANCE
            && self.right >= inner.right - EDGE_TOLERANCE
            && self.bottom >= inner.bottom - EDGE_TOLERANCE
    }
}

/// Пора ли перепроверять перекрытие. Для уже перекрытого окна проверяем на каждом проходе: они редкие (раз в
/// `COVERED_TICK`), а чем раньше заметим, что окно открыли, тем короче пустой кадр на экране. Для открытого окна
/// проверяем не чаще `POLL_INTERVAL`. `since_last`: сколько прошло с прошлой проверки (`None`: ещё не проверяли).
fn poll_due(occluded: bool, since_last: Option<Duration>) -> bool {
    occluded || since_last.is_none_or(|elapsed| elapsed >= POLL_INTERVAL)
}

/// Следит за перекрытием главного окна. Спрашивать его: `poll` на каждом проходе `App::logic`, `is_occluded` где угодно.
pub(crate) struct OcclusionWatch {
    occluded: bool,
    checked_at: Option<Instant>,
    /// Выключено переменной `MCRATE_NO_OCCLUSION_CHECK`.
    enabled: bool,
}

impl OcclusionWatch {
    pub(crate) fn new() -> Self {
        Self { occluded: false, checked_at: None, enabled: std::env::var_os("MCRATE_NO_OCCLUSION_CHECK").is_none() }
    }

    /// Окно сейчас перекрыто другим окном целиком (по результату последней проверки).
    pub(crate) fn is_occluded(&self) -> bool {
        self.occluded
    }

    /// Перепроверяет перекрытие, если пора (см. `poll_due`).
    pub(crate) fn poll(&mut self, frame: &eframe::Frame) {
        if !self.enabled {
            return;
        }
        let now = Instant::now();
        if !poll_due(self.occluded, self.checked_at.map(|at| now.saturating_duration_since(at))) {
            return;
        }
        self.checked_at = Some(now);
        self.occluded = window_is_occluded(frame);
    }

    /// Забывает прошлый результат: окно вернули из трея, и то, что было до скрытия, уже не верно.
    pub(crate) fn reset(&mut self) {
        self.occluded = false;
        self.checked_at = None;
    }
}

#[cfg(windows)]
fn window_is_occluded(frame: &eframe::Frame) -> bool {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Some(window) = frame.winit_window() else { return false };
    let Ok(handle) = window.window_handle() else { return false };
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => win::is_occluded(win32.hwnd.get() as *mut std::ffi::c_void),
        _ => false,
    }
}

#[cfg(not(windows))]
fn window_is_occluded(_frame: &eframe::Frame) -> bool {
    false
}

/// Вызовы Win32 (user32 и dwmapi, как в `platform.rs`): без лишних зависимостей, нужно меньше десятка функций.
#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    use super::{MAX_WINDOWS_WALKED, ScreenRect};

    /// Дескриптор окна (HWND).
    type Hwnd = *mut c_void;

    /// `RECT` из windef.h.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    impl From<Rect> for ScreenRect {
        fn from(r: Rect) -> Self {
            Self { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
        }
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> Hwnd;
        fn GetWindow(window: Hwnd, command: u32) -> Hwnd;
        fn IsWindowVisible(window: Hwnd) -> i32;
        fn IsIconic(window: Hwnd) -> i32;
        fn GetWindowRect(window: Hwnd, rect: *mut Rect) -> i32;
        fn GetWindowLongW(window: Hwnd, index: i32) -> i32;
        fn GetLayeredWindowAttributes(window: Hwnd, color_key: *mut u32, alpha: *mut u8, flags: *mut u32) -> i32;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmGetWindowAttribute(window: Hwnd, attribute: u32, value: *mut c_void, size: u32) -> i32;
    }

    /// `GW_HWNDPREV`: окно, лежащее на ступень выше в порядке наложения.
    const GW_HWNDPREV: u32 = 3;
    /// `GWL_EXSTYLE`: расширенные стили окна.
    const GWL_EXSTYLE: i32 = -20;
    /// Расширенные стили из winuser.h.
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020; // мышь проходит сквозь окно
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080; // служебное окно (подсказка, панель)
    const WS_EX_LAYERED: u32 = 0x0008_0000; // окно со своей прозрачностью
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000; // окно, которое не берёт фокус (оверлей)
    /// Флаги `GetLayeredWindowAttributes`.
    const LWA_COLORKEY: u32 = 0x1; // есть «прозрачный цвет»
    const LWA_ALPHA: u32 = 0x2; // есть общая прозрачность
    /// Атрибуты DWM (dwmapi.h).
    const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9; // рамка без невидимых краёв для ресайза
    const DWMWA_CLOAKED: u32 = 14; // окно спрятано системой (другой рабочий стол, спящее UWP)

    /// Закрывает ли какое-то окно выше нашего наше окно целиком.
    pub(super) fn is_occluded(own: Hwnd) -> bool {
        // SAFETY: все вызовы только читают состояние окон по дескрипторам. Окно, закрытое во время обхода,
        // Windows отдаёт ошибкой (0 или нулевой дескриптор), а не падением; нулевой дескриптор мы проверяем.
        unsafe {
            if IsWindowVisible(own) == 0 || IsIconic(own) != 0 || GetForegroundWindow() == own {
                return false;
            }
            let Some(own_rect) = visible_bounds(own) else { return false };
            let mut above = GetWindow(own, GW_HWNDPREV);
            for _ in 0..MAX_WINDOWS_WALKED {
                if above.is_null() {
                    return false;
                }
                if hides(above, own_rect) {
                    return true;
                }
                above = GetWindow(above, GW_HWNDPREV);
            }
            false
        }
    }

    /// Накрывает ли `window` прямоугольник `own` так, что пользователь сквозь него ничего не видит.
    ///
    /// # Safety
    /// `window` должен быть дескриптором окна или нулевым (тогда вернёт `false`): см. `is_occluded`.
    unsafe fn hides(window: Hwnd, own: ScreenRect) -> bool {
        // SAFETY: см. `is_occluded`; здесь вызовы только читают состояние.
        unsafe {
            if IsWindowVisible(window) == 0 || IsIconic(window) != 0 {
                return false;
            }
            // Сначала дешёвая проверка: рамка `GetWindowRect` включает невидимые края и не меньше видимой, так
            // что если она не накрывает наше окно, видимая точно не накроет. Отсекает почти все окна.
            let mut raw = Rect::default();
            if GetWindowRect(window, &mut raw) == 0 || !ScreenRect::from(raw).covers(own) {
                return false;
            }
            let Some(bounds) = visible_bounds(window) else { return false };
            bounds.covers(own) && !lets_view_through(window)
        }
    }

    /// Видимая рамка окна: без невидимых краёв для ресайза, которые Windows 10/11 добавляет в `GetWindowRect`.
    ///
    /// # Safety
    /// См. `hides`.
    unsafe fn visible_bounds(window: Hwnd) -> Option<ScreenRect> {
        let mut rect = Rect::default();
        // SAFETY: `rect` живёт до конца вызова, размер передан верный; при ошибке DWM берём обычную рамку.
        unsafe {
            let status = DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut rect).cast(), size_of::<Rect>() as u32);
            if status != 0 && GetWindowRect(window, &mut rect) == 0 {
                return None;
            }
        }
        Some(rect.into())
    }

    /// Окно, сквозь которое пользователь всё равно видит наше или которое он не видит сам: оверлей, подсказка,
    /// полупрозрачное окно, окно другого рабочего стола.
    ///
    /// # Safety
    /// См. `hides`.
    unsafe fn lets_view_through(window: Hwnd) -> bool {
        // SAFETY: все указатели ведут на локальные переменные, которые живут до конца вызова.
        unsafe {
            let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
            if style & (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) != 0 {
                return true;
            }
            if style & WS_EX_LAYERED != 0 {
                // Непрозрачным считаем окно только с полной общей прозрачностью и без «прозрачного цвета».
                // Окно с попиксельной прозрачностью (`UpdateLayeredWindow`) на этот вызов отвечает ошибкой:
                // про него не знаем ничего, значит, не считаем накрывающим.
                let (mut color_key, mut alpha, mut flags) = (0u32, 0u8, 0u32);
                let ok = GetLayeredWindowAttributes(window, &mut color_key, &mut alpha, &mut flags) != 0;
                let opaque = ok && flags & LWA_COLORKEY == 0 && (flags & LWA_ALPHA == 0 || alpha == u8::MAX);
                if !opaque {
                    return true;
                }
            }
            let mut cloaked = 0u32;
            let status = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
            status == 0 && cloaked != 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> ScreenRect {
        ScreenRect { left, top, right, bottom }
    }

    #[test]
    fn a_larger_window_covers_a_smaller_one_but_not_the_other_way_round() {
        let screen = rect(0, 0, 1920, 1080);
        let player = rect(100, 100, 1280, 860);
        assert!(screen.covers(player));
        assert!(!player.covers(screen));
    }

    #[test]
    fn two_maximized_windows_cover_each_other() {
        let work_area = rect(0, 0, 1920, 1040);
        assert!(work_area.covers(work_area));
    }

    #[test]
    fn a_window_that_misses_an_edge_by_more_than_the_tolerance_does_not_cover() {
        let own = rect(0, 0, 1920, 1080);
        assert!(rect(EDGE_TOLERANCE, 0, 1920, 1080).covers(own), "в пределах запаса");
        assert!(!rect(EDGE_TOLERANCE + 1, 0, 1920, 1080).covers(own), "слева не дотянул");
        assert!(!rect(0, EDGE_TOLERANCE + 1, 1920, 1080).covers(own), "сверху не дотянул");
        assert!(!rect(0, 0, 1920 - EDGE_TOLERANCE - 1, 1080).covers(own), "справа не дотянул");
        assert!(!rect(0, 0, 1920, 1080 - EDGE_TOLERANCE - 1).covers(own), "снизу не дотянул");
    }

    #[test]
    fn windows_on_different_monitors_do_not_cover_each_other() {
        // Второй монитор правее первого: координаты рабочего стола продолжаются.
        let first = rect(0, 0, 1920, 1080);
        let player_on_second = rect(2000, 100, 3000, 800);
        assert!(!first.covers(player_on_second));
    }

    #[test]
    fn an_open_window_is_rechecked_by_the_interval_and_an_occluded_one_every_time() {
        let early = Some(POLL_INTERVAL / 2);
        let late = Some(POLL_INTERVAL);
        assert!(poll_due(false, None), "первая проверка сразу");
        assert!(!poll_due(false, early), "открытое окно: не чаще интервала");
        assert!(poll_due(false, late));
        assert!(poll_due(true, early), "перекрытое окно: на каждом проходе");
    }
}
