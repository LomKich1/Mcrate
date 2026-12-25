//! Главная Material 3: приветствие, персональный микс, недавнее, подборки по тегам, авторы и плейлисты.
//! Что в них лежит, решает ядро (`mcrate_core::home_feed`); здесь только отрисовка и нажатия.

use egui::{Align, CursorIcon, FontId, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use mcrate_core::{HomeFeed, TagMix, Track};

use super::media_card::{MediaCard, MediaCardInteraction, media_card};
use super::shelf::{ShelfSpec, shelf};
use crate::app::{McrateApp, View};
use crate::icons::{self, Icon};
use crate::settings::HomeVisual;
use crate::theme::{ShapeRole, TextRole, Theme};
use crate::ui::format::artists_text;
use crate::ui::ripple;
use crate::ui::wave::WaveColors;
use crate::ui::widgets::{ButtonKind, IconButton, collage_sample, elided, icon_button, pill_button, playlist_cover, track_cover};

/// Зазор между разделами.
const SECTION_GAP: f32 = 24.0;
/// Высота главной карточки микса.
const HERO_H: f32 = 208.0;
/// Внутренний отступ главной карточки.
const HERO_PAD: f32 = 24.0;
/// Обложка на главной карточке появляется, только если карточка не уже этого.
const HERO_COVER_FROM: f32 = 520.0;
/// Плитка «Недавно слушали» и плейлиста.
const TILE_W: f32 = 148.0;
const TILE_H: f32 = 196.0;
/// Круглая карточка автора.
const ARTIST_W: f32 = 120.0;
const ARTIST_H: f32 = 148.0;
/// Карточка подборки по тегу.
const PICK_H: f32 = 96.0;
const PICK_MIN_W: f32 = 280.0;
const PICK_GAP: f32 = 12.0;
/// Радиус круглой кнопки запуска на подборке.
const PICK_PLAY_R: f32 = 18.0;

impl McrateApp {
    pub(super) fn home_feed_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let feed = self.ctl.home_feed();
        ui.add_space(12.0);
        if feed.mix.is_empty() && feed.artists.is_empty() && self.ctl.playlists.list().is_empty() && !self.ctl.home_loading() {
            self.home_empty(ui, theme);
            return;
        }
        self.feed_hero(ui, theme, &feed);
        self.feed_recent(ui, theme, &feed);
        self.feed_picks(ui, theme, &feed.picks);
        self.feed_artists(ui, theme, &feed);
        self.feed_playlists(ui, theme);
    }

    /// Карточка «Твой персональный микс». Внутри волна (если выбрана в настройках) и обложка первого трека.
    /// Длиннее 60 строк намеренно: линейная раскладка одной карточки.
    fn feed_hero(&mut self, ui: &mut Ui, theme: &Theme, feed: &HomeFeed) {
        let p = &theme.palette;
        let radius = theme.shape_radius(ShapeRole::ExtraLarge);
        let (card, _) = ui.allocate_exact_size(vec2(ui.available_width(), HERO_H), Sense::hover());
        ui.painter().rect_filled(card, radius, p.primary_container);
        let cover = (card.width() >= HERO_COVER_FROM).then(|| {
            let side = HERO_H - HERO_PAD * 2.0;
            Rect::from_min_size(pos2(card.right() - HERO_PAD - side, card.top() + HERO_PAD), Vec2::splat(side))
        });
        if theme.settings.home_visual == HomeVisual::Wave {
            // Отступ по радиусу: холст прямоугольный и не должен выходить за скруглённые углы.
            let canvas = card.shrink2(vec2(f32::from(radius), 4.0));
            let colors = WaveColors { base: p.on_primary_container, accent: p.primary };
            self.paint_wave(ui, theme, canvas, colors);
        }
        if let (Some(rect), Some(track)) = (cover, feed.mix.first()) {
            track_cover(ui, theme, rect, track, f32::from(theme.shape_radius(ShapeRole::Large)));
        }

        let right = cover.map_or(card.right(), |c| c.left()) - HERO_PAD;
        let body = Rect::from_min_max(card.min + Vec2::splat(HERO_PAD), pos2(right, card.bottom() - HERO_PAD));
        let loading = self.ctl.home_loading();
        let mut child = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
        let title = RichText::new("Твой персональный микс").size(theme.text_size(TextRole::HeadlineMedium)).strong();
        child.add(egui::Label::new(title.color(p.on_primary_container)).wrap());
        let about = if feed.top_tags.is_empty() {
            "Собран специально для тебя".to_owned()
        } else {
            feed.top_tags.join(" · ")
        };
        child.add(egui::Label::new(RichText::new(about).color(p.on_primary_container)).truncate());
        child.with_layout(Layout::left_to_right(Align::Max), |ui| {
            if pill_button(ui, theme, "Слушать", Some(Icon::Play), ButtonKind::Filled).clicked() {
                self.ctl.play_list(feed.mix.clone(), 0);
            }
            ui.add_space(8.0);
            if loading {
                crate::ui::widgets::loading_indicator(ui, theme, 32.0);
            } else if icon_button(ui, theme, IconButton::new(Icon::Sync, 40.0, "Обновить рекомендации")).clicked() {
                self.ctl.refresh_recommendations();
            }
        });
    }

    fn feed_recent(&mut self, ui: &mut Ui, theme: &Theme, feed: &HomeFeed) {
        if feed.recent.is_empty() {
            return;
        }
        ui.add_space(SECTION_GAP);
        let current = self.ctl.now.as_ref().map(|t| t.id.as_str());
        let playing = self.ctl.is_playing();
        let time = ui.input(|i| i.time);
        let mut play = None;
        let spec = ShelfSpec { id: "recent", title: "Недавно слушали", subtitle: None };
        shelf(ui, theme, self.bleed, &spec, |ui| {
            for (i, track) in feed.recent.iter().enumerate() {
                let artists = artists_text(track);
                let card = MediaCard {
                    seed: &track.id,
                    track: Some(track),
                    cover_url: None,
                    title: &track.title,
                    subtitle: Some(&artists),
                    artist_link: None,
                    round: false,
                    interaction: MediaCardInteraction::Card,
                    track_links: true,
                    show_play_overlay: true,
                    shelf_hover: false,
                    m3_container: false,
                    w: TILE_W,
                    h: TILE_H,
                };
                if media_card(ui, theme, &card, current == Some(track.id.as_str()), playing, time).clicked() {
                    play = Some(i);
                }
            }
        });
        if let Some(i) = play {
            self.ctl.play_list(feed.recent.clone(), i);
        }
    }

    /// «Подборки для тебя»: сетка карточек по тегам, от одной до трёх колонок.
    fn feed_picks(&mut self, ui: &mut Ui, theme: &Theme, picks: &[TagMix]) {
        if picks.is_empty() {
            return;
        }
        ui.add_space(SECTION_GAP);
        ui.label(RichText::new("Подборки для тебя").size(theme.text_size(TextRole::TitleLarge)).strong());
        ui.add_space(12.0);
        let width = ui.available_width();
        let columns = (((width + PICK_GAP) / (PICK_MIN_W + PICK_GAP)) as usize).clamp(1, 3);
        let card_w = (width - PICK_GAP * (columns - 1) as f32) / columns as f32;
        for row in picks.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = PICK_GAP;
                for mix in row {
                    if pick_card(ui, theme, mix, card_w) {
                        self.ctl.play_list(mix.tracks.clone(), 0);
                    }
                }
            });
            ui.add_space(PICK_GAP - ui.spacing().item_spacing.y);
        }
    }

    fn feed_artists(&mut self, ui: &mut Ui, theme: &Theme, feed: &HomeFeed) {
        if feed.artists.is_empty() {
            return;
        }
        ui.add_space(SECTION_GAP);
        let time = ui.input(|i| i.time);
        let mut open = None;
        let spec = ShelfSpec { id: "favourite_artists", title: "Любимые артисты", subtitle: None };
        shelf(ui, theme, self.bleed, &spec, |ui| {
            for item in &feed.artists {
                let avatar = self.ctl.subscription_profile(&item.artist).and_then(|info| info.avatar_url.as_deref());
                let card = MediaCard {
                    seed: &item.artist.name,
                    track: item.sample.as_ref(),
                    cover_url: avatar,
                    title: &item.artist.name,
                    subtitle: None,
                    artist_link: Some(item.artist.clone()),
                    round: true,
                    interaction: MediaCardInteraction::Cover,
                    track_links: false,
                    show_play_overlay: false,
                    shelf_hover: false,
                    m3_container: false,
                    w: ARTIST_W,
                    h: ARTIST_H,
                };
                if media_card(ui, theme, &card, false, false, time).clicked() {
                    open = Some(item.artist.clone());
                }
            }
        });
        if let Some(artist) = open {
            self.open_artist(artist);
        }
    }

    fn feed_playlists(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.ctl.playlists.list().is_empty() {
            return;
        }
        ui.add_space(SECTION_GAP);
        let mut open = None;
        let spec = ShelfSpec { id: "home_playlists", title: "Плейлисты", subtitle: None };
        shelf(ui, theme, self.bleed, &spec, |ui| {
            for playlist in self.ctl.playlists.list() {
                if playlist_tile(ui, theme, playlist) {
                    open = Some(playlist.id);
                }
            }
        });
        if let Some(id) = open {
            self.open_playlist = Some(id);
            self.view = View::CollectionPlaylist;
        }
    }
}

