//! Действия над треком из строки списка: очередь, плейлист, скачивание, удаление из коллекций и лайк.
//!
//! Строка (`widgets::track_row`) ничего не знает о приложении: нажатия она только записывает во временную память
//! egui (`request_menu`, `request_like`), а лайкнутые треки читает оттуда же (`is_liked`). Запрос лайка хранит ID строки,
//! чтобы на экране понравившихся можно было анимировать удаление именно нажатой строки. Выполняет всё приложение:
//! `McrateApp::sync_row_state` (лайки и состояние скачивания, раз за кадр перед экранами) и
//! `McrateApp::show_track_menu` (меню). Так одни и те же кнопки работают на всех экранах со списками.

use super::share::{has_link, track_share};
use crate::app::{McrateApp, View};
use crate::controller::{DownloadVisual, LikeKey};
use crate::icons::{self, Icon};
use crate::theme::{ShapeRole, TextRole, Theme, glass, with_alpha};
use crate::ui::anim::{OPEN_DURATION, open_spring};
use crate::ui::playlists::PlaylistDialog;
use crate::ui::ripple;
use crate::ui::thanos::{self, RemovalKind};
use egui::{
    Align2, Area, Color32, Context, FontId, Frame, Id, Key, Margin, Order, Pos2, Rect, Sense, Shadow, Shape, Stroke, StrokeKind, Ui, Vec2,
    vec2,
};
use mcrate_core::{ProviderKind, Track};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Ширина меню. Material 3 допускает 112-280 px; 260 вмещает самую длинную подпись одной строкой.
pub(super) const MENU_WIDTH: f32 = 260.0;
/// Высота пункта меню (Material 3: 48 px).
pub(super) const ITEM_HEIGHT: f32 = 48.0;
/// Вертикальный отступ внутри карточки меню (Material 3: 8 px сверху и снизу).
pub(super) const MENU_PADDING: i8 = 8;
/// Отступ значка пункта от левого края.
const ITEM_ICON_INSET: f32 = 16.0;
/// Размер значка в пункте меню.
const ITEM_ICON_SIZE: f32 = 20.0;
/// Расстояние от правого края значка до начала подписи.
const ITEM_ICON_LABEL_GAP: f32 = 12.0;
/// Зазор между кнопкой «три точки» и меню.
const ANCHOR_GAP: f32 = 4.0;
/// Прозрачность слоя наведения на пункте (Material 3: 8 % от 255); нажатие рисует `ripple`.
const HOVER_ALPHA: u8 = 20;
/// Заливка карточки меню в Liquid Glass: чуть просвечивает.
const GLASS_FILL_ALPHA: u8 = 235;
/// Тень карточки меню Material 3 (уровень 2): смещение вниз, размытие и плотность.
const SHADOW_OFFSET_Y: i8 = 2;
const SHADOW_BLUR: u8 = 10;
const SHADOW_ALPHA: u8 = 60;
/// Размер «капли», из которой вырастает меню (примерно кнопка «три точки»; у курсора выглядит как точка нажатия).
const REVEAL_START_SIZE: f32 = 36.0;
/// С какой доли раскрытия содержимое начинает проявляться и когда становится полностью видимым:
/// сначала растёт карточка, потом в ней появляются пункты.
const CONTENT_FADE_FROM: f32 = 0.2;
const CONTENT_FADE_TO: f32 = 0.7;
/// Первое время (секунды) после открытия, пока нажатия по пунктам не принимаются: пункты ещё проявляются,
/// а кнопка мыши, которой открыли меню, могла сработать по пункту под курсором.
const CLICKABLE_AFTER: f32 = 0.12;

/// От чего отсчитывать место меню (координаты окна).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum MenuAnchor {
    /// Кнопка «три точки»: меню встаёт под ней или над ней, см. `menu_position`.
    Button(Rect),
    /// Правый клик: меню открывается у курсора, см. `cursor_menu_position`.
    Cursor(Pos2),
}

/// Открытое меню: для какого трека и где его показывать.
pub(crate) struct OpenTrackMenu {
    track: Track,
    anchor: MenuAnchor,
    row_id: Id,
    /// Время egui (`InputState::time`) в момент открытия: от него идёт анимация раскрытия.
    opened_at: f64,
}

