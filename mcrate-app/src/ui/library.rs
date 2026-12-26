//! Экраны коллекций треков: «Локальная коллекция», «Скачанные», «Понравившиеся» и альбом (плейлист) сервиса.
//! Все используют одну компоновку и общий список; отличаются источником данных и меткой сервиса на обложке.
//! Треки альбома грузит контроллер (`Controller::open_album_page`), страница лишь показывает его состояние.

use std::borrow::Cow;

use egui::{Align, Layout, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};

use super::components::{
    EmptyText, HEADER_ROW_H, Tab, TabsField, TitleRow, bleed_under_header, bottom_fade, columned_track_list, draw_header_in, empty_state,
    empty_state_top_space, empty_state_with, floating_tab_strip, header_tabs_rect, pinned_tab_strip, reserve_header, title_row,
    title_scroll_page, title_shown_after, top_fade,
};
use super::format::{fmt_date, fmt_total_duration, tracks_word};
use super::home::LIKED_SCOPE_TABS;
use super::layout::{Bleed, centered_column, rows_in_view};
use super::like_reveal;
use super::playlist_page::PageSource;
use super::widgets::{
    BUTTON_PRESS_SECS, ButtonKind, ColumnSpec, IconButton, LikedButtonState, RowCells, apply_list_gap, collage_sample, elided,
    error_banner, icon_button, loading_indicator, paint_liked_download_button, paint_sync_button, pill_button, playlist_cover,
    track_columns_header,
};
use super::window_layout::EDGE;
use crate::app::{McrateApp, View};
use crate::controller::Controller;
use crate::icons::Icon;
use crate::theme::Theme;
use mcrate_core::{AlbumKind, ProviderKind, Track};
use mcrate_providers::Problem;

/// Расширения для диалога выбора файлов. Список такой же, как в LocalProvider.
const AUDIO_EXT: [&str; 6] = ["mp3", "flac", "ogg", "wav", "m4a", "aac"];
/// Ключ общей прокрутки узкой страницы «Локальная коллекция».
const UPLOADS_SCROLL_KEY: &str = "uploads_page_scroll";
/// Ключ общей прокрутки узкой страницы «Скачанные».
const DOWNLOADS_SCROLL_KEY: &str = "downloaded_page_scroll";
/// Ключ общей прокрутки узкой страницы «Понравившиеся».
const LIKED_SCROLL_KEY: &str = "liked_page_scroll";
/// Ключ общей прокрутки узкой страницы альбома.
const ALBUM_SCROLL_KEY: &str = "album_page_scroll";
const MIX_SCROLL_KEY: &str = "mcrate_mix_scroll";
/// Отступ над индикатором загрузки альбома, px.
const ALBUM_LOADING_GAP: f32 = 24.0;
/// Размер индикатора загрузки альбома, px.
const ALBUM_LOADING_SIZE: f32 = 36.0;
/// Что сказать, когда в непустой коллекции показывать нечего: такое бывает только на вкладке сервиса без лайков.
const NO_SCOPE_LIKES_TEXT: &str = "Лайков с этого сервиса пока нет";
/// Ширина блока кнопок «Файлы» и «Папка» в шапке локальной коллекции, px.
const LOCAL_BUTTONS_W: f32 = 250.0;
/// Высота ряда кнопок воспроизведения в узкой шапке (кнопки Liquid Glass не ниже 44), px.
const PLAYBACK_BUTTON_H: f32 = 44.0;
/// С этой ширины колонки шапка коллекции крупная (обложка слева от названия), уже: компактная.
const HERO_WIDE_MIN_WIDTH: f32 = 640.0;
/// Сторона обложки в крупной шапке, px.
const HERO_COVER_SIZE: f32 = 200.0;
/// Сторона обложки в компактной шапке, px.
const COMPACT_COVER_SIZE: f32 = 96.0;
/// Зазор между обложкой и текстом в крупной шапке, px.
const HERO_TEXT_GAP: f32 = 24.0;
/// Зазор между строками текста крупной шапки (подпись, название, число треков), px.
const HERO_LINE_GAP: f32 = 10.0;
/// Зазор между шапкой и рядом кнопок, px.
const HERO_ACTIONS_GAP: f32 = 24.0;
/// Зазор между рядом кнопок и заголовком таблицы, px.
const ACTIONS_TABLE_GAP: f32 = 12.0;
/// Диаметр круглой кнопки «Слушать» в крупной шапке, px.
const HERO_PLAY_SIZE: f32 = 56.0;
/// Зазор между кнопками ряда в крупной шапке, px.
const HERO_ACTIONS_ITEM_GAP: f32 = 12.0;
/// С какого смещения прокрутки (px) название начинает проявляться в верхней строке: крупное название шапки уже уехало вверх.
const HERO_TITLE_REVEAL_START: f32 = 120.0;
/// То же для компактной шапки, где название стоит рядом с маленькой обложкой, px.
const COMPACT_TITLE_REVEAL_START: f32 = 16.0;
/// Высота полосы над нижним краем шапки, в которой затемнение растворяется, чтобы у шапки не было резкой границы.
const HEADER_FADE: f32 = 20.0;
/// Насколько ниже шапки кончается затемнение, px.
const HEADER_FADE_DROP: f32 = 14.0;
/// Сторона интерактивной области круглых кнопок под обложкой (массовая загрузка, синхронизация), px.
const LIKED_DOWNLOAD_BUTTON_SIDE: f32 = 44.0;
/// Зазор между круглыми кнопками под обложкой, px.
const ROUND_BUTTONS_GAP: f32 = 4.0;

