//! Экран автора: шапка (аватар, сведения, «Слушать», «Перемешать» и «Подписаться»), популярное, альбомы и все треки.
//!
//! Один экран для всех источников. Данные приходят из `mcrate_providers::ArtistPages` (см. `Controller::open_artist_page`):
//! у автора сервиса это ответы сервиса по частям, у своих файлов и у сервиса без ответа это треки, которые приложение
//! уже знает. Если источник не предоставляет отдельный раздел (например, популярное у локальных файлов), экран
//! показывает понятное пустое состояние, не пытаясь самостоятельно строить эти данные в UI.
//!
//! Рисование только читает страницу (`&self`), а нажатия складываются в `ArtistAction` и выполняются после кадра:
//! страница лежит в контроллере, и менять его, пока она занята отрисовкой, нельзя.

use egui::{Align, Align2, CursorIcon, FontId, Id, Layout, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use mcrate_core::{AlbumKind, AlbumRef, ArtistRef, PlaylistInfo, ProviderKind, Track};
use mcrate_providers::{ArtistPage, Part, Problem};

use super::components::{same_track_as, track_list};
use super::format::followers_text;
use super::home::{MediaCard, MediaCardInteraction, QUICK_CARD_HEIGHT, QUICK_CARD_WIDTH, media_card};
use super::layout::{TRACK_LIST_MAX_WIDTH, centered_column, pane_scroll, rows_in_view, scroll_end_padding};
use super::playlists::tracks_count_text;
use super::widgets::{ButtonKind, IconButton, apply_list_gap, cover_tile, glass_icon_button, loading_indicator, pill_button, track_cover};
use crate::app::{McrateApp, View};
use crate::controller::provider_label;
use crate::icons::Icon;
use crate::theme::{TextRole, Theme};

/// Сторона круглого аватара в шапке, px.
const AVATAR_SIZE: f32 = 112.0;
/// Высота полосы переключения разделов автора, px.
const TAB_HEIGHT: f32 = 42.0;
/// Ширина вкладок «Все», «Популярные», «Альбомы», px.
const TAB_WIDTHS: [f32; 3] = [62.0, 126.0, 92.0];
/// Расстояние между вкладками, px.
const TAB_GAP: f32 = 4.0;
/// Скругление области ripple вкладки, px.
const TAB_RIPPLE_RADIUS: f32 = 8.0;
/// Боковой отступ индикатора выбранной вкладки, px.
const TAB_INDICATOR_INSET: f32 = 8.0;
/// Толщина индикатора выбранной вкладки Material 3, px.
const TAB_INDICATOR_STROKE: f32 = 2.0;
/// Толщина индикатора выбранной вкладки Liquid Glass, px.
const GLASS_TAB_INDICATOR_STROKE: f32 = 1.5;
/// Зазор индикатора от нижней границы вкладки, px.
const TAB_INDICATOR_BOTTOM: f32 = 1.0;
/// Отступ между шапкой автора и вкладками, px.
const HEAD_TABS_GAP: f32 = 10.0;
/// Отступ между вкладками и содержимым раздела, px.
const TABS_CONTENT_GAP: f32 = 8.0;
/// Верхний отступ перед сообщением пустого раздела, px.
const SECTION_MESSAGE_GAP: f32 = 24.0;
/// Верхний отступ перед индикатором загрузки раздела, px.
const SECTION_LOADING_GAP: f32 = 24.0;
/// Размер индикатора загрузки раздела, px.
const SECTION_LOADING_SIZE: f32 = 36.0;
/// Длительность перемещения индикатора между вкладками, секунды.
const TAB_ANIMATION_SECONDS: f64 = 0.17;
/// Высота фиксированной строки навигации, которая превращается в компактную шапку, px.
const COMPACT_HEADER_HEIGHT: f32 = 56.0;
/// Размер аватара в закреплённой строке автора, px.
const COMPACT_AVATAR_SIZE: f32 = 36.0;
/// Ширина фиксированной области кнопки «назад», px.
const COMPACT_HEADER_BACK_WIDTH: f32 = 48.0;
/// Дополнительный участок прокрутки, на котором компактная строка проявляется, px.
const COMPACT_HEADER_REVEAL_DISTANCE: f32 = 28.0;

/// Выбранный раздел страницы автора. Это состояние представления: сами данные загружает `ArtistPages`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum ArtistSection {
    #[default]
    All,
    Popular,
    Albums,
}

