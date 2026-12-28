//! Общие настройки, окно, интеграции, хранилище и сведения о приложении.

use egui::Ui;
use egui_material_icons::icons as mi;
use mcrate_core::{ProviderKind, secrets::TokenStore};

use super::controls::{Chip, Choice, Row, Trailing, group_label, hint_text, settings_group};
use crate::account::{AccountState, Service};
use crate::app::McrateApp;
use crate::platform;
use crate::settings::{GraphicsSettings, Language, PaneFill, WindowBackdrop};
use crate::theme::Theme;
use crate::ui::components::{ConfirmDialog, DialogChoice, TokenDialog, confirm_dialog, token_dialog};
use crate::ui::widgets::{ButtonKind, error_banner};

/// Строка «Фон панели». В Liquid Glass варианты кроме обычного доступны только с включённым материалом окна.
fn pane_fill_group(ui: &mut Ui, theme: &Theme, settings: &mut GraphicsSettings) {
    let fills = PaneFill::ALL;
    let material = platform::BACKDROP_SUPPORTED && settings.window_backdrop != WindowBackdrop::Off;
    let unlocked = !theme.glass_active() || material;
    let mut idx = fills.iter().position(|f| *f == settings.pane_fill).unwrap_or(0);
    let chips =
        fills.iter().map(|f| if *f == PaneFill::Solid || unlocked { Chip::new(f.label()) } else { Chip::locked(f.label()) }).collect();
    let row = Row::new(mi::ICON_OPACITY, "Фон панели", Trailing::Choice(Choice { chips, selected: &mut idx, stretch: true }));
    settings_group(ui, theme, "pane_fill", vec![row]);
    settings.pane_fill = fills[idx];
}

/// Подпись справа в строке сервиса: вошли ли и под каким именем.
fn account_value(state: &AccountState) -> String {
    match state {
        AccountState::SignedOut => "Войти".to_string(),
        AccountState::Checking => "Проверка…".to_string(),
        AccountState::SignedIn { name: Some(name) } => name.clone(),
        AccountState::SignedIn { name: None } => "Вы вошли".to_string(),
    }
}

/// Какое окно аккаунта сервиса открыто (хранится в памяти egui).
#[derive(Clone, Copy, PartialEq, Eq)]
enum AccountDialog {
    Closed,
    /// Ввод токена.
    Token,
    /// «Выйти из сервиса?»
    SignOut,
}

