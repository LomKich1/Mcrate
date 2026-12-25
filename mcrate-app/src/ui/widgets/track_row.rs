//! Строка списка треков.
//!
//! Подсветка строки под курсором неподвижна и у каждой строки своя: обложка затемняется, поверх неё показывается
//! кнопка воспроизведения; когда курсор уходит, всё так же плавно гаснет. При скачивании на обложке появляется
//! отдельный анимированный значок. Плашки под строкой нет ни в Material 3, ни в
//! Liquid Glass (по просьбе владельца): при наведении выделяется только обложка.
//! Те же слои включаются при нажатии (касание на Android: наведения там нет) и при фокусе с клавиатуры.

use super::buttons::{IconButton, icon_button, like_button};
use super::cover::track_cover;
use super::download_icon::paint_download_overlay;
use super::press::press_rect;
use super::press_content::{PressShift, press_content};
use super::segment::{SEGMENT_INNER_RADIUS, SegmentPos, plate_shape, pressed_plate, pressed_radius, segment_radius, track_plate};
use super::track_columns::{ColumnSpec, ExtraColumns, LIKE_SIZE, MORE_INSET_RIGHT, MORE_SIZE, RowCells, RowMetrics, paint_cells};
use super::track_links::{ArtistLinks, LinkRequest, TitleLink, artist_links, request_link, title_link};
use crate::controller::DownloadVisual;
use crate::icons::{self, Icon};
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};
use crate::ui::format::{artists_text, fmt_time};
use crate::ui::like_reveal;
use crate::ui::ripple::{self, LayerArea};
use crate::ui::thanos;
use crate::ui::track_menu::{MenuAnchor, download_visual, is_liked, request_like, request_menu};
use egui::{Align2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Response, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use mcrate_core::Track;

/// За сколько секунд подсветка строки появляется и гаснет.
const HOVER_FADE_SECS: f32 = 0.16;
/// Плотность чёрной подложки на обложке (0..255): под значком эквалайзера играющего трека и под кнопкой воспроизведения.
pub(crate) const COVER_SCRIM_ALPHA: u8 = 150;
/// Размер кнопки воспроизведения на обложке, доля стороны обложки.
const COVER_PLAY_RATIO: f32 = 0.5;
/// Правый край номера строки от левого края строки (номер прижат вправо, к обложке).
const ROW_INDEX_RIGHT: f32 = 26.0;

/// Что нужно для отрисовки строки, кроме геометрии.
#[derive(Clone, Copy)]
struct RowState {
    is_current: bool,
    is_playing: bool,
    /// Насколько строка «включена» (0..1), см. `row_hover`.
    hover: f32,
    /// Время кадра для анимации эквалайзера.
    time: f64,
    /// Скачивание этого трека; значок рисуется поверх его обложки.
    download: Option<DownloadVisual>,
}

/// Что сейчас играет относительно строки: от этого зависят подсветка, эквалайзер и кнопка на обложке.
#[derive(Clone, Copy)]
pub(crate) struct RowPlayback {
    /// Строка это текущий трек.
    pub is_current: bool,
    /// Текущий трек сейчас звучит (не пауза).
    pub is_playing: bool,
    /// Время кадра для анимации эквалайзера.
    pub time: f64,
}

/// Строка списка треков. В Material 3 двухстрочный элемент занимает 72 px;
/// Liquid Glass сохраняет исходные 56 px для совместимости с прежней геометрией.
/// Индекс выводится отдельной колонкой: он нужен для порядка в библиотеке и списка «Мои треки».
pub(crate) fn track_row(ui: &mut Ui, theme: &Theme, index: usize, track: &Track, playback: RowPlayback, pos: SegmentPos) -> Response {
    track_row_with_provider_badge(ui, theme, index, track, playback, pos, false)
}

/// Дополнительные колонки строки (`ColumnSpec`: что показывать, `RowCells`: текст этой строки).
pub(crate) type RowColumns<'a> = (ColumnSpec, &'a RowCells);