/// Источник треков, для которого строится общая страница коллекции.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum TrackCollectionKind {
    Local,
    Downloaded,
    /// Треки с сердечком (`Controller::likes`).
    Liked,
    /// Альбом или плейлист сервиса (`McrateApp::open_album`, треки в `Controller::album_page`).
    Album,
    /// Подборка или микс с главной (`McrateApp::open_mix`).
    Mix,
}

impl TrackCollectionKind {
    /// Постоянное название. У альбома оно запасное: настоящее берётся из открытого альбома (`collection_title`).
    fn title(self) -> &'static str {
        match self {
            Self::Local => "Локальная коллекция",
            Self::Downloaded => "Скачанные",
            Self::Liked => "Понравившиеся",
            Self::Album => "Альбом",
            Self::Mix => "Подборка",
        }
    }

    fn scroll_key(self) -> &'static str {
        match self {
            Self::Local => UPLOADS_SCROLL_KEY,
            Self::Downloaded => DOWNLOADS_SCROLL_KEY,
            Self::Liked => LIKED_SCROLL_KEY,
            Self::Album => ALBUM_SCROLL_KEY,
            Self::Mix => MIX_SCROLL_KEY,
        }
    }

    fn has_source_badges(self) -> bool {
        self == Self::Downloaded
    }
}

impl McrateApp {
    pub(crate) fn library_view(&mut self, ui: &mut Ui, theme: &Theme) {
        self.track_collection_view(ui, theme, TrackCollectionKind::Local);
    }

    pub(crate) fn collection_downloaded_view(&mut self, ui: &mut Ui, theme: &Theme) {
        self.track_collection_view(ui, theme, TrackCollectionKind::Downloaded);
    }

    /// «Понравившиеся»: та же страница, что у «Скачанных» (коллаж, кнопки, список), свежие лайки первыми.
    pub(crate) fn collection_liked_view(&mut self, ui: &mut Ui, theme: &Theme) {
        self.track_collection_view(ui, theme, TrackCollectionKind::Liked);
    }

    /// Экран альбома или плейлиста сервиса: та же страница, что у «Скачанных» (коллаж, кнопки, список).
    /// Какой альбом открыт, хранит `open_album`; без него показывать нечего, как и у экрана автора.
    pub(crate) fn album_view(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.open_album.is_none() {
            self.view = View::Home;
            return;
        }
        if let Some(album) = self.open_album.clone().filter(|_| !theme.glass_active()) {
            self.playlist_page(ui, theme, PageSource::Album(album));
            return;
        }
        self.track_collection_view(ui, theme, TrackCollectionKind::Album);
    }

    /// Подборка с главной: та же страница. Без открытой подборки показывать нечего.
    pub(crate) fn collection_mix_view(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.open_mix.is_none() {
            self.view = View::Home;
            return;
        }
        if !theme.glass_active() {
            self.playlist_page(ui, theme, PageSource::Mix);
            return;
        }
        self.track_collection_view(ui, theme, TrackCollectionKind::Mix);
    }