/// Ключи каталогов загружаются провайдерами при старте. В состоянии интерфейса храним
/// только текст ещё не подтверждённого ввода, а не прочитанные из хранилища секреты.
fn catalog_account(ui: &mut Ui, theme: &Theme, ctl: &mut crate::controller::Controller, kind: ProviderKind, name: &str, key: &'static str) {
    let ctx = ui.ctx().clone();
    let id = egui::Id::unique(key);
    let error = ctx.data(|d| d.get_temp::<String>(id.with("error")));
    let mut mode = ctx.data(|d| d.get_temp::<AccountDialog>(id)).unwrap_or(AccountDialog::Closed);
    let status = if ctl.find.remote_enabled(kind) { "Токен сохранён" } else { "Настроить" };
    let (subtitle, instructions) = match kind {
        ProviderKind::Yandex => (
            "Нужен токен с доступом к Яндекс Музыке",
            "Введите значение access_token для Яндекс Музыки без префикса OAuth. Токен только для профиля Яндекс ID не даёт доступа к музыке.\n\nMcrate проверит доступ при поиске. Воспроизведение возможно, если сервис вернёт прямую ссылку на аудио.",
        ),
        ProviderKind::Vk => (
            "Нужен доступ к аудиозаписям VK",
            "Введите пользовательский access_token VK без префикса Bearer. Ключ сообщества или приложения не подходит.\n\nДля поиска и воспроизведения нужны права на audio.search и audio.getById. Даже с действующим токеном VK может ограничить эти методы.",
        ),
        _ => return,
    };
    let rows = vec![Row::new(mi::ICON_MUSIC_NOTE, name, Trailing::Value(status.into())).with_subtitle(subtitle)];
    if settings_group(ui, theme, key, rows).is_some() {
        match TokenStore::new().load(kind) {
            Ok(Some(_)) => mode = AccountDialog::SignOut,
            Ok(None) => mode = AccountDialog::Token,
            Err(_) => {
                ctx.data_mut(|d| d.insert_temp(id.with("error"), "Не удалось открыть хранилище учётных данных".to_string()));
            }
        }
    }
    if let Some(message) = &error {
        error_banner(ui, theme, message);
    }
    if mode == AccountDialog::Closed {
        return;
    }
    let mut text = ctx.data(|d| d.get_temp::<String>(id.with("input"))).unwrap_or_default();
    let remove = mode == AccountDialog::SignOut;
    let choice = if remove {
        confirm_dialog(
            &ctx,
            theme,
            &ConfirmDialog {
                key,
                title: &format!("Отключить {name}?"),
                text: "Токен будет удалён из системного хранилища, а сервис отключится от поиска.",
                confirm_label: "Отключить",
            },
        )
    } else {
        token_dialog(
            &ctx,
            theme,
            &TokenDialog {
                key,
                title: name,
                instructions,
                hint: "Только значение access_token",
                error: error.as_deref(),
                busy: false,
                confirm_label: "Сохранить",
            },
            &mut text,
        )
    };
    if let Some(choice) = choice {
        let result = if choice == DialogChoice::Cancel { Ok(()) } else { ctl.set_catalog_token(kind, (!remove).then(|| text.trim())) };
        ctx.data_mut(|d| {
            d.remove::<String>(id.with("error"));
            if let Err(error) = result {
                d.insert_temp(id.with("error"), error);
            } else {
                d.remove::<String>(id.with("input"));
                d.remove::<AccountDialog>(id);
            }
        });
    } else {
        ctx.data_mut(|d| {
            d.insert_temp(id, mode);
            d.insert_temp(id.with("input"), text);
        });
    }
}

/// Через сколько после «Очистить кэш» перерисовать экран, чтобы показать новый размер: движок чистит в своём потоке.
const CACHE_REFRESH_DELAY: std::time::Duration = std::time::Duration::from_millis(300);

fn format_size(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{} КБ", bytes / 1024)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} МБ", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} ГБ", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

impl McrateApp {
    /// Язык, уведомления и полный сброс.
    pub(super) fn settings_general_content(&mut self, ui: &mut Ui, theme: &Theme) {
        group_label(ui, theme, "Язык интерфейса");
        let langs = [Language::Russian, Language::English];
        let mut idx = langs.iter().position(|l| *l == self.prefs.language).unwrap_or(0);
        let chips = langs.iter().map(|l| Chip::new(l.label())).collect();
        settings_group(ui, theme, "language", vec![Row::plain("", Trailing::Choice(Choice { chips, selected: &mut idx, stretch: true }))]);
        self.prefs.language = langs[idx];

        ui.add_space(16.0);
        let mut rows = vec![Row::new(mi::ICON_NOTIFICATIONS, "Уведомления", Trailing::Switch(&mut self.prefs.notifications))];
        if crate::tray::SUPPORTED {
            rows.push(Row::new(mi::ICON_WINDOW, "Сворачивать в трей при закрытии", Trailing::Switch(&mut self.prefs.background_play)));
        }
        settings_group(ui, theme, "general_switches", rows);

        ui.add_space(24.0);
        let reset_kind = if theme.glass_active() { ButtonKind::Tonal } else { ButtonKind::Outlined };
        self.reset_all_row(ui, theme, reset_kind);
    }

