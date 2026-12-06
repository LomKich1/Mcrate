//! Блоки правой панели «Сведения» и «Далее в очереди», кнопка подписки и окно «Сведения».
//!
//! Вынесены из `side_panel.rs`, чтобы тот не рос: здесь только то, что есть у трека и очереди (авторы, композитор и
//! издатель из `Track::credits`, следующий трек из `Controller::next_track`). Окна, как и «Об исполнителе», гаснут плавно.

use egui::{Align, Layout, RichText, Sense, Ui, UiBuilder, Vec2, vec2};
use mcrate_core::{ArtistRef, ProviderKind, Track, TrackCredits};

use super::components::fading_modal_card;
use super::now_playing::hover_link;
use super::side_panel::{CARD_PAD, CARD_TITLE_SIZE, DialogAction, SidePanelMode, card_frame, close_button, dialog_fade};
use super::widgets::{ButtonKind, artist_ref_for_name, pill_button_width, track_cover};
use crate::app::McrateApp;
use crate::controller::provider_label;
use crate::theme::{ShapeRole, TextRole, Theme};

/// Ширина кнопки подписки в строке исполнителя, px.
const FOLLOW_W: f32 = 116.0;
/// Высота строки с кнопкой (кнопка «таблетка» 40 px).
const ROW_H: f32 = 40.0;
/// Сторона обложки следующего трека, px.
const NEXT_COVER: f32 = 48.0;
/// Ширина окна «Сведения», px.
const CREDITS_DIALOG_W: f32 = 400.0;
/// Подпись исполнителя трека в блоке «Сведения».
const MAIN_ARTIST_ROLE: &str = "Основной исполнитель";

/// Строки блока «Сведения» кроме исполнителя: кто и в какой роли. Пусто, если сервис ничего не дал.
fn credit_lines(credits: &TrackCredits) -> Vec<(&str, &'static str)> {
    let mut lines = Vec::new();
    if let Some(writers) = credits.writers.as_deref() {
        lines.push((writers, "Композитор · Автор текста"));
    }
    if let Some(publisher) = credits.publisher.as_deref() {
        lines.push((publisher, "Издатель"));
    }
    lines
}

/// Можно ли подписаться на автора: подписки есть только у SoundCloud и только когда сервис знает id автора.
pub(super) fn can_follow_artist(artist: &ArtistRef) -> bool {
    artist.provider == ProviderKind::SoundCloud && artist.id.is_some()
}

/// Кнопка «Подписаться» / «Вы подписаны», как на экране автора. `true` по щелчку.
pub(super) fn follow_button(ui: &mut Ui, theme: &Theme, subscribed: bool, width: Option<f32>) -> bool {
    let (label, kind) =
        if subscribed { ("Вы подписаны", ButtonKind::Tonal) } else { ("Подписаться", ButtonKind::Outlined) };
    pill_button_width(ui, theme, label, None, (kind, width)).clicked()
}

/// Заголовок карточки и справа приглушённая ссылка («Показать все», «Показать очередь»). `true`, если по ссылке щёлкнули.
fn card_header(ui: &mut Ui, theme: &Theme, (title, link): (&str, &str)) -> bool {
    let muted = theme.palette.on_surface_variant;
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(RichText::new(title).size(CARD_TITLE_SIZE).strong()).truncate());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            clicked = hover_link(ui, RichText::new(link).size(12.5).strong().color(muted), muted).clicked();
        });
    });
    clicked
}