    /// Название страницы: у альбома то, под которым его открыли, у остальных коллекций постоянное.
    fn collection_title(&self, kind: TrackCollectionKind) -> Cow<'static, str> {
        match (kind, &self.open_album) {
            (TrackCollectionKind::Album, Some(album)) if !album.title.is_empty() => Cow::Owned(album.title.clone()),
            (TrackCollectionKind::Mix, _) => {
                self.open_mix.as_ref().map_or(Cow::Borrowed(kind.title()), |mix| Cow::Owned(mix.title.clone()))
            }
            _ => Cow::Borrowed(kind.title()),
        }
    }

    /// Ключ обложки-коллажа. У каждого альбома свой: плитка-заглушка пустого альбома красится по ключу.
    fn collection_cover_key(&self, kind: TrackCollectionKind) -> Cow<'static, str> {
        match (kind, &self.open_album) {
            (TrackCollectionKind::Local, _) => Cow::Borrowed("mcrate-local-uploads"),
            (TrackCollectionKind::Downloaded, _) => Cow::Borrowed("mcrate-downloaded-tracks"),
            (TrackCollectionKind::Liked, _) => Cow::Borrowed("mcrate-liked-tracks"),
            (TrackCollectionKind::Album, Some(album)) => {
                Cow::Owned(format!("mcrate-album-{:?}-{}-{}", album.provider, album.id, album.title))
            }
            (TrackCollectionKind::Album, None) => Cow::Borrowed("mcrate-album"),
            (TrackCollectionKind::Mix, _) => Cow::Borrowed("mcrate-mix"),
        }
    }

    /// Сколько треков в коллекции (без учёта вкладки сервиса).
    fn collection_total(&self, kind: TrackCollectionKind) -> usize {
        self.collection_items(kind).len()
    }

    /// Все треки коллекции (для обложки-коллажа и числа в карточке).
    fn collection_items(&self, kind: TrackCollectionKind) -> &[Track] {
        match kind {
            TrackCollectionKind::Local => &self.ctl.library,
            TrackCollectionKind::Downloaded => &self.ctl.downloaded,
            TrackCollectionKind::Liked => self.ctl.likes.items(),
            TrackCollectionKind::Album => self.ctl.album_tracks(),
            TrackCollectionKind::Mix => self.open_mix.as_ref().map_or(&[], |mix| mix.tracks.as_slice()),
        }
    }

    /// Общий экран локальной и онлайн-коллекции: шапка коллекции и виртуализированный список.
    fn track_collection_view(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) {
        // У каждого альбома своя область id: иначе смещение прокрутки прошлого альбома переехало бы на следующий.
        let scope = self.open_album.as_ref().filter(|_| kind == TrackCollectionKind::Album);
        let scope = scope.map(|album| (album.provider, album.id.clone(), album.title.clone()));
        // То же у подборок: у каждой своя прокрутка.
        let mix = self.open_mix.as_ref().filter(|_| kind == TrackCollectionKind::Mix).map(|mix| mix.title.clone());
        let scope = scope.or_else(|| mix.map(|title| (ProviderKind::SoundCloud, String::new(), title)));
        let retry = match scope {
            Some(scope) => ui.push_id(scope, |ui| self.track_collection_page(ui, theme, kind)).inner,
            None => self.track_collection_page(ui, theme, kind),
        };
        if retry {
            self.ctl.reload_album_page();
        }
    }

    /// Содержимое экрана коллекции. Возвращает `true`, если нажали «Повторить» у альбома: перезагрузку контроллер
    /// запускает после кадра (страница в нём занята отрисовкой).
    ///
    /// Страница одна для всех окон: сверху строка с названием и (у «Понравившихся») вкладками сервисов, под ней прокручивается
    /// шапка коллекции (обложка, название, число треков), ряд кнопок, заголовок таблицы и строки. Верхняя строка
    /// прозрачная: место под неё занято, а рисуется она после списка, который уходит под неё до верха панели.
    fn track_collection_page(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) -> bool {
        centered_column(ui, f32::INFINITY, |ui| {
            let tabs_rect = self.liked_tabs_rect(ui, theme, kind);
            let height = tabs_rect.map_or(HEADER_ROW_H, |tabs| (tabs.bottom() - ui.cursor().top()).max(HEADER_ROW_H));
            let header = reserve_header(ui, height);
            ui.add_space(10.0);

            let retry = self.collection_notices(ui, theme, kind);
            let mut clicked = None;
            if self.collection_total(kind) == 0 {
                self.empty_collection(ui, theme, kind);
            } else {
                let count = self.filtered.len();
                let current = self.ctl.now.as_ref().map(|track| (track.id.clone(), track.provider));
                let playing = self.ctl.is_playing();
                let bleed = bleed_under_header(ui, theme, self.bleed, header);
                // Полоса прокрутки начинается ниже затемнения: под ним она бы тускнела и пряталась.
                let bar_top = header.bottom() + HEADER_FADE_DROP;
                clicked = self.track_collection_scroll_page(ui, theme, bleed, (count, current.as_ref(), playing), (kind, bar_top));
            }
            if theme.page_blur_active() || self.collection_total(kind) > 0 {
                // Обрабатываем края до закреплённой шапки, чтобы её текст оставался резким.
                let panel_top = header.top() - self.bleed.top;
                page_edge_fades(ui, theme, self.bleed, (panel_top, header.bottom()), self.bottom_inset);
            }
            draw_header_in(ui, header, |ui| self.track_collection_header(ui, theme, kind));
            if let Some(tabs) = tabs_rect {
                draw_header_in(ui, tabs, |ui| self.liked_scope_pinned(ui, theme));
            }
            if let Some(index) = clicked {
                self.ctl.play_list(self.filtered.clone(), index);
            }
            retry
        })
    }

    /// Прокручиваемая часть страницы: шапка коллекции, кнопки, заголовок таблицы и строки. Всё едет вместе, а когда
    /// название шапки уходит за верх страницы, оно появляется в верхней строке (`track_collection_header`).
    fn track_collection_scroll_page(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        bleed: Bleed,
        view: (usize, Option<&(String, ProviderKind)>, bool),
        (kind, bar_top): (TrackCollectionKind, f32),
    ) -> Option<usize> {
        let (count, current, playing) = view;
        let mut clicked = None;
        title_scroll_page(ui, bleed, (self.bottom_inset, bar_top), kind.scroll_key(), |ui| {
            let wide = hero_is_wide(ui.available_width());
            self.collection_hero(ui, theme, kind, wide);
            ui.add_space(if wide { HERO_ACTIONS_GAP } else { 10.0 });
            self.collection_actions(ui, theme, kind, (count, wide));
            ui.add_space(if wide { ACTIONS_TABLE_GAP } else { 18.0 });
            if count == 0 {
                ui.label(RichText::new(NO_SCOPE_LIKES_TEXT).color(theme.palette.on_surface_variant));
                return;
            }
            if wide {
                track_columns_header(ui, theme, self.column_spec(kind));
            } else {
                collection_list_header(ui, theme, count);
            }
            clicked = self.track_collection_rows(ui, theme, &self.filtered, current, playing, kind);
            if !theme.glass_active() {
                ui.add_space(10.0);
            }
        });
        clicked
    }

    /// Шапка коллекции. Широкая: обложка слева, справа снизу вверх число треков с длительностью, название и подпись вида.
    /// Узкая: маленькая обложка и название рядом. Число и длительность считаются по показанным трекам (у «Понравившихся» с учётом вкладки сервиса).
    fn collection_hero(&self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind, wide: bool) {
        let cover_key = self.collection_cover_key(kind);
        // Обложка коллекции: коллаж из её треков (вкладка сервиса её не меняет). Пустая коллекция остаётся плиткой по ключу.
        let sample = collage_sample(self.collection_items(kind));
        let title = self.collection_title(kind);
        if !wide {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(COMPACT_COVER_SIZE), Sense::hover());
                playlist_cover(ui, theme, rect, (&cover_key, &sample), theme.shape_radius(crate::theme::ShapeRole::Medium) as f32);
                ui.add_space(14.0);
                let title = RichText::new(&*title).size(theme.text_size(crate::theme::TextRole::TitleLarge)).strong();
                ui.add(egui::Label::new(title).truncate()); // по середине высоты обложки
            });
            return;
        }
        let (hero, _) = ui.allocate_exact_size(vec2(ui.available_width(), HERO_COVER_SIZE), Sense::hover());
        let cover = Rect::from_min_size(hero.min, Vec2::splat(HERO_COVER_SIZE));
        playlist_cover(ui, theme, cover, (&cover_key, &sample), theme.shape_radius(crate::theme::ShapeRole::Large) as f32);
        let text_left = cover.right() + HERO_TEXT_GAP;
        let max_w = (hero.right() - text_left).max(0.0);
        let p = &theme.palette;
        let painter = ui.painter();
        let role = |role: crate::theme::TextRole| egui::FontId::proportional(theme.text_size(role));
        let meta = elided(painter, &self.collection_meta(), role(crate::theme::TextRole::BodyLarge), p.on_surface_variant, max_w);
        let name = elided(painter, &title, role(crate::theme::TextRole::DisplayMedium), p.on_surface, max_w);
        let caption = elided(painter, self.collection_caption(kind), role(crate::theme::TextRole::LabelLarge), p.on_surface, max_w);
        // Снизу вверх: нижняя линия текста стоит на нижней грани обложки.
        let mut bottom = hero.bottom();
        for galley in [meta, name, caption] {
            let top = bottom - galley.size().y;
            let gap = if galley.size().y > 40.0 { HERO_LINE_GAP / 2.0 } else { HERO_LINE_GAP };
            painter.galley(pos2(text_left, top), galley, p.on_surface);
            bottom = top - gap;
        }
    }

    /// Подпись вида над названием в широкой шапке.
    fn collection_caption(&self, kind: TrackCollectionKind) -> &'static str {
        match (kind, &self.open_album) {
            (TrackCollectionKind::Album, Some(album)) if album.kind == AlbumKind::Playlist => "Плейлист",
            (TrackCollectionKind::Album, _) => "Альбом",
            _ => "Коллекция",
        }
    }

    /// «262 трека · 15 ч 34 мин» по показанным трекам.
    fn collection_meta(&self) -> String {
        let count = self.filtered.len();
        let total_secs: u64 = self.filtered.iter().map(|track| track.duration_secs as u64).sum();
        let tracks = format!("{count} {}", tracks_word(count));
        if total_secs == 0 { tracks } else { format!("{tracks} · {}", fmt_total_duration(total_secs)) }
    }

    /// Какие колонки показывает экран: альбом везде, кроме страницы самого альбома, дату там, где она известна.
    pub(in crate::ui) fn column_spec(&self, kind: TrackCollectionKind) -> ColumnSpec {
        let album_page = kind == TrackCollectionKind::Album && self.open_album.as_ref().is_none_or(|album| album.kind == AlbumKind::Album);
        ColumnSpec { album: !album_page, date: matches!(kind, TrackCollectionKind::Liked | TrackCollectionKind::Downloaded) }
    }

    /// Текст колонок «Альбом» и «Дата добавления» для строки трека.
    fn collection_cells(&self, kind: TrackCollectionKind) -> impl Fn(&Track) -> RowCells + '_ {
        move |track| {
            let added = match kind {
                TrackCollectionKind::Liked => self.ctl.liked_at(track),
                TrackCollectionKind::Downloaded => self.ctl.downloaded_at(track),
                TrackCollectionKind::Local | TrackCollectionKind::Album | TrackCollectionKind::Mix => None,
            };
            RowCells { album: track.album.as_ref().map(|album| album.title.clone()), date: added.map(fmt_date) }
        }
    }

    /// Ряд кнопок под шапкой. Широкий: круглая «Слушать», «Перемешать» значком и круглые кнопки «Понравившихся».
    /// Узкий: те же действия таблетками. `view`: сколько показано (от этого зависят кнопки воспроизведения) и широкая ли шапка.
    fn collection_actions(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind, view: (usize, bool)) {
        let (filtered, wide) = view;
        let round = kind == TrackCollectionKind::Liked && !self.collection_items(kind).is_empty();
        let flags = (filtered > 0, round);
        let (shuffle, play) = if wide { self.hero_actions(ui, theme, flags) } else { self.narrow_actions(ui, theme, flags) };
        if shuffle {
            self.ctl.toggle_shuffle();
            self.ctl.play_list(self.filtered.clone(), 0);
        }
        if play {
            self.ctl.play_list(self.filtered.clone(), 0);
        }
    }

    /// Широкая шапка: круглая «Слушать», значок «Перемешать» и круглые кнопки «Понравившихся» в одном ряду.
    /// `(playback, round)`: какие кнопки показывать. Возвращает `(перемешать, слушать)`.
    fn hero_actions(&mut self, ui: &mut Ui, theme: &Theme, (playback, round): (bool, bool)) -> (bool, bool) {
        if !playback && !round {
            return (false, false);
        }
        let row = vec2(ui.available_width(), HERO_PLAY_SIZE);
        ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = HERO_ACTIONS_ITEM_GAP;
            let mut clicked = (false, false);
            if playback {
                clicked.1 =
                    icon_button(ui, theme, IconButton::new(Icon::Play, HERO_PLAY_SIZE, "Слушать").kind(ButtonKind::Filled)).clicked();
                clicked.0 = icon_button(ui, theme, IconButton::new(Icon::Shuffle, LIKED_DOWNLOAD_BUTTON_SIDE, "Перемешать")).clicked();
            }
            if round {
                self.liked_round_buttons(ui, theme);
            }
            clicked
        })
        .inner
    }

    /// Строки над списком: пояснение альбома. `true`: нажали «Повторить» у альбома.
    /// Ошибки и итоги действий показывает общее сообщение над плеером (`ui/toast.rs`).
    fn collection_notices(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) -> bool {
        kind == TrackCollectionKind::Album && self.album_notice(ui, theme)
    }

    /// Верхняя строка: название (проявляется, когда название шапки коллекции уезжает за верх).
    /// У локальной коллекции справа остаются кнопки выбора файлов и папки.
    fn track_collection_header(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) {
        let has_items = self.collection_total(kind) > 0;
        let title_start = if hero_is_wide(ui.available_width()) { HERO_TITLE_REVEAL_START } else { COMPACT_TITLE_REVEAL_START };
        let title_shown = if has_items { title_shown_after(ui, kind.scroll_key(), title_start) } else { 1.0 };
        let title = self.collection_title(kind);
        let ctl = &mut self.ctl;
        let header =
            TitleRow { title: &title, trailing_w: if kind == TrackCollectionKind::Local { LOCAL_BUTTONS_W } else { 0.0 }, title_shown };
        title_row(ui, theme, &header, &mut |ui| local_file_buttons(ui, theme, ctl, kind));
    }

    /// Узкая раскладка: все кнопки в одном ряду высотой `PLAYBACK_BUTTON_H`.
    fn narrow_actions(&mut self, ui: &mut Ui, theme: &Theme, (playback, round): (bool, bool)) -> (bool, bool) {
        if !playback && !round {
            return (false, false);
        }
        let row = vec2(ui.available_width(), PLAYBACK_BUTTON_H);
        ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
            let mut clicked = (false, false);
            if playback {
                clicked.0 = pill_button(ui, theme, "Перемешать", Some(Icon::Shuffle), ButtonKind::Tonal).clicked();
                clicked.1 = pill_button(ui, theme, "Слушать", Some(Icon::Play), ButtonKind::Filled).clicked();
            }
            if round {
                self.liked_round_buttons(ui, theme);
            }
            clicked
        })
        .inner
    }

    /// Круглые кнопки «скачать все» и (если есть вход в сервис) «синхронизировать» в текущем горизонтальном ряду.
    fn liked_round_buttons(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.spacing_mut().item_spacing.x = ROUND_BUTTONS_GAP;
        let active = self.ctl.liked_downloads_in_progress();
        if liked_download_button(ui, theme, active).clicked() {
            if active {
                self.ctl.cancel_liked_downloads();
            } else {
                self.ctl.download_liked_tracks();
            }
        }
        if self.ctl.can_sync_accounts() && sync_button(ui, theme, &self.ctl).clicked() && !self.ctl.account_syncing() {
            // Только отмечаем нажатие: страницы Liquid Glass рисуются дважды за кадр, действие выполнит `ui` приложения.
            self.sync_requested.set(true);
        }
    }

    /// Есть ли у экрана закреплённые в шапке вкладки сервисов: только у непустых «Понравившихся».
    fn liked_tabs_pinned(&self, kind: TrackCollectionKind) -> bool {
        kind == TrackCollectionKind::Liked && self.collection_total(kind) > 0
    }

    /// Место вкладок сервисов в шапке (`None`: вкладок у экрана нет). Вызывать до `reserve_header`: по курсору `ui`.
    fn liked_tabs_rect(&self, ui: &Ui, theme: &Theme, kind: TrackCollectionKind) -> Option<Rect> {
        if !self.liked_tabs_pinned(kind) {
            return None;
        }
        let tabs: Vec<Tab> = LIKED_SCOPE_TABS.iter().map(|(label, _)| Tab::fit(ui, theme, label)).collect();
        let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), HEADER_ROW_H));
        Some(header_tabs_rect(ui, theme, row, &self.collection_title(kind), &tabs))
    }

    /// Закреплённая полоса вкладок. `ui` стоит на её месте поверх прокрутки (`draw_header_in`).
    fn liked_scope_pinned(&self, ui: &mut Ui, theme: &Theme) {
        let tabs: Vec<Tab> = LIKED_SCOPE_TABS.iter().map(|(label, _)| Tab::fit(ui, theme, label)).collect();
        let selected = LIKED_SCOPE_TABS.iter().position(|(_, scope)| *scope == self.liked_scope).unwrap_or(0);
        if theme.glass_active() {
            // Страница резервирует место и запоминает полосу, стекло рисует `tab_glass_overlays` поверх страницы.
            pinned_tab_strip(ui, TabsField::LikedScope, &tabs, selected);
        } else {
            self.liked_scope_material3(ui, theme, &tabs, selected);
        }
    }

    /// Material 3: подчёркнутые вкладки без подложки прямо поверх списка. Клик не меняет состояние сразу: его применяет
    /// `refresh_filter` в следующем кадре.
    fn liked_scope_material3(&self, ui: &mut Ui, theme: &Theme, tabs: &[Tab], selected: usize) {
        if let Some(index) = floating_tab_strip(ui, theme, "liked_scope_indicator", tabs, selected) {
            self.liked_scope_pick.set(Some(LIKED_SCOPE_TABS[index].1));
            ui.ctx().request_repaint(); // без запроса следующий кадр мог бы не прийти, пока мышь не двинется
        }
    }

    /// Видимые строки коллекции; `rows_in_view` резервирует высоту полного списка, не создавая невидимые виджеты.
    pub(in crate::ui) fn track_collection_rows(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        items: &[Track],
        current: Option<&(String, ProviderKind)>,
        playing: bool,
        kind: TrackCollectionKind,
    ) -> Option<usize> {
        // Анимация появления новой строки нужна только в «Понравившихся» (см. `like_reveal`).
        like_reveal::set_liked_page(ui.ctx(), kind == TrackCollectionKind::Liked);
        apply_list_gap(ui, theme);
        let (spec, cells) = (self.column_spec(kind), self.collection_cells(kind));
        let clicked = rows_in_view(ui, items.len(), theme.list_item_height(2), |ui, range| {
            let rows = range.map(|index| (index, &items[index]));
            let is_current = |track: &Track| current.is_some_and(|(id, provider)| track.id == *id && track.provider == *provider);
            columned_track_list(ui, theme, rows, items.len(), (is_current, playing), (spec, &cells, kind.has_source_badges()))
        });
        like_reveal::set_liked_page(ui.ctx(), false);
        clicked
    }

    /// Пустая коллекция: подсказка своего вида (у альбома ещё и индикатор, пока треки грузятся).
    fn empty_collection(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) {
        match kind {
            TrackCollectionKind::Local => self.empty_library(ui, theme),
            TrackCollectionKind::Downloaded => self.empty_downloads(ui, theme),
            TrackCollectionKind::Liked => self.empty_likes(ui, theme),
            TrackCollectionKind::Album => self.empty_album(ui, theme),
            // Пустых подборок не бывает: они строятся из треков.
            TrackCollectionKind::Mix => {}
        }
    }

    /// Пояснение над списком альбома, если треки взяты не у сервиса. `true`: нажали «Повторить».
    pub(in crate::ui) fn album_notice(&self, ui: &mut Ui, theme: &Theme) -> bool {
        let Some(problem) = self.ctl.album_page().and_then(|page| page.problem.as_ref()) else {
            return false;
        };
        let (text, retry) = match problem {
            Problem::ServiceMissing => ("Сервис не подключён. Показаны треки, которые уже есть в приложении.".to_string(), false),
            Problem::Unsupported => ("Сервис не отдаёт треки этого списка. Показаны те, что уже есть в приложении.".to_string(), false),
            Problem::Failed(why) => (format!("Не удалось загрузить список: {why}. Показаны треки, которые уже есть в приложении."), true),
        };
        ui.label(RichText::new(text).size(13.0).color(theme.palette.on_surface_variant));
        let mut clicked = false;
        if retry {
            ui.add_space(6.0);
            clicked = pill_button(ui, theme, "Повторить", None, ButtonKind::Tonal).clicked();
        }
        ui.add_space(10.0);
        clicked
    }

    fn empty_album(&self, ui: &mut Ui, theme: &Theme) {
        if self.ctl.album_page().is_some_and(|page| page.tracks.is_loading()) {
            ui.vertical_centered(|ui| {
                ui.add_space(ALBUM_LOADING_GAP);
                loading_indicator(ui, theme, ALBUM_LOADING_SIZE);
            });
            return;
        }
        let top = empty_state_top_space(ui.available_height(), self.bottom_inset);
        empty_state(ui, theme, top, Icon::Note, "Треков нет", "В этом альбоме не нашлось треков.");
    }

    fn empty_library(&mut self, ui: &mut Ui, theme: &Theme) {
        let top = empty_state_top_space(ui.available_height(), self.bottom_inset);
        let audio_error = self.ctl.audio_error.as_deref();
        empty_state_with(
            ui,
            theme,
            top,
            EmptyText {
                icon: Icon::Note,
                headline: "Здесь пока пусто",
                text: "Перетащите аудиофайлы или папку в окно\nили нажмите «Файлы» / «Папка»",
            },
            |ui| {
                if let Some(err) = audio_error {
                    ui.add_space(10.0);
                    error_banner(ui, theme, &format!("Звук недоступен: {err}"));
                }
            },
        );
    }

    fn empty_likes(&self, ui: &mut Ui, theme: &Theme) {
        let top = empty_state_top_space(ui.available_height(), self.bottom_inset);
        empty_state(ui, theme, top, Icon::HeartOutline, "Лайков пока нет", "Нажмите на сердечко у трека, и он появится здесь.");
    }

    fn empty_downloads(&self, ui: &mut Ui, theme: &Theme) {
        let top = empty_state_top_space(ui.available_height(), self.bottom_inset);
        empty_state(
            ui,
            theme,
            top,
            Icon::Download,
            "Скачанных треков пока нет",
            "Сохраните онлайн-трек через меню «три точки» — он появится здесь.",
        );
    }
}