    /// Материал окна и фон панелей.
    pub(super) fn settings_performance_content(&mut self, ui: &mut Ui, theme: &Theme) {
        let app = self;
        group_label(ui, theme, "Окно");
        let backdrops = [(WindowBackdrop::Off, "Выкл"), (WindowBackdrop::Mica, "Mica"), (WindowBackdrop::Acrylic, "Acrylic")];
        let mut idx = backdrops.iter().position(|(b, _)| *b == app.settings.window_backdrop).unwrap_or(0);
        let supported = platform::BACKDROP_SUPPORTED;
        let chips =
            backdrops.iter().enumerate().map(|(i, (_, l))| if i == 0 || supported { Chip::new(l) } else { Chip::locked(l) }).collect();
        settings_group(
            ui,
            theme,
            "backdrop",
            vec![Row::new(mi::ICON_WINDOW, "Материал окна", Trailing::Choice(Choice { chips, selected: &mut idx, stretch: true }))],
        );
        app.settings.window_backdrop = backdrops[idx].0;
        pane_fill_group(ui, theme, &mut app.settings);
        if !supported {
            hint_text(ui, theme, "Материал окна доступен только в Windows 11.");
        }
        if let Some(err) = &app.backdrop_error {
            ui.add_space(8.0);
            error_banner(ui, theme, err);
        }

        if app.gpu_backend != "Dx12" {
            hint_text(
                ui,
                theme,
                &format!("Графический API: {}. Для Mica/Acrylic нужен DX12 (см. MCRATE_NO_DCOMP в CLAUDE.md).", app.gpu_backend),
            );
        }
    }

    /// «Интеграции»: какие источники музыки доступны. Нажатие на SoundCloud открывает окно входа (ввод токена)
    /// или, если вход уже есть, окно выхода.
    pub(super) fn settings_integrations_content(&mut self, ui: &mut Ui, theme: &Theme) {
        let dialog_id = egui::Id::unique("soundcloud_account_dialog");
        let yt_dialog_id = egui::Id::unique("youtube_account_dialog");
        let client_id_dialog_id = egui::Id::unique("soundcloud_client_id_dialog");
        let app = self;
        let import = Row::new(mi::ICON_MUSIC_NOTE, "Импорт треков", Trailing::Chevron)
            .with_subtitle("Из другого сервиса по ссылке или из файла");
        if settings_group(ui, theme, "import_tracks", vec![import]).is_some() {
            app.import_dialog = Some(Default::default());
        }
        group_label(ui, theme, "Источники музыки");
        let soundcloud_value = account_value(app.ctl.soundcloud_state());
        let youtube_value = account_value(app.ctl.youtube_state());
        let client_id_value = (if app.ctl.soundcloud_has_own_client_id() { "Свой" } else { "Авто" }).to_string();
        let rows = vec![
            Row::new(mi::ICON_FOLDER, "Свои файлы", Trailing::Label("Доступно".into())),
            Row::new(mi::ICON_CLOUD, "SoundCloud", Trailing::Value(soundcloud_value))
                .with_subtitle("Лайки, подписки и плейлисты по токену аккаунта"),
            Row::new(mi::ICON_PLAY_CIRCLE, "YouTube Music", Trailing::Value(youtube_value))
                .with_subtitle("Лайки и плейлисты через веб-сеанс. Поиск без входа"),
            Row::new(mi::ICON_LOCK, "SoundCloud · client_id", Trailing::Value(client_id_value))
                .with_subtitle("Идентификатор приложения, не вход в аккаунт"),
            Row::new(mi::ICON_MUSIC_NOTE, "Deezer", Trailing::Label("Без входа".into()))
                .with_subtitle("Поиск и доступные фрагменты до 30 секунд"),
        ];
        let clicked = settings_group(ui, theme, "integrations", rows);
        // Какое окно открыть, решаем в момент нажатия: после входа окно ввода само закроется, а не превратится в окно выхода.
        for (row, service, id) in [(1, Service::SoundCloud, dialog_id), (2, Service::YoutubeMusic, yt_dialog_id)] {
            if clicked == Some(row) {
                let signed_in = matches!(app.account_state(service), AccountState::SignedIn { .. });
                let mode = if signed_in { AccountDialog::SignOut } else { AccountDialog::Token };
                ui.ctx().data_mut(|d| d.insert_temp(id, mode));
            }
        }
        if clicked == Some(3) {
            let mode = if app.ctl.soundcloud_has_own_client_id() { AccountDialog::SignOut } else { AccountDialog::Token };
            ui.ctx().data_mut(|d| d.insert_temp(client_id_dialog_id, mode));
        }
        for service in [Service::SoundCloud, Service::YoutubeMusic] {
            if let Some(notice) = app.account_notice(service) {
                ui.add_space(8.0);
                error_banner(ui, theme, &notice);
            }
        }
        group_label(ui, theme, "Доступ по OAuth");
        catalog_account(ui, theme, &mut app.ctl, ProviderKind::Yandex, "Яндекс Музыка", "catalog_yandex");
        catalog_account(ui, theme, &mut app.ctl, ProviderKind::Vk, "VK Музыка", "catalog_vk");
        hint_text(
            ui,
            theme,
            "«Токен сохранён» означает, что Mcrate записал его в системное хранилище. Доступ проверяется при поиске. Чтобы заменить токен, нажмите на сервис, отключите его и подключите заново.",
        );
        app.account_dialog(ui.ctx(), theme, dialog_id, Service::SoundCloud);
        app.account_dialog(ui.ctx(), theme, yt_dialog_id, Service::YoutubeMusic);
        app.client_id_dialog(ui.ctx(), theme, client_id_dialog_id);
    }

