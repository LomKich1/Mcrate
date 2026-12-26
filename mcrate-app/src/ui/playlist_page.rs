//! Один экран Material 3 для плейлиста, альбома, подборки и микса: шапка с картинкой на фоне, крупные кнопки и список треков. При прокрутке обложка
//! уменьшается и переезжает в верхнюю строку, как фото на странице артиста.

use egui::{Align, Color32, CursorIcon, FontId, Layout, Popup, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use mcrate_core::{AlbumKind, AlbumRef, ProviderKind, Track};
use mcrate_providers::Page;

use super::artist::avatar_dock_progress;
use super::components::{empty_state, empty_state_top_space};
use super::format::{fmt_total_duration, tracks_word};
use super::home::shade;
use super::layout::{centered_column, pane_scroll, scroll_end_padding, top_margin_overflow};
use super::library::{TrackCollectionKind, edge_fade_color, page_edge_fades};
use super::playlists::PlaylistDialog;
use super::share::{Share, ShareLink, track_share};
use super::track_menu::{m3_frame, menu_item};
use super::widgets::{
    ButtonKind, IconButton, PressShift, collage_sample, elided, icon_button, loading_indicator, paint_remote_image, paint_track_image,
    playlist_cover, press_button, press_content, remote_cover, track_columns_header,
};
use crate::app::{McrateApp, View};
use crate::icons::{self, Icon};
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};

const COVER: f32 = 188.0;
const COMPACT_COVER: f32 = 40.0;
const BAR_H: f32 = 60.0;
/// Насколько ниже верха страницы начинается обложка.
const HERO_TOP: f32 = 48.0;
const BUTTON_H: f32 = 52.0;
/// Доля прокрутки, на которую отстаёт фон.
const PARALLAX: f32 = 0.4;

enum Action {
    Play,
    Shuffle,
    Favorite,
    Share,
    Rename,
    Delete,
    /// Сохранить альбом или подборку своим плейлистом.
    Save,
    /// Открыть уже сохранённую копию.
    OpenSaved(u64),
    /// Загрузить альбом заново.
    Retry,
}

/// Что открыто на странице.
pub(super) enum PageSource {
    Playlist(u64),
    Album(AlbumRef),
    Mix,
}

/// Всё, что нужно шапке, одной копией на кадр.
struct Head {
    name: String,
    /// Свой плейлист: его можно переименовать, удалить и отметить.
    own: bool,
    /// Для альбома и подборки: уже сохранённый плейлист с этим названием.
    saved: Option<u64>,
    caption: &'static str,
    meta: String,
    favorite: bool,
    sample: Vec<Track>,
    /// Картинка и описание самого плейлиста на сервисе.
    artwork: Option<String>,
    description: Option<String>,
}