/// Строка с колонками «Альбом» и «Дата добавления». Над списком таких строк стоит `track_columns_header` с теми же `ColumnSpec`.
pub(crate) fn track_row_with_columns(
    ui: &mut Ui,
    theme: &Theme,
    index: usize,
    track: &Track,
    playback: RowPlayback,
    (pos, show_provider_badge, columns): (SegmentPos, bool, RowColumns),
) -> Response {
    track_row_full(ui, theme, index, track, playback, (pos, show_provider_badge, Some(columns)))
}

/// Строка для «Скачанных» и поиска: на обложке дополнительно показывает короткую метку источника.
/// Если трек только что лайкнули и открыт список «Понравившихся», строка разворачивается (`like_reveal`).
pub(crate) fn track_row_with_provider_badge(
    ui: &mut Ui,
    theme: &Theme,
    index: usize,
    track: &Track,
    playback: RowPlayback,
    pos: SegmentPos,
    show_provider_badge: bool,
) -> Response {
    track_row_full(ui, theme, index, track, playback, (pos, show_provider_badge, None))
}

/// Общая часть всех входов: решает, показывать строку целиком или разворачивать (`like_reveal`).
fn track_row_full(
    ui: &mut Ui,
    theme: &Theme,
    index: usize,
    track: &Track,
    playback: RowPlayback,
    (pos, show_provider_badge, columns): (SegmentPos, bool, Option<RowColumns>),
) -> Response {
    let now = ui.input(|input| input.time);
    match like_reveal::row_progress(ui.ctx(), track, (pos.index, pos.count), now) {
        Some(progress) => reveal_row(ui, theme.list_item_height(2), progress, |ui| {
            track_row_body(ui, theme, index, track, playback, (pos, show_provider_badge, columns))
        }),
        None => track_row_body(ui, theme, index, track, playback, (pos, show_provider_badge, columns)),
    }
}

/// Рисует строку в полную высоту, но показывает её через окно, которое растёт от 0 до высоты строки, пока она
/// проявляется (`progress` 0..1). Содержимое не сжимается, а «открывается», поэтому текст не прыгает.
/// Зазор до следующей строки растёт вместе с окном, иначе он появился бы сразу целиком.
fn reveal_row(ui: &mut Ui, full_height: f32, progress: f32, draw: impl FnOnce(&mut Ui) -> Response) -> Response {
    let width = ui.available_width();
    let spacing = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = spacing * progress;
    let (window, _) = ui.allocate_exact_size(vec2(width, full_height * progress), Sense::hover());
    ui.spacing_mut().item_spacing.y = spacing;
    // `new_child` не резервирует место в родителе: оно уже выделено окном выше.
    let full = Rect::from_min_size(window.min, vec2(width, full_height));
    let mut child = ui.new_child(UiBuilder::new().id_salt("like_reveal_row").max_rect(full));
    child.set_clip_rect(window.intersect(ui.clip_rect()));
    child.set_opacity(progress);
    draw(&mut child)
}