#[derive(Clone, Copy)]
enum ListKind {
    Top,
    All,
}

enum ArtistAction {
    Play(ListKind, usize),
    Shuffle(ListKind),
    SelectSection(ArtistSection),
    Album(AlbumRef),
    /// Переключить подписку на автора (звать `Controller::toggle_subscription` после кадра).
    ToggleFollow(ArtistRef),
    Retry,
}

impl McrateApp {
    /// Экран автора. Что именно открыто, хранит `open_artist`, а данные загружает контроллер.
    pub(crate) fn artist_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(artist) = self.open_artist.clone() else {
            self.view = View::Home;
            return;
        };
        self.ctl.open_artist_page(&artist);
        let (back, action) = self.artist_screen(ui, theme, &artist);
        if back {
            self.navigate_up();
        }
        if let Some(action) = action {
            self.run_artist_action(action);
        }
    }

    /// Рисует страницу с фиксированной строкой навигации и одной прокручиваемой областью содержимого.
    fn artist_screen(&self, ui: &mut Ui, theme: &Theme, artist: &ArtistRef) -> (bool, Option<ArtistAction>) {
        let (mut back, mut action) = (false, None);
        let Some(page) = self.ctl.artist_page() else { return (back, action) };
        // Состояние подписки читаем до отрисовки: внутри замыканий `ui` держим только `bool`, а не `self.ctl`.
        let is_subscribed = self.ctl.is_subscribed(artist);
        centered_column(ui, f32::INFINITY, |ui| {
            // Место под строку навигации остаётся постоянным; её содержимое меняется после схлопывания большой шапки.
            let (sticky_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), COMPACT_HEADER_HEIGHT), Sense::hover());
            ui.add_space(6.0);

            let mut header_extent = 0.0;
            let scroll = ScrollArea::vertical()
                .id_salt(("artist_section", &artist.name, artist.provider, &artist.id, self.artist_section))
                .auto_shrink([false, false]);
            let output = pane_scroll(ui, self.bleed.below_header(), scroll, |area, ui| {
                area.show(ui, |ui| {
                    let header_top = ui.cursor().top();
                    action = artist_head(ui, theme, page, is_subscribed);
                    ui.add_space(HEAD_TABS_GAP);
                    action = artist_tabs(ui, theme, self.artist_section).or(action.take());
                    ui.add_space(TABS_CONTENT_GAP);
                    header_extent = (ui.cursor().top() - header_top).max(0.0);
                    action = self.artist_sections(ui, theme, page).or(action.take());
                    scroll_end_padding(ui, self.bottom_inset);
                })
            });

            let compact_start = (header_extent - COMPACT_HEADER_REVEAL_DISTANCE).max(0.0);
            let compact_progress = compact_header_progress(output.state.clamped_offset().y, compact_start, theme.settings.reduce_motion);
            back = ui
                .scope_builder(UiBuilder::new().max_rect(sticky_rect).layout(Layout::top_down(Align::Min)), |ui| {
                    artist_sticky_header(ui, theme, &artist.name, page, compact_progress)
                })
                .inner;
        });
        (back, action)
    }

    /// Выполняет действие после кадра. Копия очереди делается только по клику, не каждый кадр.
    fn run_artist_action(&mut self, action: ArtistAction) {
        match action {
            ArtistAction::Play(kind, index) => {
                let tracks = self.artist_list(kind);
                self.ctl.play_list(tracks, index);
            }
            ArtistAction::Shuffle(kind) => {
                // «Перемешать» включает перемешивание, а не переключает его: повторное нажатие не должно его выключать.
                if !self.ctl.queue.shuffle() {
                    self.ctl.toggle_shuffle();
                }
                let tracks = self.artist_list(kind);
                self.ctl.play_list(tracks, 0);
            }
            ArtistAction::Album(album) => self.open_album(album),
            ArtistAction::SelectSection(section) => self.artist_section = section,
            ArtistAction::ToggleFollow(artist) => self.ctl.toggle_subscription(&artist),
            ArtistAction::Retry => self.ctl.reload_artist_page(),
        }
    }

    /// Копия одного из списков треков автора (пустая, если списка нет).
    fn artist_list(&self, kind: ListKind) -> Vec<Track> {
        let Some(page) = self.ctl.artist_page() else { return Vec::new() };
        let list = match kind {
            ListKind::Top => page.top.ready(),
            ListKind::All => page.tracks.ready(),
        };
        list.cloned().unwrap_or_default()
    }

    /// Показывает только выбранный раздел; все три набора данных уже подготовлены `ArtistPages`.
    fn artist_sections(&self, ui: &mut Ui, theme: &Theme, page: &ArtistPage) -> Option<ArtistAction> {
        let mut action = if self.artist_section == ArtistSection::All { notice(ui, theme, page) } else { None };
        match self.artist_section {
            ArtistSection::All => match &page.tracks {
                Part::Ready(tracks) if !tracks.is_empty() => {
                    section_title(ui, theme, "Все треки", Some(tracks.len()));
                    action =
                        self.artist_track_rows(ui, theme, tracks, "artist_all").map(|i| ArtistAction::Play(ListKind::All, i)).or(action);
                }
                Part::Ready(_) => section_message(ui, theme, "Треков пока нет."),
                part => {
                    action =
                        section_part_status(ui, theme, part, "Для этого автора нет доступных треков.", "Треки пока не найдены").or(action);
                }
            },
            ArtistSection::Popular => match &page.top {
                Part::Ready(tracks) if !tracks.is_empty() => {
                    section_title(ui, theme, "Популярные треки", Some(tracks.len()));
                    action =
                        self.artist_track_rows(ui, theme, tracks, "artist_top").map(|i| ArtistAction::Play(ListKind::Top, i)).or(action);
                }
                Part::Ready(_) => section_message(ui, theme, "Популярных треков пока нет."),
                part => {
                    let unavailable = if page.artist.provider == ProviderKind::Local {
                        "Для локальных файлов популярные треки не определяются."
                    } else {
                        "Этот сервис не предоставляет список популярных треков."
                    };
                    action = section_part_status(ui, theme, part, unavailable, "Популярные треки пока не найдены").or(action);
                }
            },
            ArtistSection::Albums => match &page.playlists {
                Part::Ready(albums) if !albums.is_empty() => {
                    section_title(ui, theme, "Альбомы и плейлисты", Some(albums.len()));
                    action = artist_album_cards(ui, theme, albums).map(|index| ArtistAction::Album(albums[index].to_ref())).or(action);
                }
                Part::Ready(_) => section_message(ui, theme, "Альбомов пока нет."),
                part => {
                    let unavailable = if page.artist.provider == ProviderKind::Local {
                        "Альбомы локальных файлов пока не формируются."
                    } else {
                        "Этот сервис не предоставляет список альбомов."
                    };
                    action = section_part_status(ui, theme, part, unavailable, "Альбомы пока не найдены").or(action);
                }
            },
        }
        action
    }

    /// Строки треков (видимые, см. `rows_in_view`). `id`: у двух списков на одном экране разные номера областей,
    /// иначе один и тот же трек в «Популярном» и в «Всех треках» делил бы нажатие сам с собой.
    fn artist_track_rows(&self, ui: &mut Ui, theme: &Theme, items: &[Track], id: &str) -> Option<usize> {
        ui.push_id(id, |ui| {
            centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| {
                apply_list_gap(ui, theme);
                let current = self.ctl.now.as_ref().map(|t| (t.id.clone(), t.provider));
                let playing = self.ctl.is_playing();
                let is_current = |track: &Track| same_track_as(current.as_ref(), track);
                rows_in_view(ui, items.len(), theme.list_item_height(2), |ui, range| {
                    track_list(ui, theme, range.map(|i| (i, &items[i])), items.len(), is_current, playing)
                })
            })
        })
        .inner
    }
}

