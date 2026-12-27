//! Левая панель «Моя медиатека»: свои коллекции, плейлисты и подписки одним списком (вместо прежнего экрана «Библиотека»).
//!
//! Сверху заголовок с кнопкой «+», плашки-фильтры («Плейлисты», «Исполнители»), поиск по медиатеке и порядок списка.
//! Ниже строки: обложка, название и подпись. Что показывать и как фильтровать, решает `library_entries`; здесь только
//! данные приложения и рисование. В узкой панели остаются обложки без подписей (название в подсказке).

mod lens;
use egui::{
    Align2, CornerRadius, CursorIcon, FontId, Rect, ScrollArea, Sense, TextEdit, Ui, Vec2, pos2, scroll_area::ScrollBarVisibility, vec2,
};
use mcrate_core::ArtistRef;

use super::layout::rail_scroll_area;
use super::library_entries::{Chip, Entry, EntryKind, Target, visible};
use super::playlists::{PlaylistDialog, tracks_count_text};
use super::ripple;
use super::track_menu::{MENU_WIDTH, glass_frame, m3_frame, menu_item};
use super::widgets::{
    IconButton, artist_avatar, collage_sample, elided, icon_button, playlist_cover, press_content, press_layout, press_rect,
};
use crate::app::{McrateApp, View};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::Theme;

/// Высота строки списка и отступ обложки от её края, px.
const ROW_HEIGHT: f32 = 60.0;
const ROW_INSET: f32 = 8.0;
/// Сторона обложки: строка минус отступы, px.
const COVER_SIZE: f32 = ROW_HEIGHT - ROW_INSET * 2.0;
/// Скругление плитки обложки (плейлист или своя коллекция) и строки; строка концентрична обложке.
const COVER_RADIUS: f32 = crate::theme::radius::MEDIUM as f32;
const ROW_RADIUS: f32 = COVER_RADIUS + ROW_INSET;
/// Зазор между строками и между обложкой и текстом, px.
const ROW_GAP: f32 = 2.0;
const TEXT_GAP: f32 = 12.0;
/// Размер названия и подписи, px.
const TITLE_SIZE: f32 = 14.0;
const NOTE_SIZE: f32 = 12.0;
const TEXT_LINE_GAP: f32 = 2.0;
/// Высота строки заголовка («Моя медиатека» и «+»), px, и диаметр кнопки «+».
const HEADER_HEIGHT: f32 = 44.0;
const ADD_DIAMETER: f32 = 36.0;
/// Высота плашки-фильтра и её боковой отступ, px.
const CHIP_HEIGHT: f32 = 32.0;
const CHIP_PAD: f32 = 11.0;
const CHIP_GAP: f32 = 6.0;
/// Высота строки с поиском и порядком списка, px.
const TOOLS_HEIGHT: f32 = 36.0;
/// За сколько секунд проявляется подсветка под курсором.
const HOVER_SECS: f32 = 0.16;
/// Диаметр круга-обложки в узкой панели: как у кнопки настроек в верхней панели, px.
const COMPACT_ITEM_DIAMETER: f32 = 40.0;
/// Высота строки в узкой панели: как у пункта навигации, чтобы обложки встали в один столбец, px.
const COMPACT_ROW_HEIGHT: f32 = 48.0;
/// Размер значка на плитке своей коллекции, px.
const TILE_ICON: f32 = 24.0;

