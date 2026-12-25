//! Блоки правой панели «Сведения» и «Далее в очереди», кнопка подписки и окно «Сведения».
//!
//! Вынесены из `side_panel.rs`, чтобы тот не рос: здесь только то, что есть у трека и очереди (авторы, композитор и
//! издатель из `Track::credits`, следующий трек из `Controller::next_track`). Окна, как и «Об исполнителе», гаснут плавно.

use egui::{Align, Layout, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2, scroll_area::ScrollBarVisibility, vec2};
use mcrate_core::{ArtistRef, ProviderKind, Track, TrackCredits};

use super::components::{fading_modal_card, track_list};
use super::layout::{rows_in_view, wheel_scroll_area};
use super::now_playing::hover_link;
use super::pager::{Pager, Slide};
use super::side_panel::{CARD_PAD, CARD_TITLE_SIZE, DialogAction, SidePanelMode, card_frame, close_button, dialog_fade};
use super::widgets::{ButtonKind, apply_list_gap, pill_button_width, track_cover};
use crate::app::McrateApp;
use crate::controller::provider_label;
use crate::theme::{ShapeRole, TextRole, Theme};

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

/// Строка «имя и роль под ним».
fn person_row(ui: &mut Ui, theme: &Theme, (name, role): (&str, &str)) {
    let muted = theme.palette.on_surface_variant;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), ROW_H), Layout::top_down(Align::Min), |ui| {
            ui.add(egui::Label::new(RichText::new(name).size(14.5).strong()).truncate());
            ui.add(egui::Label::new(RichText::new(role).size(12.5).color(muted)).truncate());
        });
    });
}

impl McrateApp {
    /// Блок «Сведения»: исполнитель, композитор и издатель, если сервис их назвал.
    /// «Показать все» открывает окно с полным списком.
    pub(super) fn side_credits_card(&mut self, ui: &mut Ui, theme: &Theme, track: &Track) {
        let Some(name) = track.artists.first() else { return };
        let mut show_all = false;
        card_frame(ui, theme, |ui| {
            show_all = card_header(ui, theme, ("Сведения", "Показать все"));
            ui.add_space(10.0);
            person_row(ui, theme, (name, MAIN_ARTIST_ROLE));
            for line in credit_lines(&track.credits) {
                ui.add_space(8.0);
                person_row(ui, theme, line);
            }
        });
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

    /// Вкладка «Очередь»: что играет сейчас и ближайшие треки в порядке проигрывания (с учётом перемешивания), сколько их
    /// отдаёт движок (`PlaybackState::upcoming`). Клик по ближайшему треку сразу его включает, очередь остаётся той же.
    /// Клик по играющему ставит на паузу и обратно. Строки те же, что в остальных списках (`components::track_list`).
    pub(super) fn side_queue_list(&mut self, ui: &mut Ui, theme: &Theme) {
        let muted = theme.palette.on_surface_variant;
        let Some(now) = self.ctl.now.clone() else {
            ui.label(RichText::new("Очередь пуста: включите любой трек.").size(13.0).color(muted));
            return;
        };
        let upcoming = self.ctl.upcoming.clone(); // общий список: копируется только счётчик ссылок
        let playing = self.ctl.is_playing();
        // Смена играющего трека листается: прежний уезжает вверх и гаснет, новый приезжает снизу.
        let (time, animate) = (ui.input(|i| i.time), !theme.settings.reduce_motion);
        let key = NowKey(now);
        let pager = self.side_now.get_or_insert_with(|| Pager::new(key.clone()));
        pager.go(key, Slide::Up, time, animate);
        let (mut toggle, mut picked) = (false, None);
        wheel_scroll_area(
            ui,
            "side_queue",
            ScrollArea::vertical().auto_shrink([false, false]).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden),
            |area, ui| {
                area.show(ui, |ui| {
                    super::autoscroll::apply_to_area(ui);
                    apply_list_gap(ui, theme);
                    queue_heading(ui, theme, "Сейчас играет");
                    let row = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), theme.list_item_height(2)));
                    pager.show(ui, row, |ui, key| {
                        toggle |= track_list(ui, theme, std::iter::once((0, &key.0)), 1, |_| true, playing).is_some();
                    });
                    ui.add_space(12.0);
                    queue_heading(ui, theme, "Далее");
                    if upcoming.is_empty() {
                        ui.label(RichText::new("Дальше ничего нет.").size(13.0).color(muted));
                        return;
                    }
                    picked = rows_in_view(ui, upcoming.len(), theme.list_item_height(2), |ui, range| {
                        track_list(ui, theme, range.map(|i| (i, &upcoming[i])), upcoming.len(), |_| false, playing)
                    });
                    ui.add_space(12.0);
                })
            },
        );
        if toggle {
            self.ctl.toggle_pause();
        }
        if let Some(offset) = picked {
            self.ctl.play_upcoming(offset);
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

/// Играющий трек как страница листания в очереди: страницы различаются треком (id и сервис), а не всеми полями.
#[derive(Clone, Debug)]
pub(crate) struct NowKey(pub(super) Track);

impl PartialEq for NowKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id && self.0.provider == other.0.provider
    }
}

impl std::hash::Hash for NowKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.id.hash(state);
        self.0.provider.hash(state);
    }
}

/// Заголовок раздела списка очереди («Сейчас играет», «Далее»).
fn queue_heading(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(RichText::new(text).size(theme.text_size(TextRole::TitleMedium)).strong());
    ui.add_space(6.0);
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