/// Что выбрали в меню.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MenuAction {
    AddToQueue,
    /// Открыть окно выбора плейлиста для этого трека.
    AddToPlaylist,
    Import,
    Share,
    CopyLink,
    /// Сохранить онлайн-трек в постоянную папку загрузок.
    Download,
    /// Убрать трек из понравившихся.
    RemoveFromLiked,
    /// Удалить аудиофайл из постоянной папки загрузок.
    DeleteDownload,
    /// Убрать трек из открытого плейлиста с этим номером.
    RemoveFromPlaylist(u64),
}

/// Во временной памяти egui лежит запрос на открытие меню, пока приложение его не заберёт.
fn request_id() -> Id {
    Id::unique("track_menu_request")
}

/// Где во временной памяти лежит множество лайкнутых треков для строк.
fn liked_id() -> Id {
    Id::unique("row_liked_keys")
}

/// Где во временной памяти egui лежат состояния анимации скачивания по ключам треков.
fn download_visuals_id() -> Id {
    Id::unique("row_download_visuals")
}

/// Где лежит запрос «поставить/снять лайк», пока приложение его не заберёт.
fn like_request_id() -> Id {
    Id::unique("row_like_request")
}

/// Стоит ли лайк на треке (по множеству, которое приложение выложило в этом кадре).
pub(crate) fn is_liked(ctx: &Context, track: &Track) -> bool {
    ctx.data(|d| d.get_temp::<Arc<HashSet<LikeKey>>>(liked_id())).is_some_and(|keys| keys.contains(&(track.provider, track.id.clone())))
}

/// Снимок состояния скачивания конкретного трека для его строки.
pub(crate) fn download_visual(ctx: &Context, track: &Track) -> Option<DownloadVisual> {
    let key = (track.provider, track.id.clone());
    ctx.data(|d| d.get_temp::<Arc<HashMap<LikeKey, DownloadVisual>>>(download_visuals_id()))?.get(&key).copied()
}

/// Строка просит поставить или снять лайк с `track`; `row_id` нужен для анимации удаления из понравившихся.
pub(crate) fn request_like(ctx: &Context, track: &Track, row_id: Id) {
    ctx.data_mut(|d| d.insert_temp(like_request_id(), (track.clone(), Some(row_id))));
}

/// Лайк из мини-плеера или экрана «Сейчас играет»: на экране понравившихся снятие лайка проходит
/// с тем же распадом строки, что и из самого списка. На остальных экранах лайк меняется сразу.
pub(crate) fn like_from_player(app: &mut McrateApp, ctx: &Context, track: &Track) {
    if app.view == View::CollectionLiked && app.ctl.is_liked(track) {
        ctx.data_mut(|d| d.insert_temp(like_request_id(), (track.clone(), None::<Id>)));
        ctx.request_repaint(); // запрос заберёт следующий кадр
    } else {
        app.ctl.toggle_like(track);
    }
}

/// Строка просит открыть меню для `track` в месте `anchor` (у кнопки или у курсора).
pub(crate) fn request_menu(ctx: &Context, track: &Track, anchor: MenuAnchor, row_id: Id) {
    ctx.data_mut(|d| d.insert_temp(request_id(), (track.clone(), anchor, row_id)));
}

impl MenuAnchor {
    /// Точка, из которой вырастает меню: центр кнопки или курсор.
    fn origin(self) -> Pos2 {
        match self {
            MenuAnchor::Button(button) => button.center(),
            MenuAnchor::Cursor(cursor) => cursor,
        }
    }
}

/// Видимая часть меню на шаге раскрытия `progress` (0 у «капли», 1 у полного размера; пружина может уйти за 1).
/// Капля размера `start_size` стоит в углу, ближайшем к `origin`, и растёт к полному размеру `full`.
/// Так же раскрываются и подсказки (`ui/tooltip.rs`).
pub(super) fn reveal_rect(full: Rect, origin: Pos2, start_size: Vec2, progress: f32) -> Rect {
    let size = start_size.min(full.size());
    let min_x = if origin.x > full.center().x { full.right() - size.x } else { full.left() };
    let min_y = if origin.y > full.center().y { full.bottom() - size.y } else { full.top() };
    let start = Rect::from_min_size(Pos2::new(min_x, min_y), size);
    let p = progress.max(0.0);
    Rect::from_min_max(start.min.lerp(full.min, p), start.max.lerp(full.max, p))
}

