//! Окно ввода токена сервиса: заголовок, пояснение, скрытое поле, ошибка и кнопки «Отмена» / действие.
//! Ничего не проверяет и не сохраняет: возвращает выбор, вход выполняет вызывающий. Пока идёт проверка,
//! поле и кнопка действия заблокированы. Токен показывается точками: он даёт доступ к аккаунту.

use super::confirm_dialog::{DialogChoice, modal_card};
use crate::theme::{TextRole, Theme};
use crate::ui::widgets::{ButtonKind, dialog_button};
use egui::{Align, Context, Key, Layout, RichText, TextEdit};

/// Ширина окна: шире окна названия, пояснение про токен не должно занимать полэкрана.
const TOKEN_DIALOG_WIDTH: f32 = 420.0;
/// Самый длинный токен, который можно вставить (в символах). Токены SoundCloud нынче JWT около 860 символов;
/// поле принимает и полный Cookie-заголовок с несколькими cookies, хотя провайдер извлечёт только `oauth_token`.
const TOKEN_MAX_CHARS: usize = 8192;

/// Что показать в окне ввода токена.
pub(crate) struct TokenDialog<'a> {
    /// Ключ окна: у разных окон он разный.
    pub key: &'a str,
    pub title: &'a str,
    /// Где взять токен.
    pub instructions: &'a str,
    /// Подсказка в пустом поле.
    pub hint: &'a str,
    /// Почему не вышло (красным под полем).
    pub error: Option<&'a str>,
    /// Токен проверяется: поле и действие недоступны.
    pub busy: bool,
    /// Подпись кнопки действия («Войти»).
    pub confirm_label: &'a str,
}