/// Сама строка (геометрия, слои, нажатия). Обёртка выше решает, показывать ли её целиком или разворачивать.
fn track_row_body(
    ui: &mut Ui,
    theme: &Theme,
    index: usize,
    track: &Track,
    playback: RowPlayback,
    (pos, show_provider_badge, columns): (SegmentPos, bool, Option<RowColumns>),
) -> Response {
    let RowPlayback { is_current, is_playing, time } = playback;
    let row_height = theme.list_item_height(2);
    let row_width = ui.available_width();
    // Размеры зависят только от ширины строки и темы; их же берёт заголовок колонок (`track_columns`).
    let metrics = RowMetrics::new(row_width, theme.glass_active());
    let row_id = ui.scope_id().with(("thanos_track_row", index, track.provider, &track.id));
    let now = ui.input(|input| input.time);
    if let Some(progress) = thanos::row_progress(ui.ctx(), row_id, now) {
        let spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = spacing * (1.0 - progress);
        let (_, response) = ui.allocate_exact_size(vec2(row_width, row_height * (1.0 - progress)), Sense::hover());
        ui.spacing_mut().item_spacing.y = spacing;
        return response;
    }
    let (rect, resp) = ui.allocate_exact_size(vec2(row_width, row_height), Sense::click());
    // ПКМ по строке открывает то же меню, что и кнопка «три точки», но у курсора.
    if resp.secondary_clicked() {
        // `pointer.interact_pos`, а не `Response`: меню живёт в координатах окна, а слой строки может быть смещён.
        // Если позиции указателя нет, ставим меню по левому верхнему углу строки.
        let cursor = ui.input(|i| i.pointer.interact_pos()).unwrap_or(rect.min);
        request_menu(ui.ctx(), track, MenuAnchor::Cursor(cursor), row_id);
    }
    if !ui.is_rect_visible(rect) {
        return resp; // не в кадре: ничего не считаем и не рисуем
    }
    let id = ui.scope_id().with(("track_row", &track.id));
    // Продавливание: при нажатии сжимается вся строка, как стрелка полки: плашка M3 и слой нажатия по `body`, а
    // содержимое (номер, обложка, текст, длительность, кнопки) уменьшается вместе с ней
    // (`PressShift`, `widgets/press_content.rs`). Вид нажатия один для всего приложения (`widgets/press.rs`).
    let body = press_rect(ui, id, &resp, rect);
    let shift = PressShift::new(rect, body);
    // Плашка строки (только Material 3, сегментированный список): рисуется первой, чтобы лежать под волной
    // нажатия и содержимым, и по сжатому `body`.
    let segment_area = (!theme.glass_active()).then(|| {
        let mut radius = segment_radius(theme, pos);
        // Соседу удаляемой строки углы растут, соседу появляющейся (`like_reveal`) уменьшаются.
        let changing = thanos::segment_corner_progress(ui.ctx(), row_id, pos.index, now)
            .or_else(|| like_reveal::neighbor_corner_progress(ui.ctx(), pos.index, now));
        if let Some((reveal_top, reveal_bottom, progress)) = changing {
            let inner = f32::from(SEGMENT_INNER_RADIUS);
            let outer = f32::from(theme.shape_radius(ShapeRole::ExtraLarge));
            let animated = (inner + (outer - inner) * progress).round().clamp(0.0, 255.0) as u8;
            if reveal_top {
                radius.nw = animated;
                radius.ne = animated;
            }
            if reveal_bottom {
                radius.sw = animated;
                radius.se = animated;
            }
        }
        let rest = radius;
        let radius = pressed_radius(theme, rest, (rect, body));
        let plate = if theme.classic_press() { track_plate(ui, body) } else { pressed_plate(track_plate(ui, rect), (rect, body)) };
        ui.painter().add(plate_shape(theme, plate, rest, (rect, body), theme.palette.surface_container_high));
        // Волна и крапинки повторяют эту же плашку со всеми четырьмя углами.
        LayerArea { rect: plate, corner: radius }
    });
    let hover = row_hover(ui, theme, id.with(index), &resp);
    let ripple_slot = ripple::reserve_slot(ui);

    let (cover_left, cover_size) = (metrics.cover_left(), metrics.cover_size);
    if metrics.show_index {
        press_content(ui, shift, |ui| paint_row_index(ui, theme, rect, index));
    }
    let cover = Rect::from_min_size(pos2(rect.left() + cover_left, rect.center().y - cover_size * 0.5), Vec2::splat(cover_size));
    let download = download_visual(ui.ctx(), track);
    let state = RowState { is_current, is_playing, hover, time, download };
    press_content(ui, shift, |ui| paint_row_cover(ui, theme, cover, track, show_provider_badge, &state));
    let spec = columns.map_or_else(ColumnSpec::default, |(spec, _)| spec);
    let extra = ExtraColumns::new(rect, &metrics, spec);
    if let Some((_, cells)) = columns {
        press_content(ui, shift, |ui| paint_cells(ui, theme, rect, &extra, cells));
    }
    paint_row_text(ui, theme, rect, cover.right(), track, (&metrics, extra.title_right, is_current, shift, row_id));
    paint_row_buttons(ui, theme, rect, track, (metrics.show_like, shift), (row_id, hover));

    let area = segment_area.unwrap_or_else(|| LayerArea { rect: body, corner: theme.shape_radius(ShapeRole::Large).into() });
    ripple::press_sparkles(ui, theme, ripple_slot, &resp, area);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let accessible_label = format!("{} — {}", track.title, artists_text(track));
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is_current, accessible_label.clone()));
    thanos::record_row(ui.ctx(), row_id, rect.intersect(ui.clip_rect()), (pos.index, pos.count), track);
    resp
}

