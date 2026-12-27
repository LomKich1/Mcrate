//! Выдача без треков: обложки и профили запрашиваем только для видимых строк.
use std::collections::HashSet;

use egui::{CornerRadius, CursorIcon, FontId, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use mcrate_core::{AlbumKind, AlbumRef, ArtistRef, Playlist, ProviderKind, Track};
use mcrate_providers::SearchScope;

use super::Destination;
use crate::app::McrateApp;
use crate::controller::provider_label;
use crate::fonts;
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};
use crate::ui::format::artists_text;
use crate::ui::layout::rows_in_view;
use crate::ui::playlists::tracks_count_text;
use crate::ui::ripple;
use crate::ui::search_filters::Category;
use crate::ui::widgets::{self, SegmentPos, artist_ref_for_name, collage_sample, elided, press_content, press_layout, press_rect};

/// Размер обложки, отступ от края строки и зазор до текста в пикселях.
const COVER: f32 = 44.0;
const INSET: f32 = 16.0;
const TEXT_GAP: f32 = 12.0;
/// Слой наведения Material 3: 8 % непрозрачности.
const HOVER_ALPHA: f32 = 20.0;

enum Entity<'a> {
    Artist(ArtistRef),
    // У релиза из выдачи сервиса нет отдельной картинки: берём обложку первого трека.
    Release(&'a AlbumRef, &'a Track),
    Playlist(&'a Playlist),
}

fn entities<'a>(tracks: &'a [Track], playlists: &'a [Playlist], scope: SearchScope, category: Category, query: &str) -> Vec<Entity<'a>> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    if category == Category::Playlists {
        let query = query.to_lowercase();
        for list in playlists {
            let provider = list.remote.as_ref().map_or(ProviderKind::Local, |link| link.provider);
            if scope.includes(provider) && list.name.to_lowercase().contains(&query) {
                rows.push(Entity::Playlist(list));
            }
        }
    }
    for track in tracks.iter().filter(|t| scope.includes(t.provider)) {
        if category == Category::Artists {
            for name in &track.artists {
                if seen.insert((track.provider, name.to_lowercase()))
                    && let Some(artist) = artist_ref_for_name(track, name)
                {
                    rows.push(Entity::Artist(artist));
                }
            }
        } else if let Some(album) = &track.album
            && (album.kind == AlbumKind::Album) == (category == Category::Albums)
            && seen.insert((album.provider, if album.id.is_empty() { album.title.to_lowercase() } else { album.id.clone() }))
        {
            rows.push(Entity::Release(album, track));
        }
    }
    rows
}

impl McrateApp {
    /// Первый результат может быть местным плейлистом, пока сервисы ещё не ответили.
    pub(super) fn entity_results(&self, ui: &mut Ui, theme: &Theme, category: Category) -> (bool, Option<Destination>) {
        let query = self.search_menu.query.trim();
        let tracks = if query.is_empty() { self.ctl.history.items() } else { self.ctl.find.results() };
        let rows = entities(tracks, self.ctl.playlists.list(), self.ctl.find.scope(), category, query);
        let count = rows.len();
        if count == 0 {
            return (false, None);
        }
        ui.spacing_mut().item_spacing.y = widgets::segment_gap(ui);
        let mut picked = None;
        rows_in_view(ui, count, theme.list_item_height(2), |ui, range| {
            for index in range {
                let entity = &rows[index];
                let response = ui.push_id(index, |ui| self.entity_row(ui, theme, entity, SegmentPos { index, count })).inner;
                if response.clicked() {
                    picked = Some(match entity {
                        Entity::Artist(artist) => Destination::Artist(artist.clone()),
                        Entity::Release(album, _) => Destination::Album((*album).clone()),
                        Entity::Playlist(list) => Destination::Playlist(list.id),
                    });
                }
            }
        });
        (true, picked)
    }

    fn entity_row(&self, ui: &mut Ui, theme: &Theme, entity: &Entity<'_>, pos: SegmentPos) -> Response {
        let (base, resp) = ui.allocate_exact_size(vec2(ui.available_width(), theme.list_item_height(2)), Sense::click());
        let shown = press_rect(ui, resp.id, &resp, base);
        let hover = widgets::row_hover(ui, theme, resp.id, &resp);
        if theme.glass_active() {
            glass_background(ui, theme, shown, &resp, hover);
        } else {
            m3_background(ui, theme, (base, shown), pos, &resp, hover);
        }
        let (area, shift) = press_layout(theme, base, shown);
        let cover = Rect::from_center_size(pos2(area.left() + INSET + COVER * 0.5, area.center().y), Vec2::splat(COVER));
        let radius = f32::from(theme.shape_radius(ShapeRole::Medium));
        press_content(ui, shift, |ui| {
            let (title, detail) = match entity {
                Entity::Artist(artist) => {
                    let photo = self.ctl.artist_photo(artist);
                    widgets::artist_avatar(ui, theme, cover, photo.as_deref(), &artist.name, COVER * 0.5);
                    (&artist.name, format!("Исполнитель · {}", provider_label(artist.provider)))
                }
                Entity::Release(album, track) => {
                    widgets::track_cover(ui, theme, cover, track, radius);
                    let source = provider_label(album.provider);
                    let detail = match album.kind {
                        AlbumKind::Album => format!("{} · {source}", artists_text(track)),
                        AlbumKind::Playlist => format!("Плейлист · {source}"),
                    };
                    (&album.title, detail)
                }
                Entity::Playlist(list) => {
                    widgets::playlist_cover(ui, theme, cover, (&list.name, &collage_sample(&list.tracks)), radius);
                    (&list.name, format!("Медиатека · {}", tracks_count_text(list.tracks.len())))
                }
            };
            row_text(ui, theme, area.with_min_x(cover.right() + TEXT_GAP), title, &detail);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
        });
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }
}

