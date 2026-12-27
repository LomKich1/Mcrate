//! Правая панель: подписка на артиста и очередь воспроизведения.

use egui::{Align, Layout, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2, scroll_area::ScrollBarVisibility, vec2};
use mcrate_core::{ArtistRef, ProviderKind, Track};

use super::components::track_list;
use super::layout::{rows_in_view, wheel_scroll_area};
use super::now_playing::hover_link;
use super::pager::{Pager, Slide};
use super::side_panel::{CARD_PAD, CARD_TITLE_SIZE, SidePanelMode, card_frame};
use super::widgets::{ButtonKind, apply_list_gap, pill_button_width, track_cover};
use crate::app::McrateApp;
use crate::theme::{ShapeRole, TextRole, Theme};

/// Сторона обложки следующего трека, px.
const NEXT_COVER: f32 = 48.0;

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

impl McrateApp {
    /// Блок «Далее в очереди»: следующий трек. Нажатие по треку переходит к нему, «Показать очередь» открывает вкладку
    /// очереди. Без следующего трека (очередь кончается, повтор выключен) блока нет.
    pub(super) fn side_next_card(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(next) = self.ctl.next_track.clone() else { return };
        let (mut show_queue, mut play) = (false, false);
        card_frame(ui, theme, |ui| {
            let muted = theme.palette.on_surface_variant;
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new("Далее в очереди").size(CARD_TITLE_SIZE).strong()).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    show_queue = hover_link(ui, RichText::new("Показать очередь").size(12.5).strong().color(muted), muted).clicked();
                });
            });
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
                    apply_list_gap(ui, theme);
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

/// Заголовок следующих треков в очереди.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_needs_a_soundcloud_author_with_an_id() {
        assert!(can_follow_artist(&ArtistRef::new("А", ProviderKind::SoundCloud, Some("1".into()))));
        assert!(!can_follow_artist(&ArtistRef::new("А", ProviderKind::SoundCloud, None)));
        assert!(!can_follow_artist(&ArtistRef::new("А", ProviderKind::Local, Some("1".into()))));
    }
}