/// Строка «имя и роль под ним»; справа, если нужно, кнопка подписки. Возвращает `true` по щелчку на кнопке.
fn person_row(ui: &mut Ui, theme: &Theme, (name, role): (&str, &str), follow: Option<bool>) -> bool {
    let muted = theme.palette.on_surface_variant;
    let mut clicked = false;
    ui.horizontal(|ui| {
        let button_w = if follow.is_some() { FOLLOW_W + ui.spacing().item_spacing.x } else { 0.0 };
        let text_w = (ui.available_width() - button_w).max(0.0);
        ui.allocate_ui_with_layout(vec2(text_w, ROW_H), Layout::top_down(Align::Min), |ui| {
            ui.add(egui::Label::new(RichText::new(name).size(14.5).strong()).truncate());
            ui.add(egui::Label::new(RichText::new(role).size(12.5).color(muted)).truncate());
        });
        if let Some(subscribed) = follow {
            clicked = follow_button(ui, theme, subscribed, Some(FOLLOW_W));
        }
    });
    clicked
}

impl McrateApp {
    /// Блок «Сведения»: исполнитель с кнопкой подписки, композитор и издатель, если сервис их назвал.
    /// «Показать все» открывает окно с полным списком.
    pub(super) fn side_credits_card(&mut self, ui: &mut Ui, theme: &Theme, track: &Track) {
        let Some(name) = track.artists.first() else { return };
        let artist = artist_ref_for_name(track, name);
        let follow = artist.as_ref().filter(|a| can_follow_artist(a)).map(|a| self.ctl.is_subscribed(a));
        let (mut show_all, mut toggle) = (false, false);
        card_frame(ui, theme, |ui| {
            show_all = card_header(ui, theme, ("Сведения", "Показать все"));
            ui.add_space(10.0);
            toggle = person_row(ui, theme, (name, MAIN_ARTIST_ROLE), follow);
            for line in credit_lines(&track.credits) {
                ui.add_space(8.0);
                person_row(ui, theme, line, None);
            }
        });
        if toggle && let Some(artist) = &artist {
            self.ctl.toggle_subscription(artist);
        }
        if show_all {
            self.side_credits_dialog = true;
        }
    }

    /// Блок «Далее в очереди»: следующий трек. Нажатие по треку переходит к нему, «Показать очередь» открывает вкладку
    /// очереди. Без следующего трека (очередь кончается, повтор выключен) блока нет.
    pub(super) fn side_next_card(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(next) = self.ctl.next_track.clone() else { return };
        let (mut show_queue, mut play) = (false, false);
        card_frame(ui, theme, |ui| {
            show_queue = card_header(ui, theme, ("Далее в очереди", "Показать очередь"));
            ui.add_space(10.0);
            play = next_row(ui, theme, &next);
        });
        if play {
            self.ctl.next();
        }
        if show_queue {
            self.side_mode = SidePanelMode::Queue;
        }
    }

    /// Окно «Сведения»: все исполнители трека, композитор и издатель, источник. Звать каждый кадр из `app.rs`.
    pub(crate) fn show_side_credits_dialog(&mut self, ctx: &egui::Context, theme: &Theme) {
        let fade = dialog_fade(ctx, theme, "side_credits", self.side_credits_dialog);
        if fade <= 0.0 {
            return;
        }
        let Some(track) = self.ctl.now.clone() else {
            self.side_credits_dialog = false;
            return;
        };
        let out = fading_modal_card(ctx, theme, ("side_credits_info", CREDITS_DIALOG_W), fade, |ui| credits_dialog_body(ui, theme, &track));
        if !self.side_credits_dialog {
            return; // окно гаснет: повторные щелчки и Esc ему уже не нужны
        }
        if matches!(out.inner, Some(DialogAction::Close)) || (out.inner.is_none() && out.dismissed) {
            self.side_credits_dialog = false;
        }
    }
}

