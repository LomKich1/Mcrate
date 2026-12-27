//! Раздел «Профиль» меню настроек: локальный баннер, крупная аватарка, имя и карточка со сведениями.
//!
//! Профиль только локальный: учётных записей в приложении нет, всё хранится на этом компьютере (`mcrate_core::Profile`,
//! аватарка обрабатывается в `mcrate_providers::avatar`, баннер — в `mcrate_providers::wallpaper`).
//! Раскладка как у профиля в мессенджерах: аватарка и имя по центру, под ними ряд кнопок («Выбрать фото», «Изменить»,
//! «Убрать фото»), ниже строки «значение и подпись», каждая на своей плашке с зазором, как блоки настроек. Интеграции и сведения о коллекции здесь не повторяются: они
//! есть в «Подключениях» настроек и в самой библиотеке.
//!
//! Кнопки без контура и продавливаются целиком: плашка и содержимое уменьшаются вместе (как плитки и карточка профиля на главном экране настроек), а не
//! только содержимым.

use std::path::Path;
use std::sync::Arc;

use egui::{Align2, ColorImage, Context, CursorIcon, FontId, Id, Rect, Response, RichText, Sense, TextureOptions, Ui, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons as mi;
use mcrate_core::{NICKNAME_MAX_CHARS, paths};
use mcrate_providers::wallpaper;

use super::apple::{GROUP_RADIUS, group_fill};
use super::controls::{Row, Trailing, paint_avatar, paint_symbol, settings_group};
use super::local_user_name;
use crate::account::AccountState;
use crate::app::McrateApp;
use crate::app_background::{self, BackgroundStyle, SOURCE_SIDE};
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};
use crate::ui::components::{DialogChoice, TextDialog, text_dialog};
use crate::ui::ripple::state_layer;
use crate::ui::widgets::{
    PressShift, SegmentPos, SelectableText, error_banner, press_button, press_content, segment_gap, segment_radius, segment_shape,
    selectable_galley, snap_plate,
};

/// Сторона большой аватарки в шапке экрана, в точках.
const AVATAR_SIZE: f32 = 120.0;
/// Высота баннера: половина аватарки заходит на его нижний край.
const BANNER_HEIGHT: f32 = 144.0;
/// Разделяет фотографию и аватарку даже на пёстрой шапке.
const AVATAR_BORDER: f32 = 4.0;
/// Зазор над группой действий с баннером.
const BANNER_GAP: f32 = 10.0;
/// Расширения картинок, которые умеет читать движок (`mcrate_providers::avatar`).
pub(in crate::ui) const PICTURE_EXT: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
/// Высота кнопки действия в ряду, в точках.
const ACTION_H: f32 = 76.0;
/// Зазор между кнопками ряда.
const ACTION_GAP: f32 = 10.0;
/// Запас ширины под длинную подпись в ряду быстрых действий Liquid Glass.
const GLASS_ACTION_MIN_W: f32 = 136.0;
/// Зазор от имени до границы карточки профиля.
const HERO_PAD: i8 = 18;
/// Размер аватарки в компактной карточке профиля.
const GLASS_AVATAR_SIZE: f32 = 96.0;
/// Высота широкой кнопки («Вернуть имя по умолчанию»).
const WIDE_ACTION_H: f32 = 56.0;
/// Строка сведений: отступ текста от края плашки, вертикальные поля, зазор между значением и подписью, наименьшая высота.
const INFO_PAD_X: f32 = 20.0;
const INFO_PAD_Y: f32 = 12.0;
const INFO_TEXT_GAP: f32 = 2.0;
const INFO_ROW_MIN_H: f32 = 60.0;

/// Что делают кнопки экрана.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    PickAvatar,
    Nickname,
    RemoveAvatar,
    PickBanner,
    RemoveBanner,
    ResetNickname,
}

/// В памяти egui разделяем только пиксели: для Liquid Glass текстуры у каждого контекста свои.
#[derive(Clone, Default)]
struct ProfileBanner {
    image: Option<Arc<ColorImage>>,
    /// Повреждённый файл тоже можно убрать, хотя его пиксели показать нельзя.
    has_file: bool,
    error: Option<String>,
}

impl ProfileBanner {
    fn id() -> Id {
        Id::unique("profile_banner")
    }

