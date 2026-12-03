//! Экраны автора и альбома: пока только заглушки, чтобы эти места уже существовали в навигации (`nav_history`).
//!
//! Настоящий экран автора делает фаза 5 (T-04), вид альбома и плейлиста сервиса живёт в `ui/library.rs`
//! (`TrackCollectionKind`, см. правило в `CLAUDE.md`). Открыть эти экраны пока ничто не может, так что заглушки
//! никто не увидит: они нужны, чтобы `match` по `View` собирался.

use crate::app::McrateApp;
use crate::theme::Theme;
use egui::{RichText, Ui};

impl McrateApp {
    /// Экран автора (заглушка до T-04).
    pub(crate) fn artist_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let name = self.open_artist.as_ref().map_or("", |a| a.name.as_str()).to_owned();
        pending(ui, theme, &name);
    }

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