    /// Окно своего client_id SoundCloud: ввод ключа (`Token`) или возврат к автоматическому (`SignOut`).
    /// Ошибка последнего сохранения живёт во временной памяти egui рядом с введённым текстом.
    fn client_id_dialog(&mut self, ctx: &egui::Context, theme: &Theme, dialog_id: egui::Id) {
        let mode = ctx.data(|d| d.get_temp::<AccountDialog>(dialog_id)).unwrap_or(AccountDialog::Closed);
        let (text_id, error_id) = (dialog_id.with("text"), dialog_id.with("error"));
        let close = |ctx: &egui::Context| {
            ctx.data_mut(|d| {
                d.insert_temp(dialog_id, AccountDialog::Closed);
                d.insert_temp(text_id, String::new()); // введённый ключ в памяти не оставляем
                d.insert_temp(error_id, String::new());
            });
        };
        match mode {
            AccountDialog::Closed => {}
            AccountDialog::Token => {
                let mut text = ctx.data(|d| d.get_temp::<String>(text_id)).unwrap_or_default();
                let error = ctx.data(|d| d.get_temp::<String>(error_id)).filter(|e| !e.is_empty());
                let instructions = "Оставьте «Авто», если у вас нет собственного приложения SoundCloud. Для своего приложения введите client_id из его настроек: 32 латинские буквы или цифры.\n\nЭто не вход в аккаунт. Не вводите client_secret или токен пользователя.";
                let spec = TokenDialog {
                    key: "soundcloud_client_id",
                    title: "Свой client_id",
                    instructions,
                    hint: "client_id",
                    error: error.as_deref(),
                    busy: false,
                    confirm_label: "Сохранить",
                };
                match token_dialog(ctx, theme, &spec, &mut text) {
                    Some(DialogChoice::Confirm) => match self.ctl.soundcloud_set_client_id(&text) {
                        Ok(()) => close(ctx),
                        Err(e) => ctx.data_mut(|d| {
                            d.insert_temp(text_id, text);
                            d.insert_temp(error_id, e);
                        }),
                    },
                    Some(DialogChoice::Cancel) => close(ctx),
                    None => ctx.data_mut(|d| {
                        d.insert_temp(text_id, text);
                    }),
                }
            }
            AccountDialog::SignOut => {
                let spec = ConfirmDialog {
                    key: "soundcloud_client_id_reset",
                    title: "Вернуть автоматический ключ?",
                    text: "Свой client_id будет удалён с этого компьютера, Mcrate снова станет брать ключ с сайта SoundCloud.",
                    confirm_label: "Вернуть",
                };
                match confirm_dialog(ctx, theme, &spec) {
                    Some(DialogChoice::Confirm) => {
                        let _ = self.ctl.soundcloud_clear_client_id();
                        close(ctx);
                    }
                    Some(DialogChoice::Cancel) => close(ctx),
                    None => {}
                }
            }
        }
    }