    fn from_image(image: image::RgbaImage) -> Self {
        let size = [image.width() as usize, image.height() as usize];
        let pixels = ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        Self { image: Some(Arc::new(pixels)), has_file: true, error: None }
    }

    fn load() -> Self {
        let Some(path) = paths::profile_banner_file() else { return Self::default() };
        match wallpaper::load_profile_banner(&path, SOURCE_SIDE) {
            Ok(Some(image)) => Self::from_image(image),
            Ok(None) => Self::default(),
            Err(e) => {
                Self { has_file: true, error: Some(format!("Не удалось загрузить баннер: {e}")), image: None }
            }
        }
    }

    fn cached(ctx: &Context) -> Self {
        if let Some(banner) = ctx.data(|d| d.get_temp::<Self>(Self::id())) {
            return banner;
        }
        let banner = Self::load();
        ctx.data_mut(|d| d.insert_temp(Self::id(), banner.clone()));
        banner
    }

    fn change(ctx: &Context, source: Option<&Path>) {
        let result = match (paths::profile_banner_file(), source) {
            (Some(path), Some(file)) => wallpaper::import_profile_banner(file, &path, SOURCE_SIDE).map(Self::from_image),
            (Some(path), None) => wallpaper::remove_profile_banner(&path).map(|()| Self::default()),
            (None, _) => Err("Не найдена папка приложения для баннера.".to_string()),
        };
        let banner = result.unwrap_or_else(|error| Self { error: Some(error), ..Self::cached(ctx) });
        ctx.data_mut(|d| d.insert_temp(Self::id(), banner));
        ctx.request_repaint();
    }
}

/// После полного сброса шапка открывается с диска заново, без прежних пикселей и сообщений об ошибках.
pub(super) fn forget_profile_banner(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<ProfileBanner>(ProfileBanner::id()));
}

/// Как кнопка выглядит.
struct ActionButton {
    icon: MaterialIcon,
    label: &'static str,
    enabled: bool,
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
    /// «Профиль»: аватарка и имя, кнопки действий, карточка сведений. В Liquid Glass
    /// быстрые действия становятся списком при нехватке ширины. Обработку всех действий
    /// оставляем в конце отрисовки, чтобы за кадр применялось не более одного выбора.
    pub(super) fn settings_profile_content(&mut self, ui: &mut Ui, theme: &Theme) {
        // Пока строка есть в памяти egui, окно ввода никнейма открыто; в ней же лежит текст поля.
        let dialog_id = egui::Id::unique("profile_nickname_dialog");
        let app = self;
        let apple = theme.glass_active();
        let name = app.ctl.profile.display_name(local_user_name()).to_string();
        let has_nickname = app.ctl.profile.nickname().is_some();
        let has_avatar = app.ctl.avatar().is_some();
        let busy = app.ctl.avatar_busy();

        let banner = ProfileBanner::cached(ui.ctx());
        if apple {
            let top = if banner.image.is_some() { 0 } else { HERO_PAD };
            let margin = egui::Margin { top, bottom: HERO_PAD, ..Default::default() };
            egui::Frame::new().fill(group_fill(theme)).corner_radius(GROUP_RADIUS).inner_margin(margin).show(ui, |ui| {
                ui.set_width(ui.available_width());
                profile_hero(ui, theme, &name, app, banner.image);
            });
        } else {
            profile_hero(ui, theme, &name, app, banner.image);
        }

        for err in [app.ctl.avatar_error(), banner.error.as_deref()].into_iter().flatten() {
            ui.add_space(8.0);
            error_banner(ui, theme, err);
        }

        // Пока картинка обрабатывается, выбрать другую нельзя: две обработки сразу не нужны.
        let buttons = [
            ActionButton {
                icon: mi::ICON_ADD_A_PHOTO, label: if busy { "Обработка…" } else { "Выбрать фото" }, enabled: !busy
            },
            ActionButton { icon: mi::ICON_EDIT, label: "Изменить имя", enabled: true },
            ActionButton { icon: mi::ICON_DELETE, label: "Убрать фото", enabled: has_avatar && !busy },
        ];
        let actions = [Action::PickAvatar, Action::Nickname, Action::RemoveAvatar];
        ui.add_space(20.0);
        let min_width = (GLASS_ACTION_MIN_W + ACTION_GAP) * buttons.len() as f32 - ACTION_GAP;
        let pressed =
            if apple && ui.available_width() < min_width { action_list(ui, theme, &buttons) } else { action_row(ui, theme, &buttons) };
        let mut chosen = pressed.map(|i| actions[i]).or(banner_actions(ui, theme, banner.has_file));

        ui.add_space(16.0);
        let created = format_date(app.ctl.profile.created_date());
        // Никнейм отдельной строкой не повторяем: он уже крупно написан в шапке.
        if apple {
            let rows = vec![Row::plain("Профиль создан", Trailing::Label(created.clone()))];
            settings_group(ui, theme, "profile_info", rows);
        } else {
            info_rows(ui, theme, &[(&created, "Профиль создан")]);
        }

        if has_nickname {
            ui.add_space(10.0);
            let reset = ActionButton { icon: mi::ICON_RESTART_ALT, label: "Вернуть имя по умолчанию", enabled: true };
            let clicked = if apple {
                let rows = vec![Row::new(reset.icon, reset.label, Trailing::Action)];
                settings_group(ui, theme, "profile_reset_name", rows).is_some()
            } else {
                wide_action(ui, theme, "profile_reset_name", &reset)
            };
            if clicked {
                chosen = Some(Action::ResetNickname);
            }
        }

        if let Some(action) = chosen {
            app.run_profile_action(ui.ctx(), action, dialog_id);
        }
        app.nickname_dialog(ui.ctx(), theme, dialog_id);
    }