impl McrateApp {
    /// Содержимое левой панели. `compact`: узкая панель (только обложки).
    pub(crate) fn rail_view(&mut self, ui: &mut Ui, theme: &Theme, compact: bool) {
        if theme.glass_active() {
            lens::reset(ui);
        }
        // Профиль автора запоминаем, как только страница автора его загрузила: по нему в списке рисуется аватар.
        if let Some(info) = self.ctl.artist_page().and_then(|page| page.info.ready().cloned()) {
            self.ctl.remember_artist_profile(info);
        }
        // «Сейчас играет» не раздел: пока он открыт, выбрана запись, с которой его открыли.
        let nav_view = if self.view == View::NowPlaying { self.view_before_np } else { self.view };
        let entries = self.library_entries();
        let opened = if compact {
            self.library_compact(ui, theme, &entries, nav_view)
        } else {
            self.library_header(ui, theme);
            self.library_chips(ui, theme);
            self.library_tools(ui, theme);
            self.library_list(ui, theme, &entries, nav_view)
        };
        if let Some(target) = opened {
            self.open_library_target(target);
        }
    }

    /// Все записи медиатеки в исходном порядке: свои коллекции, плейлисты, подписки.
    fn library_entries(&self) -> Vec<Entry> {
        let collection = |target, title: &str, count: usize| Entry {
            target,
            kind: EntryKind::Collection,
            title: title.into(),
            subtitle: format!("Коллекция · {}", tracks_count_text(count)),
            pinned: true,
        };
        let mut entries = vec![
            Entry {
                subtitle: format!("Плейлист · {}", tracks_count_text(self.ctl.likes.items().len())),
                ..collection(Target::Liked, "Понравившиеся", 0)
            },
            collection(Target::Downloaded, "Скачанные", self.ctl.downloaded.len()),
            collection(Target::Local, "Локальная коллекция", self.ctl.library.len()),
        ];
        for playlist in self.ctl.playlists.list() {
            entries.push(Entry {
                target: Target::Playlist(playlist.id),
                kind: EntryKind::Playlist,
                title: playlist.name.clone(),
                subtitle: format!("Плейлист · {}", tracks_count_text(playlist.tracks.len())),
                pinned: self.ctl.playlists.is_pinned(playlist.id),
            });
        }
        for (index, sub) in self.ctl.subscriptions.items().iter().enumerate() {
            entries.push(Entry {
                target: Target::Artist(index),
                kind: EntryKind::Artist,
                title: sub.name.clone(),
                subtitle: "Исполнитель".into(),
                pinned: false,
            });
        }
        entries
    }

    /// Открывает экран записи.
    fn open_library_target(&mut self, target: Target) {
        match target {
            Target::Liked => self.view = View::CollectionLiked,
            Target::Downloaded => self.view = View::CollectionDownloaded,
            Target::Local => self.view = View::Library,
            Target::Playlist(id) => {
                self.open_playlist = Some(id);
                self.view = View::CollectionPlaylist;
            }
            Target::Artist(index) => {
                if let Some(artist) = self.subscription_artist(index) {
                    self.open_artist(artist);
                }
            }
        }
    }

    /// Автор подписки по номеру: первая страница с id (по ней открывается автор), иначе только имя.
    fn subscription_artist(&self, index: usize) -> Option<ArtistRef> {
        let sub = self.ctl.subscriptions.items().get(index)?;
        let found = sub.refs.iter().find(|r| r.id.is_some()).cloned();
        Some(found.unwrap_or_else(|| ArtistRef::new(sub.name.clone(), mcrate_core::ProviderKind::Local, None)))
    }

    /// Выбрана ли запись: открыт её экран.
    fn library_target_selected(&self, nav_view: View, target: Target) -> bool {
        match target {
            Target::Liked => nav_view == View::CollectionLiked,
            Target::Downloaded => nav_view == View::CollectionDownloaded,
            Target::Local => nav_view == View::Library,
            Target::Playlist(id) => nav_view == View::CollectionPlaylist && self.open_playlist == Some(id),
            Target::Artist(index) => {
                nav_view == View::Artist
                    && self
                        .open_artist
                        .as_ref()
                        .zip(self.ctl.subscriptions.items().get(index))
                        .is_some_and(|(open, sub)| open.name == sub.name)
            }
        }
    }