/// Закреплённая строка сохраняет возврат; заголовок плавно сменяется аватаром и именем автора слева.
fn artist_sticky_header(ui: &mut Ui, theme: &Theme, title: &str, page: &ArtistPage, progress: f32) -> bool {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), COMPACT_HEADER_HEIGHT), Sense::hover());
    let back_rect = Rect::from_min_size(row.min, vec2(COMPACT_HEADER_BACK_WIDTH, row.height()));
    let details_rect = Rect::from_min_max(pos2(back_rect.right(), row.top()), row.max);
    let back = ui
        .scope_builder(UiBuilder::new().max_rect(back_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            glass_icon_button(ui, theme, IconButton::new(Icon::ChevronBack, 40.0, "Назад")).clicked()
        })
        .inner;

    if progress < 1.0 {
        ui.scope_builder(UiBuilder::new().max_rect(details_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.multiply_opacity(1.0 - progress);
            super::components::screen_title(ui, theme, title);
        });
    }

    if progress > 0.0 {
        ui.scope_builder(UiBuilder::new().max_rect(details_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.multiply_opacity(progress);
            compact_artist_details(ui, theme, page);
        });
    }
    back
}

/// Аватар и имя автора слева внутри закреплённой строки. Кнопок действий здесь нет.
fn compact_artist_details(ui: &mut Ui, theme: &Theme, page: &ArtistPage) {
    let (avatar_rect, _) = ui.allocate_exact_size(Vec2::splat(COMPACT_AVATAR_SIZE), Sense::hover());
    avatar(ui, theme, avatar_rect, page);
    ui.add_space(8.0);

    let name_width = ui.available_width().max(32.0);
    ui.add_sized(
        vec2(name_width, COMPACT_AVATAR_SIZE),
        egui::Label::new(RichText::new(page.artist.name.clone()).size(theme.text_size(TextRole::TitleMedium)).strong()).truncate(),
    );
}

