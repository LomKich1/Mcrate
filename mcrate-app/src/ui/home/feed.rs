//! Главная Material 3: подборки по тегам, миксы, недавнее, любимые артисты и плейлисты.
//! Что в них лежит, решает ядро (`mcrate_core::home_feed`); здесь только отрисовка и нажатия.

use egui::{Color32, CornerRadius, CursorIcon, FontId, Id, Rect, Response, RichText, Sense, Ui, Vec2, pos2, vec2};
use mcrate_core::{HomeFeed, Mix, Track};

use super::carousel::{CarouselSpec, Item, RoundButton, carousel, corner, round_button};
use super::shade;
use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha, with_alpha_over};
use crate::ui::format::artists_text;
use crate::ui::ripple;
use crate::ui::widgets::{
    COVER_SCRIM_ALPHA, PressShift, album_or_single, artist_avatar, collage_sample, cover_hover, cover_tile, edge_colors, elided,
    playlist_cover, press_content, press_rect, track_cover, track_cover_shaped,
};

/// Зазор между разделами.
const SECTION_GAP: f32 = 24.0;
/// Желаемые размеры крупных карточек каруселей.
const RECENT_SIDE: f32 = 184.0;
const ARTIST_SIDE: f32 = 168.0;
const PLAYLIST_SIDE: f32 = 184.0;
/// Карточка подборки по тегу.
const PICK_H: f32 = 112.0;
const PICK_MIN_W: f32 = 300.0;
const PICK_GAP: f32 = 12.0;
/// Радиус круглой кнопки запуска.
const PLAY_R: f32 = 22.0;
const PLAY_INSET: f32 = 10.0;
/// Появление подписи и кнопки при наведении, с.
const REVEAL_SECS: f32 = 0.18;
/// Слабое затемнение широкой карточки сохраняет контраст тёмных подписей светлой темы.
const PICK_DIM: f32 = 0.18;
/// Доля высоты карточки, затемнённая под постоянной подписью плейлиста.
const SCRIM_SHARE: f32 = 0.6;
/// Насколько цвет обложки окрашивает карточку.
const TINT: f32 = 0.45;

/// Что сделал пользователь с карточкой.
#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Open,
    Play,
}

