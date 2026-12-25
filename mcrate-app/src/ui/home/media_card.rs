//! Общая медиакарточка полок: обложка, состояние наведения и подпись.

use super::shelf::SHELF_HOVER_KEY;
use crate::icons::{self, Icon};
use crate::theme::{TextRole, Theme, with_alpha};
use crate::ui::ripple;
use crate::ui::widgets::{
    ArtistLinks, COVER_SCRIM_ALPHA, LinkRequest, TitleLink, artist_links, cover_tile, elided, press_content, press_layout, press_rect,
    remote_cover, request_link, row_hover, title_link, track_cover,
};
use egui::{Color32, CursorIcon, FontId, Id, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use mcrate_core::{ArtistRef, Track};

/// Размер кнопки воспроизведения на обложке карточки, доля стороны обложки (у строки трека 0,5: там обложка мелкая).
const PLAY_RATIO: f32 = 0.34;
/// Размер карточки быстрого выбора; тот же размер используется для сетки альбомов на странице автора.
pub(crate) const QUICK_CARD_WIDTH: f32 = 160.0;
pub(crate) const QUICK_CARD_HEIGHT: f32 = 214.0;

/// Какая часть медиакарточки принимает нажатие.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaCardInteraction {
    /// Интерактивна вся карточка (например, трек в «Быстром выборе» или альбом).
    Card,
    /// Интерактивна только обложка; подпись может иметь отдельную ссылку.
    Cover,
}

/// Что показать на карточке полки.
pub(crate) struct MediaCard<'a> {
    /// От чего зависит цвет плитки-заглушки (когда обложки нет или она ещё грузится).
    pub(crate) seed: &'a str,
    /// Трек, чья обложка на карточке (у исполнителя его первый трек: фото исполнителей в данных нет).
    pub(crate) track: Option<&'a Track>,
    /// Прямая обложка медиа, если у карточки нет трека (например, у альбома сервиса).
    pub(crate) cover_url: Option<&'a str>,
    pub(crate) title: &'a str,
    /// Дополнительная строка под заголовком. `None` оставляет только название.
    pub(crate) subtitle: Option<&'a str>,
    /// Куда ведёт отдельная подпись карточки (например, на страницу исполнителя).
    pub(crate) artist_link: Option<ArtistRef>,
    /// Круглая картинка (исполнитель) вместо скруглённого квадрата (трек).
    pub(crate) round: bool,
    pub(crate) interaction: MediaCardInteraction,
    /// Разрешить ссылки на альбом и исполнителя из данных трека, используемого для обложки.
    pub(crate) track_links: bool,
    /// Показывать Play на обложке при наведении. Выключено у карточек, которые открывают страницу, а не запускают музыку.
    pub(crate) show_play_overlay: bool,
    /// Передавать положение наведения общей анимации горизонтальной полки главной.
    pub(crate) shelf_hover: bool,
    /// Рисовать заполненный контейнер Material 3. Для прозрачных карточек исполнителей выключено.
    pub(crate) m3_container: bool,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

