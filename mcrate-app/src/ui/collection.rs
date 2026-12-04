//! Раздел «Библиотека»: главный экран-список и его подэкраны.
//!
//! Главный экран (`View::Collection`): строки-переходы «Понравившиеся», «Подписки», «Плейлисты», «Скачанные»,
//! «Локальная коллекция» и внизу блок «Недавно слушали» (последние `RECENT_COUNT` треков + «Смотреть все»).
//! «Локальная коллекция» и «Скачанные» — два варианта общей страницы коллекции (`ui/library.rs`):
//! первый показывает локальные файлы, второй — постоянные онлайн-загрузки с меткой сервиса на обложке.
//! «Понравившиеся», «Плейлисты» и один плейлист (`View::CollectionPlaylist`) лежат здесь;
//! история хранится на диске (`Controller::history`).

use egui::{CursorIcon, FontId, RichText, ScrollArea, Sense, Ui, Vec2, pos2, vec2};
use mcrate_core::{ArtistRef, Track};

use egui_material_icons::icons as mi;

use super::components::{
    FLAT_HEADER_H, back_header, bleed_under_header, draw_header_in, empty_state, empty_state_top_space, flat_back_header, nav_list,
    reserve_header, same_track_as, track_list,
};
use super::format::followers_text;
use super::layout::{
    SETTINGS_CONTENT_MAX_WIDTH, TRACK_LIST_MAX_WIDTH, centered_column, pane_scroll, rows_in_view, scroll_end_padding,
};
use super::playlists::{PlaylistDialog, playlist_row, tracks_count_text};
use super::settings::controls::{Row, Trailing, settings_group};
use super::widgets::{ButtonKind, SegmentPos, apply_list_gap, artist_avatar, collage_sample, elided, pill_button, playlist_cover, press_rect, segment_gap};
use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::theme::Theme;

/// Сторона круга-аватара на экране подписок, px.
const SUBSCRIPTION_AVATAR: f32 = 112.0;
/// Ширина одной карточки автора (аватар + подписи), px.
const SUBSCRIPTION_CARD_W: f32 = 128.0;
/// Высота карточки автора, px.
const SUBSCRIPTION_CARD_H: f32 = 168.0;
/// Зазор между карточками в сетке, px.
const SUBSCRIPTION_GAP: f32 = 12.0;
/// Насколько затемняется аватар под курсором (непрозрачность слоя состояния): намёк, что карточку можно нажать.
const SUBSCRIPTION_HOVER_ALPHA: f32 = 0.10;
/// За сколько секунд подсветка наведения появляется и гаснет.
const SUBSCRIPTION_HOVER_SECS: f32 = 0.14;

/// Сколько последних треков показываем внизу главного экрана раздела.
const RECENT_COUNT: usize = 10;
/// Сторона обложки плейлиста на его экране и скругление её внешних углов.
const PLAYLIST_COVER_SIZE: f32 = 96.0;
const PLAYLIST_COVER_RADIUS: f32 = 14.0;

/// Кнопки экрана плейлиста.
#[derive(Clone, Copy)]
enum PlaylistAction {
    Play,
    Rename,
    Delete,
}