impl McrateApp {
    pub(super) fn home_feed_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let feed = self.ctl.home_feed();
        let empty = feed.picks.is_empty() && feed.mixes.is_empty() && feed.recent.is_empty() && feed.artists.is_empty();
        let local_shelves = theme.glass_active() && !self.ctl.library.is_empty();
        if empty && self.ctl.playlists.list().is_empty() && !local_shelves {
            if self.ctl.home_loading() {
                ui.vertical_centered(|ui| crate::ui::widgets::loading_indicator(ui, theme, 48.0));
            } else {
                self.home_empty(ui, theme);
            }
            return;
        }
        self.feed_picks(ui, theme, &feed.picks);
        self.feed_mixes(ui, theme, &feed.mixes);
        self.feed_recent(ui, theme, &feed);
        self.feed_artists(ui, theme, &feed);
        self.feed_playlists(ui, theme);
        if local_shelves {
            if feed.recent.is_empty() {
                self.home_quick(ui, theme);
                ui.add_space(SECTION_GAP);
            }
            if feed.artists.is_empty() {
                self.home_artists(ui, theme);
                ui.add_space(SECTION_GAP);
            }
            self.home_chart(ui, theme);
        }
    }

    /// Открывает подборку экраном или запускает её.
    fn mix_hit(&mut self, mix: &Mix, hit: Hit) {
        match hit {
            Hit::Play => self.ctl.play_list(mix.tracks.clone(), 0),
            Hit::Open => {
                self.open_mix = Some(mix.clone());
                self.filter_key = None;
                self.view = View::CollectionMix;
            }
        }
    }

    /// «Подборки для тебя»: сетка карточек по тегам, от одной до трёх колонок.
    fn feed_picks(&mut self, ui: &mut Ui, theme: &Theme, picks: &[Mix]) {
        if picks.is_empty() {
            return;
        }
        ui.label(RichText::new("Подборки для тебя").size(theme.text_size(TextRole::TitleLarge)).family(crate::fonts::bold()).strong());
        ui.add_space(12.0);
        let width = ui.available_width();
        let columns = (((width + PICK_GAP) / (PICK_MIN_W + PICK_GAP)) as usize).clamp(1, 3);
        let card_w = (width - PICK_GAP * (columns - 1) as f32) / columns as f32;
        let mut hit = None;
        for row in picks.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = PICK_GAP;
                for mix in row {
                    let (rect, resp) = ui.allocate_exact_size(vec2(card_w, PICK_H), Sense::click());
                    let card = WideCard { rect, title: &mix.title, subtitle: tracks_text(mix.tracks.len()) };
                    if let Some(h) = wide_card(ui, theme, &card, self.ctl.pick_cover(mix), resp) {
                        hit = Some((mix.clone(), h));
                    }
                }
            });
            ui.add_space(PICK_GAP - ui.spacing().item_spacing.y);
        }
        ui.add_space(SECTION_GAP - PICK_GAP);
        if let Some((mix, h)) = hit {
            self.mix_hit(&mix, h);
        }
    }

    /// «Миксы»: такие же карточки, как «Недавно слушали». Клик открывает микс, кнопка играет.
    fn feed_mixes(&mut self, ui: &mut Ui, theme: &Theme, mixes: &[Mix]) {
        if mixes.is_empty() {
            return;
        }
        let spec = square_spec("mixes", "Миксы", mixes.len(), RECENT_SIDE);
        let mut hit = None;
        carousel(ui, theme, &spec, |ui, item| {
            let mix = &mixes[item.index];
            let authors = authors_text(mix);
            let card = CoverCard { title: &mix.title, subtitle: &authors, on_hover: true, playing: false, round: false };
            let cover = |ui: &mut Ui, rect: Rect, r: f32| match mix.tracks.first() {
                Some(track) => track_cover(ui, theme, rect, track, r),
                None => cover_tile(ui, theme, rect, &mix.title, r),
            };
            if let Some(h) = cover_card(ui, theme, item, &card, cover) {
                hit = Some((item.index, h));
            }
        });
        ui.add_space(SECTION_GAP);
        if let Some((i, h)) = hit {
            self.mix_hit(&mixes[i], h);
        }
    }

    fn feed_recent(&mut self, ui: &mut Ui, theme: &Theme, feed: &HomeFeed) {
        if feed.recent.is_empty() {
            return;
        }
        let is_current = |track: &Track| self.ctl.now.as_ref().is_some_and(|t| t.provider == track.provider && t.id == track.id);
        let playing = self.ctl.is_playing();
        let keys: Vec<_> = feed.recent.iter().map(|t| ui.scope_id().with(("recent", t.provider, &t.id))).collect();
        let mut spec = square_spec("recent", "Недавно слушали", keys.len(), RECENT_SIDE);
        spec.keys = Some(&keys);
        let mut hit = None;
        carousel(ui, theme, &spec, |ui, item| {
            let track = &feed.recent[item.index];
            let subtitle = artists_text(track);
            let card =
                CoverCard { title: &track.title, subtitle: &subtitle, on_hover: true, playing: is_current(track) && playing, round: false };
            if let Some(h) = cover_card(ui, theme, item, &card, |ui, rect, r| track_cover(ui, theme, rect, track, r)) {
                hit = Some((item.index, h));
            }
        });
        ui.add_space(SECTION_GAP);
        let Some((i, h)) = hit else { return };
        let track = &feed.recent[i];
        match h {
            Hit::Open => self.open_album(album_or_single(track)),
            // У играющего трека кнопка ставит паузу.
            Hit::Play if is_current(track) => self.ctl.toggle_pause(),
            Hit::Play => self.ctl.play_list(feed.recent.clone(), i),
        }
    }

    fn feed_artists(&mut self, ui: &mut Ui, theme: &Theme, feed: &HomeFeed) {
        if feed.artists.is_empty() {
            return;
        }
        let spec = square_spec("favourite_artists", "Любимые артисты", feed.artists.len(), ARTIST_SIDE);
        let mut hit = None;
        carousel(ui, theme, &spec, |ui, item| {
            let artist = &feed.artists[item.index];
            let avatar = self.ctl.artist_photo(&artist.artist);
            let name = &artist.artist.name;
            let track_title = artist.sample.as_ref().map_or("", |t| t.title.as_str());
            let card = CoverCard { title: name, subtitle: track_title, on_hover: true, playing: false, round: true };
            // Только фото автора: обложка трека вместо него вводит в заблуждение.
            let cover = |ui: &mut Ui, rect: Rect, r: f32| artist_avatar(ui, theme, rect, avatar.as_deref(), name, r);
            if let Some(h) = cover_card(ui, theme, item, &card, cover) {
                hit = Some((item.index, h));
            }
        });
        ui.add_space(SECTION_GAP);
        let Some((i, h)) = hit else { return };
        let artist = &feed.artists[i];
        match (h, &artist.sample) {
            (Hit::Play, Some(sample)) => {
                let tracks = self.tracks_of_artist(sample, &artist.artist.name);
                self.ctl.play_list(tracks, 0);
            }
            // Подписка без известных треков: играть нечего, открываем страницу.
            _ => self.open_artist(artist.artist.clone()),
        }
    }

    /// Известные треки артиста, первым тот, что показан на карточке.
    fn tracks_of_artist(&self, first: &Track, name: &str) -> Vec<Track> {
        let mut tracks = vec![first.clone()];
        let known = self.ctl.history.items().iter().chain(self.ctl.likes.items()).chain(&self.ctl.library);
        for track in known.filter(|t| t.artists.iter().any(|a| a == name)) {
            if !tracks.iter().any(|t| t.id == track.id && t.provider == track.provider) {
                tracks.push(track.clone());
            }
        }
        tracks
    }

    fn feed_playlists(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.ctl.playlists.list().len();
        if count == 0 {
            return;
        }
        let spec = square_spec("home_playlists", "Плейлисты", count, PLAYLIST_SIDE);
        // Избранные первыми; сортировка устойчивая, остальной порядок не меняется.
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by_key(|&i| !self.ctl.playlists.is_favorite(self.ctl.playlists.list()[i].id));
        let mut hit = None;
        carousel(ui, theme, &spec, |ui, item| {
            let playlist = &self.ctl.playlists.list()[order[item.index]];
            let sample = collage_sample(&playlist.tracks);
            let subtitle = tracks_text(playlist.tracks.len());
            let card = CoverCard { title: &playlist.name, subtitle: &subtitle, on_hover: false, playing: false, round: false };
            let cover = |ui: &mut Ui, rect: Rect, r: f32| {
                // В узкой карточке плитки коллажа мельче радиуса, и углы выходят острыми: берём одну обложку.
                let tiles = if rect.width() < r * 4.0 { &sample[..sample.len().min(1)] } else { &sample[..] };
                playlist_cover(ui, theme, rect, (&playlist.name, tiles), r);
            };
            if let Some(h) = cover_card(ui, theme, item, &card, cover) {
                hit = Some((playlist.id, h));
            }
        });
        match hit {
            Some((id, Hit::Play)) => {
                let tracks = self.ctl.playlists.get(id).map(|p| p.tracks.clone()).unwrap_or_default();
                self.ctl.play_list(tracks, 0);
            }
            Some((id, Hit::Open)) => {
                self.open_playlist = Some(id);
                self.view = View::CollectionPlaylist;
            }
            None => {}
        }
    }
}