/// Номер строки в левой колонке.
fn paint_row_index(ui: &Ui, theme: &Theme, rect: Rect, index: usize) {
    ui.painter().text(
        pos2(rect.left() + ROW_INDEX_RIGHT, rect.center().y),
        Align2::RIGHT_CENTER,
        format!("{}", index + 1),
        FontId::proportional(theme.text_size(TextRole::BodySmall)),
        theme.palette.on_surface_variant,
    );
}

/// Обложка и слои поверх неё: у текущего трека затемнение с эквалайзером (при наведении он сменяется кнопкой
/// воспроизведения), у остальных затемнение и кнопка только при наведении.
fn paint_row_cover(ui: &mut Ui, theme: &Theme, cover: Rect, track: &Track, show_provider_badge: bool, state: &RowState) {
    let RowState { is_current, is_playing, hover, time, download } = *state;
    let cover_radius = if theme.glass_active() { 12.0 } else { theme.shape_radius(ShapeRole::Medium) as f32 };
    track_cover(ui, theme, cover, track, cover_radius);
    if let Some(download) = download {
        paint_download_overlay(ui, theme, cover, cover_radius, download);
        return;
    }
    let painter = ui.painter();
    if is_current {
        painter.rect_filled(cover, crate::theme::radius::MEDIUM, Color32::from_black_alpha(COVER_SCRIM_ALPHA));
        // При наведении эквалайзер плавно сменяется кнопкой воспроизведения (клик по строке запускает трек заново).
        let bars = with_alpha(Color32::WHITE, (255.0 * (1.0 - hover)).round() as u8);
        icons::paint_equalizer(painter, cover.center(), 18.0, bars, time, is_playing);
        if is_playing {
            // Следующий кадр сразу: иначе без движения мыши эквалайзер шёл бы с частотой опроса движка (10 к/с).
            ui.ctx().request_repaint();
        }
        paint_play_icon(ui, theme, cover, hover);
    } else {
        paint_cover_play(ui, theme, cover, cover_radius, hover);
    }
    if show_provider_badge {
        paint_provider_badge(ui, cover, track);
    }
}

/// Короткий код источника трека. Остальные коды добавляются вместе с провайдерами:
/// Yandex -> "YM", VK -> "VK", Spotify -> "SP".
fn provider_badge(provider: mcrate_core::ProviderKind) -> Option<&'static str> {
    match provider {
        mcrate_core::ProviderKind::SoundCloud => Some("SC"),
        mcrate_core::ProviderKind::Yandex => None, // TODO: Some("YM") после подключения Yandex Music.
        mcrate_core::ProviderKind::Vk => None,     // TODO: Some("VK") после подключения VK Music.
        mcrate_core::ProviderKind::Spotify => None, // TODO: Some("SP") после подключения Spotify.
        mcrate_core::ProviderKind::YoutubeMusic => Some("YT"),
        mcrate_core::ProviderKind::Local => Some("ПК"),
    }
}

/// Тёмная плашка с кодом сервиса в правом нижнем углу обложки (как на макете скачанного трека).
fn paint_provider_badge(ui: &Ui, cover: Rect, track: &Track) {
    let Some(label) = provider_badge(track.provider) else { return };
    let width = (cover.width() * 0.42).clamp(14.0, 21.0);
    let height = (cover.height() * 0.26).clamp(10.0, 13.0);
    let badge = Rect::from_min_size(pos2(cover.right() - width, cover.bottom() - height), vec2(width, height));
    ui.painter().rect_filled(badge, crate::theme::radius::EXTRA_SMALL, Color32::from_black_alpha(205));
    ui.painter().text(badge.center(), Align2::CENTER_CENTER, label, FontId::proportional(height * 0.78), Color32::WHITE);
}