/// Прогресс превращения закреплённого заголовка в компактную шапку привязан к прокрутке.
fn compact_header_progress(offset: f32, start: f32, reduce_motion: bool) -> f32 {
    let progress = ((offset - start) / COMPACT_HEADER_REVEAL_DISTANCE).clamp(0.0, 1.0);
    if reduce_motion { if progress >= 0.5 { 1.0 } else { 0.0 } } else { ease_in_out(progress) }
}

/// Анимация индикатора: прямоугольники позволяют плавно менять и положение, и ширину линии.
#[derive(Clone, Copy)]
struct TabIndicatorAnimation {
    from: Rect,
    to: Rect,
    started_at: f64,
    target_index: usize,
}

impl Default for TabIndicatorAnimation {
    fn default() -> Self {
        Self { from: Rect::NOTHING, to: Rect::NOTHING, started_at: 0.0, target_index: 0 }
    }
}

/// Переключатель разделов: текстовые пункты и единый скользящий индикатор.
fn artist_tabs(ui: &mut Ui, theme: &Theme, selected: ArtistSection) -> Option<ArtistAction> {
    let tabs = [
        (ArtistSection::All, "Все", TAB_WIDTHS[0]),
        (ArtistSection::Popular, "Популярные", TAB_WIDTHS[1]),
        (ArtistSection::Albums, "Альбомы", TAB_WIDTHS[2]),
    ];
    let mut rects = [Rect::NOTHING; 3];
    let mut clicked_index = None;
    ui.horizontal(|ui| {
        for (index, (section, label, width)) in tabs.iter().copied().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(width, TAB_HEIGHT), Sense::click());
            rects[index] = rect;
            let active = section == selected;
            if theme.glass_active() {
                paint_artist_tab_glass(ui, theme, &response, rect, label, active);
            } else {
                paint_artist_tab_material3(ui, theme, &response, rect, label, active);
            }
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
            if response.clicked() && !active {
                clicked_index = Some(index);
            }
            if index < 2 {
                ui.add_space(TAB_GAP);
            }
        }
    });

    let selected_index = section_index(selected);
    let id: Id = ui.scope_id().with("artist_tab_indicator");
    let now = ui.input(|input| input.time);
    let mut animation = ui.ctx().data_mut(|data| data.get_temp::<TabIndicatorAnimation>(id));
    if animation.is_some_and(|state| state.target_index != selected_index) {
        animation = None;
        ui.ctx().data_mut(|data| data.remove_temp::<TabIndicatorAnimation>(id));
    }

    let target = tab_indicator_rect(rects[selected_index]);
    let mut indicator = target;
    if let Some(state) = animation {
        let progress = ((now - state.started_at) / TAB_ANIMATION_SECONDS).clamp(0.0, 1.0) as f32;
        indicator = interpolate_rect(state.from, state.to, ease_in_out(progress));
        if progress >= 1.0 {
            ui.ctx().data_mut(|data| data.remove_temp::<TabIndicatorAnimation>(id));
        } else {
            ui.ctx().request_repaint();
        }
    }

    let mut action = None;
    if let Some(index) = clicked_index {
        let section = tabs[index].0;
        let destination = tab_indicator_rect(rects[index]);
        if theme.settings.reduce_motion {
            ui.ctx().data_mut(|data| data.remove_temp::<TabIndicatorAnimation>(id));
        } else {
            ui.ctx().data_mut(|data| {
                data.insert_temp(id, TabIndicatorAnimation { from: indicator, to: destination, started_at: now, target_index: index });
            });
            ui.ctx().request_repaint();
        }
        action = Some(ArtistAction::SelectSection(section));
    }

    let color = if theme.glass_active() { theme.palette.on_surface } else { theme.palette.primary };
    let width = if theme.glass_active() { GLASS_TAB_INDICATOR_STROKE } else { TAB_INDICATOR_STROKE };
    ui.painter().line_segment([indicator.min, indicator.max], Stroke::new(width, color));
    action
}