    /// Выполняет действие нажатой кнопки.
    fn run_profile_action(&mut self, ctx: &egui::Context, action: Action, dialog_id: egui::Id) {
        match action {
            Action::Nickname => {
                let current = self.ctl.profile.nickname().unwrap_or_default().to_string();
                ctx.data_mut(|d| d.insert_temp(dialog_id, current));
            }
            Action::PickAvatar | Action::PickBanner => {
                let Some(file) = rfd::FileDialog::new().add_filter("Картинки", &PICTURE_EXT).pick_file() else { return };
                if action == Action::PickBanner {
                    ProfileBanner::change(ctx, Some(&file));
                } else {
                    self.ctl.set_avatar_from(file);
                }
            }
            Action::RemoveBanner => ProfileBanner::change(ctx, None),
            Action::RemoveAvatar => self.ctl.remove_avatar(),
            Action::ResetNickname => {
                self.ctl.profile.set_nickname("");
            }
        }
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

/// Кнопки шапки отдельной группой, чтобы не путать их с выбором и удалением аватарки.
fn banner_actions(ui: &mut Ui, theme: &Theme, has_file: bool) -> Option<Action> {
    ui.add_space(BANNER_GAP);
    let title = if has_file { "Заменить баннер" } else { "Выбрать баннер" };
    let mut rows = vec![Row::new(mi::ICON_IMAGE, title, Trailing::Action)];
    if has_file {
        rows.push(Row::new(mi::ICON_DELETE, "Убрать баннер", Trailing::Action));
    }
    match settings_group(ui, theme, "profile_banner_actions", rows) {
        Some(0) => Some(Action::PickBanner),
        Some(1) => Some(Action::RemoveBanner),
        _ => None,
    }
}

/// Верх экрана: большая аватарка, имя и строка о состоянии профиля, всё по центру.
fn profile_hero(ui: &mut Ui, theme: &Theme, name: &str, app: &McrateApp, banner: Option<Arc<ColorImage>>) {
    let p = &theme.palette;
    let glass = theme.glass_active();
    let avatar_size = if glass { GLASS_AVATAR_SIZE } else { AVATAR_SIZE };
    if !glass {
        ui.add_space(8.0);
    }
    ui.vertical_centered(|ui| {
        let radius = avatar_size / 2.0;
        let center = if let Some(image) = banner {
            let size = vec2(ui.available_width(), BANNER_HEIGHT + radius);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let rect = Rect::from_min_size(area.min, vec2(area.width(), BANNER_HEIGHT));
            let texture = ui.ctx().load_texture_cached("profile_banner", ProfileBanner::id(), image, TextureOptions::LINEAR);
            let style = BackgroundStyle { dim: 0.0, ..Default::default() };
            app_background::paint(ui.painter(), (rect, plate_radius(theme, rect)), &texture, &style);
            let center = rect.center_bottom();
            ui.painter().circle_filled(center, radius + AVATAR_BORDER, if glass { group_fill(theme) } else { p.surface });
            center
        } else {
            ui.allocate_exact_size(vec2(avatar_size, avatar_size), Sense::hover()).0.center()
        };
        paint_avatar(ui, theme, center, radius, avatar_size * 0.4, name, app.ctl.avatar());
        ui.add_space(14.0);
        ui.add(
            egui::Label::new(
                RichText::new(name).family(crate::fonts::bold()).size(theme.text_size(TextRole::HeadlineSmall)).color(p.on_surface),
            )
            .truncate(),
        );
        ui.add_space(2.0);
        let status = profile_subtitle(app.ctl.soundcloud_state());
        ui.add(egui::Label::new(RichText::new(status).size(theme.text_size(TextRole::BodyMedium)).color(p.on_surface_variant)).truncate());
    });
}

/// Ряд кнопок одинаковой ширины на всю строку. Возвращает номер нажатой.
fn action_row(ui: &mut Ui, theme: &Theme, buttons: &[ActionButton]) -> Option<usize> {
    let total_w = ui.available_width();
    let count = buttons.len().max(1) as f32;
    let width = (total_w - ACTION_GAP * (count - 1.0)) / count;
    let (area, _) = ui.allocate_exact_size(vec2(total_w, ACTION_H), Sense::hover());
    let mut clicked = None;
    for (i, button) in buttons.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(area.left() + i as f32 * (width + ACTION_GAP), area.top()), vec2(width, ACTION_H));
        let sense = if button.enabled { Sense::click() } else { Sense::hover() };
        let resp = ui.interact(rect, ui.scope_id().with(("profile_action", i)), sense);
        let (shown, scale) = paint_plate(ui, theme, rect, &resp, button.enabled);
        paint_action_content(ui, theme, (rect, scale), button, false);
        finish_plate(ui, theme, shown, &resp, button.enabled);
        let label = button.label;
        let enabled = button.enabled;
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        if button.enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// Те же кнопки списком строк (Liquid Glass). Недоступная кнопка показана со знаком «—» и не нажимается.
/// Возвращает номер нажатой.
fn action_list(ui: &mut Ui, theme: &Theme, buttons: &[ActionButton]) -> Option<usize> {
    let rows = buttons
        .iter()
        .map(|b| Row::new(b.icon, b.label, if b.enabled { Trailing::Chevron } else { Trailing::Label("—".into()) }))
        .collect();
    settings_group(ui, theme, "profile_actions", rows).filter(|&i| buttons[i].enabled)
}

/// Кнопка на всю ширину: значок слева, подпись рядом. Возвращает `true`, если нажали.
fn wide_action(ui: &mut Ui, theme: &Theme, id: &str, button: &ActionButton) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), WIDE_ACTION_H), Sense::hover());
    let resp = ui.interact(rect, ui.scope_id().with(id), if button.enabled { Sense::click() } else { Sense::hover() });
    let (shown, scale) = paint_plate(ui, theme, rect, &resp, button.enabled);
    paint_action_content(ui, theme, (rect, scale), button, true);
    finish_plate(ui, theme, shown, &resp, button.enabled);
    let label = button.label;
    let enabled = button.enabled;
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    button.enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Радиус плашки кнопки: крупный, но не больше половины высоты.
fn plate_radius(theme: &Theme, rect: Rect) -> f32 {
    let radius = if theme.glass_active() { GROUP_RADIUS } else { theme.shape_radius(ShapeRole::ExtraLarge) as f32 };
    radius.min(rect.height() * 0.5)
}