fn m3_background(ui: &Ui, theme: &Theme, (base, shown): (Rect, Rect), pos: SegmentPos, resp: &Response, hover: f32) {
    let radius = widgets::segment_radius(theme, pos);
    let plate = widgets::snap_plate(ui, shown);
    let p = &theme.palette;
    ui.painter().add(widgets::plate_shape(theme, plate, radius, (base, shown), p.surface_container_high));
    let corner = widgets::pressed_radius(theme, radius, (base, shown));
    ui.painter().rect_filled(plate, corner, with_alpha(p.on_surface, (hover * HOVER_ALPHA) as u8));
    ripple::state_layer(ui, theme, ui.painter(), resp, plate, corner);
}

fn glass_background(ui: &Ui, theme: &Theme, rect: Rect, resp: &Response, hover: f32) {
    let corner = CornerRadius::same(theme.shape_radius(ShapeRole::Large));
    ui.painter().add(crate::ui::ripple::hover_light(ui.ctx(), theme, rect, corner, hover));
    ripple::state_layer(ui, theme, ui.painter(), resp, rect, corner);
}

fn row_text(ui: &Ui, theme: &Theme, area: Rect, title: &str, detail: &str) {
    let p = &theme.palette;
    let width = (area.width() - INSET).max(0.0);
    let font = FontId::new(theme.text_size(TextRole::TitleMedium), fonts::semibold());
    let title = elided(ui.painter(), title, font, p.on_surface, width);
    let font = FontId::proportional(theme.text_size(TextRole::BodyMedium));
    let detail = elided(ui.painter(), detail, font, p.on_surface_variant, width);
    let top = area.center().y - (title.size().y + detail.size().y) * 0.5;
    let second = top + title.size().y;
    ui.painter().galley(pos2(area.left(), top), title, p.on_surface);
    ui.painter().galley(pos2(area.left(), second), detail, p.on_surface_variant);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artist_rows_keep_profile_id_and_deduplicate_within_provider() {
        let artist = ArtistRef::new("Группа", ProviderKind::SoundCloud, Some("42".into()));
        let track = Track {
            provider: artist.provider,
            artists: vec![artist.name.clone()],
            artist_refs: vec![artist.clone()],
            ..Default::default()
        };
        let local = Track { provider: ProviderKind::Local, artists: vec!["группа".into()], ..Default::default() };
        let tracks = [track.clone(), track, local];
        let rows = entities(&tracks, &[], SearchScope::All, Category::Artists, "");
        assert!(
            matches!(rows.as_slice(), [Entity::Artist(first), Entity::Artist(second)] if first == &artist && second.provider == ProviderKind::Local)
        );
    }

    #[test]
    fn release_rows_keep_cover_track_and_do_not_mask_empty_playlist_results() {
        let provider = ProviderKind::SoundCloud;
        let album = AlbumRef { provider, id: "42".into(), title: "Альбом".into(), kind: AlbumKind::Album };
        let track = Track { provider, album: Some(album), ..Default::default() };
        let tracks = [track.clone(), track];
        let rows = entities(&tracks, &[], SearchScope::All, Category::Albums, "");
        assert!(matches!(rows.as_slice(), [Entity::Release(_, cover)] if std::ptr::eq(*cover, &tracks[0])));
        assert!(entities(&tracks, &[], SearchScope::All, Category::Playlists, "").is_empty());
    }

    #[test]
    fn local_playlist_can_appear_before_remote_tracks_arrive() {
        let lists = [Playlist { id: 7, name: "Подборка".into(), tracks: vec![], remote: None }];
        let rows = entities(&[], &lists, SearchScope::All, Category::Playlists, "ПОД");
        assert!(matches!(rows.as_slice(), [Entity::Playlist(list)] if list.id == 7));
        let remote = SearchScope::Only(ProviderKind::SoundCloud);
        assert!(entities(&[], &lists, remote, Category::Playlists, "под").is_empty());
    }
}