impl McrateApp {
    pub(super) fn playlist_page(&mut self, ui: &mut Ui, theme: &Theme, source: PageSource) {
        let head = self.page_head(&source);
        let kind = match source {
            PageSource::Album(_) => TrackCollectionKind::Album,
            _ => TrackCollectionKind::Mix,
        };
        // У каждой страницы своя прокрутка.
        let scroll_key = match &source {
            PageSource::Playlist(id) => format!("playlist:{id}"),
            PageSource::Album(a) => format!("album:{:?}:{}:{}", a.provider, a.id, a.title),
            PageSource::Mix => format!("mix:{}", head.name),
        };

        let mut action = None;
        let mut clicked = None;
        centered_column(ui, f32::INFINITY, |ui| {
            let bar = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), BAR_H));
            let mut slot = Rect::NOTHING;
            // Смещение прошлого кадра: по нему фон отстаёт от прокрутки.
            let key = egui::Id::unique(("page_offset", &scroll_key));
            let last: f32 = ui.ctx().data(|d| d.get_temp(key)).unwrap_or(0.0);
            let area = ScrollArea::vertical().id_salt(&scroll_key).auto_shrink([false, false]);
            let output = pane_scroll(ui, self.bleed, area, |area, ui| {
                area.show(ui, |ui| {
                    crate::ui::autoscroll::apply_to_area(ui);
                    // Без подложки верхней строки строки списка обрезаются по её нижнему краю, а не уходят под неё.
                    if !theme.page_blur_active() && edge_fade_color(theme).is_none() {
                        let mut clip = ui.clip_rect();
                        clip.min.y = clip.min.y.max((bar.top() - self.bleed.top + last).min(bar.bottom()));
                        ui.set_clip_rect(clip);
                    }
                    ui.add_space(top_margin_overflow(self.bleed));
                    action = self.playlist_hero(ui, theme, &head, (last, &mut slot));
                    if matches!(source, PageSource::Album(_)) && self.album_notice(ui, theme) {
                        action = Some(Action::Retry);
                    }
                    let tracks = self.page_tracks(&source);
                    if tracks.is_empty() {
                        self.page_empty(ui, theme, &source);
                    } else {
                        track_columns_header(ui, theme, self.column_spec(kind));
                        let current = self.ctl.now.as_ref().map(|t| (t.id.clone(), t.provider));
                        let playing = self.ctl.is_playing();
                        clicked = self.track_collection_rows(ui, theme, tracks, current.as_ref(), playing, kind);
                    }
                    scroll_end_padding(ui, self.bottom_inset);
                })
            });
            let offset = output.state.clamped_offset().y;
            if (offset - last).abs() > 0.01 {
                ui.ctx().data_mut(|d| d.insert_temp(key, offset));
                ui.ctx().request_repaint();
            }
            let panel_top = bar.top() - self.bleed.top;
            let fade_to = if theme.page_blur_active() { bar.bottom() } else { panel_top };
            page_edge_fades(ui, theme, self.bleed, (panel_top, fade_to), self.bottom_inset);
            self.playlist_bar(ui, theme, &head, (bar, slot, offset));
        });
        match action {
            Some(Action::Play) => clicked = Some(0),
            Some(Action::Shuffle) => {
                if !self.ctl.queue.shuffle() {
                    self.ctl.toggle_shuffle();
                }
                clicked = Some(0);
            }
            Some(Action::Share) => self.share = Some(self.page_share(&source, &head)),
            Some(Action::Save) => {
                let tracks = self.page_tracks(&source).to_vec();
                if self.ctl.playlists.create_with(&head.name, &tracks).is_some() {
                    self.ctl.download_status = Some("Сохранено в плейлисты".to_owned());
                }
            }
            Some(Action::OpenSaved(id)) => {
                self.open_playlist = Some(id);
                self.view = View::CollectionPlaylist;
            }
            Some(Action::Retry) => self.ctl.reload_album_page(),
            Some(own) => {
                let PageSource::Playlist(id) = source else { return };
                match own {
                    Action::Favorite => self.ctl.playlists.toggle_favorite(id),
                    Action::Rename => self.playlist_dialog = Some(PlaylistDialog::Rename { id, text: head.name.clone() }),
                    Action::Delete => self.playlist_dialog = Some(PlaylistDialog::Delete(id)),
                    _ => {}
                }
            }
            None => {}
        }
        if let Some(i) = clicked {
            let tracks = self.page_tracks(&source).to_vec();
            self.ctl.play_list(tracks, i);
        }
    }

    fn page_tracks(&self, source: &PageSource) -> &[Track] {
        match source {
            PageSource::Playlist(id) => self.ctl.playlists.get(*id).map_or(&[], |p| p.tracks.as_slice()),
            PageSource::Album(_) => self.ctl.album_tracks(),
            PageSource::Mix => self.open_mix.as_ref().map_or(&[], |mix| mix.tracks.as_slice()),
        }
    }

    fn page_head(&self, source: &PageSource) -> Head {
        let tracks = self.page_tracks(source);
        let secs: u64 = tracks.iter().map(|t| u64::from(t.duration_secs)).sum();
        let mut meta = format!("{} {}", tracks.len(), tracks_word(tracks.len()));
        if secs > 0 {
            meta = format!("{meta} · {}", fmt_total_duration(secs));
        }
        // Название, подпись вида и номер плейлиста на SoundCloud, откуда взять картинку и описание.
        let (name, caption, remote) = match source {
            PageSource::Playlist(id) => {
                let playlist = self.ctl.playlists.get(*id);
                let remote = playlist.and_then(|p| p.remote.as_ref());
                let id = remote.filter(|r| r.provider == ProviderKind::SoundCloud).map(|r| r.remote_id.clone());
                let caption = if remote.is_some() { "Плейлист" } else { "Коллекция" };
                (playlist.map(|p| p.name.clone()).unwrap_or_default(), caption, id)
            }
            PageSource::Album(album) => {
                let caption = if album.kind == AlbumKind::Playlist { "Плейлист" } else { "Альбом" };
                let id = Some(album.id.clone()).filter(|id| album.provider == ProviderKind::SoundCloud && !id.is_empty());
                (album.title.clone(), caption, id)
            }
            PageSource::Mix => (self.open_mix.as_ref().map(|m| m.title.clone()).unwrap_or_default(), "Подборка", None),
        };
        let own = matches!(source, PageSource::Playlist(_));
        let mut head = Head {
            own,
            saved: if own { None } else { self.ctl.playlists.list().iter().find(|p| p.name == name).map(|p| p.id) },
            favorite: matches!(source, PageSource::Playlist(id) if self.ctl.playlists.is_favorite(*id)),
            name,
            caption,
            meta,
            sample: collage_sample(tracks),
            artwork: None,
            description: None,
        };
        if let Some(Page::Ready(info)) = remote.and_then(|r| self.ctl.page_info(true, &r)) {
            (head.artwork, head.description) = (info.cover_url, info.description);
        }
        head
    }

    fn page_empty(&self, ui: &mut Ui, theme: &Theme, source: &PageSource) {
        if matches!(source, PageSource::Album(_)) && self.ctl.album_page().is_some_and(|page| page.tracks.is_loading()) {
            ui.vertical_centered(|ui| loading_indicator(ui, theme, 48.0));
            return;
        }
        let (title, hint) = match source {
            PageSource::Playlist(_) => ("В плейлисте пока пусто", "Добавьте треки через меню «три точки» у любого трека."),
            _ => ("Треков нет", "Здесь не нашлось треков."),
        };
        let top = empty_state_top_space(ui.available_height(), self.bottom_inset);
        empty_state(ui, theme, top, Icon::Queue, title, hint);
    }

    fn page_share(&self, source: &PageSource, head: &Head) -> Share {
        let tracks = self.page_tracks(source);
        let youtube_list = |id: &str| ShareLink::Ready(format!("https://music.youtube.com/playlist?list={id}"));
        let link = match source {
            PageSource::Playlist(id) => match self.ctl.playlists.get(*id).and_then(|p| p.remote.as_ref()) {
                Some(r) if r.provider == ProviderKind::SoundCloud => ShareLink::Page { playlist: true, id: r.remote_id.clone() },
                Some(r) if r.provider == ProviderKind::YoutubeMusic => youtube_list(&r.remote_id),
                _ => ShareLink::None,
            },
            // Сингл без номера альбома: ссылка на сам трек.
            PageSource::Album(a) if a.id.is_empty() => match tracks {
                [only] => track_share(only, false).link,
                _ => ShareLink::None,
            },
            PageSource::Album(a) if a.provider == ProviderKind::SoundCloud => ShareLink::Page { playlist: true, id: a.id.clone() },
            PageSource::Album(a) if a.provider == ProviderKind::YoutubeMusic && a.kind == AlbumKind::Playlist => youtube_list(&a.id),
            _ => ShareLink::None,
        };
        let mut text = head.name.clone();
        for (i, track) in tracks.iter().enumerate() {
            text.push_str(&format!("\n{}. {} — {}", i + 1, track.artists.join(", "), track.title));
        }
        Share { title: head.name.clone(), link, text, copy_only: false }
    }

    /// Большая шапка внутри прокрутки. Обложку рисует верхняя строка (`playlist_bar`), здесь под неё только место.
    fn playlist_hero(&mut self, ui: &mut Ui, theme: &Theme, head: &Head, (offset, slot): (f32, &mut Rect)) -> Option<Action> {
        let p = &theme.palette;
        let width = ui.available_width();
        let height = HERO_TOP + COVER + 20.0 + BUTTON_H + 20.0;
        let (hero, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let background = Rect::from_min_max(hero.min - vec2(self.bleed.left, self.bleed.top), hero.max + vec2(self.bleed.right, 0.0));
        paint_backdrop(ui, theme, background, head, offset);

        *slot = Rect::from_min_size(hero.min + vec2(0.0, HERO_TOP), Vec2::splat(COVER));
        let left = slot.right() + 24.0;
        let max_w = (hero.right() - left).max(0.0);
        let painter = ui.painter();
        let font = |role| FontId::proportional(theme.text_size(role));
        let caption = elided(painter, head.caption, font(TextRole::LabelLarge), p.on_surface_variant, max_w);
        let name = elided(painter, &head.name, font(TextRole::DisplayMedium), p.on_surface, max_w);
        let meta = elided(painter, &head.meta, font(TextRole::BodyLarge), p.on_surface_variant, max_w);
        let about = head.description.as_deref().map(|text| {
            painter.layout(text.lines().take(2).collect::<Vec<_>>().join(" "), font(TextRole::BodyMedium), p.on_surface, max_w.min(460.0))
        });
        // Снизу вверх: текст стоит на нижней грани обложки.
        let mut bottom = slot.bottom();
        if let Some(about) = about {
            let clip = Rect::from_min_size(pos2(left, bottom - about.size().y.min(40.0)), vec2(max_w, 40.0));
            painter.with_clip_rect(clip.intersect(ui.clip_rect())).galley(clip.min, about, p.on_surface);
            bottom = clip.top() - 8.0;
        }
        for galley in [meta, name, caption] {
            bottom -= galley.size().y;
            painter.galley(pos2(left, bottom), galley, p.on_surface);
            bottom -= 4.0;
        }

        let row = Rect::from_min_size(pos2(hero.left(), slot.bottom() + 20.0), vec2(width, BUTTON_H));
        let mut action = None;
        let layout = Layout::left_to_right(Align::Center);
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if big_button(ui, theme, Icon::Play, "Слушать", ButtonKind::Filled) {
                action = Some(Action::Play);
            }
            if icon_button(ui, theme, IconButton::new(Icon::Shuffle, BUTTON_H, "Перемешать").kind(ButtonKind::Tonal)).clicked() {
                action = Some(Action::Shuffle);
            }
            if head.own {
                let more = IconButton::new(Icon::MoreVertical, BUTTON_H, "Ещё").kind(ButtonKind::Tonal);
                let more = icon_button(ui, theme, more);
                Popup::menu(&more).frame(m3_frame(theme)).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if menu_item(ui, theme, Icon::Settings, "Переименовать") {
                        action = Some(Action::Rename);
                    }
                    if menu_item(ui, theme, Icon::Trash, "Удалить плейлист") {
                        action = Some(Action::Delete);
                    }
                });
            }
            // Справа: в избранное и поделиться (справа налево, поэтому порядок обратный).
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if big_button(ui, theme, Icon::Share, "Поделиться", ButtonKind::Tonal) {
                    action = Some(Action::Share);
                }
                let (icon, label, second) = match (head.own, head.saved) {
                    (true, _) if head.favorite => (Icon::Heart, "В избранном", Action::Favorite),
                    (true, _) => (Icon::HeartOutline, "В избранное", Action::Favorite),
                    (false, Some(id)) => (Icon::Checkmark, "Сохранено", Action::OpenSaved(id)),
                    (false, None) => (Icon::Plus, "Сохранить", Action::Save),
                };
                if big_button(ui, theme, icon, label, ButtonKind::Tonal) {
                    action = Some(second);
                }
            });
        });
        action
    }

    /// Верхняя строка и обложка, переезжающая в неё из шапки.
    fn playlist_bar(&self, ui: &mut Ui, theme: &Theme, head: &Head, (bar, slot, offset): (Rect, Rect, f32)) {
        let p = &theme.palette;
        let (shrink, rise) = avatar_dock_progress(offset, theme.settings.reduce_motion);
        if rise > 0.0 {
            let back = Rect::from_min_max(bar.min - vec2(self.bleed.left, self.bleed.top), bar.max + vec2(self.bleed.right, 0.0));
            if let Some(color) = edge_fade_color(theme) {
                ui.painter().rect_filled(back, 0.0, with_alpha(color, (255.0 * rise) as u8));
            }
            // Нажатия по строке не должны доходить до треков под ней.
            if rise > 0.5 {
                ui.interact(back, ui.scope_id().with("playlist_bar"), Sense::click());
            }
            let left = bar.left() + COMPACT_COVER + 12.0;
            let color = with_alpha(p.on_surface, (255.0 * rise) as u8);
            let font = FontId::proportional(theme.text_size(TextRole::TitleLarge));
            let title = elided(ui.painter(), &head.name, font, color, bar.right() - left);
            ui.painter().galley(pos2(left, bar.center().y - title.size().y / 2.0), title, color);
        }
        if slot == Rect::NOTHING {
            return;
        }
        let target = pos2(bar.left() + COMPACT_COVER / 2.0, bar.center().y);
        let size = egui::lerp(COVER..=COMPACT_COVER, shrink);
        // Высота считается от места обложки в покое (`+ offset`), а не от уехавшего вместе со страницей.
        let from = slot.center();
        let center = pos2(egui::lerp(from.x..=target.x, shrink), egui::lerp(from.y + offset..=target.y, rise));
        let rect = Rect::from_center_size(center, Vec2::splat(size));
        let radius = f32::from(theme.shape_radius(ShapeRole::Large)).min(size / 5.0);
        match &head.artwork {
            Some(url) => remote_cover(ui, theme, rect, url, &head.name, radius),
            None => playlist_cover(ui, theme, rect, (&head.name, &head.sample), radius),
        }
    }
}

