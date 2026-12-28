//! Один экран Material 3 для плейлиста, альбома, подборки и микса: шапка с картинкой на фоне, крупные кнопки и список треков. При прокрутке обложка
//! уменьшается и переезжает в верхнюю строку, как фото на странице артиста.

use egui::{Align, Color32, CursorIcon, FontId, Layout, Popup, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use mcrate_core::{AlbumKind, AlbumRef, ProviderKind, Track};
use mcrate_providers::Page;

use super::artist::avatar_dock_progress;
use super::components::{empty_state, empty_state_top_space};
use super::format::{fmt_total_duration, tracks_word};
use super::home::shade;
use super::layout::centered_column;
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
pub(super) const BUTTON_H: f32 = 52.0;
/// Доля прокрутки, на которую отстаёт фон.
const PARALLAX: f32 = 0.4;

/// Реальные координаты обложки и заголовка в прокручиваемой шапке.
#[derive(Clone, Copy)]
pub(super) struct Dock {
    pub cover: Rect,
    pub title: egui::Pos2,
    pub font: f32,
}

impl Dock {
    pub(super) fn details_alpha(offset: f32, reduced: bool) -> f32 {
        // Подписи должны уйти раньше, чем уменьшающийся заголовок пройдёт через них.
        if reduced {
            return 1.0 - avatar_dock_progress(offset, true).1;
        }
        (1.0 - offset / 36.0).clamp(0.0, 1.0)
    }

    fn geometry(self, bar: Rect, offset: f32, reduced: bool) -> (Rect, egui::Pos2) {
        let (shrink, rise) = avatar_dock_progress(offset, reduced);
        let target = pos2(bar.left() + COMPACT_COVER * 0.5, bar.center().y);
        let scroll = vec2(0.0, offset);
        let origin = self.cover.center() + scroll;
        let center = pos2(egui::lerp(origin.x..=target.x, shrink), egui::lerp(origin.y..=target.y, rise));
        let size = egui::lerp(self.cover.width()..=COMPACT_COVER, shrink);
        let rect = Rect::from_center_size(center, Vec2::splat(size));
        let start = self.title + scroll;
        let left = egui::lerp(start.x..=bar.left() + COMPACT_COVER + 12.0, shrink).max(rect.right() + 8.0);
        let y = egui::lerp(start.y..=bar.center().y, rise);
        (rect, pos2(left, y))
    }

    pub(super) fn paint(self, ui: &mut Ui, theme: &Theme, bar: Rect, offset: f32, title: &str, cover: impl FnOnce(&mut Ui, Rect, f32)) {
        let (rect, anchor) = self.geometry(bar, offset, theme.settings.reduce_motion);
        let radius = f32::from(theme.shape_radius(ShapeRole::Large)).min(rect.width() / 5.0);
        cover(ui, rect, radius);
        let (shrink, rise) = avatar_dock_progress(offset, theme.settings.reduce_motion);
        let (left, y) = (anchor.x, anchor.y);
        let right = egui::lerp(ui.max_rect().right()..=bar.right(), rise);
        let font = FontId::new(egui::lerp(self.font..=theme.text_size(TextRole::TitleLarge), shrink), crate::fonts::bold());
        let color = theme.palette.on_surface;
        let label = elided(ui.painter(), title, font, color, (right - left).max(1.0));
        ui.painter().galley(pos2(left, y - label.size().y * 0.5), label, color);
    }
}

enum Action {
    Play,
    Shuffle,
    Download,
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
    /// Нет кнопки у пустых и полностью локальных списков.
    downloading: Option<bool>,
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
            let mut dock = None;
            let (_, offset) = super::components::title_scroll_page(ui, self.bleed, (self.bottom_inset, None), &scroll_key, |ui, offset| {
                // Без подложки верхней строки строки списка обрезаются по её нижнему краю, а не уходят под неё.
                if !theme.page_blur_active() && edge_fade_color(theme).is_none() {
                    let mut clip = ui.clip_rect();
                    clip.min.y = clip.min.y.max((bar.top() - self.bleed.top + offset).min(bar.bottom()));
                    ui.set_clip_rect(clip);
                }
                action = self.playlist_hero(ui, theme, &head, (offset, &mut dock));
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
            });
            let panel_top = bar.top() - self.bleed.top;
            let fade_to = if theme.page_blur_active() { bar.bottom() } else { panel_top };
            page_edge_fades(ui, theme, self.bleed, (panel_top, fade_to), self.bottom_inset);
            if let Some(dock) = dock {
                self.playlist_bar(ui, theme, &head, (bar, dock, offset));
            }
        });
        match action {
            Some(Action::Play) => clicked = Some(0),
            Some(Action::Shuffle) => {
                if !self.ctl.queue.shuffle() {
                    self.ctl.toggle_shuffle();
                }
                clicked = Some(0);
            }
            Some(Action::Download) => self.ctl.toggle_list_download(&self.page_tracks(&source).to_vec()),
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
            downloading: ((own || matches!(source, PageSource::Album(a) if a.kind == AlbumKind::Playlist))
                && tracks.iter().any(|t| t.provider != ProviderKind::Local))
                .then(|| self.ctl.list_downloading(tracks)),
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
    fn playlist_hero(&mut self, ui: &mut Ui, theme: &Theme, head: &Head, (offset, dock): (f32, &mut Option<Dock>)) -> Option<Action> {
        let p = &theme.palette;
        let width = ui.available_width();
        let compact = width < 640.0;
        let side = if compact { 96.0 } else { COVER };
        let title_role = if compact { TextRole::TitleLarge } else { TextRole::DisplayMedium };
        let height = HERO_TOP + side + 20.0 + BUTTON_H + 20.0;
        let (hero, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let background = Rect::from_min_max(hero.min - vec2(self.bleed.left, self.bleed.top), hero.max + vec2(self.bleed.right, 0.0));
        paint_backdrop(ui, theme, background, head.artwork.as_deref(), head.sample.first(), offset);

        let slot = Rect::from_min_size(hero.min + vec2(0.0, HERO_TOP), Vec2::splat(side));
        let left = slot.right() + 24.0;
        let max_w = (hero.right() - left).max(0.0);
        let painter = ui.painter();
        let font = |role| FontId::proportional(theme.text_size(role));
        let caption = elided(painter, head.caption, font(TextRole::LabelLarge), p.on_surface_variant, max_w);
        let name = elided(painter, &head.name, FontId::new(theme.text_size(title_role), crate::fonts::bold()), p.on_surface, max_w);
        let meta = elided(painter, &head.meta, font(TextRole::BodyLarge), p.on_surface_variant, max_w);
        let about = head.description.as_deref().filter(|_| !compact).map(|text| {
            painter.layout(text.lines().take(2).collect::<Vec<_>>().join(" "), font(TextRole::BodyMedium), p.on_surface, max_w.min(460.0))
        });
        // Снизу вверх: текст стоит на нижней грани обложки.
        let mut bottom = slot.bottom();
        let mut layer = painter.clone();
        layer.multiply_opacity(Dock::details_alpha(offset, theme.settings.reduce_motion));
        if let Some(about) = about {
            let clip = Rect::from_min_size(pos2(left, bottom - about.size().y.min(40.0)), vec2(max_w, 40.0));
            layer.with_clip_rect(clip.intersect(ui.clip_rect())).galley(clip.min, about, p.on_surface);
            bottom = clip.top() - 8.0;
        }
        for (index, galley) in [meta, name, caption].into_iter().enumerate() {
            bottom -= galley.size().y;
            if index == 1 {
                *dock = Some(Dock { cover: slot, title: pos2(left, bottom + galley.size().y * 0.5), font: theme.text_size(title_role) });
            } else {
                layer.galley(pos2(left, bottom), galley, p.on_surface);
            }
            bottom -= 4.0;
        }

        let row = Rect::from_min_size(pos2(hero.left(), slot.bottom() + 20.0), vec2(width, BUTTON_H));
        let mut action = None;
        let layout = Layout::left_to_right(Align::Center);
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (play, shuffle) = playback_buttons(ui, theme);
            if play {
                action = Some(Action::Play);
            }
            if shuffle {
                action = Some(Action::Shuffle);
            }
            if let Some(active) = head.downloading {
                if super::library::list_download_button(ui, theme, active, "Скачать все треки плейлиста").clicked() {
                    action = Some(Action::Download);
                }
            }
            if head.own {
                let more = IconButton::new(Icon::MoreVertical, BUTTON_H, "Ещё").kind(ButtonKind::Tonal);
                let more = icon_button(ui, theme, more);
                let frame = if theme.glass_active() { super::track_menu::glass_frame(theme) } else { m3_frame(theme) };
                Popup::menu(&more).frame(frame).show(|ui| {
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
                let compact_actions = ui.available_width() < 380.0;
                let action_button = |ui: &mut Ui, icon, label| {
                    if compact_actions {
                        icon_button(ui, theme, IconButton::new(icon, BUTTON_H, label).kind(ButtonKind::Tonal)).clicked()
                    } else {
                        big_button(ui, theme, icon, label, ButtonKind::Tonal)
                    }
                };
                if action_button(ui, Icon::Share, "Поделиться") {
                    action = Some(Action::Share);
                }
                let (icon, label, second) = match (head.own, head.saved) {
                    (true, _) if head.favorite => (Icon::Heart, "В избранном", Action::Favorite),
                    (true, _) => (Icon::HeartOutline, "В избранное", Action::Favorite),
                    (false, Some(id)) => (Icon::Checkmark, "Сохранено", Action::OpenSaved(id)),
                    (false, None) => (Icon::Plus, "Сохранить", Action::Save),
                };
                if action_button(ui, icon, label) {
                    action = Some(second);
                }
            });
        });
        action
    }

    /// Верхняя строка и обложка, переезжающая в неё из шапки.
    fn playlist_bar(&self, ui: &mut Ui, theme: &Theme, head: &Head, (bar, dock, offset): (Rect, Dock, f32)) {
        let (_, rise) = avatar_dock_progress(offset, theme.settings.reduce_motion);
        if rise > 0.0 {
            let back = Rect::from_min_max(bar.min - vec2(self.bleed.left, self.bleed.top), bar.max + vec2(self.bleed.right, 0.0));
            if let Some(color) = edge_fade_color(theme) {
                ui.painter().rect_filled(back, 0.0, with_alpha(color, (255.0 * rise) as u8));
            }
            // Нажатия по строке не должны доходить до треков под ней.
            if rise > 0.5 {
                ui.interact(back, ui.scope_id().with("playlist_bar"), Sense::click());
            }
        }
        dock.paint(ui, theme, bar, offset, &head.name, |ui, rect, radius| match &head.artwork {
            Some(url) => remote_cover(ui, theme, rect, url, &head.name, radius),
            None => playlist_cover(ui, theme, rect, (&head.name, &head.sample), radius),
        });
    }
}

