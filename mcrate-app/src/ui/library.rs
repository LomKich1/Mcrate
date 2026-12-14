//! Экраны коллекций треков: «Локальная коллекция», «Скачанные», «Понравившиеся» и альбом (плейлист) сервиса.
//! Все используют одну компоновку и общий список; отличаются источником данных и меткой сервиса на обложке.
//! Треки альбома грузит контроллер (`Controller::open_album_page`), страница лишь показывает его состояние.

use std::borrow::Cow;

use egui::{Align, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2, pos2, vec2};

use super::components::{
    EmptyText, HEADER_ROW_H, SIDE_COVER_SIZE, SplitPage, TitleRow, badged_track_list, bleed_under_header, column_search_row, corner_title,
    draw_header_in, empty_state, empty_state_top_space, empty_state_with, narrow_title_shown, reserve_header, side_center_x, main_column_left, split_is_wide, split_page,
    title_scroll_page, title_search_row, track_list, TAB_HEIGHT, Tab, TabsField, floating_tab_strip, pinned_tab_strip,
};
use super::home::LIKED_SCOPE_TABS;
use super::like_reveal;
use super::layout::{Bleed, TRACK_LIST_MAX_WIDTH, centered_column, rows_in_view, scroll_end_padding, wheel_scroll_area};
use super::window_layout::EDGE;
use super::widgets::{
    BUTTON_PRESS_SECS, ButtonKind, LikedButtonState, SearchField, SearchSpec, apply_list_gap, collage_sample, error_banner, loading_indicator,
    paint_liked_download_button, paint_sync_button, pill_button, pill_button_width, playlist_cover,
};
use crate::app::{McrateApp, View};
use crate::controller::Controller;
use crate::icons::Icon;
use crate::theme::Theme;
use mcrate_core::{ProviderKind, Track};
use mcrate_providers::{Problem, SearchScope};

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
/// Верхний отступ перед индикатором загрузки альбома, px.
/// Зазор между названием в шапке и полем поиска справа, px.
const TITLE_SEARCH_GAP: f32 = 16.0;
/// Отступ над индикатором загрузки альбома, px.
const ALBUM_LOADING_GAP: f32 = 24.0;
/// Размер индикатора загрузки альбома, px.
const ALBUM_LOADING_SIZE: f32 = 36.0;
/// Подсказка в пустом поле поиска коллекции.
const SEARCH_HINT: &str = "Поиск по названию и исполнителю";
/// Ширина блока кнопок «Файлы» и «Папка» справа от поиска у локальной коллекции, px.
const LOCAL_BUTTONS_W: f32 = 250.0;
/// Отступ между вкладками сервисов «Понравившихся» и списком, px.
const LIKED_TABS_GAP: f32 = 6.0;
/// Зазор между строкой «назад + поиск» и закреплёнными вкладками сервисов в узкой раскладке, px.
const NARROW_TABS_GAP: f32 = 6.0;
/// Размер числа треков под обложкой, px.
const COUNT_SIZE: f32 = 13.0;
/// Зазор между словом «Треки» и числом, px.
const COUNT_GAP: f32 = 8.0;
/// Доля высоты строки, на которой лежит базовая линия шрифта (ascent / высота строки): по ней число встаёт вровень со словом.
const FONT_ASCENT_RATIO: f32 = 0.78;
/// Высота ряда кнопок воспроизведения под обложкой (кнопки Liquid Glass не ниже 44), px.
const PLAYBACK_BUTTON_H: f32 = 44.0;
/// Зазор между кнопками «Перемешать» и «Слушать», px.
const PLAYBACK_BUTTON_GAP: f32 = 8.0;
/// Зазор между строкой «назад + название» и карточкой коллекции в широкой раскладке, px.
const SIDE_TOP_GAP: f32 = 10.0;
/// Добавка к верхнему отступу обложки «Понравившихся» в широкой раскладке:
/// вкладки сервисов и заголовок списка стоят над первым треком, обложка опускается до его верхней грани.
const LIKED_COVER_DROP: f32 = 61.0;
/// Сторона интерактивной области круглых кнопок под обложкой (массовая загрузка, синхронизация), px.
const LIKED_DOWNLOAD_BUTTON_SIDE: f32 = 44.0;
/// Зазор между круглыми кнопками под обложкой, px.
const ROUND_BUTTONS_GAP: f32 = 4.0;