/// Картинка за шапкой: своя у плейлиста на сервисе, иначе обложка первого трека. Уходит в цвет страницы снизу и слева.
fn paint_backdrop(ui: &mut Ui, theme: &Theme, rect: Rect, head: &Head, offset: f32) {
    // Свой фон приложения заменяет картинку шапки: её растворение в сплошной цвет легло бы поверх него плашкой.
    if theme.settings.background.is_some() {
        return;
    }
    let color = edge_fade_color(theme).unwrap_or(theme.palette.surface);
    // Картинка квадратная: берём полосу чуть выше середины, там обычно главное.
    let side = rect.width().max(rect.height());
    let top = rect.top() - (side - rect.height()) * 0.35 + offset.clamp(0.0, rect.height()) * PARALLAX;
    let image = Rect::from_min_size(pos2(rect.left(), top), Vec2::splat(side));
    let clip = ui.clip_rect();
    ui.set_clip_rect(rect.intersect(clip));
    let painted = match (&head.artwork, head.sample.first()) {
        (Some(url), _) => paint_remote_image(ui, image, url, egui::CornerRadius::ZERO),
        (None, Some(track)) => paint_track_image(ui, image, track, egui::CornerRadius::ZERO),
        (None, None) => false,
    };
    ui.set_clip_rect(clip);
    if !painted {
        return;
    }
    let alpha = |share: f32| (255.0 * share.clamp(0.0, 1.0)) as u8;
    // Общее приглушение и растворение к низу.
    let middle = rect.left() + rect.width() * 0.55;
    shade::fill(ui, rect, 0.0, &[middle], |_, y| {
        let down = (y - rect.top()) / rect.height();
        with_alpha(color, alpha(0.3 + 0.7 * down * down))
    });
    // Под текстом слева темнее.
    shade::fill(ui, rect, 0.0, &[middle], |x, _| with_alpha(color, alpha(0.75 * (middle - x) / (middle - rect.left()))));
    // Последние точки целиком в цвет страницы, чтобы не осталось кромки.
    let edge = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.max);
    ui.painter().rect_filled(edge, 0.0, Color32::from_rgb(color.r(), color.g(), color.b()));
}

/// Крупная кнопка со значком и подписью; вжимается как остальные кнопки.
fn big_button(ui: &mut Ui, theme: &Theme, icon: Icon, label: &str, kind: ButtonKind) -> bool {
    let p = &theme.palette;
    let (fill, color) = match kind {
        ButtonKind::Filled => (p.primary, p.on_primary),
        _ => (theme.tonal_fill(), theme.on_tonal()),
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(theme.text_size(TextRole::TitleMedium)), color);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 74.0, BUTTON_H), Sense::click());
    let (_, scale) = press_button(ui, resp.id, &resp, rect);
    press_content(ui, PressShift::uniform(rect.center(), scale), |ui| {
        let painter = ui.painter();
        painter.rect_filled(rect, BUTTON_H / 2.0, fill);
        icons::paint(theme, painter, icon, pos2(rect.left() + 32.0, rect.center().y), 24.0, color);
        painter.galley(pos2(rect.left() + 50.0, rect.center().y - galley.size().y / 2.0), galley, color);
        super::ripple::state_layer(ui, theme, ui.painter(), &resp, rect, BUTTON_H / 2.0);
    });
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