/// Название, исполнитель и длительность. `cover_right`: правый край обложки, от него идёт текст.
/// В `flags`: `is_current`: название цветом акцента;
/// `metrics`: размеры строки, `title_right`: правая граница названия (до колонок «Альбом» и «Дата»); `shift`: сдвиг содержимого при нажатии;
/// `row_id`: номер строки, от него берутся номера областей нажатия на название и авторов.
/// Название с исполнителем сжимается вокруг своего левого края, длительность вокруг правого: каждое остаётся на месте.
fn paint_row_text(
    ui: &mut Ui,
    theme: &Theme,
    rect: Rect,
    cover_right: f32,
    track: &Track,
    (metrics, title_right, is_current, shift, row_id): (&RowMetrics, f32, bool, PressShift, Id),
) {
    let text_left = cover_right + metrics.text_gap();
    let dur_x = metrics.duration_x(rect.right());
    let clip = Rect::from_min_max(pos2(text_left, rect.top()), pos2(title_right.max(text_left), rect.bottom()));
    press_content(ui, shift, |ui| paint_row_title(ui, theme, (rect, clip), track, (is_current, row_id)));
    press_content(ui, shift, |ui| paint_row_duration(ui, theme, pos2(dur_x, rect.center().y), track));
}

/// Название и исполнитель в области `clip`; левый край текста совпадает с левым краем `clip`.
/// Название не кликабельно, а каждое имя автора ведёт на его экран: щелчок по имени только записывает
/// переход (`request_link`) и не запускает трек, потому что области имён лежат выше области строки.
fn paint_row_title(ui: &Ui, theme: &Theme, (rect, clip): (Rect, Rect), track: &Track, (is_current, row_id): (bool, Id)) {
    let p = &theme.palette;
    let text_left = clip.left();
    let title_color = if is_current { p.primary } else { p.on_surface };
    let title_offset = if theme.glass_active() { 9.0 } else { 11.0 };
    let caption_offset = if theme.glass_active() { 10.0 } else { 12.0 };
    let supporting_role = if theme.glass_active() { TextRole::BodySmall } else { TextRole::BodyMedium };

    let title_font = FontId::proportional(theme.text_size(TextRole::TitleMedium));
    let title = ui.painter().layout_no_wrap(track.title.clone(), title_font, title_color);
    let title_pos = pos2(text_left, rect.center().y - title_offset - title.size().y * 0.5);
    // Название в строке списка не кликабельно (`linked = false`): нажатие по строке только запускает трек.
    let spec = TitleLink { id: row_id.with("title_link"), pos: title_pos, color: title_color, clip };
    title_link(ui, spec, title, false);

    let font = FontId::proportional(theme.text_size(supporting_role));
    if track.artists.is_empty() {
        let clipped = ui.painter().with_clip_rect(clip);
        clipped.text(
            pos2(text_left, rect.center().y + caption_offset),
            Align2::LEFT_CENTER,
            artists_text(track),
            font,
            p.on_surface_variant,
        );
        return;
    }
    // Верхний край строки авторов: текст стоит по центру линии `center + caption_offset`.
    let line_h = ui.painter().layout_no_wrap("Ag".to_owned(), font.clone(), p.on_surface_variant).size().y;
    let spec = ArtistLinks {
        id: row_id.with("artist_links"),
        pos: pos2(text_left, rect.center().y + caption_offset - line_h * 0.5),
        max_w: clip.width(),
        font,
        color: p.on_surface_variant,
    };
    if let Some(artist) = artist_links(ui, spec, track) {
        request_link(ui.ctx(), LinkRequest::Artist(artist));
    }
}

/// Длительность трека; `at`: правый край её текста по середине строки.
fn paint_row_duration(ui: &Ui, theme: &Theme, at: Pos2, track: &Track) {
    let time_size = theme.text_size(TextRole::BodySmall);
    ui.painter().text(
        at,
        Align2::RIGHT_CENTER,
        fmt_time(track.duration_secs as u64),
        FontId::proportional(time_size),
        theme.palette.on_surface_variant,
    );
}