/// Крупная ли шапка коллекции при такой ширине колонки.
fn hero_is_wide(column_width: f32) -> bool {
    column_width >= HERO_WIDE_MIN_WIDTH
}

/// Области затемнения списка по краям: верхняя от `top.0` (верх панели) до `top.1` (где затемнение кончается), нижняя от верха
/// плеера (`bottom_inset` над низом панели) до низа панели. `x`: левый и правый края по ширине. Одна для широкой и узкой
/// раскладок, чтобы края вели себя одинаково.
fn edge_fade_areas(ui: &Ui, x: (f32, f32), top: (f32, f32), bottom_inset: f32) -> (Rect, Rect) {
    let bottom = pane_bottom(ui);
    (Rect::from_min_max(pos2(x.0, top.0), pos2(x.1, top.1)), Rect::from_min_max(pos2(x.0, bottom - bottom_inset), pos2(x.1, bottom)))
}

/// Затемнение у краёв списка: `top` под шапкой (от верха панели; первые `top_solid` px плотные, ниже градиент), `bottom` над
/// низом панели (от верха плеера). В Liquid Glass и над фотографией вместо заливки плавно меняется радиус размытия.
fn paint_edge_fades(ui: &Ui, theme: &Theme, (top, bottom): (Rect, Rect), top_solid: f32) {
    if theme.page_blur_active() {
        const EDGE_BLUR: f32 = 24.0;
        egui_glass::paint_edge_blur(ui, top, EDGE_BLUR, false);
        egui_glass::paint_edge_blur(ui, bottom, EDGE_BLUR, true);
        return;
    }
    let Some(pane) = edge_fade_color(theme) else { return };
    if top.height() > 0.0 {
        top_fade(ui.painter(), top, pane, top_solid);
    }
    bottom_fade(ui.painter(), bottom, pane);
}