/// Скругление в ходе раскрытия: у капли почти круг, к концу обычное скругление меню. Не больше половины меньшей стороны.
pub(super) fn reveal_radius(rect: Rect, final_radius: f32, progress: f32) -> f32 {
    let start = REVEAL_START_SIZE / 2.0;
    let radius = start + (final_radius - start) * progress.clamp(0.0, 1.0);
    radius.min(rect.width().min(rect.height()) / 2.0)
}

/// Прозрачность содержимого на шаге раскрытия: плавно 0 -> 1 между `CONTENT_FADE_FROM` и `CONTENT_FADE_TO`.
pub(super) fn content_opacity(progress: f32) -> f32 {
    let x = ((progress - CONTENT_FADE_FROM) / (CONTENT_FADE_TO - CONTENT_FADE_FROM)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl McrateApp {
    /// Выполняет запрошенный лайк и выкладывает актуальное множество лайков для строк. Раз за кадр, до отрисовки экранов.
    pub(crate) fn sync_row_state(&mut self, ctx: &Context) {
        // Щелчок по названию или автору в строке списка или на экране «Сейчас играет» (`widgets/track_links.rs`).
        let link = crate::ui::widgets::take_link(ctx);
        if link.is_some() {
            self.close_home_search();
        }
        match link {
            Some(crate::ui::widgets::LinkRequest::Artist(artist)) => self.open_artist(artist),
            Some(crate::ui::widgets::LinkRequest::Album(album)) => self.open_album(album),
            None => {}
        }
        let request = ctx.data_mut(|d| {
            let request = d.get_temp::<(Track, Option<Id>)>(like_request_id());
            d.remove::<(Track, Option<Id>)>(like_request_id());
            request
        });
        if let Some((track, row_id)) = request {
            // Лайк снят вне списка (мини-плеер): строку ищем по треку среди видимых в прошлом кадре.
            let row_id = row_id.or_else(|| thanos::row_id_for_track(ctx, &track));
            // На экране понравившихся снятие лайка одновременно удаляет строку.
            // Запускаем тот же Thanos-эффект, что и в контекстном меню, и снимаем лайк
            // только после завершения анимации.
            let remove_from_liked = self.view == View::CollectionLiked && is_liked(ctx, &track);
            if remove_from_liked && let Some(row_id) = row_id {
                // Одновременно поддерживаем только один распад: иначе виртуализированный
                // список изменит геометрию под уже захваченным снимком.
                if !thanos::has_active_removal(ctx)
                    && !thanos::start(ctx, row_id, track.clone(), RemovalKind::Liked, self.frame_time, self.theme.settings.reduce_motion)
                {
                    self.ctl.remove_like(&track);
                }
            } else {
                // Не экран понравившихся либо трека нет среди видимых строк: лайк снимается сразу, без распада.
                self.ctl.toggle_like(&track);
            }
        }
        ctx.data_mut(|d| {
            d.insert_temp(liked_id(), self.ctl.liked_keys());
            d.insert_temp(download_visuals_id(), self.ctl.download_visuals());
        });
    }

    /// Открывает запрошенное меню, рисует его поверх интерфейса и выполняет выбранное действие.
    /// Вызывается один раз за кадр после отрисовки экранов.
    pub(crate) fn show_track_menu(&mut self, ctx: &Context, theme: &Theme) {
        let request = ctx.data_mut(|d| {
            let request = d.get_temp::<(Track, MenuAnchor, Id)>(request_id());
            d.remove::<(Track, MenuAnchor, Id)>(request_id());
            request
        });
        if let Some((track, anchor, row_id)) = request {
            let opened_at = ctx.input(|i| i.time);
            self.track_menu = Some(OpenTrackMenu { track, anchor, row_id, opened_at });
        }
        let Some(open) = &self.track_menu else { return };
        // Пока распадается одна строка, не запускаем второе удаление: это сохраняет стабильную геометрию виртуального списка.
        let removal = if self.search_menu.visible || thanos::has_active_removal(ctx) {
            None
        } else {
            match self.view {
                View::CollectionLiked => Some(RemovalKind::Liked),
                View::CollectionDownloaded => Some(RemovalKind::Downloaded),
                View::CollectionPlaylist => self.open_playlist.map(RemovalKind::Playlist),
                _ => None,
            }
        };
        let downloadable =
            open.track.provider != ProviderKind::Local && (self.search_menu.visible || self.view != View::CollectionDownloaded);
        let mut items = menu_items(downloadable, has_link(&open.track), removal);
        if matches!(open.track.provider, ProviderKind::Deezer | ProviderKind::Yandex | ProviderKind::Vk | ProviderKind::Spotify) {
            items.insert(2, (MenuAction::Import, Icon::Search, "Импорт трека"));
        }
        // В Liquid Glass рамка без заливки: под пунктами настоящее стекло.
        let glassy = theme.glass_active();
        let frame = if glassy { glass_frame(theme) } else { m3_frame(theme) };
        let pos = anchored_position(ctx.content_rect(), open.anchor, items.len(), &frame);
        let reveal = Reveal::new(ctx, open, theme, items.len(), pos);
        if reveal.animating {
            ctx.request_repaint();
        }
        // Раскладка пунктов идёт по полному размеру, а фон и обрезку по видимой части задаёт `reveal`.
        let layout = Frame::new().inner_margin(frame.inner_margin);
        let final_radius = if glassy { glass::MENU_RADIUS } else { f32::from(theme.shape_radius(ShapeRole::Medium)) };

        let area = Area::new(Id::unique("track_menu")).order(Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            let slot = ui.painter().add(Shape::Noop);
            let shown = layout.show(ui, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(reveal.rect));
                ui.set_opacity(reveal.content_opacity);
                ui.set_width(MENU_WIDTH);
                ui.spacing_mut().item_spacing.y = 0.0;
                items.iter().find_map(|&(action, icon, label)| menu_item(ui, theme, icon, label).then_some(action))
            });
            let radius = reveal_radius(reveal.rect, final_radius, reveal.progress);
            if glassy {
                glass::paint_floating(ui, theme, slot, reveal.rect, radius);
            } else {
                ui.painter().set(slot, m3_background(theme, reveal.rect, radius, reveal.content_opacity));
            }
            shown.inner
        });

        let outside_press =
            ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        // Пока меню раскрывается, выбор не принимаем (см. `CLICKABLE_AFTER`).
        let chosen = if reveal.elapsed < CLICKABLE_AFTER { None } else { area.inner };
        if let Some(action) = chosen
            && let Some(open) = &self.track_menu
        {
            let track = open.track.clone();
            let row_id = open.row_id;
            match action {
                MenuAction::AddToQueue => self.ctl.add_to_queue(track),
                MenuAction::AddToPlaylist => self.playlist_dialog = Some(PlaylistDialog::Pick(track)),
                MenuAction::Import => self.import_dialog = Some(crate::ui::import::ImportDialog::for_track(&track)),
                MenuAction::Download => self.ctl.download_track(track),
                MenuAction::Share => self.share = Some(track_share(&track, false)),
                MenuAction::CopyLink => self.share = Some(track_share(&track, true)),
                MenuAction::RemoveFromLiked => self.begin_track_removal(ctx, row_id, track, RemovalKind::Liked, theme),
                MenuAction::DeleteDownload => self.begin_track_removal(ctx, row_id, track, RemovalKind::Downloaded, theme),
                MenuAction::RemoveFromPlaylist(id) => self.begin_track_removal(ctx, row_id, track, RemovalKind::Playlist(id), theme),
            }
        }
        if chosen.is_some() || outside_press || escape {
            self.track_menu = None;
        }
    }

    /// Запускает общий распад; если снимок строки недоступен или включено уменьшение движения — удаляет сразу.
    fn begin_track_removal(&mut self, ctx: &Context, row_id: Id, track: Track, kind: RemovalKind, theme: &Theme) {
        if !thanos::start(ctx, row_id, track.clone(), kind, self.frame_time, theme.settings.reduce_motion) {
            self.finish_track_removal(track, kind);
        }
    }

    /// Применяет завершённое удаление к нужному хранилищу; анимация не управляет бизнес-логикой.
    fn finish_track_removal(&mut self, track: Track, kind: RemovalKind) {
        match kind {
            RemovalKind::Liked => {
                self.ctl.remove_like(&track);
            }
            RemovalKind::Downloaded => {
                if let Err(error) = self.ctl.remove_downloaded_track(&track) {
                    self.ctl.download_status = Some(format!("Не удалось удалить скачанный трек: {error}"));
                }
            }
            RemovalKind::Playlist(id) => {
                self.ctl.playlists.remove_track(id, track.provider, &track.id);
            }
        }
    }

    /// Забирает действия, у которых распад завершился, и передаёт их контроллеру.
    pub(crate) fn finish_thanos_removals(&mut self, ctx: &Context, now: f64) {
        for finished in thanos::take_finished(ctx, now) {
            self.finish_track_removal(finished.track, finished.kind);
        }
    }
}