    /// «Моя медиатека» и кнопка «+» (новый плейлист).
    fn library_header(&mut self, ui: &mut Ui, theme: &Theme) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_HEIGHT), Sense::hover());
        ui.painter().text(
            pos2(row.left() + ROW_INSET, row.center().y),
            Align2::LEFT_CENTER,
            "Моя медиатека",
            FontId::new(16.0, if theme.glass_active() { fonts::bold() } else { fonts::semibold() }),
            theme.palette.on_surface,
        );
        let button = Rect::from_center_size(pos2(row.right() - ADD_DIAMETER / 2.0, row.center().y), Vec2::splat(ADD_DIAMETER));
        let add = ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| {
            icon_button(ui, theme, IconButton::new(Icon::Plus, ADD_DIAMETER, "Новый плейлист"))
        });
        if add.inner.clicked() {
            self.playlist_dialog = Some(PlaylistDialog::Create { text: String::new(), then_add: None });
        }
    }

    /// Плашки-фильтры «Плейлисты» и «Исполнители». Не помещаются в узкую панель: ряд листается вбок, как в Spotify.
    fn library_chips(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.add_space(4.0);
        ScrollArea::horizontal()
            .id_salt("library_chips")
            .auto_shrink([false, true])
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = CHIP_GAP;
                    ui.add_space(ROW_INSET);
                    for chip in Chip::ALL {
                        if chip_button(ui, theme, chip.label(), self.library.chip == Some(chip)).clicked() {
                            self.library.toggle_chip(chip);
                        }
                    }
                });
            });
        ui.add_space(8.0);
    }

    /// Поиск по медиатеке слева и порядок списка справа.
    fn library_tools(&mut self, ui: &mut Ui, theme: &Theme) {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), TOOLS_HEIGHT), Sense::hover());
        let p = &theme.palette;
        let search_button = Rect::from_center_size(pos2(row.left() + TOOLS_HEIGHT / 2.0, row.center().y), Vec2::splat(TOOLS_HEIGHT));
        let sort_text = self.library.sort.label();
        let sort_galley =
            ui.painter().layout_no_wrap(sort_text.to_owned(), FontId::new(NOTE_SIZE + 1.0, fonts::semibold()), p.on_surface_variant);
        let sort_rect = Rect::from_min_size(
            pos2(row.right() - sort_galley.size().x - ROW_INSET, row.center().y - TOOLS_HEIGHT / 2.0),
            vec2(sort_galley.size().x + ROW_INSET, TOOLS_HEIGHT),
        );

        if self.library.search_open {
            let field =
                Rect::from_min_max(pos2(row.left() + ROW_INSET, row.top() + 2.0), pos2(sort_rect.left() - ROW_INSET, row.bottom() - 2.0));
            let edit =
                ui.put(field, TextEdit::singleline(&mut self.library.query).hint_text("Поиск в медиатеке").desired_width(field.width()));
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.library.query.clear();
                self.library.search_open = false;
            }
            if !edit.has_focus() && self.library.query.is_empty() && !edit.lost_focus() {
                edit.request_focus(); // сразу после открытия курсор в поле
            }
        } else {
            let resp = ui.interact(search_button, ui.scope_id().with("library_search"), Sense::click());
            let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), HOVER_SECS);
            ui.painter().add(ripple::hover_light(ui.ctx(), theme, search_button, TOOLS_HEIGHT / 2.0, hover));
            icons::paint(theme, ui.painter(), Icon::Search, search_button.center(), 20.0, p.on_surface_variant);
            if crate::ui::tooltip::tip(resp, theme, "Поиск в медиатеке").on_hover_cursor(CursorIcon::PointingHand).clicked()
            {
                self.library.search_open = true;
            }
        }

        let resp = ui.interact(sort_rect, ui.scope_id().with("library_sort"), Sense::click());
        let color = if resp.hovered() { p.on_surface } else { p.on_surface_variant };
        ui.painter().text(
            pos2(sort_rect.right() - ROW_INSET / 2.0, sort_rect.center().y),
            Align2::RIGHT_CENTER,
            sort_text,
            FontId::new(NOTE_SIZE + 1.0, fonts::semibold()),
            color,
        );
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.library.sort = self.library.sort.next();
        }
        ui.add_space(4.0);
    }

    /// Прокручиваемый список. Возвращает запись, по которой кликнули.
    fn library_list(&mut self, ui: &mut Ui, theme: &Theme, entries: &[Entry], nav_view: View) -> Option<Target> {
        let shown = visible(entries, &self.library);
        if shown.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
            let text = if entries.is_empty() { "Пока пусто" } else { "Ничего не найдено" };
            ui.painter().text(
                pos2(rect.left() + ROW_INSET, rect.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(NOTE_SIZE),
                theme.palette.on_surface_variant,
            );
            return None;
        }
        let mut clicked = None;
        ui.scope(|ui| {
            // `show_rows` прибавляет к высоте строки вертикальный зазор из стиля: задаём его заранее.
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            let area = ScrollArea::vertical()
                .max_height(ui.available_height())
                .auto_shrink([false, false])
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            rail_scroll_area(ui, "library_list", area, |area, ui| {
                area.show_rows(ui, ROW_HEIGHT, shown.len(), |ui, range| {
                    clicked = self.library_rows(ui, theme, &shown[range], nav_view, false);
                })
            });
        });
        clicked
    }

    /// Узкая панель: столбик обложек, название в подсказке. Возвращает запись, по которой кликнули.
    fn library_compact(&mut self, ui: &mut Ui, theme: &Theme, entries: &[Entry], nav_view: View) -> Option<Target> {
        ui.add_space(HEADER_HEIGHT / 2.0);
        let shown = visible(entries, &self.library);
        let mut clicked = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            let area = ScrollArea::vertical()
                .max_height(ui.available_height())
                .auto_shrink([false, false])
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            rail_scroll_area(ui, "library_list_compact", area, |area, ui| {
                area.show_rows(ui, COMPACT_ROW_HEIGHT, shown.len(), |ui, range| {
                    clicked = self.library_rows(ui, theme, &shown[range], nav_view, true);
                })
            });
        });
        clicked
    }

    fn library_rows(&mut self, ui: &mut Ui, theme: &Theme, entries: &[&Entry], nav_view: View, compact: bool) -> Option<Target> {
        let mut rows = Vec::new();
        let mut clicked = None;
        for &entry in entries {
            let selected = self.library_target_selected(nav_view, entry.target);
            let resp = if compact { self.compact_entry(ui, theme, entry, selected) } else { self.entry_row(ui, theme, entry, selected) };
            self.playlist_context_menu(theme, entry, &resp);
            if theme.glass_active() {
                rows.push((entry, resp, selected));
            } else if resp.clicked() {
                clicked = Some(entry.target);
            }
        }
        if theme.glass_active() { lens::select(ui, theme, compact, &rows) } else { clicked }
    }

    /// Меню привязано к id плейлиста, а не к позиции в прокручиваемом списке или названию.
    fn playlist_context_menu(&mut self, theme: &Theme, entry: &Entry, resp: &egui::Response) {
        let Target::Playlist(id) = entry.target else { return };
        let frame = if theme.glass_active() { glass_frame(theme) } else { m3_frame(theme) };
        egui::Popup::context_menu(resp).id(egui::Id::unique(("library_playlist_menu", id))).frame(frame).show(|ui| {
            ui.set_width(MENU_WIDTH);
            ui.spacing_mut().item_spacing.y = 0.0;
            let Some(playlist) = self.ctl.playlists.get(id) else { return };
            let favorite = self.ctl.playlists.is_favorite(id);
            let play = ui.add_enabled_ui(!playlist.tracks.is_empty(), |ui| menu_item(ui, theme, Icon::Play, "Слушать")).inner;
            if play {
                self.ctl.play_list(playlist.tracks.clone(), 0);
            } else if menu_item(ui, theme, Icon::Pin, if entry.pinned { "Открепить" } else { "Закрепить" }) {
                self.ctl.playlists.toggle_pin(id);
            } else if menu_item(
                ui,
                theme,
                if favorite { Icon::Heart } else { Icon::HeartOutline },
                if favorite { "Убрать из избранного" } else { "В избранное" },
            ) {
                self.ctl.playlists.toggle_favorite(id);
            } else if menu_item(ui, theme, Icon::Edit, "Переименовать") {
                self.playlist_dialog = Some(PlaylistDialog::Rename { id, text: entry.title.clone() });
            } else if menu_item(ui, theme, Icon::Trash, "Удалить плейлист") {
                self.playlist_dialog = Some(PlaylistDialog::Delete(id));
            } else {
                return;
            }
            ui.close();
        });
    }

    fn entry_row(&self, ui: &mut Ui, theme: &Theme, entry: &Entry, selected: bool) -> egui::Response {
        let sense = if theme.glass_active() { Sense::click_and_drag() } else { Sense::click() };
        let (base, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), sense);
        let rect = if theme.glass_active() { base } else { press_rect(ui, resp.id, &resp, base) };
        let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), HOVER_SECS);
        if !theme.glass_active() || !ui.input(|i| i.pointer.primary_down() || i.pointer.primary_released()) {
            ui.painter().add(ripple::hover_light(ui.ctx(), theme, rect, ROW_RADIUS, hover));
        }
        ripple::state_layer(ui, theme, ui.painter(), &resp, rect, ROW_RADIUS);

        let (area, shift) = press_layout(theme, base, rect);
        press_content(ui, shift, |ui| {
            let cover = Rect::from_min_size(pos2(area.left() + ROW_INSET, area.center().y - COVER_SIZE / 2.0), Vec2::splat(COVER_SIZE));
            self.paint_entry_cover(ui, theme, entry, cover);
            paint_row_text(ui, theme, entry, (area, cover.right() + TEXT_GAP), selected);
        });

        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &entry.title));
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }

    /// Обложка записи в узкой панели. Нажимается и вдавливается сама обложка; выбранную обводит акцентное кольцо.
    fn compact_entry(&self, ui: &mut Ui, theme: &Theme, entry: &Entry, selected: bool) -> egui::Response {
        let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), COMPACT_ROW_HEIGHT), Sense::hover());
        let base = Rect::from_center_size(slot.center(), Vec2::splat(COMPACT_ITEM_DIAMETER));
        let id = ui.scope_id().with(("library_compact", entry.target));
        let resp = ui.interact(base, id, if theme.glass_active() { Sense::click_and_drag() } else { Sense::click() });
        let rect = if theme.glass_active() { base } else { press_rect(ui, resp.id, &resp, base) };
        self.paint_entry_cover(ui, theme, entry, rect);
        if selected && !theme.glass_active() {
            let ring = egui::Stroke::new(2.0, theme.palette.primary);
            ui.painter().rect_stroke(rect.expand(3.0), COVER_RADIUS + 3.0, ring, egui::StrokeKind::Inside);
        }
        crate::ui::tooltip::tip(resp, theme, &entry.title).on_hover_cursor(CursorIcon::PointingHand)
    }

    /// Обложка записи: плитка со значком у своих коллекций, коллаж у плейлиста, круглый аватар у автора.
    fn paint_entry_cover(&self, ui: &mut Ui, theme: &Theme, entry: &Entry, rect: Rect) {
        let p = &theme.palette;
        let tile = |ui: &mut Ui, icon: Icon| {
            if theme.glass_active() {
                crate::theme::glass::relief(ui, theme, rect, COVER_RADIUS, p.primary_container);
            } else {
                ui.painter().rect_filled(rect, COVER_RADIUS, p.primary_container);
            }
            icons::paint(theme, ui.painter(), icon, rect.center(), TILE_ICON, p.on_primary_container);
        };
        match entry.target {
            Target::Liked => tile(ui, Icon::Heart),
            Target::Downloaded => tile(ui, Icon::Download),
            Target::Local => tile(ui, Icon::Folder),
            Target::Playlist(id) => {
                let sample = self.ctl.playlists.get(id).map(|playlist| collage_sample(&playlist.tracks)).unwrap_or_default();
                playlist_cover(ui, theme, rect, (&entry.title, &sample), COVER_RADIUS);
            }
            Target::Artist(index) => {
                let avatar = self.subscription_artist(index).and_then(|artist| self.ctl.artist_photo(&artist));
                artist_avatar(ui, theme, rect, avatar.as_deref(), &entry.title, rect.width() / 2.0);
            }
        }
    }
}