fn square_spec<'a>(id: &'a str, title: &'a str, count: usize, side: f32) -> CarouselSpec<'a> {
    CarouselSpec { id, title, count, keys: None, target_w: side, height: side }
}

fn tracks_text(count: usize) -> String {
    format!("Треков: {count}")
}

/// Первые три разных автора подборки.
fn authors_text(mix: &Mix) -> String {
    let mut names: Vec<&str> = Vec::new();
    for name in mix.tracks.iter().filter_map(|t| t.artists.first()) {
        if names.len() < 3 && !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    names.join(", ")
}

/// Подписи квадратной карточки.
struct CoverCard<'a> {
    title: &'a str,
    subtitle: &'a str,
    /// Подписи и кнопка видны только при наведении.
    on_hover: bool,
    playing: bool,
    /// Круглая карточка (артист): подписи по центру, кнопка под ними.
    round: bool,
}

/// Карточка карусели, где всё лежит на обложке. Вжимается целиком (см. `squish`).
fn cover_card(ui: &mut Ui, theme: &Theme, item: &Item, card: &CoverCard, cover: impl FnOnce(&mut Ui, Rect, f32)) -> Option<Hit> {
    let id = item.id;
    // Круг помещается в видимую часть целиком: у узкой соседней карточки он просто меньше.
    let rest = if card.round { Rect::from_center_size(item.rect.center(), Vec2::splat(item.rect.size().min_elem())) } else { item.rect };
    let radius = if card.round { rest.width() / 2.0 } else { corner(theme, rest) };
    item.shape.set((rest, radius));
    let resp = ui.interact(rest, id, Sense::click());
    let hover = card_hover(ui, theme, id, rest);
    let reveal = if card.on_hover { hover } else { 1.0 } * item.full * item.full;
    let (scale, shift) = squish(ui, id, &resp, rest);
    item.scale.set(scale);
    let mut play = false;
    press_content(ui, shift, |ui| {
        let alpha = f32::from(COVER_SCRIM_ALPHA) * hover;
        if !card.on_hover && hover > 0.0 {
            // Через зазоры коллажа виден фон страницы. Затемняем его под плитками, не перекрывая сами фото.
            ui.painter().rect_filled(rest, radius, Color32::from_black_alpha(alpha.round() as u8));
        }
        cover_hover(ui, hover, alpha / 255.0, |ui| cover(ui, rest, radius));
        // Подпись плейлиста видна и в покое. При наведении градиент уступает место сплошному затемнению.
        if !card.on_hover && hover < 1.0 {
            scrim(ui, rest, radius, reveal * (1.0 - hover));
        }
        if reveal > 0.01 {
            let a = (255.0 * reveal) as u8;
            let left = item.anchor_x + 12.0;
            // Место справа от подписи занимает кнопка (в круге она под подписью).
            let max_w = if card.round { rest.width() * 0.72 } else { (rest.width() - 24.0 - PLAY_R * 2.0).max(0.0) };
            let painter = ui.painter().with_clip_rect(rest.intersect(ui.clip_rect()));
            let font = |role| FontId::proportional(theme.text_size(role));
            let white = with_alpha(Color32::WHITE, a);
            let sub = elided(&painter, card.subtitle, font(TextRole::BodySmall), white, max_w);
            let title_font = FontId::new(theme.text_size(TextRole::TitleSmall), crate::fonts::semibold());
            let title = elided(&painter, card.title, title_font, white, max_w);
            let (title_h, sub_h) = (title.size().y, sub.size().y);
            let (title_at, sub_at) = if card.round {
                let c = rest.center();
                let top = c.y - title_h - sub_h * 0.5 - 4.0;
                (pos2(c.x - title.size().x / 2.0, top), pos2(c.x - sub.size().x / 2.0, top + title_h + 2.0))
            } else {
                let sub_y = rest.bottom() - 12.0 - sub_h;
                (pos2(left, sub_y - title_h - 2.0), pos2(left, sub_y))
            };
            painter.galley(title_at, title, white);
            painter.galley(sub_at, sub, white);
        }
        let button = if card.on_hover { reveal } else { hover * item.full };
        if button > 0.01 {
            let center = if card.round {
                rest.center() + vec2(0.0, rest.height() * 0.26)
            } else {
                rest.right_bottom() - Vec2::splat(PLAY_R + PLAY_INSET)
            };
            play = play_button(ui, theme, id.with("play"), (center, button, card.playing));
        }
        ripple::state_layer(ui, theme, ui.painter(), &resp, rest, radius);
    });
    let open = resp.on_hover_cursor(CursorIcon::PointingHand).clicked();
    play.then_some(Hit::Play).or(open.then_some(Hit::Open))
}