/// Состояние раскрытия меню в этом кадре.
struct Reveal {
    /// Видимая часть меню (капля -> полный размер).
    rect: Rect,
    /// Шаг пружины: 0 в начале, чуть больше 1 в пике, 1 в конце.
    progress: f32,
    /// Прозрачность пунктов и тени.
    content_opacity: f32,
    /// Секунд с момента открытия.
    elapsed: f32,
    animating: bool,
}

impl Reveal {
    /// `pos` это левый верхний угол полного меню. При включённом «уменьшении движения» меню появляется сразу.
    fn new(ctx: &Context, open: &OpenTrackMenu, theme: &Theme, item_count: usize, pos: Pos2) -> Self {
        let full = Rect::from_min_size(pos, vec2(MENU_WIDTH, item_count as f32 * ITEM_HEIGHT + 2.0 * f32::from(MENU_PADDING)));
        let elapsed = (ctx.input(|i| i.time) - open.opened_at).max(0.0) as f32;
        if theme.settings.reduce_motion || elapsed >= OPEN_DURATION {
            return Self { rect: full, progress: 1.0, content_opacity: 1.0, elapsed, animating: false };
        }
        let progress = open_spring(elapsed);
        Self {
            rect: reveal_rect(full, open.anchor.origin(), Vec2::splat(REVEAL_START_SIZE), progress),
            progress,
            content_opacity: content_opacity(progress),
            elapsed,
            animating: true,
        }
    }
}