/// Заливка плашки (без контура). Нажатая кнопка сжимается целиком, вместе с плашкой (`press_button`), а содержимое
/// уменьшается в той же мере. Возвращает сжатый прямоугольник и масштаб содержимого (1 в покое).
fn paint_plate(ui: &Ui, theme: &Theme, base: Rect, resp: &Response, enabled: bool) -> (Rect, f32) {
    let p = &theme.palette;
    let (shown, scale) = if enabled { press_button(ui, resp.id, resp, base) } else { (base, 1.0) };
    let fill = if theme.glass_active() { group_fill(theme) } else { p.surface_container_high };
    ui.painter().rect_filled(shown, plate_radius(theme, shown), fill);
    (shown, scale)
}

/// Слой состояния (наведение и крапинки нажатия) поверх содержимого, как у плиток настроек. У недоступной кнопки его нет.
fn finish_plate(ui: &Ui, theme: &Theme, shown: Rect, resp: &Response, enabled: bool) {
    if enabled {
        state_layer(ui, theme, ui.painter(), resp, shown, plate_radius(theme, shown));
    }
}

/// Значок и подпись кнопки: столбиком по центру или (`wide`) в строку слева. Рисуются по `base` (кнопка в покое)
/// и сжимаются вместе с плашкой в `scale` раз. Недоступная кнопка бледная.
fn paint_action_content(ui: &mut Ui, theme: &Theme, (base, scale): (Rect, f32), button: &ActionButton, wide: bool) {
    let p = &theme.palette;
    let color = if button.enabled { p.on_surface } else { with_alpha(p.on_surface, 97) };
    let font = if theme.glass_active() {
        FontId::new(theme.text_size(TextRole::LabelLarge), crate::fonts::bold())
    } else {
        FontId::proportional(theme.text_size(TextRole::BodyMedium))
    };
    press_content(ui, PressShift::uniform(base.center(), scale), |ui| {
        let painter = ui.painter().with_clip_rect(base.shrink2(vec2(6.0, 0.0)));
        if wide {
            let cy = base.center().y;
            paint_symbol(&painter, button.icon, pos2(base.left() + 30.0, cy), 24.0, color);
            painter.text(pos2(base.left() + 56.0, cy), Align2::LEFT_CENTER, button.label, font, color);
        } else {
            let center = base.center();
            let tint = if theme.glass_active() && button.enabled { p.primary } else { color };
            paint_symbol(&painter, button.icon, pos2(center.x, center.y - 13.0), 24.0, tint);
            painter.text(pos2(center.x, center.y + 19.0), Align2::CENTER_CENTER, button.label, font, color);
        }
    });
}