/// Кнопки у правого края строки: «три точки» (меню трека) и левее неё сердечко «Нравится» (`show_like`).
/// Нажатия только просят приложение что-то сделать (`track_menu::request_menu`, `request_like`),
/// само действие выполняется там. `shift`: сдвиг содержимого при нажатии на строку, кнопки едут к центру строки вместе с остальным.
/// Меню и пустое сердце видны, пока строка под курсором (`hover`: 0..1) или одна из кнопок в фокусе клавиатуры;
/// залитое сердце видно всегда. Места под кнопки заняты постоянно: раскладка не прыгает.
fn paint_row_buttons(
    ui: &mut Ui,
    theme: &Theme,
    rect: Rect,
    track: &Track,
    (show_like, shift): (bool, PressShift),
    (row_id, hover): (Id, f32),
) {
    let focus_id = row_id.with("button_focus");
    let focused = ui.ctx().data_mut(|data| data.get_temp::<bool>(focus_id)).unwrap_or(false);
    let shown = if focused { 1.0 } else { hover };
    let more_center = pos2(rect.right() - MORE_INSET_RIGHT - MORE_SIZE / 2.0, rect.center().y);
    let more = place_in_row(ui, (more_center, MORE_SIZE, shift), |ui| {
        ui.multiply_opacity(shown);
        icon_button(ui, theme, IconButton::new(Icon::MoreVertical, MORE_SIZE, "Ещё"))
    });
    if more.clicked() {
        request_menu(ui.ctx(), track, MenuAnchor::Button(more.rect), row_id);
    }
    let mut has_focus = more.has_focus();
    if show_like {
        let like_center = pos2(more_center.x - MORE_SIZE / 2.0 - LIKE_SIZE / 2.0, rect.center().y);
        let liked = is_liked(ui.ctx(), track);
        let like = place_in_row(ui, (like_center, LIKE_SIZE, shift), |ui| {
            ui.multiply_opacity(if liked { 1.0 } else { shown });
            like_button(ui, theme, liked, LIKE_SIZE)
        });
        has_focus |= like.has_focus();
        if like.clicked() {
            request_like(ui.ctx(), track, row_id);
        }
    }
    ui.ctx().data_mut(|data| data.insert_temp(focus_id, has_focus));
}

/// Кнопка внутри уже выделенной строки: как `buttons::place_at`, но курсор списка не сдвигается. Иначе видимая строка
/// (с кнопками) и невидимая (без них) занимали бы разную высоту, и список дёргался бы при прокрутке.
/// `(center, size, shift)`: центр и сторона кнопки и сдвиг содержимого строки при нажатии.
fn place_in_row<R>(ui: &mut Ui, (center, size, shift): (Pos2, f32, PressShift), add: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    press_content(ui, shift, |ui| add(&mut ui.new_child(UiBuilder::new().max_rect(rect))))
}

/// Общая и для карточек полок (`home/media_card.rs`): у них та же подсветка обложки при наведении.
/// Насколько строка «включена» (0..1): курсор над ней, нажатие или фокус с клавиатуры. Значение плавно растёт и спадает.
/// `id` включает номер строки: один трек может стоять в списке дважды (история), а состояние у каждой строки своё.
pub(crate) fn row_hover(ui: &Ui, theme: &Theme, id: Id, resp: &Response) -> f32 {
    // `contains_pointer`: курсор над кнопкой внутри строки тоже считается, иначе кнопки гасли бы под ним.
    let active = resp.contains_pointer() || resp.is_pointer_button_down_on() || resp.has_focus();
    let secs = if theme.settings.reduce_motion { 0.0 } else { HOVER_FADE_SECS };
    ui.ctx().animate_bool_with_time(id.with("hover"), active, secs)
}

/// Затемнение обложки и кнопка воспроизведения поверх неё для обычной строки; появляются и гаснут плавно (`hover`: 0..1).
fn paint_cover_play(ui: &Ui, theme: &Theme, cover: Rect, radius: f32, hover: f32) {
    if hover <= 0.0 {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(cover, radius, Color32::from_black_alpha((COVER_SCRIM_ALPHA as f32 * hover).round() as u8));
    paint_play_icon(ui, theme, cover, hover);
}

/// Белая кнопка воспроизведения по центру обложки; `hover`: 0..1, прозрачность.
fn paint_play_icon(ui: &Ui, theme: &Theme, cover: Rect, hover: f32) {
    let icon = with_alpha(Color32::WHITE, (255.0 * hover).round() as u8);
    icons::paint(theme, ui.painter(), Icon::Play, cover.center(), cover.height() * COVER_PLAY_RATIO, icon);
}