/// Фон и тень карточки Material 3 для видимой части меню. Тень проявляется вместе с пунктами.
fn m3_background(theme: &Theme, rect: Rect, radius: f32, opacity: f32) -> Shape {
    let shadow = Shadow {
        offset: [0, SHADOW_OFFSET_Y],
        blur: SHADOW_BLUR,
        spread: 0,
        color: Color32::from_black_alpha((f32::from(SHADOW_ALPHA) * opacity) as u8),
    };
    let corner = egui::CornerRadius::same(radius.round() as u8);
    Shape::Vec(vec![
        shadow.as_shape(rect, corner).into(),
        egui::epaint::RectShape::filled(rect, corner, theme.palette.surface_container).into(),
    ])
}

/// Пункты меню в порядке показа. Удаление зависит от коллекции, в которой показан трек.
fn menu_items(downloadable: bool, linkable: bool, removal: Option<RemovalKind>) -> Vec<(MenuAction, Icon, &'static str)> {
    let mut items =
        vec![(MenuAction::AddToQueue, Icon::Queue, "Добавить в очередь"), (MenuAction::AddToPlaylist, Icon::Plus, "Добавить в плейлист")];
    if downloadable {
        items.push((MenuAction::Download, Icon::Download, "Скачать трек"));
    }
    if linkable {
        items.push((MenuAction::Share, Icon::Share, "Поделиться"));
        items.push((MenuAction::CopyLink, Icon::Link, "Скопировать ссылку"));
    }
    match removal {
        Some(RemovalKind::Liked) => items.push((MenuAction::RemoveFromLiked, Icon::Trash, "Убрать из понравившихся")),
        Some(RemovalKind::Downloaded) => items.push((MenuAction::DeleteDownload, Icon::Trash, "Удалить скачанный трек")),
        Some(RemovalKind::Playlist(id)) => items.push((MenuAction::RemoveFromPlaylist(id), Icon::Trash, "Убрать из плейлиста")),
        None => {}
    }
    items
}