/// Индекс вкладки нужен только для выбора геометрии индикатора.
fn section_index(section: ArtistSection) -> usize {
    match section {
        ArtistSection::All => 0,
        ArtistSection::Popular => 1,
        ArtistSection::Albums => 2,
    }
}

/// Прямоугольник линии под названием вкладки.
fn tab_indicator_rect(tab: Rect) -> Rect {
    let y = tab.bottom() - TAB_INDICATOR_BOTTOM;
    Rect::from_min_max(pos2(tab.left() + TAB_INDICATOR_INSET, y), pos2(tab.right() - TAB_INDICATOR_INSET, y))
}

/// Плавное перемещение с медленным стартом и финишем и максимальной скоростью в середине.
fn ease_in_out(progress: f32) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Линейно смешивает геометрию двух линий; сглаживание уже применено к `progress`.
fn interpolate_rect(from: Rect, to: Rect, progress: f32) -> Rect {
    Rect::from_min_max(from.min.lerp(to.min, progress), from.max.lerp(to.max, progress))
}

/// Отрисовка вкладки Liquid Glass: спокойный текст без M3-заливки.
fn paint_artist_tab_glass(ui: &Ui, theme: &Theme, response: &egui::Response, rect: Rect, label: &str, active: bool) {
    let color = if active || response.hovered() { theme.palette.on_surface } else { theme.palette.on_surface_variant };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(theme.text_size(TextRole::TitleMedium)), color);
}

/// Отрисовка вкладки Material 3: слой нажатия и текст.
fn paint_artist_tab_material3(ui: &Ui, theme: &Theme, response: &egui::Response, rect: Rect, label: &str, active: bool) {
    let color = if active || response.hovered() { theme.palette.on_surface } else { theme.palette.on_surface_variant };
    crate::ui::ripple::state_layer(ui, theme, ui.painter(), response, rect, TAB_RIPPLE_RADIUS);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(theme.text_size(TextRole::TitleMedium)), color);
}

/// Короткое состояние пустого раздела без отдельной карточки.
fn section_message(ui: &mut Ui, theme: &Theme, message: &str) {
    ui.add_space(SECTION_MESSAGE_GAP);
    ui.label(RichText::new(message).color(theme.palette.on_surface_variant));
}

/// Отображает состояние части страницы, которую ещё грузят, которую источник не поддерживает или которая завершилась ошибкой.
fn section_part_status<T>(ui: &mut Ui, theme: &Theme, part: &Part<T>, unsupported: &str, empty: &str) -> Option<ArtistAction> {
    match part {
        Part::Loading => {
            ui.vertical_centered(|ui| {
                ui.add_space(SECTION_LOADING_GAP);
                loading_indicator(ui, theme, SECTION_LOADING_SIZE);
            });
            None
        }
        Part::Ready(_) => {
            section_message(ui, theme, empty);
            None
        }
        Part::Unsupported => {
            section_message(ui, theme, unsupported);
            None
        }
        Part::Failed(error) => {
            section_message(ui, theme, &format!("Не удалось загрузить раздел: {error}"));
            if pill_button(ui, theme, "Повторить", None, ButtonKind::Tonal).clicked() { Some(ArtistAction::Retry) } else { None }
        }
    }
}