/// Кнопка воспроизведения внутри карточки не должна прерывать приближение фото.
fn card_hover(ui: &Ui, theme: &Theme, id: Id, rest: Rect) -> f32 {
    let secs = if theme.settings.reduce_motion { 0.0 } else { REVEAL_SECS };
    ui.ctx().animate_bool_with_time(id.with("reveal"), ui.rect_contains_pointer(rest), secs)
}

/// Вжатие карточки, как у кнопок: всё рисуется в покое и сжимается готовой картинкой вокруг центра. Если каждый кадр
/// рисовать обложку в новом прямоугольнике, egui округляет её края до пикселей то так, то так, и она дёргается.
fn squish(ui: &Ui, id: Id, resp: &Response, rest: Rect) -> (f32, PressShift) {
    let shown = press_rect(ui, id, resp, rest);
    // Берём меньшее сжатие из двух осей: у широкой карточки края уходят не дальше, чем у `press_rect`.
    let scale = (shown.width() / rest.width().max(1.0)).max(shown.height() / rest.height().max(1.0));
    (scale, PressShift::uniform(rest.center(), scale))
}

/// Затемнение снизу под подписью.
fn scrim(ui: &Ui, area: Rect, radius: f32, alpha: f32) {
    let top = area.bottom() - area.height() * SCRIM_SHARE;
    let span = (area.bottom() - radius - top).max(1.0);
    shade::fill(ui, area, radius, &[], |_, y| Color32::from_black_alpha((190.0 * alpha * ((y - top) / span).clamp(0.0, 1.0)) as u8));
}

