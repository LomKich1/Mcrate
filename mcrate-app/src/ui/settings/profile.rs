//! Экран «Профиль» (Material 3): аватарка, никнейм, состояние интеграций и сведения о коллекции.
//!
//! Профиль только локальный: учётных записей в приложении нет, всё хранится на этом компьютере (`mcrate_core::Profile`,
//! аватарка обрабатывается в `mcrate_providers::avatar`). Здесь только вид и выбор файла, логики данных нет.
//! Устройство взято у профилей реальных сервисов: имя и фото вверху (Spotify), никнейм отдельно от логина и
//! удаление картинки (SoundCloud), сведения об аккаунте сервиса отдельной строкой (Яндекс берёт имя из своего ID).

use egui::{RichText, Sense, Ui, vec2};
use egui_material_icons::icons as mi;
use mcrate_core::NICKNAME_MAX_CHARS;

use super::controls::{Row, Trailing, group_label, hint_text, paint_avatar, settings_card, settings_group};
use super::main::local_user_name;
use crate::account::AccountState;
use crate::app::{McrateApp, View};
use crate::theme::{TextRole, Theme};
use crate::ui::components::{DialogChoice, TextDialog, text_dialog};
use crate::ui::widgets::error_banner;

/// Сторона большой аватарки в шапке экрана, в точках.
const AVATAR_SIZE: f32 = 96.0;
/// Расширения картинок, которые умеет читать движок (`mcrate_providers::avatar`).
const PICTURE_EXT: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// Что можно сделать строкой блока «Профиль» (порядок строк зависит от того, что уже задано).
#[derive(Clone, Copy)]
enum Action {
    Nickname,
    PickAvatar,
    RemoveAvatar,
    ResetNickname,
}

/// Подпись карточки профиля в настройках: профиль локальный, а если выполнен вход в SoundCloud, это видно сразу.
pub(super) fn profile_subtitle(state: &AccountState) -> String {
    match state {
        AccountState::SignedIn { name: Some(name) } => format!("Локальный профиль · SoundCloud: {name}"),
        AccountState::SignedIn { name: None } => "Локальный профиль · SoundCloud подключён".to_string(),
        AccountState::SignedOut | AccountState::Checking => "Локальный профиль · аккаунт не подключён".to_string(),
    }
}

/// Дата для показа: `02.12.2026`.
fn format_date((year, month, day): (i32, u32, u32)) -> String {
    format!("{day:02}.{month:02}.{year}")
}

impl McrateApp {
    /// «Профиль»: шапка с аватаркой, блок правки, интеграции и сведения о коллекции.
    pub(crate) fn settings_profile_view(&mut self, ui: &mut Ui, theme: &Theme) {
        // Пока строка есть в памяти egui, окно ввода никнейма открыто; в ней же лежит текст поля.
        let dialog_id = egui::Id::unique("profile_nickname_dialog");
        self.settings_page(ui, theme, "Профиль", |app, ui| {
            let p = &theme.palette;
            let name = app.ctl.profile.display_name(local_user_name()).to_string();

            ui.add_space(8.0);
            settings_card(ui, theme, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(10.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(AVATAR_SIZE, AVATAR_SIZE), Sense::hover());
                    paint_avatar(ui, theme, rect.center(), AVATAR_SIZE / 2.0, AVATAR_SIZE * 0.4, &name, app.ctl.avatar());
                    ui.add_space(12.0);
                    ui.label(RichText::new(&name).size(theme.text_size(TextRole::TitleLarge)).strong().color(p.on_surface));
                    ui.add_space(4.0);
                    ui.label(RichText::new(profile_subtitle(app.ctl.soundcloud_state())).color(p.on_surface_variant));
                    ui.add_space(10.0);
                });
            });

            if let Some(err) = app.ctl.avatar_error().map(str::to_owned) {
                ui.add_space(8.0);
                error_banner(ui, theme, &err);
            }

