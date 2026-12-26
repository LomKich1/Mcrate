//! Экран одного плейлиста (`View::CollectionPlaylist`): «Слушать», «Переименовать», «Удалить» и список треков.
//! Список своих плейлистов, подписок и коллекций живёт в левой панели (`ui/library_panel.rs`).
//! «Локальная коллекция», «Скачанные» и «Понравившиеся» это варианты общей страницы коллекции (`ui/library.rs`).

use egui::{RichText, ScrollArea, Sense, Ui, Vec2};
use mcrate_core::Track;

use super::components::{empty_state, empty_state_top_space, same_track_as, track_list};
use super::layout::{TRACK_LIST_MAX_WIDTH, centered_column, pane_scroll, rows_in_view, scroll_end_padding};
use super::library::page_edge_fades;
use super::playlist_page::PageSource;
use super::playlists::{PlaylistDialog, tracks_count_text};
use super::widgets::{ButtonKind, apply_list_gap, collage_sample, pill_button, playlist_cover};
use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::theme::Theme;

/// Сторона обложки плейлиста на его экране и скругление её внешних углов.
const PLAYLIST_COVER_SIZE: f32 = 96.0;
/// Скругление обложки плейлиста в Liquid Glass; в Material 3 берётся из общей шкалы.
const PLAYLIST_COVER_RADIUS: f32 = 14.0;

/// Кнопки экрана плейлиста.
#[derive(Clone, Copy)]
enum PlaylistAction {
    Play,
    Rename,
    Delete,
}

impl McrateApp {
    /// Один плейлист: «Слушать», «Переименовать», «Удалить» и список треков. Трек убирают через меню «три точки».
    pub(crate) fn collection_playlist_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(playlist) = self.open_playlist.and_then(|id| self.ctl.playlists.get(id)) else {
            self.open_playlist = None;
            self.view = View::Home;
            return;
        };
        // Material 3: новый экран (`playlist_page.rs`). Liquid Glass остаётся прежним.
        if !theme.glass_active() {
            let id = playlist.id;
            self.playlist_page(ui, theme, PageSource::Playlist(id));
            return;
        }
        let (id, name, count) = (playlist.id, playlist.name.clone(), playlist.tracks.len());
        // В обложку идут несколько треков с разными обложками: копируются они, а не весь список (в нём могут быть тысячи).
        let cover_tracks: Vec<Track> = collage_sample(&playlist.tracks);
        let mut action = None;
        let mut clicked = None;
        centered_column(ui, f32::INFINITY, |ui| {
            let p = &theme.palette;
            ui.heading(&name);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (cover, _) = ui.allocate_exact_size(Vec2::splat(PLAYLIST_COVER_SIZE), Sense::hover());
                playlist_cover(
                    ui,
                    theme,
                    cover,
                    (&name, &cover_tracks),
                    if theme.glass_active() { PLAYLIST_COVER_RADIUS } else { f32::from(crate::theme::radius::LARGE) },
                );
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(tracks_count_text(count)).color(p.on_surface_variant));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(count > 0, |ui| {
                            if pill_button(ui, theme, "Слушать", Some(Icon::Play), ButtonKind::Filled).clicked() {
                                action = Some(PlaylistAction::Play);
                            }
                        });
                        if pill_button(ui, theme, "Переименовать", None, ButtonKind::Tonal).clicked() {
                            action = Some(PlaylistAction::Rename);
                        }
                        if pill_button(ui, theme, "Удалить", None, ButtonKind::Tonal).clicked() {
                            action = Some(PlaylistAction::Delete);
                        }
                    });
                });
            });
            ui.add_space(6.0);
            let list_top = ui.cursor().top();
            pane_scroll(ui, self.bleed.below_header(), ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
                    crate::ui::autoscroll::apply_to_area(ui);
                    match self.ctl.playlists.get(id) {
                        Some(pl) if !pl.tracks.is_empty() => clicked = self.track_rows_in_view(ui, theme, &pl.tracks),
                        _ => {
                            let top = empty_state_top_space(ui.available_height(), self.bottom_inset);
                            empty_state(
                                ui,
                                theme,
                                top,
                                Icon::Queue,
                                "В плейлисте пока пусто",
                                "Добавьте треки через меню «три точки» у любого трека.",
                            );
                        }
                    }
                    scroll_end_padding(ui, self.bottom_inset);
                })
            });
            // Шапка плейлиста не перекрывает список, поэтому сверху только короткое растворение у его начала.
            page_edge_fades(ui, theme, self.bleed, (list_top, list_top + 6.0), self.bottom_inset);
        });
        match action {
            Some(PlaylistAction::Play) => clicked = clicked.or(Some(0)),
            Some(PlaylistAction::Rename) => self.playlist_dialog = Some(PlaylistDialog::Rename { id, text: name }),
            Some(PlaylistAction::Delete) => self.playlist_dialog = Some(PlaylistDialog::Delete(id)),
            None => {}
        }
        if let Some(i) = clicked {
            // Копия очереди делается только по клику, не каждый кадр.
            let tracks = self.ctl.playlists.get(id).map(|p| p.tracks.clone()).unwrap_or_default();
            self.ctl.play_list(tracks, i);
        }
    }

    /// Любой список треков в общей прокрутке: рисуются только видимые строки. Возвращает номер строки, по которой кликнули.
    fn track_rows_in_view(&self, ui: &mut Ui, theme: &Theme, items: &[Track]) -> Option<usize> {
        centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| {
            apply_list_gap(ui, theme);
            let current = self.ctl.now.as_ref().map(|t| (t.id.clone(), t.provider));
            let playing = self.ctl.is_playing();
            let is_current = |track: &Track| same_track_as(current.as_ref(), track);
            rows_in_view(ui, items.len(), theme.list_item_height(2), |ui, range| {
                track_list(ui, theme, range.map(|i| (i, &items[i])), items.len(), is_current, playing)
            })
        })
    }
}