/// Шапка: круглый аватар, строка сведений, кнопки воспроизведения и подписки.
/// `is_subscribed`: локальное состояние подписки (источник — `Controller::is_subscribed`).
fn artist_head(ui: &mut Ui, theme: &Theme, page: &ArtistPage, is_subscribed: bool) -> Option<ArtistAction> {
    let mut action = None;
    let playable = main_list(page);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(AVATAR_SIZE), Sense::hover());
        avatar(ui, theme, rect, page);
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(subtitle(page)).color(theme.palette.on_surface_variant));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(playable.is_some(), |ui| {
                    let play = pill_button(ui, theme, "Слушать", Some(Icon::Play), ButtonKind::Filled).clicked();
                    let shuffle = pill_button(ui, theme, "Перемешать", Some(Icon::Shuffle), ButtonKind::Tonal).clicked();
                    if let Some(kind) = playable {
                        if play {
                            action = Some(ArtistAction::Play(kind, 0));
                        } else if shuffle {
                            action = Some(ArtistAction::Shuffle(kind));
                        }
                    }
                });
                // Подписка сейчас есть только у SoundCloud и только когда сервис знает id автора.
                if page.artist.provider == ProviderKind::SoundCloud && page.artist.id.is_some() {
                    let (label, kind) = if is_subscribed {
                        ("Вы подписаны", ButtonKind::Tonal)
                    } else {
                        ("Подписаться", ButtonKind::Outlined)
                    };
                    if pill_button(ui, theme, label, None, kind).clicked() {
                        action = Some(ArtistAction::ToggleFollow(page.artist.clone()));
                    }
                }
            });
        });
    });
    action
}

/// Список, который играют «Слушать» и «Перемешать»: все треки, а если их нет, популярное. `None`: играть нечего.
fn main_list(page: &ArtistPage) -> Option<ListKind> {
    if page.tracks.ready().is_some_and(|tracks| !tracks.is_empty()) {
        Some(ListKind::All)
    } else if page.top.ready().is_some_and(|tracks| !tracks.is_empty()) {
        Some(ListKind::Top)
    } else {
        None
    }
}

/// Круглый аватар. Фото авторов в данных нет (у сервиса есть лишь адрес, а загрузчик обложек знает только треки),
/// поэтому, как у карточек автора на главной, на нём обложка его первого трека; нет треков: цветная заглушка.
fn avatar(ui: &mut Ui, theme: &Theme, rect: Rect, page: &ArtistPage) {
    let first = page.top.ready().and_then(|t| t.first()).or_else(|| page.tracks.ready().and_then(|t| t.first()));
    let radius = rect.width().min(rect.height()) * 0.5;
    match first {
        Some(track) => track_cover(ui, theme, rect, track, radius),
        None => cover_tile(ui, theme, rect, &page.artist.name, radius),
    }
}

/// «SoundCloud · 1 234 подписчика · 12 треков»: то, что известно об авторе.
fn subtitle(page: &ArtistPage) -> String {
    let mut parts = vec![provider_label(page.artist.provider).to_string()];
    let info = page.info.ready();
    if let Some(followers) = info.and_then(|i| i.followers) {
        parts.push(followers_text(followers));
    }
    // Число треков от сервиса точнее длины списка (список мог прийти не весь), но у своих файлов оно только из списка.
    let count = info.and_then(|i| i.track_count).map(|n| n as usize).or_else(|| page.tracks.ready().map(Vec::len));
    if let Some(count) = count {
        parts.push(tracks_count_text(count));
    }
    parts.join(" · ")
}

/// Пояснение над списками, если треки взяты не у сервиса. Возвращает «Повторить», когда это имеет смысл.
fn notice(ui: &mut Ui, theme: &Theme, page: &ArtistPage) -> Option<ArtistAction> {
    let problem = page.problem.as_ref()?;
    let (text, retry) = match problem {
        Problem::ServiceMissing => ("Сервис не подключён. Показаны треки автора, которые уже есть в приложении.".to_string(), false),
        Problem::Unsupported => ("Сервис не отдаёт треки автора. Показаны те, что уже есть в приложении.".to_string(), false),
        Problem::Failed(why) => (format!("Не удалось загрузить автора: {why}. Показаны треки, которые уже есть в приложении."), true),
    };
    ui.label(RichText::new(text).size(13.0).color(theme.palette.on_surface_variant));
    let mut action = None;
    if retry {
        ui.add_space(6.0);
        if pill_button(ui, theme, "Повторить", None, ButtonKind::Tonal).clicked() {
            action = Some(ArtistAction::Retry);
        }
    }
    ui.add_space(10.0);
    action
}