/// Круглая кнопка запуска поверх карточки. Добавляется после карточки, поэтому клик достаётся ей.
fn play_button(ui: &mut Ui, theme: &Theme, id: Id, (center, alpha, playing): (egui::Pos2, f32, bool)) -> bool {
    let p = &theme.palette;
    let icon = if playing { Icon::Pause } else { Icon::Play };
    let button = RoundButton { id, center, radius: PLAY_R, fill: p.primary, color: p.on_primary, icon, mirrored: false, alpha };
    round_button(ui, theme, button)
}

/// Широкая карточка: квадратная обложка во всю высоту слева, её цвет растекается по остальной части.
struct WideCard<'a> {
    rect: Rect,
    title: &'a str,
    subtitle: String,
}

fn wide_card(ui: &mut Ui, theme: &Theme, card: &WideCard, track: Option<&Track>, resp: Response) -> Option<Hit> {
    if !ui.is_rect_visible(card.rect) {
        return None;
    }
    let id = resp.id;
    let rest = card.rect;
    let radius = theme.shape_radius(ShapeRole::Large).min((rest.width() / 2.0 - 1.0).max(0.0) as u8);
    let cover = Rect::from_min_size(rest.min, vec2(rest.height().min(rest.width()), rest.height()));
    let hover = card_hover(ui, theme, id, rest);
    let (_, shift) = squish(ui, id, &resp, rest);
    let mut play = false;
    press_content(ui, shift, |ui| {
        cover_hover(ui, hover, PICK_DIM * hover, |ui| diffusion(ui, theme, (rest, cover), track, radius));
        let p = &theme.palette;
        let left = rest.left() + rest.height() + 16.0;
        let max_w = (rest.right() - left - 16.0).max(0.0);
        let painter = ui.painter().with_clip_rect(rest.intersect(ui.clip_rect()));
        let font = |role| FontId::proportional(theme.text_size(role));
        let role = if rest.height() > PICK_H { TextRole::HeadlineSmall } else { TextRole::TitleMedium };
        let title = elided(&painter, card.title, FontId::new(theme.text_size(role), crate::fonts::bold()), p.on_surface, max_w);
        let top = rest.top() + 18.0;
        let sub_y = top + title.size().y + 4.0;
        painter.galley(pos2(left, top), title, p.on_surface);
        let sub_w = (max_w - PLAY_R * 2.0 - 8.0).max(0.0);
        let sub = elided(&painter, &card.subtitle, font(TextRole::BodySmall), p.on_surface_variant, sub_w);
        painter.galley(pos2(left, sub_y), sub, p.on_surface_variant);
        let center = rest.right_bottom() - Vec2::splat(PLAY_R + PLAY_INSET);
        play = play_button(ui, theme, id.with("play"), (center, 1.0, false));
        ripple::state_layer(ui, theme, ui.painter(), &resp, rest, radius);
    });
    let open = resp.on_hover_cursor(CursorIcon::PointingHand).clicked();
    play.then_some(Hit::Play).or(open.then_some(Hit::Open))
}