impl McrateApp {
    /// Главный экран раздела «Библиотека».
    pub(crate) fn collection_view(&mut self, ui: &mut Ui, theme: &Theme) {
        centered_column(ui, f32::INFINITY, |ui| {
            // Заголовок у левого края содержимого (на одной вертикали со стрелкой «назад» подэкранов), а не над меню.
            ui.heading("Библиотека");
            ui.add_space(8.0);
            pane_scroll(ui, self.bleed.below_header(), ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
                    self.collection_menu(ui, theme);
                    self.collection_recent(ui, theme);
                    scroll_end_padding(ui, self.bottom_inset);
                })
            });
        });
    }

    /// Меню подразделов: «Понравившиеся», «Подписки», «Плейлисты», «Скачанные», «Локальная коллекция».
    fn collection_menu(&mut self, ui: &mut Ui, theme: &Theme) {
        let uploads = format!("Своих файлов: {}", self.ctl.library.len());
        let liked = tracks_count_text(self.ctl.likes.items().len());
        let subscriptions = format!("Авторов: {}", self.ctl.subscriptions.items().len());
        let playlists = format!("Плейлистов: {}", self.ctl.playlists.list().len());
        let downloaded = tracks_count_text(self.ctl.downloaded.len());
        let views = [
            View::CollectionLiked,
            View::CollectionSubscriptions,
            View::CollectionPlaylists,
            View::CollectionDownloaded,
            View::Library,
        ];
        // Меню шириной 700 и с тем же видом пунктов, что на экране настроек.
        centered_column(ui, SETTINGS_CONTENT_MAX_WIDTH, |ui| {
            if theme.glass_active() {
                let rows = [
                    (views[0], "Понравившиеся", liked),
                    (views[1], "Подписки", subscriptions),
                    (views[2], "Плейлисты", playlists),
                    (views[3], "Скачанные", downloaded),
                    (views[4], "Локальная коллекция", uploads),
                ];
                if let Some(view) = nav_list(ui, theme, &rows, SETTINGS_CONTENT_MAX_WIDTH, true) {
                    self.view = view;
                }
            } else {
                let rows = vec![
                    Row::new(mi::ICON_FAVORITE, "Понравившиеся", Trailing::Value(liked)),
                    Row::new(mi::ICON_GROUP, "Подписки", Trailing::Value(subscriptions)),
                    Row::new(mi::ICON_QUEUE_MUSIC, "Плейлисты", Trailing::Value(playlists)),
                    Row::new(mi::ICON_DOWNLOAD, "Скачанные", Trailing::Value(downloaded)),
                    Row::new(mi::ICON_FOLDER, "Локальная коллекция", Trailing::Value(uploads)),
                ];
                if let Some(i) = settings_group(ui, theme, "collection", rows) {
                    self.view = views[i];
                }
            }
        });
    }

    /// Блок «Недавно слушали»: последние `RECENT_COUNT` треков и «Смотреть все».
    fn collection_recent(&mut self, ui: &mut Ui, theme: &Theme) {
        let p = &theme.palette;
        centered_column(ui, SETTINGS_CONTENT_MAX_WIDTH, |ui| {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Недавно слушали").size(18.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.ctl.history.items().is_empty() && pill_button(ui, theme, "Смотреть все", None, ButtonKind::Tonal).clicked()
                    {
                        self.view = View::CollectionHistory;
                    }
                });
            });
            ui.add_space(6.0);
            if self.ctl.history.items().is_empty() {
                ui.label(RichText::new("Здесь появятся треки, которые вы включали в этом сеансе.").color(p.on_surface_variant));
            } else {
                let history = self.ctl.history.items();
                let recent = &history[..history.len().min(RECENT_COUNT)];
                if let Some(i) = self.history_rows(ui, theme, recent) {
                    // Очередь = эти же три трека (как в «Моей музыке»: очередь это показанный список).
                    self.ctl.play_list(recent.to_vec(), i);
                }
            }
        });
    }

    /// Полная история прослушивания (за сеанс).
    pub(crate) fn collection_history_view(&mut self, ui: &mut Ui, theme: &Theme) {
        centered_column(ui, f32::INFINITY, |ui| {
            let p = &theme.palette;
            if back_header(ui, theme, "История") {
                self.view = View::Collection;
            }
            ui.add_space(4.0);
            pane_scroll(ui, self.bleed.below_header(), ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
                    if self.ctl.history.items().is_empty() {
                        ui.label(RichText::new("Пока пусто: включите любой трек.").color(p.on_surface_variant));
                    } else {
                        if let Some(i) = self.history_rows_in_view(ui, theme) {
                            // Копия очереди делается только по клику, не каждый кадр.
                            let items = self.ctl.history.items().to_vec();
                            self.ctl.play_list(items, i);
                        }
                    }
                    scroll_end_padding(ui, self.bottom_inset);
                })
            });
        });
    }

    /// Экран подписок: сетка авторов с аватаром, именем и числом подписчиков (как в списке подписок сервиса).
    pub(crate) fn collection_subscriptions_view(&mut self, ui: &mut Ui, theme: &Theme) {
        // Если только что смотрели автора — запомним его профиль для сетки (аватар, подписчики).
        if let Some(info) = self.ctl.artist_page().and_then(|page| page.info.ready().cloned()) {
            self.ctl.remember_artist_profile(info);
        }
        let mut open: Option<ArtistRef> = None;
        let mut back = false;
        centered_column(ui, f32::INFINITY, |ui| {
            // Шапка прозрачная: рисуется после сетки, которая уходит под неё до верха панели.
            let header = reserve_header(ui, FLAT_HEADER_H);
            ui.add_space(8.0);
            let items = self.ctl.subscriptions.items();
            if items.is_empty() {
                back = draw_header_in(ui, header, |ui| flat_back_header(ui, theme, "Подписки"));
                let top = empty_state_top_space(ui.available_height(), self.bottom_inset);
                empty_state(
                    ui,
                    theme,
                    top,
                    Icon::HeartOutline,
                    "Подписок пока нет",
                    "Нажмите «Подписаться» на странице автора — он появится здесь.",
                );
                return;
            }
            let bleed = bleed_under_header(ui, self.bleed.below_header(), header);
            pane_scroll(ui, bleed, ScrollArea::vertical().id_salt("subscriptions_grid").auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
                    centered_column(ui, SETTINGS_CONTENT_MAX_WIDTH, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(SUBSCRIPTION_GAP, SUBSCRIPTION_GAP + 4.0);
                            for sub in items {
                                // Берём первую страницу с id: по ней открываем автора и ищем профиль.
                                let artist = sub
                                    .refs
                                    .iter()
                                    .find(|r| r.id.is_some())
                                    .cloned()
                                    .unwrap_or_else(|| ArtistRef::new(sub.name.clone(), mcrate_core::ProviderKind::Local, None));
                                let profile = self.ctl.subscription_profile(&artist);
                                let avatar_url = profile.and_then(|p| p.avatar_url.as_deref());
                                let followers = profile.and_then(|p| p.followers);
                                if subscription_card(ui, theme, &sub.name, avatar_url, followers) {
                                    open = Some(artist);
                                }
                            }
                        });
                    });
                    scroll_end_padding(ui, self.bottom_inset);
                })
            });
            back = draw_header_in(ui, header, |ui| flat_back_header(ui, theme, "Подписки"));
        });
        if back {
            self.view = View::Collection;
        }
        if let Some(artist) = open {
            self.open_artist(artist);
        }
    }

    /// «Плейлисты»: список плейлистов; клик открывает плейлист.
    pub(crate) fn collection_playlists_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut back = false;
        let mut open = None;
        centered_column(ui, f32::INFINITY, |ui| {
            // Шапка прозрачная: рисуется после списка, который уходит под неё до верха панели.
            let header = reserve_header(ui, FLAT_HEADER_H);
            ui.add_space(4.0);
            let bleed = bleed_under_header(ui, self.bleed.below_header(), header);
            pane_scroll(ui, bleed, ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
                    centered_column(ui, SETTINGS_CONTENT_MAX_WIDTH, |ui| {
                        let playlists = self.ctl.playlists.list();
                        if playlists.is_empty() {
                            let top = empty_state_top_space(ui.available_height(), self.bottom_inset);
                            empty_state(
                                ui,
                                theme,
                                top,
                                Icon::Queue,
                                "Плейлистов пока нет",
                                "Создайте первый и собирайте в него любимые треки.",
                            );
                        }
                        // Material 3: сегментированный список (зазор и крупные углы у краёв), Liquid Glass: строки встык.
                        ui.spacing_mut().item_spacing.y = if theme.glass_active() { 0.0 } else { segment_gap(ui) };
                        let count = playlists.len();
                        for (index, playlist) in playlists.iter().enumerate() {
                            if playlist_row(ui, theme, playlist, None, Some(SegmentPos { index, count })) {
                                open = Some(playlist.id);
                            }
                        }
                    });
                    scroll_end_padding(ui, self.bottom_inset);
                })
            });
            back = draw_header_in(ui, header, |ui| flat_back_header(ui, theme, "Плейлисты"));
        });
        if back {
            self.view = View::Collection;
        }
        if let Some(id) = open {
            self.open_playlist = Some(id);
            self.view = View::CollectionPlaylist;
        }
    }

    /// Один плейлист: «Слушать», «Переименовать», «Удалить» и список треков. Трек убирают через меню «три точки».
    pub(crate) fn collection_playlist_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(playlist) = self.open_playlist.and_then(|id| self.ctl.playlists.get(id)) else {
            self.open_playlist = None;
            self.view = View::CollectionPlaylists;
            return;
        };
        let (id, name, count) = (playlist.id, playlist.name.clone(), playlist.tracks.len());
        // В обложку идут несколько треков с разными обложками: копируются они, а не весь список (в нём могут быть тысячи).
        let cover_tracks: Vec<Track> = collage_sample(&playlist.tracks);
        let mut back = false;
        let mut action = None;
        let mut clicked = None;
        centered_column(ui, f32::INFINITY, |ui| {
            let p = &theme.palette;
            back = back_header(ui, theme, &name);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (cover, _) = ui.allocate_exact_size(Vec2::splat(PLAYLIST_COVER_SIZE), Sense::hover());
                playlist_cover(ui, theme, cover, (&name, &cover_tracks), PLAYLIST_COVER_RADIUS);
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
            pane_scroll(ui, self.bleed.below_header(), ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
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
        });
        if back {
            self.view = View::CollectionPlaylists;
        }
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

    /// Вся история в общей прокрутке: рисуются только видимые строки (`layout::rows_in_view`), а не все 700.
    /// Возвращает номер строки, по которой кликнули.
    fn history_rows_in_view(&self, ui: &mut Ui, theme: &Theme) -> Option<usize> {
        self.track_rows_in_view(ui, theme, self.ctl.history.items())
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

    /// Список треков из истории; возвращает номер строки, по которой кликнули.
    fn history_rows(&self, ui: &mut Ui, theme: &Theme, items: &[Track]) -> Option<usize> {
        centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| {
            apply_list_gap(ui, theme);
            let current = self.ctl.now.as_ref().map(|t| (t.id.clone(), t.provider));
            let playing = self.ctl.is_playing();
            let is_current = |track: &Track| same_track_as(current.as_ref(), track);
            track_list(ui, theme, items.iter().enumerate(), items.len(), is_current, playing)
        })
    }
}