/// Медиакарточка. В M3 можно использовать filled-контейнер; в Liquid Glass обложка и подписи
/// располагаются непосредственно на контентной поверхности.
///
/// Длиннее 60 строк намеренно: линейная раскладка одной карточки (фон, обложка, слои наведения, подписи), каждый шаг
/// опирается на геометрию предыдущего, а общих частей, которые стоило бы вынести, нет.
pub(crate) fn media_card(ui: &mut Ui, theme: &Theme, card: &MediaCard, is_current: bool, is_playing: bool, time: f64) -> Response {
    let p = &theme.palette;
    let glass = theme.glass_active();
    let layout_sense = if card.interaction == MediaCardInteraction::Card { Sense::click() } else { Sense::hover() };
    let (layout_rect, layout_resp) = ui.allocate_exact_size(vec2(card.w, card.h), layout_sense);
    if !ui.is_rect_visible(layout_rect) {
        return layout_resp;
    }
    let card_id = layout_resp.id;

    let radius = if glass { 14.0 } else { 16.0 };
    let pad = if glass { 4.0 } else { 8.0 };
    let cover_side = layout_rect.width() - pad * 2.0;
    let layout_cover = Rect::from_min_size(layout_rect.min + vec2(pad, pad), Vec2::splat(cover_side));
    let cover_radius = if card.round {
        cover_side / 2.0
    } else if glass {
        10.0
    } else {
        12.0
    };

    // В обычной карточке сжимается весь прямоугольник; в карточке автора — только обложка.
    let (paint_rect, cover, resp, text_rect, shift) = match card.interaction {
        MediaCardInteraction::Card => {
            let pressed = press_rect(ui, layout_resp.id, &layout_resp, layout_rect);
            let (area, shift) = press_layout(theme, layout_rect, pressed);
            let cover = Rect::from_min_size(area.min + vec2(pad, pad), Vec2::splat(area.width() - pad * 2.0));
            (pressed, cover, layout_resp, area, shift)
        }
        MediaCardInteraction::Cover => {
            let cover_resp = ui.interact(layout_cover, layout_resp.id.with("cover"), Sense::click());
            let pressed_cover = press_rect(ui, cover_resp.id, &cover_resp, layout_cover);
            // Обложка сжимается сама, остальное содержимое на месте.
            (layout_rect, pressed_cover, cover_resp, layout_rect, press_layout(theme, layout_rect, layout_rect).1)
        }
    };

    // Подсветку под карточкой рисует полка (скользит между карточками). Карточка лишь сообщает,
    // где сейчас курсор; для режима Cover её областью остаётся только сама обложка.
    if card.shelf_hover && (resp.hovered() || resp.is_pointer_button_down_on()) {
        ui.ctx().data_mut(|d| d.insert_temp(Id::unique(SHELF_HOVER_KEY), Some((resp.id.value(), paint_rect))));
    }
    let (on_container, on_variant) = if is_current && !glass {
        (p.on_secondary_container, with_alpha(p.on_secondary_container, 200))
    } else {
        (p.on_surface, p.on_surface_variant)
    };
    {
        let painter = ui.painter();
        if !glass && card.m3_container {
            let container = if is_current { p.secondary_container } else { p.surface_container_highest };
            painter.rect_filled(paint_rect, radius, container);
        }
    }

    press_content(ui, shift, |ui| {
        match (card.cover_url, card.track) {
            (Some(url), _) => remote_cover(ui, theme, cover, url, card.seed, cover_radius),
            (None, Some(track)) => track_cover(ui, theme, cover, track, cover_radius),
            (None, None) => cover_tile(ui, theme, cover, card.seed, cover_radius),
        }
        let painter = ui.painter();

        // Состояние наведения привязано к той же области, которая принимает нажатие.
        let hover = if card.show_play_overlay { row_hover(ui, theme, resp.id, &resp) } else { 0.0 };
        let scrim = if is_current { 1.0 } else { hover };
        if scrim > 0.0 {
            let shade = Color32::from_black_alpha((COVER_SCRIM_ALPHA as f32 * scrim).round() as u8);
            if card.round {
                painter.circle_filled(cover.center(), cover.width() / 2.0, shade);
            } else {
                painter.rect_filled(cover, cover_radius, shade);
            }
        }
        if is_current {
            let bars = with_alpha(Color32::WHITE, (255.0 * (1.0 - hover)).round() as u8);
            icons::paint_equalizer(painter, cover.center(), 32.0, bars, time, is_playing);
            if is_playing {
                ui.ctx().request_repaint();
            }
        }
        if hover > 0.0 {
            let icon = with_alpha(Color32::WHITE, (255.0 * hover).round() as u8);
            icons::paint(theme, painter, Icon::Play, cover.center(), cover.height() * PLAY_RATIO, icon);
        }

        let text_w = text_rect.width() - pad * 2.0 - 4.0;
        let text_cover_bottom = if card.interaction == MediaCardInteraction::Cover { layout_cover.bottom() } else { cover.bottom() };
        let ty = text_cover_bottom + if glass { 8.0 } else { 10.0 };
        let title = elided(painter, card.title, FontId::proportional(14.5), on_container, text_w);
        let tx = text_rect.left() + pad + 2.0;
        let sub_y = ty + title.size().y + 2.0;

        if let Some(artist) = card.artist_link.as_ref() {
            // Имя автора — отдельная ссылка; она не входит в область нажатия обложки.
            let clip = Rect::from_min_size(pos2(tx, ty), vec2(text_w, title.size().y));
            let spec = TitleLink { id: card_id.with("artist_title_link"), pos: pos2(tx, ty), color: on_container, clip };
            if title_link(ui, spec, title, true) {
                request_link(ui.ctx(), LinkRequest::Artist(artist.clone()));
            }
        } else if let Some(track) = card.track.filter(|_| card.track_links && !card.round) {
            let clip = Rect::from_min_size(pos2(tx, ty), vec2(text_w, title.size().y));
            let spec = TitleLink { id: card_id.with("title_link"), pos: pos2(tx, ty), color: on_container, clip };
            // Название трека на карточке не кликабельно: нажатие по карточке запускает трек.
            title_link(ui, spec, title, false);
            let spec = ArtistLinks {
                id: card_id.with("artist_links"),
                pos: pos2(tx, sub_y),
                max_w: text_w,
                font: FontId::proportional(theme.text_size(TextRole::BodySmall)),
                color: on_variant,
            };
            if let Some(artist) = artist_links(ui, spec, track) {
                request_link(ui.ctx(), LinkRequest::Artist(artist));
            }
        } else {
            painter.galley(pos2(tx, ty), title, on_container);
            if let Some(subtitle) = card.subtitle {
                let sub = elided(painter, subtitle, FontId::proportional(theme.text_size(TextRole::BodySmall)), on_variant, text_w);
                painter.galley(pos2(tx, sub_y), sub, on_variant);
            }
        }
    });

    // Для режима Cover слой состояния и область hit-test обрезаны по обложке, а не по всей карточке.
    match card.interaction {
        MediaCardInteraction::Card => ripple::state_layer(ui, theme, ui.painter(), &resp, paint_rect, radius),
        MediaCardInteraction::Cover => ripple::state_layer(ui, theme, ui.painter(), &resp, cover, cover_radius),
    }

    resp.on_hover_cursor(CursorIcon::PointingHand)
}