/// Сведения: каждая строка на своей плашке, между плашками зазор, крупные углы у первой сверху и последней снизу, мелкие
/// на стыках (как в блоках настроек, `settings_group`). Значение крупнее, под ним приглушённая подпись.
fn info_rows(ui: &mut Ui, theme: &Theme, rows: &[(&str, &str)]) {
    let p = &theme.palette;
    let count = rows.len();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = segment_gap(ui);
        ui.set_width(ui.available_width());
        for (index, (value, label)) in rows.iter().enumerate() {
            let value_galley =
                ui.painter().layout_no_wrap(value.to_string(), FontId::proportional(theme.text_size(TextRole::TitleMedium)), p.on_surface);
            let label_galley = ui.painter().layout_no_wrap(
                label.to_string(),
                FontId::proportional(theme.text_size(TextRole::BodySmall)),
                p.on_surface_variant,
            );
            let height = (value_galley.size().y + INFO_TEXT_GAP + label_galley.size().y + INFO_PAD_Y * 2.0).max(INFO_ROW_MIN_H);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let radius = segment_radius(theme, SegmentPos { index, count });
            ui.painter().add(segment_shape(snap_plate(ui, rect), radius, p.surface_container_high));
            // Длинное значение обрезается краем плашки, а не вылезает за неё.
            let clip = rect.shrink2(vec2(INFO_PAD_X, 0.0));
            let top = rect.center().y - (value_galley.size().y + INFO_TEXT_GAP + label_galley.size().y) * 0.5;
            let label_y = top + value_galley.size().y + INFO_TEXT_GAP;
            // Сведения можно выделять и копировать мышью (`widgets/selectable.rs`).
            let value = SelectableText {
                id: Id::unique(("profile_info_value", index)),
                pos: pos2(rect.left() + INFO_PAD_X, top),
                color: p.on_surface,
                clip,
            };
            selectable_galley(ui, value, value_galley);
            let label = SelectableText {
                id: Id::unique(("profile_info_label", index)),
                pos: pos2(rect.left() + INFO_PAD_X, label_y),
                color: p.on_surface_variant,
                clip,
            };
            selectable_galley(ui, label, label_galley);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_forgets_cached_profile_banner() {
        let ctx = Context::default();
        let banner = ProfileBanner::from_image(image::RgbaImage::new(6, 2));
        ctx.data_mut(|d| d.insert_temp(ProfileBanner::id(), banner));
        assert_eq!(ProfileBanner::cached(&ctx).image.unwrap().size, [6, 2]);
        forget_profile_banner(&ctx);
        assert!(ctx.data(|d| d.get_temp::<ProfileBanner>(ProfileBanner::id())).is_none());
    }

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