    fn account_state(&self, service: Service) -> AccountState {
        match service {
            Service::SoundCloud => self.ctl.soundcloud_state().clone(),
            Service::YoutubeMusic => self.ctl.youtube_state().clone(),
        }
    }

    fn account_notice(&self, service: Service) -> Option<String> {
        match service {
            Service::SoundCloud => self.ctl.soundcloud_notice(),
            Service::YoutubeMusic => self.ctl.youtube_notice(),
        }
        .map(str::to_owned)
    }

    /// Окно аккаунта сервиса, если оно открыто (`dialog_id` хранит, какое именно, во временной памяти egui).
    fn account_dialog(&mut self, ctx: &egui::Context, theme: &Theme, dialog_id: egui::Id, service: Service) {
        let mode = ctx.data(|d| d.get_temp::<AccountDialog>(dialog_id)).unwrap_or(AccountDialog::Closed);
        let text_id = dialog_id.with("token_text");
        let close = |ctx: &egui::Context| {
            ctx.data_mut(|d| {
                d.insert_temp(dialog_id, AccountDialog::Closed);
                d.insert_temp(text_id, String::new()); // введённый токен в памяти не оставляем
            });
        };
        let name = service.name();
        match mode {
            AccountDialog::Closed => {}
            AccountDialog::Token => {
                if matches!(self.account_state(service), AccountState::SignedIn { .. }) {
                    close(ctx); // вход выполнен: окно своё дело сделало
                    return;
                }
                let mut text = ctx.data(|d| d.get_temp::<String>(text_id)).unwrap_or_default();
                let busy = matches!(self.account_state(service), AccountState::Checking);
                let title = format!("Подключить {name}");
                let (instructions, hint) = service.login_help();
                let error = match service {
                    Service::SoundCloud => self.ctl.soundcloud_error(),
                    Service::YoutubeMusic => self.ctl.youtube_error(),
                };
                let key = if service == Service::SoundCloud { "soundcloud_token" } else { "youtube_token" };
                let spec = TokenDialog { key, title: &title, instructions, hint, error, busy, confirm_label: "Войти" };
                match token_dialog(ctx, theme, &spec, &mut text) {
                    Some(DialogChoice::Confirm) => {
                        match service {
                            Service::SoundCloud => self.ctl.soundcloud_sign_in(&text),
                            Service::YoutubeMusic => self.ctl.youtube_sign_in(&text),
                        }
                        ctx.data_mut(|d| d.insert_temp(text_id, text));
                    }
                    Some(DialogChoice::Cancel) => {
                        match service {
                            Service::SoundCloud => self.ctl.soundcloud_dismiss_error(),
                            Service::YoutubeMusic => self.ctl.youtube_dismiss_error(),
                        }
                        close(ctx);
                    }
                    None => {
                        ctx.data_mut(|d| d.insert_temp(text_id, text));
                    }
                }
            }
            AccountDialog::SignOut => {
                let AccountState::SignedIn { name: who } = self.account_state(service) else {
                    close(ctx); // вход пропал (устарел): выходить не из чего
                    return;
                };
                let account = who.unwrap_or_else(|| name.to_owned());
                let text = format!(
                    "Mcrate удалит сохранённые данные входа для «{account}» с этого устройства. Сеанс в браузере останется открытым."
                );
                let title = format!("Выйти из {name}?");
                let spec = ConfirmDialog {
                    key: if service == Service::SoundCloud { "soundcloud_sign_out" } else { "youtube_sign_out" },
                    title: &title,
                    text: &text,
                    confirm_label: "Выйти",
                };
                match confirm_dialog(ctx, theme, &spec) {
                    Some(DialogChoice::Confirm) => {
                        match service {
                            Service::SoundCloud => self.ctl.soundcloud_sign_out(),
                            Service::YoutubeMusic => self.ctl.youtube_sign_out(),
                        }
                        close(ctx);
                    }
                    Some(DialogChoice::Cancel) => close(ctx),
                    None => {}
                }
            }
        }
    }

