//! Экраны коллекций треков: «Локальная коллекция», «Скачанные», «Понравившиеся» и альбом (плейлист) сервиса.
//! Все используют одну компоновку и общий список; отличаются источником данных и меткой сервиса на обложке.
//! Треки альбома грузит контроллер (`Controller::open_album_page`), страница лишь показывает его состояние.

use std::borrow::Cow;

use egui::{Align, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2, pos2, vec2};

use super::components::{
    EmptyText, HEADER_ROW_H, SIDE_COVER_SIZE, SplitPage, TitleRow, badged_track_list, bleed_under_header, column_search_row, corner_title,
    draw_header_in, empty_state, empty_state_top_space, empty_state_with, narrow_title_shown, reserve_header, side_center_x, main_column_left, split_is_wide, split_page,
    title_scroll_page, title_search_row, track_list,
};
use super::home::{LIKED_SCOPE_TABS, scope_tab_strip};
use super::like_reveal;
use super::layout::{Bleed, TRACK_LIST_MAX_WIDTH, centered_column, rows_in_view, scroll_end_padding, wheel_scroll_area};
use super::window_layout::EDGE;
use super::widgets::{
    ButtonKind, apply_list_gap, collage_sample, error_banner, loading_indicator, pill_button,
    pill_button_width, playlist_cover,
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
/// Сторона индикатора «идёт синхронизация» под вкладками, px.
const SYNC_INDICATOR_SIZE: f32 = 20.0;
/// Отступ после строки «идёт синхронизация», px.
const SYNC_NOTE_GAP: f32 = 8.0;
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
            let header = reserve_header(ui, HEADER_ROW_H);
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
                    let bleed = bleed_under_header(ui, self.bleed.below_header(), header);
                    clicked = self.track_collection_narrow_page(ui, theme, page, bleed, (count, current.as_ref(), playing), kind);
                });
            }
            draw_header_in(ui, header, |ui| self.track_collection_header(ui, theme, kind));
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
                ui.add_space(HEADER_ROW_H + SIDE_TOP_GAP);
                let info = PanelInfo { filtered: count, cover_size: SIDE_COVER_SIZE, vertical: true, kind };
                self.track_collection_panel(ui, theme, info)
            });
            page.main(ui, |ui| {
                // Колонка той же ширины, что и у плашек треков: левый и правый края поиска совпадают с их краями.
                let search = centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| reserve_header(ui, HEADER_ROW_H));
                ui.add_space(SIDE_TOP_GAP);
                retry = self.collection_notices(ui, theme, kind);
                let reach_top = search.top() - self.bleed.top;
                clicked = self.track_collection_list(ui, theme, (count, current.as_ref(), playing), reach_top, kind);
                draw_header_in(ui, search, |ui| self.collection_search_row(ui, theme, kind));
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
        column_search_row(ui, theme, SEARCH_HINT, &mut self.search, trailing_w, &mut |ui| local_file_buttons(ui, theme, ctl, kind));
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
            hint: SEARCH_HINT,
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
            ui.add_space(12.0);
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

        if filtered > 0 {
            let (shuffle, play) = playback_buttons(ui, theme, cover_rect);
            if shuffle {
                self.ctl.toggle_shuffle();
                self.ctl.play_list(self.filtered.clone(), 0);
            }
            if play {
                self.ctl.play_list(self.filtered.clone(), 0);
            }
        }
        if kind == TrackCollectionKind::Liked && !self.collection_items(kind).is_empty() {
            ui.add_space(10.0);
            ui.vertical_centered(|ui| {
                let active = self.ctl.liked_downloads_in_progress();
                let response = liked_download_button(ui, theme, active);
                if response.clicked() {
                    if active {
                        self.ctl.cancel_liked_downloads();
                    } else {
                        self.ctl.download_liked_tracks();
                    }
                }
            });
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
                self.liked_scope_header(ui, theme, kind);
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

    /// Над списком «Понравившихся»: вкладки «Все / сервисы» (как в поиске главной) и строка, пока идёт сверка с аккаунтом.
    /// У остальных коллекций ничего не рисует. Клик не меняет состояние сразу: его применяет `refresh_filter` в следующем кадре.
    fn liked_scope_header(&self, ui: &mut Ui, theme: &Theme, kind: TrackCollectionKind) {
        if kind != TrackCollectionKind::Liked {
            return;
        }
        centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| {
            if let Some(scope) = scope_tab_strip(ui, theme, "liked_scope_indicator", &LIKED_SCOPE_TABS, self.liked_scope) {
                self.liked_scope_pick.set(Some(scope));
                ui.ctx().request_repaint(); // без запроса следующий кадр мог бы не прийти, пока мышь не двинется
            }
            ui.add_space(LIKED_TABS_GAP);
            if self.ctl.likes_syncing() {
                ui.horizontal(|ui| {
                    loading_indicator(ui, theme, SYNC_INDICATOR_SIZE);
                    ui.label(RichText::new("Синхронизация лайков с SoundCloud…").size(13.0).color(theme.palette.on_surface_variant));
                });
                ui.add_space(SYNC_NOTE_GAP);
            }
        });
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

/// Плоская кнопка массовой загрузки. Вся область 44×44 является нажимаемой; фон не рисуется.
/// Во время активной загрузки наведение плавно превращает стрелку в крестик отмены.
fn liked_download_button(ui: &mut Ui, theme: &Theme, active: bool) -> egui::Response {
    use egui::{Color32, CursorIcon, Sense, Stroke, pos2, vec2};
    use std::time::Duration;

    const SIDE: f32 = 44.0;
    let (rect, response) = ui.allocate_exact_size(vec2(SIDE, SIDE), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let morph = ui.ctx().animate_bool_with_time(
        response.id.with("liked_download_cancel_morph"),
        active && response.hovered(),
        0.18,
    );
    if active && morph > 0.0 && morph < 1.0 {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
    let color = theme.palette.on_surface;
    let stroke = Stroke::new(2.0, color);
    let center = rect.center();
    let size = 17.0;

    // Лоток и стрелка загрузки.
    let tray_alpha = 1.0 - morph;
    if tray_alpha > 0.01 {
        let tray_color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (255.0 * tray_alpha) as u8);
        let tray_stroke = Stroke::new(stroke.width, tray_color);
        let left = center.x - size * 0.62;
        let right = center.x + size * 0.62;
        let top = center.y - size * 0.10;
        let bottom = center.y + size * 0.50;
        ui.painter().line_segment([pos2(left, top), pos2(left, bottom)], tray_stroke);
        ui.painter().line_segment([pos2(left, bottom), pos2(right, bottom)], tray_stroke);
        ui.painter().line_segment([pos2(right, bottom), pos2(right, top)], tray_stroke);
    }

    // Вертикальный стержень стрелки плавно становится первой диагональю X;
    // наконечник — второй диагональю. Третья сторона наконечника растворяется.
    let arrow_top = pos2(center.x, center.y - size * 0.66);
    let arrow_tip = pos2(center.x, center.y + size * 0.20);
    let x_left_top = pos2(center.x - size * 0.48, center.y - size * 0.48);
    let x_right_bottom = pos2(center.x + size * 0.48, center.y + size * 0.48);
    let x_right_top = pos2(center.x + size * 0.48, center.y - size * 0.48);
    let x_left_bottom = pos2(center.x - size * 0.48, center.y + size * 0.48);
    let shaft_start = arrow_top.lerp(x_left_top, morph);
    let shaft_end = arrow_tip.lerp(x_right_bottom, morph);
    ui.painter().line_segment([shaft_start, shaft_end], stroke);
    let head_alpha = 1.0 - morph;
    if head_alpha > 0.01 {
        let head_color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (255.0 * head_alpha) as u8);
        let head_stroke = Stroke::new(stroke.width, head_color);
        ui.painter().line_segment([pos2(center.x - size * 0.28, center.y - size * 0.08), arrow_tip], head_stroke);
        ui.painter().line_segment([arrow_tip, pos2(center.x + size * 0.28, center.y - size * 0.08)], head_stroke);
    }
    if morph > 0.01 {
        ui.painter().line_segment([x_right_top, x_left_bottom], Stroke::new(stroke.width * morph, color));
    }
    response.on_hover_text(if active { "Отменить скачивание" } else { "Скачать все понравившиеся треки" })
}

/// Кнопки «Перемешать» и «Слушать». Под обложкой (`cover`) делят её ширину пополам: левая граница первой совпадает
/// с левым краем обложки, правая граница второй с правым. В узком окне обложки над ними нет, и кнопки идут по содержимому.
fn playback_buttons(ui: &mut Ui, theme: &Theme, cover: Option<Rect>) -> (bool, bool) {
    let Some(cover) = cover else {
        return ui
            .horizontal(|ui| {
                let shuffle = pill_button(ui, theme, "Перемешать", Some(Icon::Shuffle), ButtonKind::Tonal).clicked();
                let play = pill_button(ui, theme, "Слушать", Some(Icon::Play), ButtonKind::Filled).clicked();
                (shuffle, play)
            })
            .inner;
    };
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