/// Источник треков, для которого строится общая страница коллекции.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackCollectionKind {
    Local,
    Downloaded,
    /// Треки с сердечком (`Controller::likes`).
    Liked,
    /// Альбом или плейлист сервиса (`McrateApp::open_album`, треки в `Controller::album_page`).
    Album,
}

impl TrackCollectionKind {
    /// Постоянное название. У альбома оно запасное: настоящее берётся из открытого альбома (`collection_title`).
    fn title(self) -> &'static str {
        match self {
            Self::Local => "Локальная коллекция",
            Self::Downloaded => "Скачанные",
            Self::Liked => "Понравившиеся",
            Self::Album => "Альбом",
        }
    }

    fn scroll_key(self) -> &'static str {
        match self {
            Self::Local => UPLOADS_SCROLL_KEY,
            Self::Downloaded => DOWNLOADS_SCROLL_KEY,
            Self::Liked => LIKED_SCROLL_KEY,
            Self::Album => ALBUM_SCROLL_KEY,
        }
    }

    fn has_source_badges(self) -> bool {
        self == Self::Downloaded
    }
}

/// Что показывает боковая карточка коллекции.
#[derive(Clone, Copy)]
struct PanelInfo {
    /// Сколько осталось после поиска: от этого зависят кнопки воспроизведения.
    filtered: usize,
    /// Сторона обложки в px.
    cover_size: f32,
    /// Вертикальная раскладка (широкое окно) или обложка слева от текста (узкое).
    vertical: bool,
    kind: TrackCollectionKind,
}

impl McrateApp {
    pub(crate) fn library_view(&mut self, ui: &mut Ui, theme: &Theme) {
        self.track_collection_view(ui, theme, TrackCollectionKind::Local);
    }

    pub(crate) fn collection_downloaded_view(&mut self, ui: &mut Ui, theme: &Theme) {
        self.track_collection_view(ui, theme, TrackCollectionKind::Downloaded);
    }

    /// «Понравившиеся»: та же страница, что у «Скачанных» (коллаж, кнопки, поиск, список), свежие лайки первыми.
    pub(crate) fn collection_liked_view(&mut self, ui: &mut Ui, theme: &Theme) {
        self.track_collection_view(ui, theme, TrackCollectionKind::Liked);
    }

    /// Экран альбома или плейлиста сервиса: та же страница, что у «Скачанных» (коллаж, кнопки, поиск, список).
    /// Какой альбом открыт, хранит `open_album`; без него показывать нечего, как и у экрана автора.
    pub(crate) fn album_view(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.open_album.is_none() {
            self.view = View::Home;
            return;
        }
        self.track_collection_view(ui, theme, TrackCollectionKind::Album);
    }