/// Заголовок раздела и, если задано, число элементов в нём.
fn section_title(ui: &mut Ui, theme: &Theme, title: &str, count: Option<usize>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(theme.text_size(TextRole::TitleLarge)).strong());
        if let Some(count) = count {
            ui.add_space(8.0);
            ui.label(RichText::new(count.to_string()).size(13.0).color(theme.palette.on_surface_variant));
        }
    });
    ui.add_space(8.0);
}

/// Альбомы автора раскладываются общей медиакарточкой главной в сетку без отдельной горизонтальной прокрутки.
fn artist_album_cards(ui: &mut Ui, theme: &Theme, albums: &[PlaylistInfo]) -> Option<usize> {
    let mut selected = None;
    let time = ui.input(|input| input.time);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 16.0);
        for (index, album) in albums.iter().enumerate() {
            let caption = album_caption(album);
            let card = MediaCard {
                seed: &album.id,
                track: None,
                cover_url: album.cover_url.as_deref(),
                title: &album.title,
                subtitle: Some(&caption),
                round: false,
                artist_link: None,
                interaction: MediaCardInteraction::Card,
                track_links: false,
                show_play_overlay: false,
                shelf_hover: false,
                m3_container: true,
                w: QUICK_CARD_WIDTH,
                h: QUICK_CARD_HEIGHT,
            };
            if media_card(ui, theme, &card, false, false, time).clicked() {
                selected = Some(index);
            }
        }
    });
    selected
}

/// «Альбом · 12 треков» или «Плейлист · 3 трека».
fn album_caption(album: &PlaylistInfo) -> String {
    let kind = match album.kind {
        AlbumKind::Album => "Альбом",
        AlbumKind::Playlist => "Плейлист",
    };
    format!("{kind} · {}", tracks_count_text(album.track_count as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(artist: ArtistRef) -> ArtistPage {
        ArtistPage {
            artist,
            info: Part::Unsupported,
            top: Part::Unsupported,
            tracks: Part::Ready(Vec::new()),
            playlists: Part::Unsupported,
            from_known: true,
            problem: None,
        }
    }

    #[test]
    fn subtitle_of_local_artist_has_service_and_track_count_only() {
        let mut p = page(ArtistRef::new("Кино", ProviderKind::Local, None));
        p.tracks = Part::Ready(vec![Track::default(), Track::default()]);
        assert_eq!(subtitle(&p), "Свои файлы · 2 трека");
    }

    #[test]
    fn album_caption_names_kind_and_count() {
        let album = PlaylistInfo {
            provider: ProviderKind::SoundCloud,
            id: "1".into(),
            title: "Т".into(),
            kind: AlbumKind::Playlist,
            track_count: 3,
            cover_url: None,
        };
        assert_eq!(album_caption(&album), "Плейлист · 3 трека");
    }

    #[test]
    fn main_list_prefers_all_tracks_then_top_then_nothing() {
        let mut p = page(ArtistRef::new("А", ProviderKind::Local, None));
        assert!(main_list(&p).is_none(), "пустой список играть нельзя");
        p.top = Part::Ready(vec![Track::default()]);
        assert!(matches!(main_list(&p), Some(ListKind::Top)));
        p.tracks = Part::Ready(vec![Track::default()]);
        assert!(matches!(main_list(&p), Some(ListKind::All)));
    }

    #[test]
    fn tab_indicator_easing_is_slow_at_both_ends() {
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(0.5), 0.5);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert!(ease_in_out(0.1) < 0.1);
        assert!(ease_in_out(0.9) > 0.9);
    }

    #[test]
    fn compact_header_reveals_as_the_large_header_leaves_the_viewport() {
        assert_eq!(compact_header_progress(80.0, 100.0, false), 0.0);
        assert_eq!(compact_header_progress(128.0, 100.0, false), 1.0);
        assert_eq!(compact_header_progress(108.0, 100.0, true), 0.0);
        assert_eq!(compact_header_progress(114.0, 100.0, true), 1.0);
    }
}