    /// «Хранилище и кеш»: где лежит кэш онлайн-треков и сколько он занимает. Данные даёт движок
    /// (`Controller::cache_info`), сам экран диск не читает. Строка «Очистить кэш» просит движок
    /// (`Controller::cache_clear`) удалить скачанные треки, кроме играющего и следующего.
    pub(super) fn settings_storage_content(&mut self, ui: &mut Ui, theme: &Theme) {
        let app = self;
        let info = app.ctl.cache_info();
        // Папка кэша — часть данных движка, поэтому пояснение строится из неё.
        let cache_subtitle = info.as_ref().map(|i| format!("Кэш: {}", i.dir.display()));
        let (bytes, files, limit) = info.as_ref().map_or((0, 0, 0), |i| (i.stats.bytes, i.stats.files, i.limit));
        group_label(ui, theme, "Кэш потока");
        let rows = vec![
            Row::new(mi::ICON_STORAGE, "Занято", Trailing::Label(format_size(bytes)))
                .with_subtitle(cache_subtitle.as_deref().unwrap_or_default()),
            Row::new(mi::ICON_AUDIO_FILE, "Треков в кэше", Trailing::Label(format!("{files} из {limit}"))),
        ];
        settings_group(ui, theme, "cache", rows);
        if info.is_none() {
            hint_text(ui, theme, "Звуковой движок не запущен, кэш недоступен.");
        }
        if info.is_some() {
            let clear = vec![Row::new(mi::ICON_DELETE, "Очистить кэш", Trailing::Action)];
            let pending_id = egui::Id::unique("cache_clear_confirm");
            if settings_group(ui, theme, "cache_clear", clear).is_some() {
                ui.ctx().data_mut(|d| d.insert_temp(pending_id, true));
            }
            if ui.ctx().data(|d| d.get_temp::<bool>(pending_id)).unwrap_or(false) {
                app.cache_clear_dialog(ui.ctx(), theme, pending_id);
            }
        }
    }

    /// Окно «Очистить кэш?»: до подтверждения ничего не удаляется. `pending_id` это флаг «окно открыто»
    /// во временной памяти egui; после выбора он снимается.
    fn cache_clear_dialog(&mut self, ctx: &egui::Context, theme: &Theme, pending_id: egui::Id) {
        let spec = ConfirmDialog {
            key: "cache_clear",
            title: "Очистить кэш?",
            text: "Скачанные треки будут удалены, играющий и следующий останутся. Остальные скачаются заново, когда понадобятся.",
            confirm_label: "Очистить",
        };
        let Some(choice) = confirm_dialog(ctx, theme, &spec) else { return };
        ctx.data_mut(|d| d.insert_temp(pending_id, false));
        if choice == DialogChoice::Confirm {
            self.ctl.cache_clear();
            // Движок чистит в своём потоке: через мгновение перерисуемся, чтобы показать новый размер.
            ctx.request_repaint_after(CACHE_REFRESH_DELAY);
        }
    }

    /// «О приложении» и «Поддержка»: версия, окружение и сведения, которые пригодятся при сообщении об ошибке.
    pub(super) fn settings_about_content(&mut self, ui: &mut Ui, theme: &Theme) {
        group_label(ui, theme, "Mcrate");
        let rows = vec![
            Row::new(mi::ICON_INFO, "Версия", Trailing::Label(env!("CARGO_PKG_VERSION").to_string())),
            Row::new(mi::ICON_MEMORY, "Графический API", Trailing::Label(self.gpu_backend.clone())),
            Row::new(mi::ICON_COMPUTER, "Система", Trailing::Label(std::env::consts::OS.to_string())),
        ];
        settings_group(ui, theme, "about", rows);
    }
}