/// Показывает окно. `None`, пока пользователь ничего не выбрал; клик по затемнению и Esc это отмена.
/// Enter в поле подтверждает, если токен не пуст и проверка не идёт.
pub(crate) fn token_dialog(ctx: &Context, theme: &Theme, spec: &TokenDialog, text: &mut String) -> Option<DialogChoice> {
    let out = modal_card(ctx, theme, (spec.key, TOKEN_DIALOG_WIDTH), |ui| {
        let p = &theme.palette;
        ui.label(RichText::new(spec.title).size(theme.text_size(TextRole::HeadlineSmall)).color(p.on_surface));
        ui.add_space(12.0);
        let body = RichText::new(spec.instructions).size(theme.text_size(TextRole::BodyMedium)).color(p.on_surface_variant);
        ui.add(egui::Label::new(body).wrap());
        ui.add_space(16.0);

        let field = ui.add_enabled(
            !spec.busy,
            TextEdit::singleline(text).password(true).hint_text(spec.hint).desired_width(f32::INFINITY).char_limit(TOKEN_MAX_CHARS),
        );
        // Курсор сразу в поле: окно открыто ради ввода. Пока идёт проверка фокус не отбираем.
        if !spec.busy && !field.has_focus() && spec.error.is_none() {
            field.request_focus();
        }
        let can_confirm = !spec.busy && !text.trim().is_empty();
        let enter = field.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));

        if spec.busy {
            ui.add_space(10.0);
            ui.label(RichText::new("Проверяю доступ к аккаунту…").size(theme.text_size(TextRole::BodySmall)).color(p.on_surface_variant));
        } else if let Some(error) = spec.error {
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new(error).size(theme.text_size(TextRole::BodySmall)).color(p.error)).wrap());
        }

        ui.add_space(24.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // В right_to_left первой рисуется самая правая кнопка.
            let confirm =
                ui.add_enabled_ui(can_confirm, |ui| dialog_button(ui, theme, spec.confirm_label, None, ButtonKind::Tonal).clicked()).inner;
            if confirm || (enter && can_confirm) {
                return Some(DialogChoice::Confirm);
            }
            if dialog_button(ui, theme, "Отмена", None, ButtonKind::Plain).clicked() {
                return Some(DialogChoice::Cancel);
            }
            None
        })
        .inner
    });
    match out.inner {
        Some(choice) => Some(choice),
        None if out.dismissed => Some(DialogChoice::Cancel),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Design, GraphicsSettings};
    use egui::{Event, Modifiers, RawInput, Rect, pos2, vec2};

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    /// Прогоняет окно несколько кадров (первый даёт фокус полю) и возвращает ответ последнего.
    fn run(design: Design, text: &str, busy: bool, error: Option<&str>, last_events: Vec<Event>) -> Option<DialogChoice> {
        let ctx = Context::default();
        let theme = Theme::new(&GraphicsSettings { design, ..GraphicsSettings::default() });
        let mut text = text.to_string();
        let mut answer = None;
        for events in [vec![], vec![], last_events] {
            let input =
                RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))), events, ..RawInput::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let spec = TokenDialog {
                    key: "t",
                    title: "Вход",
                    instructions: "Как взять токен",
                    hint: "Токен",
                    error,
                    busy,
                    confirm_label: "Войти",
                };
                answer = token_dialog(ui.ctx(), &theme, &spec, &mut text);
            });
            output.textures_delta.clear(); // egui требует явно отбросить текстуры шрифта
        }
        answer
    }

    #[test]
    fn enter_confirms_a_non_empty_token_in_both_designs() {
        for design in [Design::Material3, Design::LiquidGlass] {
            assert_eq!(run(design, "2-1-2-abc", false, None, vec![key(Key::Enter)]), Some(DialogChoice::Confirm), "{design:?}");
        }
    }

    #[test]
    fn enter_does_nothing_for_an_empty_token_or_while_checking() {
        assert_eq!(run(Design::Material3, "   ", false, None, vec![key(Key::Enter)]), None);
        assert_eq!(
            run(Design::Material3, "2-1-2-abc", true, None, vec![key(Key::Enter)]),
            None,
            "пока идёт проверка, второй вход не запускается"
        );
    }

    #[test]
    fn pasted_text_lands_in_the_hidden_field_and_can_be_confirmed() {
        // Событие вставки приходит от системы (Ctrl+V); здесь проверяем, что скрытое поле его принимает.
        for design in [Design::Material3, Design::LiquidGlass] {
            let ctx = Context::default();
            let theme = Theme::new(&GraphicsSettings { design, ..GraphicsSettings::default() });
            let mut text = String::new();
            let mut answers = Vec::new();
            for events in [vec![], vec![], vec![Event::Paste("2-1-2-abc".to_string())], vec![key(Key::Enter)]] {
                let input =
                    RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))), events, ..RawInput::default() };
                let mut output = ctx.run_ui(input, |ui| {
                    let spec = TokenDialog {
                        key: "p",
                        title: "Вход",
                        instructions: "Как взять токен",
                        hint: "Токен",
                        error: None,
                        busy: false,
                        confirm_label: "Войти",
                    };
                    answers.push(token_dialog(ui.ctx(), &theme, &spec, &mut text));
                });
                output.textures_delta.clear(); // egui требует явно отбросить текстуры шрифта
            }
            assert_eq!(text, "2-1-2-abc", "{design:?}: вставленный токен не попал в поле");
            assert_eq!(answers.last(), Some(&Some(DialogChoice::Confirm)), "{design:?}: Enter после вставки должен подтвердить");
        }
    }

    #[test]
    fn escape_cancels() {
        assert_eq!(run(Design::Material3, "2-1-2-abc", false, None, vec![key(Key::Escape)]), Some(DialogChoice::Cancel));
    }

    #[test]
    fn an_error_does_not_steal_focus_back_from_the_user() {
        // После отказа поле остаётся доступным и окно ничего не выбирает само.
        assert_eq!(run(Design::Material3, "плохой", false, Some("SoundCloud не принял токен."), vec![]), None);
    }
}
