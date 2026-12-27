//! Пользовательские плейлисты используют общую страницу с анимированной шапкой в обеих темах.
use super::playlist_page::PageSource;
use crate::app::{McrateApp, View};
use crate::theme::Theme;

impl McrateApp {
    pub(crate) fn collection_playlist_view(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(id) = self.open_playlist.filter(|id| self.ctl.playlists.get(*id).is_some()) else {
            self.open_playlist = None;
            self.view = View::Home;
            return;
        };
        self.playlist_page(ui, theme, PageSource::Playlist(id));
    }
}