/// Яркость цвета приводим к теме, чтобы текст на нём читался.
fn readable(color: Color32, dark: bool) -> Color32 {
    let luma = 0.299 * f32::from(color.r()) + 0.587 * f32::from(color.g()) + 0.114 * f32::from(color.b());
    if dark && luma > 80.0 {
        return with_alpha_over(color, Color32::BLACK, 1.0 - 80.0 / luma);
    }
    if !dark && luma < 180.0 {
        return with_alpha_over(color, Color32::WHITE, (180.0 - luma) / (255.0 - luma));
    }
    color
}

/// Обложка и растекающийся от её правого края цвет.
fn diffusion(ui: &mut Ui, theme: &Theme, (area, cover): (Rect, Rect), track: Option<&Track>, radius: u8) {
    let p = &theme.palette;
    let edge = track.and_then(edge_colors).unwrap_or([p.primary_container; 4]).map(|c| readable(c, p.dark));
    let average = |i: usize| (edge.iter().map(|c| u32::from(c.to_array()[i])).sum::<u32>() / 4) as u8;
    let base = with_alpha_over(p.surface_container_high, Color32::from_rgb(average(0), average(1), average(2)), TINT);
    // Цвет правого края обложки на высоте `y`: между четырьмя замерами плавный переход.
    let at = |y: f32| {
        let pos = ((y - area.top()) / area.height().max(1.0)).clamp(0.0, 1.0) * 3.0;
        let band = (pos.floor() as usize).min(2);
        with_alpha_over(edge[band], edge[band + 1], pos - band as f32)
    };
    let middle = cover.right() + (area.right() - cover.right()).max(0.0) * 0.35;
    let end = (area.right() - f32::from(radius)).max(middle);
    // Под обложкой тот же цвет, что у её края: по сглаженной кромке картинки не просвечивает полоска.
    shade::fill(ui, area, f32::from(radius), &[cover.right(), middle, end], |x, y| {
        let t = ((x - cover.right()) / (end - cover.right()).max(1.0)).clamp(0.0, 1.0);
        with_alpha_over(at(y), base, t)
    });
    let Some(track) = track else { return };
    // Правые углы скругляются, когда обложка подошла к краю карточки: иначе из-за него торчали бы прямые.
    let gap = (area.right() - cover.right()).max(0.0) as u8;
    let right = radius.saturating_sub(gap);
    track_cover_shaped(ui, theme, cover, track, CornerRadius { nw: radius, sw: radius, ne: right, se: right });
    if gap >= radius {
        // Правая треть обложки уходит в цвет своего же края.
        let from = cover.right() - cover.width() * 0.35;
        let seam = Rect::from_min_max(pos2(from, area.top()), pos2(cover.right() + 1.0, area.bottom()));
        shade::fill(ui, seam, 0.0, &[], |x, y| {
            with_alpha(at(y), (255.0 * ((x - from) / (cover.right() - from).max(1.0)).clamp(0.0, 1.0)) as u8)
        });
    }
}