/// Цвет, в который растворяются края списка. `None`: затемнения нет (Liquid Glass, либо сквозь панель видна картинка
/// или материал окна).
pub(in crate::ui) fn edge_fade_color(theme: &Theme) -> Option<egui::Color32> {
    if theme.page_blur_active() {
        return None;
    }
    let surface = theme.palette.surface_container_low;
    let pane = theme.pane_color(surface, surface);
    // За панелью сплошной цвет окна: края растворяются в том, что получается на экране.
    match theme.flat_backdrop() {
        Some(backdrop) => Some(backdrop.blend(pane)),
        None => Some(pane).filter(|pane| pane.a() == u8::MAX),
    }
}

/// Затемнение краёв прокручиваемой страницы, как на «Понравившихся». `fade_from`: откуда
/// начинается верхнее затемнение, `header_bottom`: низ закреплённой шапки. `ui`: колонка страницы.
pub(in crate::ui) fn page_edge_fades(ui: &mut Ui, theme: &Theme, bleed: Bleed, (fade_from, header_bottom): (f32, f32), bottom_inset: f32) {
    let column = ui.max_rect();
    let x = (column.left() - bleed.left, column.right() + bleed.right);
    // Размытие симметрично по высоте; только затемнение M3 зависит от размера шапки.
    let fade_end = if theme.page_blur_active() { fade_from + bottom_inset } else { header_bottom + HEADER_FADE_DROP };
    let areas = edge_fade_areas(ui, x, (fade_from, fade_end), bottom_inset);
    paint_edge_fades(ui, theme, areas, fade_end - HEADER_FADE - fade_from);
}