/// Позиция левого верхнего угла меню для любого якоря. `frame`: карточка меню, её отступы и обводка входят в размер.
fn anchored_position(window: Rect, anchor: MenuAnchor, item_count: usize, frame: &Frame) -> Pos2 {
    match anchor {
        MenuAnchor::Button(button) => menu_position(window, button, item_count),
        MenuAnchor::Cursor(cursor) => {
            let items = vec2(MENU_WIDTH, item_count as f32 * ITEM_HEIGHT);
            cursor_menu_position(window, cursor, items + frame.total_margin().sum())
        }
    }
}

/// Меню размером `size` у курсора: вправо и вниз от него; где не помещается, раскрывается в другую сторону
/// (влево или вверх). Если не помещается ни так, ни так, прижимается к краю окна.
fn cursor_menu_position(window: Rect, cursor: Pos2, size: Vec2) -> Pos2 {
    // Одна ось: `min` и `max` это границы окна, `length` это размер меню вдоль оси.
    let axis = |at: f32, length: f32, min: f32, max: f32| {
        let start = if at + length <= max { at } else { at - length };
        start.clamp(min, (max - length).max(min))
    };
    Pos2::new(axis(cursor.x, size.x, window.left(), window.right()), axis(cursor.y, size.y, window.top(), window.bottom()))
}

/// Где поставить меню у кнопки: правым краем к правому краю кнопки, под ней; если снизу не хватает места — над ней;
/// по горизонтали не выходит за окно.
fn menu_position(window: Rect, anchor: Rect, item_count: usize) -> Pos2 {
    let height = item_count as f32 * ITEM_HEIGHT + 2.0 * f32::from(MENU_PADDING);
    let below = anchor.bottom() + ANCHOR_GAP;
    let y = if below + height <= window.bottom() { below } else { (anchor.top() - ANCHOR_GAP - height).max(window.top()) };
    let x = (anchor.right() - MENU_WIDTH).clamp(window.left(), (window.right() - MENU_WIDTH).max(window.left()));
    Pos2::new(x, y)
}

/// Карточка меню Material 3: тональная поверхность, небольшое скругление и тень.
pub(super) fn m3_frame(theme: &Theme) -> Frame {
    Frame::new()
        .fill(theme.palette.surface_container)
        .corner_radius(theme.shape_radius(ShapeRole::Medium))
        .inner_margin(Margin::symmetric(0, MENU_PADDING))
        .shadow(Shadow { offset: [0, SHADOW_OFFSET_Y], blur: SHADOW_BLUR, spread: 0, color: Color32::from_black_alpha(SHADOW_ALPHA) })
}

/// Карточка меню Liquid Glass без обводки. Меню строки кладёт под неё стекло и убирает заливку;
/// меню трея живёт в отдельном окне без фона стекла, поэтому оставляет её.
pub(super) fn glass_frame(theme: &Theme) -> Frame {
    let p = &theme.palette;
    Frame::new()
        .fill(with_alpha(p.surface_container, GLASS_FILL_ALPHA))
        .corner_radius(glass::MENU_RADIUS as u8)
        .inner_margin(Margin::symmetric(0, MENU_PADDING))
}

/// Размеры пункта меню: у меню трека и у меню трея они разные.
#[derive(Clone, Copy)]
pub(super) struct ItemSize {
    pub width: f32,
    pub height: f32,
    /// Размер значка.
    pub icon: f32,
    /// Отступ значка от левого края.
    pub inset: f32,
    /// Размер подписи; `None`: крупный основной текст темы (`TextRole::BodyLarge`).
    pub text: Option<f32>,
}

impl ItemSize {
    /// Размеры пункта в меню трека (Material 3).
    pub(super) const TRACK: Self =
        Self { width: MENU_WIDTH, height: ITEM_HEIGHT, icon: ITEM_ICON_SIZE, inset: ITEM_ICON_INSET, text: None };
}