/// Плашка-фильтр: выбранная светлая, остальные тёмные. Возвращает ответ (клик переключает фильтр).
fn chip_button(ui: &mut Ui, theme: &Theme, label: &str, selected: bool) -> egui::Response {
    let p = &theme.palette;
    let font = FontId::new(12.5, fonts::semibold());
    let text_color = if selected { p.surface } else { p.on_surface };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, text_color);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + CHIP_PAD * 2.0, CHIP_HEIGHT), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), HOVER_SECS);
    let fill = if selected { p.on_surface } else { p.surface_container_high };
    let rect = if theme.glass_active() {
        let shown = press_rect(ui, resp.id, &resp, rect);
        crate::theme::glass::relief(ui, theme, shown, shown.height() * 0.5, fill);
        shown
    } else {
        ui.painter().rect_filled(rect, CornerRadius::same((CHIP_HEIGHT / 2.0) as u8), fill);
        rect
    };
    if !selected {
        ui.painter().add(ripple::hover_light(ui.ctx(), theme, rect, CHIP_HEIGHT / 2.0, hover));
    }
    ui.painter().galley(pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, text_color);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Название (у выбранной записи акцентным цветом) и подпись под ним, вместе по центру строки.
fn paint_row_text(ui: &Ui, theme: &Theme, entry: &Entry, (rect, left): (Rect, f32), selected: bool) {
    let p = &theme.palette;
    let max_w = (rect.right() - ROW_INSET - left).max(0.0);
    let title_color = if selected { p.primary } else { p.on_surface };
    let title_font = if theme.glass_active() {
        FontId::new(TITLE_SIZE, if selected { fonts::bold() } else { fonts::semibold() })
    } else if selected {
        FontId::new(TITLE_SIZE, fonts::semibold())
    } else {
        FontId::proportional(TITLE_SIZE)
    };
    let title = elided(ui.painter(), &entry.title, title_font, title_color, max_w);
    let pinned = entry.pinned && entry.kind == EntryKind::Playlist;
    let pin_width = if pinned { 18.0 } else { 0.0 };
    let note = elided(ui.painter(), &entry.subtitle, FontId::proportional(NOTE_SIZE), p.on_surface_variant, (max_w - pin_width).max(0.0));
    let block = title.size().y + TEXT_LINE_GAP + note.size().y;
    let top = rect.center().y - block * 0.5;
    let note_top = top + title.size().y + TEXT_LINE_GAP;
    ui.painter().galley(pos2(left, top), title, title_color);
    if pinned {
        icons::paint_centered(theme, ui.painter(), Icon::Pin, pos2(left + 7.0, note_top + note.size().y * 0.5), 14.0, p.primary);
    }
    ui.painter().galley(pos2(left + pin_width, note_top), note, p.on_surface_variant);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_is_concentric_with_the_row() {
        // Внешний радиус строки = радиус обложки + отступ между их краями.
        assert_eq!(COVER_RADIUS + ROW_INSET, ROW_RADIUS);
        assert_eq!(COVER_SIZE + ROW_INSET * 2.0, ROW_HEIGHT);
    }
}