            group_label(ui, theme, "Внешний вид профиля");
            let has_nickname = app.ctl.profile.nickname().is_some();
            let has_avatar = app.ctl.avatar().is_some();
            let avatar_value = if app.ctl.avatar_busy() {
                "Обработка…"
            } else if has_avatar {
                "Изменить"
            } else {
                "Выбрать"
            };
            let mut rows = vec![
                Row::new(mi::ICON_PERSON, "Никнейм", Trailing::Value(name.clone())),
                Row::new(mi::ICON_IMAGE, "Аватарка", Trailing::Value(avatar_value.to_string())),
            ];
            let mut actions = vec![Action::Nickname, Action::PickAvatar];
            if has_avatar {
                rows.push(Row::new(mi::ICON_DELETE, "Убрать аватарку", Trailing::Action));
                actions.push(Action::RemoveAvatar);
            }
            if has_nickname {
                rows.push(Row::new(mi::ICON_CLOSE, "Вернуть имя по умолчанию", Trailing::Action));
                actions.push(Action::ResetNickname);
            }
            if let Some(index) = settings_group(ui, theme, "profile_edit", rows) {
                match actions[index] {
                    Action::Nickname => {
                        let current = app.ctl.profile.nickname().unwrap_or_default().to_string();
                        ui.ctx().data_mut(|d| d.insert_temp(dialog_id, current));
                    }
                    Action::PickAvatar => {
                        if let Some(file) = rfd::FileDialog::new().add_filter("Картинки", &PICTURE_EXT).pick_file() {
                            app.ctl.set_avatar_from(file);
                        }
                    }
                    Action::RemoveAvatar => app.ctl.remove_avatar(),
                    Action::ResetNickname => {
                        app.ctl.profile.set_nickname("");
                    }
                }
            }
            hint_text(
                ui,
                theme,
                "Аватарка обрезается до квадрата и уменьшается до 256 на 256, оригинал не копируется. Подойдут JPEG, PNG и WebP до 10 МБ.",
            );

            group_label(ui, theme, "Интеграции");
            let soundcloud = match app.ctl.soundcloud_state() {
                AccountState::SignedOut => "Не подключён".to_string(),
                AccountState::Checking => "Проверка…".to_string(),
                AccountState::SignedIn { name: Some(name) } => name.clone(),
                AccountState::SignedIn { name: None } => "Подключён".to_string(),
            };
            let rows = vec![
                Row::new(mi::ICON_CLOUD, "SoundCloud", Trailing::Value(soundcloud)),
                Row::new(mi::ICON_LIBRARY_MUSIC, "Другие сервисы", Trailing::Chevron).subtitle("VK Музыка и YouTube Music: скоро"),
            ];
            if settings_group(ui, theme, "profile_integrations", rows).is_some() {
                app.view = View::SettingsIntegrations; // вход и выход делаются там
            }

            group_label(ui, theme, "Коллекция");
            let rows = vec![
                Row::new(mi::ICON_FAVORITE, "Понравившиеся", Trailing::Label(app.ctl.likes.items().len().to_string())),
                Row::new(mi::ICON_QUEUE_MUSIC, "Плейлисты", Trailing::Label(app.ctl.playlists.list().len().to_string())),
                Row::new(mi::ICON_DOWNLOAD, "Скачанные", Trailing::Label(app.ctl.downloaded.len().to_string())),
                Row::new(mi::ICON_INFO, "Профиль создан", Trailing::Label(format_date(app.ctl.profile.created_date()))),
            ];
            settings_group(ui, theme, "profile_stats", rows);
            hint_text(ui, theme, "Профиль хранится только на этом компьютере и никуда не отправляется.");

            app.nickname_dialog(ui.ctx(), theme, dialog_id);
        });
    }

    /// Окно ввода никнейма. Открыто, пока в памяти egui лежит текст поля; пустой никнейм принять нельзя
    /// (имя по умолчанию возвращает отдельная строка).
        fn nickname_dialog(&mut self, ctx: &egui::Context, theme: &Theme, dialog_id: egui::Id) {
        let Some(mut text) = ctx.data(|d| d.get_temp::<String>(dialog_id)) else { return };
        let spec = TextDialog {
            key: "profile_nickname",
            title: "Никнейм",
            hint: "Как вас называть",
            confirm_label: "Сохранить",
            max_chars: NICKNAME_MAX_CHARS,
        };
        match text_dialog(ctx, theme, &spec, &mut text) {
            Some(DialogChoice::Confirm) => {
                self.ctl.profile.set_nickname(&text);
            }
            Some(DialogChoice::Cancel) => {}
            None => {
                ctx.data_mut(|d| d.insert_temp(dialog_id, text));
                return;
            }
        }
        ctx.data_mut(|d| d.remove_temp::<String>(dialog_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_mentions_soundcloud_only_when_signed_in() {
        assert_eq!(profile_subtitle(&AccountState::SignedOut), "Локальный профиль · аккаунт не подключён");
        assert_eq!(profile_subtitle(&AccountState::Checking), "Локальный профиль · аккаунт не подключён");
        assert_eq!(profile_subtitle(&AccountState::SignedIn { name: None }), "Локальный профиль · SoundCloud подключён");
        assert_eq!(profile_subtitle(&AccountState::SignedIn { name: Some("Ann".into()) }), "Локальный профиль · SoundCloud: Ann");
    }

    #[test]
    fn date_has_leading_zeros() {
        assert_eq!(format_date((2026, 12, 2)), "02.12.2026");
        assert_eq!(format_date((2027, 1, 31)), "31.01.2027");
    }
}