/// Один пункт меню трека: слой наведения/нажатия, значок и подпись. Возвращает true, если по нему кликнули.
pub(super) fn menu_item(ui: &mut Ui, theme: &Theme, icon: Icon, label: &str) -> bool {
    menu_item_sized(ui, theme, icon, label, ItemSize::TRACK)
}

/// Пункт меню заданного размера (`menu_item` это он же с размерами меню трека).
pub(super) fn menu_item_sized(ui: &mut Ui, theme: &Theme, icon: Icon, label: &str, size: ItemSize) -> bool {
    let p = &theme.palette;
    let (rect, resp) = ui.allocate_exact_size(vec2(size.width, size.height), Sense::click());
    // Liquid Glass: подсветка отступает от краёв меню и скруглена концентрично ему.
    let (plate, corner, hover) = if theme.glass_active() {
        let inset = f32::from(MENU_PADDING);
        (rect.shrink2(vec2(inset, 0.0)), glass::MENU_RADIUS - inset, theme.hover_lift(1.0))
    } else {
        (rect, 0.0, with_alpha(p.on_surface, HOVER_ALPHA))
    };
    if resp.hovered() && !resp.is_pointer_button_down_on() {
        if theme.glass_active() {
            ui.painter().add(ripple::hover_light(ui.ctx(), theme, plate, corner, 1.0));
        } else {
            ui.painter().rect_filled(plate, corner, hover);
        }
    }
    if resp.has_focus() && theme.glass_active() {
        ui.painter().rect_stroke(plate, corner, Stroke::new(1.5, p.primary), StrokeKind::Inside);
    }
    ripple::state_layer(ui, theme, ui.painter(), &resp, plate, corner);
    let icon_center = Pos2::new(rect.left() + size.inset + size.icon / 2.0, rect.center().y);
    icons::paint(theme, ui.painter(), icon, icon_center, size.icon, p.on_surface_variant);
    ui.painter().text(
        Pos2::new(rect.left() + size.inset + size.icon + ITEM_ICON_LABEL_GAP, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(size.text.unwrap_or_else(|| theme.text_size(TextRole::BodyLarge))),
        p.on_surface,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1000.0, 700.0));

    fn anchor(x: f32, y: f32) -> Rect {
        Rect::from_min_size(Pos2::new(x, y), vec2(36.0, 36.0))
    }

    #[test]
    fn menu_opens_below_button_right_aligned() {
        let a = anchor(900.0, 100.0);
        let pos = menu_position(WINDOW, a, 2);
        assert_eq!(pos.y, a.bottom() + ANCHOR_GAP);
        assert_eq!(pos.x + MENU_WIDTH, a.right());
    }

    #[test]
    fn menu_flips_above_when_no_room_below() {
        let a = anchor(900.0, 660.0);
        let pos = menu_position(WINDOW, a, 2);
        let height = 2.0 * ITEM_HEIGHT + 2.0 * f32::from(MENU_PADDING);
        assert_eq!(pos.y, a.top() - ANCHOR_GAP - height);
        assert!(pos.y + height <= a.top());
    }

    #[test]
    fn menu_stays_inside_window_horizontally() {
        let left = menu_position(WINDOW, anchor(10.0, 100.0), 2);
        assert_eq!(left.x, 0.0, "слишком близко к левому краю: прижимается к нему");
        let right = menu_position(WINDOW, anchor(990.0, 100.0), 2);
        assert!(right.x + MENU_WIDTH <= WINDOW.right());
    }

    #[test]
    fn cursor_menu_opens_right_and_down_from_cursor() {
        let cursor = Pos2::new(100.0, 100.0);
        assert_eq!(cursor_menu_position(WINDOW, cursor, vec2(260.0, 160.0)), cursor);
    }

    #[test]
    fn cursor_menu_flips_near_bottom_right_corner() {
        let pos = cursor_menu_position(WINDOW, Pos2::new(990.0, 690.0), vec2(260.0, 160.0));
        assert_eq!(pos, Pos2::new(730.0, 530.0));
    }

    #[test]
    fn cursor_menu_is_clamped_when_neither_side_fits() {
        let window = Rect::from_min_max(Pos2::ZERO, Pos2::new(300.0, 200.0));
        let pos = cursor_menu_position(window, Pos2::new(150.0, 100.0), vec2(260.0, 160.0));
        assert_eq!(pos, Pos2::ZERO);
        // Окно меньше меню: виден хотя бы левый верхний угол.
        let tiny = cursor_menu_position(window, Pos2::new(150.0, 100.0), vec2(400.0, 300.0));
        assert_eq!(tiny, Pos2::ZERO);
    }

    #[test]
    fn cursor_menu_size_includes_frame() {
        let frame = Frame::new().inner_margin(Margin::symmetric(0, MENU_PADDING)).stroke(Stroke::new(1.0, Color32::WHITE));
        let anchor = MenuAnchor::Cursor(Pos2::new(1000.0, 700.0));
        let pos = anchored_position(WINDOW, anchor, 2, &frame);
        assert_eq!(pos, Pos2::new(1000.0 - MENU_WIDTH - 2.0, 700.0 - 2.0 * ITEM_HEIGHT - 18.0));
    }

    #[test]
    fn reveal_starts_as_a_drop_in_the_corner_nearest_the_origin() {
        let full = Rect::from_min_size(Pos2::new(100.0, 100.0), vec2(260.0, 160.0));
        let drop = reveal_rect(full, Pos2::new(100.0, 100.0), Vec2::splat(REVEAL_START_SIZE), 0.0);
        assert_eq!(drop, Rect::from_min_size(full.min, Vec2::splat(REVEAL_START_SIZE)));
        let flipped = reveal_rect(full, Pos2::new(360.0, 260.0), Vec2::splat(REVEAL_START_SIZE), 0.0);
        assert_eq!(flipped.max, full.max, "курсор у правого нижнего угла: капля стоит в нём");
        assert_eq!(reveal_rect(full, Pos2::new(100.0, 100.0), Vec2::splat(REVEAL_START_SIZE), 1.0), full);
    }

    #[test]
    fn reveal_radius_goes_from_round_to_menu_radius() {
        let full = Rect::from_min_size(Pos2::ZERO, vec2(260.0, 160.0));
        assert_eq!(reveal_radius(Rect::from_min_size(Pos2::ZERO, Vec2::splat(REVEAL_START_SIZE)), 12.0, 0.0), REVEAL_START_SIZE / 2.0);
        assert_eq!(reveal_radius(full, 12.0, 1.0), 12.0);
        assert_eq!(content_opacity(0.0), 0.0);
        assert_eq!(content_opacity(1.0), 1.0);
    }

    #[test]
    fn menu_removal_matches_the_current_collection() {
        let local: Vec<MenuAction> = menu_items(false, false, None).iter().map(|item| item.0).collect();
        assert_eq!(local, [MenuAction::AddToQueue, MenuAction::AddToPlaylist], "локальный трек не скачивается повторно");
        let online: Vec<MenuAction> = menu_items(true, false, None).iter().map(|item| item.0).collect();
        assert_eq!(online, [MenuAction::AddToQueue, MenuAction::AddToPlaylist, MenuAction::Download]);
        let liked: Vec<MenuAction> = menu_items(true, false, Some(RemovalKind::Liked)).iter().map(|item| item.0).collect();
        assert_eq!(liked, [MenuAction::AddToQueue, MenuAction::AddToPlaylist, MenuAction::Download, MenuAction::RemoveFromLiked]);
        let downloaded: Vec<MenuAction> = menu_items(false, false, Some(RemovalKind::Downloaded)).iter().map(|item| item.0).collect();
        assert_eq!(downloaded, [MenuAction::AddToQueue, MenuAction::AddToPlaylist, MenuAction::DeleteDownload]);
        let playlist: Vec<MenuAction> = menu_items(true, false, Some(RemovalKind::Playlist(7))).iter().map(|item| item.0).collect();
        assert_eq!(playlist, [MenuAction::AddToQueue, MenuAction::AddToPlaylist, MenuAction::Download, MenuAction::RemoveFromPlaylist(7)]);
    }
}