/// Карточка подборки: обложка слева, тег и число треков, кнопка запуска. Нажимается целиком.
fn pick_card(ui: &mut Ui, theme: &Theme, mix: &TagMix, width: f32) -> bool {
    let p = &theme.palette;
    let radius = theme.shape_radius(ShapeRole::Large);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, PICK_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp.clicked();
    }
    ui.painter().rect_filled(rect, radius, p.surface_container_high);
    let cover = Rect::from_min_size(rect.min + Vec2::splat(8.0), Vec2::splat(PICK_H - 16.0));
    if let Some(track) = mix.tracks.first() {
        track_cover(ui, theme, cover, track, f32::from(theme.shape_radius(ShapeRole::Medium)));
    }
    let painter = ui.painter();
    let button = pos2(rect.right() - 12.0 - PICK_PLAY_R, rect.center().y);
    let text_x = cover.right() + 12.0;
    let text_w = (button.x - PICK_PLAY_R - 8.0 - text_x).max(0.0);
    let title = elided(painter, &mix.tag, FontId::proportional(theme.text_size(TextRole::TitleMedium)), p.on_surface, text_w);
    painter.galley(pos2(text_x, rect.center().y - title.size().y), title, p.on_surface);
    let count = format!("Треков: {}", mix.tracks.len());
    let count = elided(painter, &count, FontId::proportional(theme.text_size(TextRole::BodySmall)), p.on_surface_variant, text_w);
    painter.galley(pos2(text_x, rect.center().y + 4.0), count, p.on_surface_variant);
    painter.circle_filled(button, PICK_PLAY_R, p.primary);
    icons::paint(theme, painter, Icon::Play, button, PICK_PLAY_R, p.on_primary);
    ripple::state_layer(ui, theme, ui.painter(), &resp, rect, radius);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Плитка своего плейлиста: коллаж, название и число треков.
