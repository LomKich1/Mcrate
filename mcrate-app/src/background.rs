//! Работа в фоне: окно скрывается в трей, музыка продолжает играть.
//!
//! Что здесь решается:
//! - Кнопка закрытия окна (крестик, Alt+F4) прячет окно в трей, если включён переключатель
//!   «Сворачивать в трей при закрытии» (`Preferences::background_play`) и иконка в трее создалась.
//!   Иначе приложение закрывается как раньше.
//! - Настоящий выход: пункт «Выход» в меню иконки.
//! - Команды иконки и глобальные медиаклавиши выполняются и при скрытом окне.
//! - Повторный запуск приложения показывает это окно (`single_instance.rs`).
//!
//! Как это работает с eframe 0.37: пока окно скрыто (`ViewportCommand::Visible(false)`), он не рисует интерфейс
//! и не вызывает `App::ui`, но на каждый `request_repaint` зовёт `App::logic`. Поэтому всё, что должно жить в
//! фоне, вызывается из `logic` (`McrateApp::background_logic`). В обычном режиме `logic` идёт в том же проходе
//! прямо перед `ui`. Читать клавиатуру и мышь в `logic` нельзя: у скрытого окна egui отдаёт там события
//! последнего показанного кадра, команды сработали бы повторно. Поэтому ввод остаётся в `ui` (ui/shortcuts.rs).
//!
//! Пока окно скрыто, никто не зовёт `ui`, а значит и `Controller::tick`, который забирает события движка. Его
//! вызывает `background_logic` по таймеру (`HIDDEN_TICK`), пока окно скрыто.
//!
//! Окно, свёрнутое в панель задач (кнопка «свернуть»), eframe тоже считает невидимым и `ui` для него не зовёт, так что
//! для меню иконки и опроса движка оно приравнено к окну в трее (`window_is_minimized`).
//!
//! Окно, перекрытое другим окном целиком (`occlusion.rs`), ведёт себя так же, только eframe про него не знает и
//! зовёт `ui` сам: `McrateApp::ui` сразу выходит, а `background_logic` тикает движок по таймеру (`COVERED_TICK`).

use std::time::Duration;

use eframe::egui::{Context, ViewportCommand};

use crate::app::{McrateApp, View};
use crate::tray::{TrayCommand, tooltip_text};
use crate::ui::format::artists_text;
use crate::ui::shortcuts::Shortcut;

/// Как часто пробуждаем скрытое окно, чтобы забрать события движка и обновить подсказку иконки.
const HIDDEN_TICK: Duration = Duration::from_millis(500);

/// То же для окна, перекрытого другим окном. Короче, чем `HIDDEN_TICK`: у перекрытого окна eframe выводит пустой
/// кадр на каждом проходе, и если перекрытие снимут без единого события окну (закрыли верхнее окно), на экране
/// остаётся пустой кадр, пока не пройдёт следующий тик. Чем короче тик, тем меньше это заметно.
const COVERED_TICK: Duration = Duration::from_millis(250);

/// Свёрнуто ли окно в панель задач (или eframe иначе считает его невидимым). `visible()` пуст, пока система не
/// сообщила состояние: тогда считаем окно видимым. Информация об окне у скрытого окна актуальна, в отличие от событий ввода.
fn window_is_minimized(ctx: &Context) -> bool {
    ctx.input(|i| i.viewport().visible()) == Some(false)
}

