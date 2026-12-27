//! Категории выдачи в порядке горизонтального перехода.
use super::settings::controls::segmented_choice;
use crate::theme::Theme;
use egui::Ui;

#[derive(Default, Debug, Copy, Clone, Hash, PartialEq, Eq)]
pub(super) enum Category {
    #[default]
    Tracks,
    Artists,
    Albums,
    Playlists,
}

impl Category {
    pub(super) const ALL: [Self; 4] = [Self::Tracks, Self::Artists, Self::Albums, Self::Playlists];

    pub(super) fn picker(&mut self, ui: &mut Ui, theme: &Theme) -> usize {
        let mut index = Self::ALL.iter().position(|c| c == self).unwrap_or_default();
        segmented_choice(
            ui,
            theme,
            ui.make_persistent_id("categories"),
            ui.available_width(),
            &["Треки", "Исполнители", "Альбомы", "Плейлисты"],
            &mut index,
        );
        *self = Self::ALL[index];
        index
    }
}