fn playlist_tile(ui: &mut Ui, theme: &Theme, playlist: &mcrate_core::Playlist) -> bool {
    let p = &theme.palette;
    let (rect, resp) = ui.allocate_exact_size(vec2(TILE_W, TILE_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp.clicked();
    }
    let cover = Rect::from_min_size(rect.min + Vec2::splat(8.0), Vec2::splat(TILE_W - 16.0));
    let radius = f32::from(theme.shape_radius(ShapeRole::Medium));
    let sample: Vec<Track> = collage_sample(&playlist.tracks);
    playlist_cover(ui, theme, cover, (&playlist.name, &sample), radius);
    let painter = ui.painter();
    let title = elided(painter, &playlist.name, FontId::proportional(14.5), p.on_surface, cover.width());
    let sub_y = cover.bottom() + 12.0 + title.size().y;
    painter.galley(pos2(cover.left(), cover.bottom() + 10.0), title, p.on_surface);
    let count = format!("Треков: {}", playlist.tracks.len());
    let count = elided(painter, &count, FontId::proportional(theme.text_size(TextRole::BodySmall)), p.on_surface_variant, cover.width());
    painter.galley(pos2(cover.left(), sub_y), count, p.on_surface_variant);
    ripple::state_layer(ui, theme, ui.painter(), &resp, cover, theme.shape_radius(ShapeRole::Medium));
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