/// Круглый аватар, имя и число подписчиков. `true`, если нажали карточку.
///
/// Наведение: курсор-«рука», затемнение аватара и имя цвета акцента. Нажатие вдавливает только аватар (`press_rect`);
/// подписи стоят на месте. Клик ловится по всей карточке, а не по сжатому кругу, поэтому край не дрожит под курсором.
fn subscription_card(ui: &mut Ui, theme: &Theme, name: &str, avatar_url: Option<&str>, followers: Option<u64>) -> bool {
    let p = &theme.palette;
    let (rect, resp) = ui.allocate_exact_size(vec2(SUBSCRIPTION_CARD_W, SUBSCRIPTION_CARD_H), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("subscription_hover"), resp.hovered(), SUBSCRIPTION_HOVER_SECS);
    let avatar_side = SUBSCRIPTION_AVATAR.min(rect.width());
    let avatar_rest = egui::Rect::from_center_size(pos2(rect.center().x, rect.top() + avatar_side * 0.5), Vec2::splat(avatar_side));
    // Вдавливается только аватар: имя и подпись ниже рисуются от `avatar_rest`, то есть от места в покое.
    let avatar_rect = press_rect(ui, resp.id, &resp, avatar_rest);
    // Именно `new_child`, а не `scope_builder`: scope после выхода сдвигает курсор родителя на свой `min_rect`,
    // а карточка уже выделена целиком через `allocate_exact_size`. Двойное выделение ломало раскладку
    // `horizontal_wrapped`, и карточки наезжали друг на друга по диагонали.
    let mut avatar_ui = ui.new_child(egui::UiBuilder::new().max_rect(avatar_rect));
    artist_avatar(&mut avatar_ui, theme, avatar_rect, avatar_url, name, avatar_rect.width() * 0.5);
    let painter = ui.painter();
    painter.circle_filled(avatar_rect.center(), avatar_rect.width() * 0.5, p.on_surface.gamma_multiply(SUBSCRIPTION_HOVER_ALPHA * hover));
    let text_w = rect.width() - 4.0;
    let name_color = p.on_surface.lerp_to_gamma(p.primary, hover);
    let name_pos = pos2(rect.center().x, avatar_rest.bottom() + 10.0);
    let name_galley = elided(painter, name, FontId::proportional(13.0), name_color, text_w);
    painter.galley(pos2(name_pos.x - name_galley.size().x * 0.5, name_pos.y), name_galley, name_color);
    if let Some(count) = followers {
        let caption = followers_text(count);
        let sub = elided(painter, &caption, FontId::proportional(12.0), p.on_surface_variant, text_w);
        painter.galley(pos2(rect.center().x - sub.size().x * 0.5, name_pos.y + 18.0), sub, p.on_surface_variant);
    }
    resp.clicked()
}