/// Картинка за шапкой: своя у плейлиста на сервисе, иначе обложка первого трека. Уходит в цвет страницы снизу и слева.
pub(super) fn paint_backdrop(ui: &mut Ui, theme: &Theme, rect: Rect, artwork: Option<&str>, first: Option<&Track>, offset: f32) {
    // Свой фон приложения заменяет картинку шапки: её растворение в сплошной цвет легло бы поверх него плашкой.
    if theme.settings.background.is_some() {
        return;
    }
    if theme.glass_active() {
        // На общих обоях не вставляем прямоугольник с собственным непрозрачным фоном.
        // Из обложки берём рассеянный цвет, сводя его к нулю по всем четырём краям.
        if let Some(colors) = first.and_then(super::widgets::edge_colors)
            && rect.is_positive()
            && ui.is_rect_visible(rect)
        {
            let stops = [0.12, 0.30, 0.55, 0.80].map(|t| rect.left() + rect.width() * t);
            shade::fill(ui, rect, 0.0, &stops, |x, y| {
                let u = ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                let v = ((y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                let hue = colors[0].lerp_to_gamma(colors[1], u).lerp_to_gamma(colors[2].lerp_to_gamma(colors[3], u), v);
                let weight = (u / 0.30).min((1.0 - u) / 0.70) * 4.0 * v * (1.0 - v);
                with_alpha(hue, (weight * 58.0) as u8)
            });
        }
        return;
    }
    let color = edge_fade_color(theme).unwrap_or(theme.palette.surface);
    // Картинка квадратная: берём полосу чуть выше середины, там обычно главное.
    let side = rect.width().max(rect.height());
    let top = rect.top() - (side - rect.height()) * 0.35 + offset.clamp(0.0, rect.height()) * PARALLAX;
    let image = Rect::from_min_size(pos2(rect.left(), top), Vec2::splat(side));
    let clip = ui.clip_rect();
    ui.set_clip_rect(rect.intersect(clip));
    let painted = match (artwork, first) {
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

/// Общий ряд воспроизведения для плейлистов и коллекций.
pub(super) fn playback_buttons(ui: &mut Ui, theme: &Theme) -> (bool, bool) {
    let play = big_button(ui, theme, Icon::Play, "Слушать", ButtonKind::Filled);
    let shuffle = icon_button(ui, theme, IconButton::new(Icon::Shuffle, BUTTON_H, "Перемешать").kind(ButtonKind::Tonal)).clicked();
    (play, shuffle)
}

/// Крупная кнопка со значком и подписью; вжимается как остальные кнопки.
fn big_button(ui: &mut Ui, theme: &Theme, icon: Icon, label: &str, kind: ButtonKind) -> bool {
    let p = &theme.palette;
    let (fill, color) = match kind {
        ButtonKind::Filled => (p.primary, p.on_primary),
        _ => (theme.tonal_fill(), theme.on_tonal()),
    };
    let size = theme.text_size(TextRole::TitleMedium);
    let font = if theme.glass_active() { FontId::new(size, crate::fonts::bold()) } else { FontId::proportional(size) };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 74.0, BUTTON_H), Sense::click());
    let (_, scale) = press_button(ui, resp.id, &resp, rect);
    press_content(ui, PressShift::uniform(rect.center(), scale), |ui| {
        let painter = ui.painter();
        if theme.glass_active() {
            crate::theme::glass::relief(ui, theme, rect, BUTTON_H / 2.0, fill);
        } else {
            painter.rect_filled(rect, BUTTON_H / 2.0, fill);
        }
        icons::paint(theme, painter, icon, pos2(rect.left() + 32.0, rect.center().y), 24.0, color);
        painter.galley(pos2(rect.left() + 50.0, rect.center().y - galley.size().y / 2.0), galley, color);
        super::ripple::state_layer(ui, theme, ui.painter(), &resp, rect, BUTTON_H / 2.0);
    });
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_and_title_dock_together_without_drifting_after_scroll() {
        let bar = Rect::from_min_size(pos2(12.0, 10.0), vec2(480.0, 60.0));
        for side in [96.0, COVER] {
            let origin = Rect::from_min_size(pos2(12.0, 90.0), Vec2::splat(side));
            let title = origin.right_center() + vec2(24.0, 0.0);
            let frame = |offset: f32| {
                let delta = vec2(0.0, -offset);
                Dock { cover: origin.translate(delta), title: title + delta, font: 28.0 }.geometry(bar, offset, false)
            };
            assert_eq!(frame(0.0), (origin, title));
            let (small, label) = frame(450.0);
            assert_eq!(small.width(), COMPACT_COVER);
            assert_eq!(small.center().y, bar.center().y);
            assert_eq!(label.y, bar.center().y);
            assert_eq!(frame(900.0), (small, label));
            for y in 0..450 {
                let (rect, pos) = frame(y as f32);
                assert!(pos.x >= rect.right() + 8.0);
            }
        }
    }
}
