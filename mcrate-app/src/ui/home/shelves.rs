//! Горизонтальные полки главной: «Быстрый выбор» (Liquid Glass) и «Ваши исполнители».

use super::media_card::{MediaCard, MediaCardInteraction, media_card, QUICK_CARD_HEIGHT, QUICK_CARD_WIDTH};
use super::shelf::{ShelfSpec, shelf};
use crate::app::McrateApp;
use crate::theme::Theme;
use crate::ui::format::artists_text;
use crate::ui::widgets::artist_ref_for_name;
use egui::Ui;
use mcrate_core::Track;
use std::collections::HashMap;

/// Ширина карточки исполнителя: квадратная обложка с боковыми отступами.
const ARTIST_W: f32 = 144.0;
/// Высота карточки: обложка, зазор и одна строка названия.
const ARTIST_H: f32 = 172.0;
const GLASS_QUICK_COUNT: usize = 12; // прежнее количество карточек Liquid Glass
const ARTISTS_COUNT: usize = 12; // сколько исполнителей на полке

impl McrateApp {
    /// Полка «Быстрый выбор»: последние добавленные треки (LocalProvider хранит их в порядке добавления).
    pub(super) fn home_quick(&mut self, ui: &mut Ui, theme: &Theme) {
        // Liquid Glass сохраняет исходные 12 карточек.
        let recents: Vec<(usize, &Track)> = self.ctl.library.iter().enumerate().rev().take(GLASS_QUICK_COUNT).collect();
        let current_id = self.ctl.now.as_ref().map(|t| t.id.as_str());
        let playing = self.ctl.is_playing();
        let time = ui.input(|i| i.time);
        let mut play_index: Option<usize> = None;

        let spec =
            ShelfSpec {
                id: "quick", title: "Быстрый выбор", subtitle: Some("Недавно добавленные: запустите музыку с любого трека")
            };
        shelf(ui, theme, self.bleed, &spec, |ui| {
            for (idx, track) in &recents {
                let is_current = current_id == Some(track.id.as_str());
                let artists = artists_text(track);
                let card = MediaCard {
                    seed: &track.id,
                    track: Some(track),
                    cover_url: None,
                    title: &track.title,
                    subtitle: Some(&artists),
                    round: false,
                    artist_link: None,
                    interaction: MediaCardInteraction::Card,
                    track_links: true,
                    show_play_overlay: true,
                    shelf_hover: true,
                    m3_container: true,
                    w: QUICK_CARD_WIDTH,
                    h: QUICK_CARD_HEIGHT,
                };
                if media_card(ui, theme, &card, is_current, playing, time).clicked() {
                    play_index = Some(*idx);
                }
            }
        });
        if let Some(i) = play_index {
            self.play_library_from(i);
        }
    }

    /// Полка «Ваши исполнители»: обложка запускает треки, имя открывает экран автора.
    pub(super) fn home_artists(&mut self, ui: &mut Ui, theme: &Theme) {
        let artists = self.top_artists(ui);
        if artists.is_empty() {
            return;
        }
        let time = ui.input(|input| input.time);
        let mut play_artist: Option<String> = None;

        let spec = ShelfSpec { id: "artists", title: "Ваши исполнители", subtitle: None };
        shelf(ui, theme, self.bleed, &spec, |ui| {
            for (name, _, first) in &artists {
                let first_track = self.ctl.library.get(*first);
                let artist_link = first_track.and_then(|track| artist_ref_for_name(track, name));
                let card = MediaCard {
                    seed: name,
                    track: first_track,
                    cover_url: None,
                    title: name,
                    subtitle: None,
                    artist_link,
                    round: false,
                    // Обложка запускает треки автора; имя ниже — отдельная ссылка на его экран.
                    interaction: MediaCardInteraction::Cover,
                    track_links: false,
                    show_play_overlay: true,
                    shelf_hover: false,
                    m3_container: false,
                    w: ARTIST_W,
                    h: ARTIST_H,
                };
                if media_card(ui, theme, &card, false, false, time).clicked() {
                    play_artist = Some(name.clone());
                }
            }
        });

        if let Some(name) = play_artist {
            let tracks: Vec<Track> = self.ctl.library.iter().filter(|track| track.artists.contains(&name)).cloned().collect();
            if !tracks.is_empty() {
                self.ctl.play_list(tracks, 0);
            }
        }
    }

    /// Исполнители по числу треков: имя, число треков и номер в библиотеке первого его трека (его обложка идёт на аватар:
    /// фото исполнителей в данных нет). Пересчитываем только когда меняется размер библиотеки.
    fn top_artists(&self, ui: &Ui) -> Vec<(String, usize, usize)> {
        let id = ui.scope_id().with("artists_cache");
        let len = self.ctl.library.len();
        if let Some((cached_len, items)) = ui.ctx().data_mut(|d| d.get_temp::<(usize, Vec<(String, usize, usize)>)>(id))
            && cached_len == len
        {
            return items;
        }
        let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
        for (index, track) in self.ctl.library.iter().enumerate() {
            for artist in &track.artists {
                counts.entry(artist.as_str()).or_insert((0, index)).0 += 1; // индекс запоминается у первого трека
            }
        }
        let mut items: Vec<(String, usize, usize)> = counts.into_iter().map(|(a, (n, first))| (a.to_string(), n, first)).collect();
        items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        items.truncate(ARTISTS_COUNT);
        ui.ctx().data_mut(|d| d.insert_temp(id, (len, items.clone())));
        items
    }
}