/// Нижний край контентной панели: список доходит до него под плавающим мини-плеером.
fn pane_bottom(ui: &Ui) -> f32 {
    ui.ctx().content_rect().bottom() - EDGE
}

/// Плоская кнопка массовой загрузки без подложки. Вся область 44×44 остаётся нажимаемой.
fn liked_download_button(ui: &mut Ui, theme: &Theme, active: bool) -> egui::Response {
    use egui::{CursorIcon, Sense, vec2};
    use std::time::{Duration, Instant};

    let (rect, response) = ui.allocate_exact_size(vec2(LIKED_DOWNLOAD_BUTTON_SIDE, LIKED_DOWNLOAD_BUTTON_SIDE), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let animation_id = response.id.with("liked_download_click_animation");
    let stored = || ui.ctx().data(|data| data.get_temp::<Option<Instant>>(animation_id).flatten());
    // Анимацию нажатия запускает только клик, начинающий загрузку: клик по крестику отмены её не повторяет,
    // иначе кольцо схлопывалось бы и раскрывалось заново. Загрузка, начатая не здесь, тоже получает «нажатие».
    if (response.clicked() && !active) || (active && stored().is_none()) {
        ui.ctx().data_mut(|data| data.insert_temp(animation_id, Some(Instant::now())));
    }
    let pressed_at = stored();
    let state = LikedButtonState { pressed_at, active, hovered: response.hovered() };
    paint_liked_download_button(ui, theme, (rect, response.id), state);

    if !active && pressed_at.is_some_and(|at| at.elapsed() >= Duration::from_secs_f32(BUTTON_PRESS_SECS)) {
        ui.ctx().data_mut(|data| data.insert_temp(animation_id, Option::<Instant>::None));
    }
    crate::ui::tooltip::tip(response, theme, if active { "Отменить скачивание" } else { "Скачать все понравившиеся треки" })
}

/// Кнопка синхронизации с аккаунтами в стиле кнопки загрузки: без подложки, область 44×44. Значок вращается только
/// пока идёт настоящая синхронизация. Во время неё нажатие ничего не делает.
fn sync_button(ui: &mut Ui, theme: &Theme, ctl: &Controller) -> egui::Response {
    use egui::{CursorIcon, Sense, vec2};

    let syncing = ctl.account_syncing();
    let (rect, response) = ui.allocate_exact_size(vec2(LIKED_DOWNLOAD_BUTTON_SIDE, LIKED_DOWNLOAD_BUTTON_SIDE), Sense::click());
    let response = if syncing { response } else { response.on_hover_cursor(CursorIcon::PointingHand) };
    paint_sync_button(ui, theme, (rect, response.id), syncing);
    let tip = match (syncing, ctl.likes_syncing()) {
        (false, _) => "Синхронизировать с аккаунтами",
        (true, true) => "Синхронизация лайков…",
        (true, false) => "Синхронизация плейлистов…",
    };
    crate::ui::tooltip::tip(response, theme, tip)
}

/// Кнопки «Файлы» и «Папка» у локальной коллекции (у остальных коллекций блока справа нет).
fn local_file_buttons(ui: &mut Ui, theme: &Theme, ctl: &mut Controller, kind: TrackCollectionKind) {
    if kind != TrackCollectionKind::Local {
        return;
    }
    // right_to_left: первой добавленная кнопка окажется правее.
    if pill_button(ui, theme, "Файлы", Some(Icon::Plus), ButtonKind::Filled).clicked()
        && let Some(files) = rfd::FileDialog::new().add_filter("Аудио", &AUDIO_EXT).pick_files()
    {
        ctl.add_paths(&files);
    }
    if pill_button(ui, theme, "Папка", Some(Icon::Folder), ButtonKind::Tonal).clicked()
        && let Some(dir) = rfd::FileDialog::new().pick_folder()
    {
        ctl.add_paths(&[dir]);
    }
}

/// Заголовок списка в узком окне: «Треки» и число найденных.
fn collection_list_header(ui: &mut Ui, theme: &Theme, count: usize) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Треки").size(theme.text_size(crate::theme::TextRole::TitleLarge)).strong());
        ui.add_space(8.0);
        ui.label(RichText::new(count.to_string()).size(13.0).color(theme.palette.on_surface_variant));
    });
    ui.add_space(8.0);
}