    /// Название страницы: у альбома то, под которым его открыли, у остальных коллекций постоянное.
    fn collection_title(&self, kind: TrackCollectionKind) -> Cow<'static, str> {
        match (kind, &self.open_album) {
            (TrackCollectionKind::Album, Some(album)) if !album.title.is_empty() => Cow::Owned(album.title.clone()),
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
        }
    }

    /// Сколько треков в коллекции до поиска.
    fn collection_total(&self, kind: TrackCollectionKind) -> usize {
        self.collection_items(kind).len()
    }

    /// Все треки коллекции до поиска (для обложки-коллажа и числа в карточке).
    fn collection_items(&self, kind: TrackCollectionKind) -> &[Track] {
        match kind {
            TrackCollectionKind::Local => &self.ctl.library,
            TrackCollectionKind::Downloaded => &self.ctl.downloaded,
            TrackCollectionKind::Liked => self.ctl.likes.items(),
            TrackCollectionKind::Album => self.ctl.album_tracks(),
        }
    }

    /// Общий экран локальной и онлайн-коллекции: левая карточка, поиск и виртуализированный список.
    fn track_collection_view(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) {
        // У каждого альбома своя область id: иначе смещение прокрутки прошлого альбома переехало бы на следующий.
        let scope = self.open_album.as_ref().filter(|_| kind == TrackCollectionKind::Album);
        let scope = scope.map(|album| (album.provider, album.id.clone(), album.title.clone()));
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
    fn track_collection_page(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) -> bool {
        centered_column(ui, f32::INFINITY, |ui| {
            if self.collection_total(kind) > 0 && split_is_wide(ui.available_width()) {
                return self.track_collection_wide_page(ui, theme, kind);
            }
            // Шапка прозрачная: место под неё занято, а рисуется она после списка, который уходит под неё до верха панели.
            // У «Понравившихся» под строкой поиска закреплены вкладки сервисов: шапка выше на их высоту.
            let pinned_tabs = self.liked_tabs_pinned(kind);
            let header = reserve_header(ui, HEADER_ROW_H + if pinned_tabs { NARROW_TABS_GAP + TAB_HEIGHT } else { 0.0 });
            ui.add_space(10.0);

            let retry = self.collection_notices(ui, theme, kind);
            let mut clicked = None;
            if self.collection_total(kind) == 0 {
                self.empty_collection(ui, theme, kind);
            } else {
                let count = self.filtered.len();
                let current = self.ctl.now.as_ref().map(|track| (track.id.clone(), track.provider));
                let playing = self.ctl.is_playing();
                split_page(ui, Align::Min, 18.0, |ui, page| {
                    let bleed = bleed_under_header(ui, self.bleed, header);
                    clicked = self.track_collection_narrow_page(ui, theme, page, bleed, (count, current.as_ref(), playing), kind);
                });
            }
            draw_header_in(ui, header, |ui| self.track_collection_header(ui, theme, kind));
            if pinned_tabs {
                let top = header.top() + HEADER_ROW_H + NARROW_TABS_GAP;
                let tabs = Rect::from_min_size(pos2(header.left(), top), vec2(header.width(), TAB_HEIGHT));
                draw_header_in(ui, tabs, |ui| self.liked_scope_pinned(ui, theme));
            }
            if let Some(index) = clicked {
                self.ctl.play_list(self.filtered.clone(), index);
            }
            retry
        })
    }

    /// Широкая раскладка непустой коллекции. «Назад» и название лежат в левом верхнем углу панели (как «Библиотека»),
    /// а поиск стоит на той же строке над списком: он занимает колонку плашек треков от левого края до правого.
    /// Строку с названием рисует `corner_title` без сдвига курсора, поэтому карточка слева оставляет под неё место,
    /// а поиск справа сам первая строка колонки: так обе строки лежат на одной линии. Список идёт под поиск до верха
    /// панели, поиск рисуется поверх него (шапка прозрачная).
    fn track_collection_wide_page(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) -> bool {
        let top_left = ui.available_rect_before_wrap().min;
        let row = Rect::from_min_size(top_left, vec2(ui.available_width(), HEADER_ROW_H));
        let title = self.collection_title(kind);
        // Название стоит по середине обложки (она по середине боковой колонки), стрелка «назад» остаётся слева.
        let cover_center = side_center_x(ui.available_rect_before_wrap());
        // Название не заходит под поле поиска: длинное обрезается многоточием, как в плеере.
        let search_left = main_column_left(ui.available_rect_before_wrap(), TRACK_LIST_MAX_WIDTH);
        let title_row = Rect::from_min_max(row.min, pos2(row.right().min(search_left - TITLE_SEARCH_GAP), row.bottom()));
        if corner_title(ui, theme, title_row, (&title, cover_center)) {
            self.collection_back(kind);
        }

        let count = self.filtered.len();
        let current = self.ctl.now.as_ref().map(|track| (track.id.clone(), track.provider));
        let playing = self.ctl.is_playing();
        let (mut clicked, mut retry) = (None, false);
        split_page(ui, Align::Min, 18.0, |ui, page| {
            page.side(ui, |ui| {
                ui.add_space(HEADER_ROW_H + SIDE_TOP_GAP + cover_drop(kind));
                let info = PanelInfo { filtered: count, cover_size: SIDE_COVER_SIZE, vertical: true, kind };
                self.track_collection_panel(ui, theme, info)
            });
            page.main(ui, |ui| {
                // Колонка той же ширины, что и у плашек треков: левый и правый края поиска совпадают с их краями.
                let search = centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| reserve_header(ui, HEADER_ROW_H));
                ui.add_space(SIDE_TOP_GAP);
                retry = self.collection_notices(ui, theme, kind);
                // Закреплённые вкладки стоят там, где список начинается без прокрутки: первая строка лежит сразу под ними.
                let tabs = self
                    .liked_tabs_pinned(kind)
                    .then(|| Rect::from_min_size(pos2(search.left(), ui.cursor().top()), vec2(search.width(), TAB_HEIGHT)));
                let reach_top = search.top() - self.bleed.top;
                clicked = self.track_collection_list(ui, theme, (count, current.as_ref(), playing), reach_top, kind);
                draw_header_in(ui, search, |ui| self.collection_search_row(ui, theme, kind));
                if let Some(tabs) = tabs {
                    draw_header_in(ui, tabs, |ui| self.liked_scope_pinned(ui, theme));
                }
            });
        });
        if let Some(index) = clicked {
            self.ctl.play_list(self.filtered.clone(), index);
        }
        retry
    }

    /// Строки над списком: пояснение альбома. `true`: нажали «Повторить» у альбома.
    /// Ошибки и итоги действий показывает общее сообщение над плеером (`ui/toast.rs`).
    fn collection_notices(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) -> bool {
        kind == TrackCollectionKind::Album && self.album_notice(ui, theme)
    }

    /// «Назад» из коллекции: из альбома туда, откуда его открыли (автор, трек, «Сейчас играет»), а не в раздел.
    fn collection_back(&mut self, kind: TrackCollectionKind) {
        if kind == TrackCollectionKind::Album {
            self.navigate_up();
        } else {
            self.view = View::Collection;
        }
    }

    /// Строка поиска в колонке списка (широкая раскладка); у локальной коллекции справа остаются кнопки файлов и папки.
    /// Ширину задаёт `Ui` шапки: это колонка плашек треков.
    fn collection_search_row(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) {
        let ctl = &mut self.ctl;
        let trailing_w = if kind == TrackCollectionKind::Local { LOCAL_BUTTONS_W } else { 0.0 };
        column_search_row(ui, theme, SearchSpec::new(SEARCH_HINT, SearchField::Collection), &mut self.search, trailing_w, &mut |ui| local_file_buttons(ui, theme, ctl, kind));
    }

    /// Шапка поиска для узкого окна и пустой коллекции: название слева, поиск правее. У локальной коллекции справа
    /// остаются кнопки выбора файлов и папки.
    fn track_collection_header(&mut self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) {
        let has_items = self.collection_total(kind) > 0;
        let title_shown = if has_items { narrow_title_shown(ui, kind.scroll_key()) } else { 1.0 };
        let title = self.collection_title(kind);
        let ctl = &mut self.ctl;
        let header = TitleRow {
            title: &title,
            back: true,
            search: SearchSpec::new(SEARCH_HINT, SearchField::Collection),
            trailing_w: if kind == TrackCollectionKind::Local { LOCAL_BUTTONS_W } else { 0.0 },
            title_shown,
        };
        let (_, back) = title_search_row(ui, theme, &header, &mut self.search, &mut |ui| local_file_buttons(ui, theme, ctl, kind));
        if back {
            self.collection_back(kind);
        }
    }

    /// Левая карточка коллекции: обложка, подпись «Треки N» (в узком окне вместо неё название) и действия воспроизведения.
    fn track_collection_panel(&mut self, ui: &mut Ui, theme: &Theme, panel: PanelInfo) {
        let PanelInfo { filtered, cover_size, vertical, kind } = panel;
        let cover_key = self.collection_cover_key(kind);
        let title = self.collection_title(kind);
        // Число найденных треков (без поиска это вся коллекция): раньше его показывал заголовок списка.
        let count_total = filtered;
        // Обложка коллекции: коллаж из её треков (поиск по списку её не меняет). Пустая коллекция остаётся плиткой по ключу.
        let sample = collage_sample(self.collection_items(kind));
        let mut cover_rect = None;
        if vertical {
            // Без верхнего отступа: обложка встаёт на ту же линию, что и первый элемент правой колонки
            // (вкладки сервисов у «Понравившихся», первая плашка у остальных коллекций).
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(cover_size), Sense::hover());
            playlist_cover(ui, theme, rect, (&cover_key, &sample), theme.shape_radius(crate::theme::ShapeRole::Large) as f32);
            ui.add_space(18.0);
            tracks_caption(ui, theme, rect, count_total);
            ui.add_space(18.0);
            cover_rect = Some(rect);
        } else {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(cover_size), Sense::hover());
                playlist_cover(ui, theme, rect, (&cover_key, &sample), theme.shape_radius(crate::theme::ShapeRole::Medium) as f32);
                ui.add_space(14.0);
                let title = RichText::new(&*title).size(theme.text_size(crate::theme::TextRole::TitleLarge)).strong();
                ui.add(egui::Label::new(title).truncate()); // по середине высоты обложки
            });
            ui.add_space(10.0);
        }

        let round = kind == TrackCollectionKind::Liked && !self.collection_items(kind).is_empty();
        let (shuffle, play) = match cover_rect {
            Some(cover) => self.wide_actions(ui, theme, cover, (filtered > 0, round)),
            None => self.narrow_actions(ui, theme, (filtered > 0, round)),
        };
        if shuffle {
            self.ctl.toggle_shuffle();
            self.ctl.play_list(self.filtered.clone(), 0);
        }
        if play {
            self.ctl.play_list(self.filtered.clone(), 0);
        }
    }

    /// Широкая раскладка: «Перемешать» и «Слушать» на ширину обложки, круглые кнопки отдельным рядом по её середине
    /// (все четыре в ширину обложки не помещаются). `(playback, round)`: какие кнопки показывать.
    fn wide_actions(&mut self, ui: &mut Ui, theme: &Theme, cover: Rect, (playback, round): (bool, bool)) -> (bool, bool) {
        let clicked = if playback { cover_playback_buttons(ui, theme, cover) } else { (false, false) };
        if round {
            ui.add_space(10.0);
            let count = 1 + usize::from(self.ctl.can_sync_accounts());
            let width = LIKED_DOWNLOAD_BUTTON_SIDE * count as f32 + ROUND_BUTTONS_GAP * (count - 1) as f32;
            let row = Rect::from_min_size(pos2(cover.center().x - width * 0.5, ui.cursor().top()), vec2(width, LIKED_DOWNLOAD_BUTTON_SIDE));
            ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
                self.liked_round_buttons(ui, theme);
            });
        }
        clicked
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

    /// Отдельная прокрутка треков в правой колонке широкой страницы. `view`: сколько найдено, какой трек сейчас играет и
    /// играет ли он. `reach_top`: y, с которого начинается область прокрутки: выше текущего места, у верха панели, чтобы
    /// треки уходили под прозрачный поиск, а не обрезались под ним.
    fn track_collection_list(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        view: (usize, Option<&(String, ProviderKind)>, bool),
        reach_top: f32,
        kind: TrackCollectionKind,
    ) -> Option<usize> {
        let (count, current, playing) = view;
        if count == 0 {
            // Вкладки нужны и здесь: пустой сервис не должен запирать пользователя на пустой вкладке.
            self.liked_scope_header(ui, theme, kind);
            ui.label(RichText::new(self.nothing_found_text(kind)).color(theme.palette.on_surface_variant));
            return None;
        }
        let end_inset = self.bottom_inset;
        // Список доходит до нижнего края панели под мини-плеером; нижний запас позволяет прокрутить последнюю строку выше него.
        let pane_bottom = ui.ctx().content_rect().bottom() - EDGE;
        let free = ui.available_rect_before_wrap();
        let top = reach_top.min(free.top());
        let area = Rect::from_min_max(pos2(free.min.x, top), pos2(free.max.x, pane_bottom.max(free.min.y)));
        let mut clicked = None;
        ui.scope_builder(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)), |ui| {
            let scroll_id = match kind {
                TrackCollectionKind::Local => "uploads_playlist_tracks",
                TrackCollectionKind::Downloaded => "downloaded_tracks",
                TrackCollectionKind::Liked => "liked_tracks",
                TrackCollectionKind::Album => "album_tracks",
            };
            // Колесо как на остальных страницах (Chromium-кривая, см. `wheel_ease.rs`), а не встроенное egui.
            wheel_scroll_area(ui, scroll_id, egui::ScrollArea::vertical().id_salt(scroll_id).auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
                    // Первая строка стоит там же, где стояла бы под поиском; над ней область пустая и уходит под поиск.
                    ui.add_space(free.top() - top);
                    self.liked_scope_header(ui, theme, kind);
                    clicked = self.track_collection_rows(ui, theme, &self.filtered, current, playing, kind);
                    if !theme.glass_active() {
                        ui.add_space(10.0);
                    }
                    scroll_end_padding(ui, end_inset);
                })
            });
        });
        clicked
    }

    /// Узкое окно: карточка и список прокручиваются вместе, заголовок появляется в верхней строке.
    fn track_collection_narrow_page(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        page: &SplitPage,
        bleed: Bleed,
        view: (usize, Option<&(String, ProviderKind)>, bool),
        kind: TrackCollectionKind,
    ) -> Option<usize> {
        let (count, current, playing) = view;
        let mut clicked = None;
        title_scroll_page(ui, bleed, self.bottom_inset, kind.scroll_key(), |ui| {
            page.side(ui, |ui| {
                self.track_collection_panel(ui, theme, PanelInfo { filtered: count, cover_size: 96.0, vertical: false, kind })
            });
            page.main(ui, |ui| {
                collection_list_header(ui, theme, count);
                if count == 0 {
                    ui.label(RichText::new(self.nothing_found_text(kind)).color(theme.palette.on_surface_variant));
                } else {
                    clicked = self.track_collection_rows(ui, theme, &self.filtered, current, playing, kind);
                }
            });
        });
        clicked
    }

    /// Есть ли у экрана закреплённые под поиском вкладки сервисов: только у непустых «Понравившихся».
    fn liked_tabs_pinned(&self, kind: TrackCollectionKind) -> bool {
        kind == TrackCollectionKind::Liked && self.collection_total(kind) > 0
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

    /// Над списком «Понравившихся» в широкой раскладке: место под закреплённые вкладки сервисов.
    /// У остальных коллекций ничего не рисует. В узкой раскладке вкладки закреплены в шапке, места под них в списке нет.
    /// Кнопка синхронизации стоит у кнопок воспроизведения (`liked_round_buttons`), а не над списком.
    fn liked_scope_header(&self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) {
        if kind == TrackCollectionKind::Liked && self.liked_tabs_pinned(kind) {
            centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| reserve_liked_tabs(ui, theme));
        }
    }

    /// Что сказать, когда список пуст: после выбора сервиса без лайков причина не в поиске, а в самом сервисе.
    fn nothing_found_text(&self, kind: TrackCollectionKind) -> &'static str {
        if kind == TrackCollectionKind::Liked && self.search.trim().is_empty() && self.liked_scope != SearchScope::All {
            "Лайков с этого сервиса пока нет"
        } else {
            "Ничего не найдено"
        }
    }

    /// Видимые строки коллекции; `rows_in_view` резервирует высоту полного списка, не создавая невидимые виджеты.
    fn track_collection_rows(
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
        let clicked = centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| {
            apply_list_gap(ui, theme);
            rows_in_view(ui, items.len(), theme.list_item_height(2), |ui, range| {
                let rows = range.map(|index| (index, &items[index]));
                let is_current = |track: &Track| current.is_some_and(|(id, provider)| track.id == *id && track.provider == *provider);
                if kind.has_source_badges() {
                    badged_track_list(ui, theme, rows, items.len(), is_current, playing)
                } else {
                    track_list(ui, theme, rows, items.len(), is_current, playing)
                }
            })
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
        }
    }

    /// Пояснение над списком альбома, если треки взяты не у сервиса. `true`: нажали «Повторить».
    fn album_notice(&self, ui: &mut Ui, theme: &Theme) -> bool {
        let Some(problem) = self.ctl.album_page().and_then(|page| page.problem.as_ref()) else {
            return false;
        };
        let (text, retry) = match problem {
            Problem::ServiceMissing => ("Сервис не подключён. Показаны треки, которые уже есть в приложении.".to_string(), false),
            Problem::Unsupported => ("Сервис не отдаёт треки этого списка. Показаны те, что уже есть в приложении.".to_string(), false),
            Problem::Failed(why) => (
                format!("Не удалось загрузить список: {why}. Показаны треки, которые уже есть в приложении."),
                true,
            ),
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

/// Смещение обложки в широкой раскладке: только у «Понравившихся» над треками есть вкладки сервисов.
fn cover_drop(kind: TrackCollectionKind) -> f32 {
    if kind == TrackCollectionKind::Liked { LIKED_COVER_DROP } else { 0.0 }
}

/// Подпись под обложкой в широкой раскладке: «Треки» и число найденных одной строкой, по середине ширины обложки `cover`.
/// Место берётся ровно по ширине обложки, а не по колонке: середина подписи совпадает с серединой обложки при любой раскладке.
fn tracks_caption(ui: &mut Ui, theme: &Theme, cover: Rect, count: usize) {
    let p = &theme.palette;
    let title_size = theme.text_size(crate::theme::TextRole::TitleLarge);
    let big = ui.painter().layout_no_wrap("Треки".to_owned(), egui::FontId::proportional(title_size), ui.visuals().strong_text_color());
    let small = ui.painter().layout_no_wrap(count.to_string(), egui::FontId::proportional(COUNT_SIZE), p.on_surface_variant);
    let total_w = big.size().x + COUNT_GAP + small.size().x;
    let slot = Rect::from_min_size(pos2(cover.left(), ui.cursor().top()), vec2(cover.width(), big.size().y));
    ui.allocate_rect(slot, Sense::hover());
    let left = slot.center().x - total_w * 0.5;
    // Число рисуем отдельно и сажаем на базовую линию слова: в одной строке текста мелкий шрифт опускался бы ниже неё.
    let small_y = slot.top() + FONT_ASCENT_RATIO * (big.size().y - small.size().y);
    let count_pos = pos2(left + big.size().x + COUNT_GAP, small_y);
    ui.painter().galley(pos2(left, slot.top()), big, p.on_surface);
    ui.painter().galley(count_pos, small, p.on_surface_variant);
}

/// Пустое место в списке под закреплёнными вкладками. В Material 3 к высоте вкладок добавляется промежуток
/// `item_spacing.y`, который оставляла бы строка вкладок в прокрутке: первая строка списка лежит там же, где раньше.
fn reserve_liked_tabs(ui: &mut Ui, theme: &Theme) {
    let spacing = if theme.glass_active() { 0.0 } else { ui.spacing().item_spacing.y };
    ui.add_space(TAB_HEIGHT + spacing);
    ui.add_space(LIKED_TABS_GAP);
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

/// Кнопки «Перемешать» и «Слушать» под обложкой: делят её ширину пополам, левая граница первой совпадает с левым
/// краем обложки, правая граница второй с правым.
fn cover_playback_buttons(ui: &mut Ui, theme: &Theme, cover: Rect) -> (bool, bool) {
    let row = Rect::from_min_size(pos2(cover.left(), ui.cursor().top()), vec2(cover.width(), PLAYBACK_BUTTON_H));
    let width = (cover.width() - PLAYBACK_BUTTON_GAP) * 0.5;
    ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = PLAYBACK_BUTTON_GAP;
        let shuffle = pill_button_width(ui, theme, "Перемешать", Some(Icon::Shuffle), (ButtonKind::Tonal, Some(width))).clicked();
        let play = pill_button_width(ui, theme, "Слушать", Some(Icon::Play), (ButtonKind::Filled, Some(width))).clicked();
        (shuffle, play)
    })
    .inner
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