impl McrateApp {
    /// Всё, что должно работать независимо от того, видно ли окно. Вызывается из `App::logic` перед каждым кадром
    /// и, пока окно скрыто, по `request_repaint`.
    pub(crate) fn background_logic(&mut self, ctx: &Context, frame: &eframe::Frame) {
        self.handle_close_request(ctx);
        self.run_background_commands(ctx);
        self.handle_relaunches(ctx);
        self.update_tray_tooltip();
        // Окно не показано, если оно спрятано в трей или свёрнуто в панель задач: eframe в обоих случаях не зовёт `ui`.
        // Раньше учитывался только трей, и после сворачивания меню иконки не открывалось (его рисует `ui`).
        let unseen = self.hidden_to_tray || window_is_minimized(ctx);
        if !self.hidden_to_tray {
            // Перекрытие проверяем до `ui` в том же проходе: перекрытое окно `ui` пропустит. Скрытому в трей окну
            // проверять нечего.
            self.occlusion.poll(frame);
        }
        if unseen && self.tray_menu_is_open() {
            // Меню трея рисуется из `App::ui`, а у скрытого окна его не зовут: просим один кадр на каждый проход.
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        if unseen {
            // Окно скрыто: `ui` не вызывается, движок опрашиваем сами и просим разбудить нас снова.
            self.ctl.tick();
            self.discard_pending_toasts_if_disabled();
            ctx.request_repaint_after(HIDDEN_TICK);
        } else if self.occlusion.is_occluded() {
            // Окно перекрыто: `ui` выйдет сразу и не опросит движок и не закажет следующий проход, делаем это здесь.
            self.ctl.tick();
            self.discard_pending_toasts_if_disabled();
            ctx.request_repaint_after(COVERED_TICK);
        }
    }

    /// Крестик окна: прячем в трей вместо выхода, если так настроено. Свой выход (`quitting`) не перехватываем.
    fn handle_close_request(&mut self, ctx: &Context) {
        if self.quitting || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if !self.prefs.background_play || self.tray.is_none() {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if self.tray.as_ref().is_some_and(|t| t.is_visible()) {
            self.hide_to_tray(ctx);
        } else {
            // Windows не видит иконку (панель задач не готова или иконку не приняли): окно, спрятанное без
            // иконки, вернуть нечем. Сворачиваем в панель задач, пока иконка не появится.
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }

    /// Выполняет команды меню иконки и медиаклавиши с клавиатуры (они приходят из системы и в фоне).
    fn run_background_commands(&mut self, ctx: &Context) {
        let tray_commands = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for command in tray_commands {
            self.run_tray_command(ctx, command);
        }
        let media_keys = self.media_keys.as_ref().map(|k| k.poll()).unwrap_or_default();
        for key in media_keys {
            self.run_shortcut(Shortcut::from(key));
        }
    }

    /// Приложение запустили ещё раз: показываем это окно и добавляем переданные файлы, как при обычном запуске.
    fn handle_relaunches(&mut self, ctx: &Context) {
        let relaunches: Vec<_> = self.relaunches.as_ref().map(|r| r.try_iter().collect()).unwrap_or_default();
        for paths in relaunches {
            if !paths.is_empty() {
                self.ctl.add_paths(&paths);
                self.view = View::Library;
            }
            self.run_tray_command(ctx, TrayCommand::Show);
        }
    }

    /// Выполняет команду иконки в трее или её меню.
    pub(crate) fn run_tray_command(&mut self, ctx: &Context, command: TrayCommand) {
        match command {
            TrayCommand::Show => {
                self.tray_menu = None;
                self.show_from_tray(ctx);
            }
            TrayCommand::TogglePause => self.run_shortcut(Shortcut::TogglePause),
            TrayCommand::Next => self.run_shortcut(Shortcut::NextTrack),
            TrayCommand::Previous => self.run_shortcut(Shortcut::PrevTrack),
            TrayCommand::OpenMenu { x, y } => self.open_tray_menu(ctx, (x, y)),
            TrayCommand::Quit => self.quit(ctx),
        }
    }

    /// Прячет окно: пропадает с экрана и из панели задач, остаётся иконка в трее.
    fn hide_to_tray(&mut self, ctx: &Context) {
        self.hidden_to_tray = true;
        self.tray_menu = None;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        ctx.request_repaint(); // чтобы `logic` вызвалась сразу и запустила таймер опроса движка
    }

    /// Возвращает окно из трея на передний план (и разворачивает, если оно было свёрнуто).
    fn show_from_tray(&mut self, ctx: &Context) {
        self.hidden_to_tray = false;
        self.occlusion.reset(); // за время в трее перекрытие могло смениться: проверим заново
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    /// Настоящий выход (пункт «Выход» в меню иконки). Помечаем, чтобы `handle_close_request` не спрятал окно снова.
    fn quit(&mut self, ctx: &Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint(); // скрытому окну нужен ещё один проход, чтобы заметить запрос закрытия
    }

    /// Подсказка иконки: играющий трек или имя приложения.
    fn update_tray_tooltip(&mut self) {
        let Some(tray) = self.tray.as_mut() else { return };
        let now = self.ctl.now.as_ref().map(|t| (artists_text(t), t.title.clone()));
        let text = tooltip_text(now.as_ref().map(|(artists, title)| (artists.as_str(), title.as_str())));
        tray.set_tooltip(&text);
    }
}