/// Следующий трек в карточке: обложка, название и исполнители. `true`, если по строке щёлкнули.
fn next_row(ui: &mut Ui, theme: &Theme, track: &Track) -> bool {
    let muted = theme.palette.on_surface_variant;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), NEXT_COVER), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let cover = egui::Rect::from_min_size(rect.min, Vec2::splat(NEXT_COVER));
    track_cover(ui, theme, cover, track, f32::from(theme.shape_radius(ShapeRole::Small)));
    let text = egui::Rect::from_min_max(egui::pos2(cover.right() + f32::from(CARD_PAD), rect.top()), rect.right_bottom());
    let mut text_ui = ui.new_child(UiBuilder::new().max_rect(text).layout(Layout::top_down(Align::Min)));
    let title = RichText::new(&track.title).size(14.5).strong();
    let title = if resp.hovered() { title.underline() } else { title };
    text_ui.add_space(6.0);
    text_ui.add(egui::Label::new(title).truncate());
    text_ui.add(egui::Label::new(RichText::new(track.artists.join(", ")).size(12.5).color(muted)).truncate());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Далее: {}", track.title)));
    resp.clicked()
}

/// Содержимое окна «Сведения». Разделы без данных не рисуются.
fn credits_dialog_body(ui: &mut Ui, theme: &Theme, track: &Track) -> Option<DialogAction> {
    let muted = theme.palette.on_surface_variant;
    let mut action = None;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Сведения").size(theme.text_size(TextRole::TitleLarge)).strong());
            ui.add(egui::Label::new(RichText::new(&track.title).size(13.0).strong().color(muted)).truncate());
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if close_button(ui, theme) {
                action = Some(DialogAction::Close);
            }
        });
    });
    section(ui, theme, "Исполнитель", &track.artists.iter().map(|a| (a.as_str(), MAIN_ARTIST_ROLE)).collect::<Vec<_>>());
    for (who, role) in credit_lines(&track.credits) {
        let heading = if role == "Издатель" { "Издатель" } else { "Композиция и текст" };
        section(ui, theme, heading, &[(who, role)]);
    }
    section(ui, theme, "Источник", &[(provider_label(track.provider), "")]);
    action
}

/// Раздел окна: заголовок и строки «имя, роль». Пустой список не рисуется.
fn section(ui: &mut Ui, theme: &Theme, heading: &str, lines: &[(&str, &str)]) {
    if lines.is_empty() {
        return;
    }
    ui.add_space(16.0);
    ui.label(RichText::new(heading).size(theme.text_size(TextRole::TitleMedium)).strong());
    for (name, role) in lines {
        ui.add_space(6.0);
        ui.label(RichText::new(*name).size(14.5));
        if !role.is_empty() {
            ui.label(RichText::new(*role).size(12.5).color(theme.palette.on_surface_variant));
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::Id;

    use super::*;

    /// Композитор и издатель попадают в блок по порядку, пустые записи пропускаются.
    #[test]
    fn credit_lines_list_only_what_the_service_gave() {
        assert!(credit_lines(&TrackCredits::default()).is_empty());
        let both = TrackCredits { writers: Some("Иванов".into()), publisher: Some("Лейбл".into()) };
        assert_eq!(credit_lines(&both), [("Иванов", "Композитор · Автор текста"), ("Лейбл", "Издатель")]);
        let only_label = TrackCredits { writers: None, publisher: Some("Лейбл".into()) };
        assert_eq!(credit_lines(&only_label), [("Лейбл", "Издатель")]);
    }

    /// Подписаться можно только на автора SoundCloud с известным id.
    #[test]
    fn follow_needs_a_soundcloud_author_with_an_id() {
        assert!(can_follow_artist(&ArtistRef::new("А", ProviderKind::SoundCloud, Some("1".into()))));
        assert!(!can_follow_artist(&ArtistRef::new("А", ProviderKind::SoundCloud, None)));
        assert!(!can_follow_artist(&ArtistRef::new("А", ProviderKind::Local, Some("1".into()))));
    }

    /// Идентификаторы окон и кнопок не совпадают: пустая заглушка не заберёт щелчок чужого окна.
    #[test]
    fn dialog_ids_are_distinct() {
        assert_ne!(Id::unique("side_credits_info"), Id::unique("side_artist_info"));
    }
}
