//! Экран альбома: пока только заглушка, чтобы это место уже существовало в навигации (`nav_history`).
//!
//! Экран автора живёт в `ui/artist.rs`. Вид альбома и плейлиста сервиса будет жить в `ui/library.rs`
//! (`TrackCollectionKind`, см. правило в `CLAUDE.md`). Пока он не сделан, заглушка видна по клику на альбом автора
//! или на название трека.

use crate::app::McrateApp;
use crate::theme::Theme;
use egui::{RichText, Ui};

impl McrateApp {
    /// Альбом или плейлист сервиса (заглушка до переноса в `ui/library.rs`).
    pub(crate) fn album_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let title = self.open_album.as_ref().map_or("", |a| a.title.as_str()).to_owned();
        pending(ui, theme, &title);
    }
}

/// Название и пометка «скоро» по центру.
fn pending(ui: &mut Ui, theme: &Theme, title: &str) {
    let p = &theme.palette;
    ui.vertical_centered(|ui| {
        ui.add_space(80.0);
        ui.label(RichText::new(title).size(22.0).strong().color(p.on_surface));
        ui.add_space(6.0);
        ui.label(RichText::new("Скоро").color(p.on_surface_variant));
    });
}
