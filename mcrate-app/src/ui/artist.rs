//! Экран автора: шапка (аватар, сведения, «Слушать» и «Перемешать»), популярное, альбомы и все треки.
//!
//! Один экран для всех источников. Данные приходят из `mcrate_providers::ArtistPages` (см. `Controller::open_artist_page`):
//! у автора сервиса это ответы сервиса по частям, у своих файлов и у сервиса без ответа это треки, которые приложение
//! уже знает. Часть, которой у источника нет (у своих файлов нет «популярного» и альбомов), просто не рисуется.
//!
//! Рисование только читает страницу (`&self`), а нажатия складываются в `ArtistAction` и выполняются после кадра:
//! страница лежит в контроллере, и менять его, пока она занята отрисовкой, нельзя.

use egui::{Align2, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Ui, Vec2, vec2};
use mcrate_core::{AlbumKind, AlbumRef, ArtistRef, PlaylistInfo, ProviderKind, Track};
use mcrate_providers::{ArtistPage, Problem};

use super::components::{back_header, empty_state, empty_state_top_space, same_track_as, track_list};
use super::format::followers_text;
use super::layout::{TRACK_LIST_MAX_WIDTH, centered_column, pane_scroll, rows_in_view, scroll_end_padding};
use super::playlists::tracks_count_text;
use super::widgets::{ButtonKind, apply_list_gap, cover_tile, loading_indicator, pill_button, track_cover};
use crate::app::{McrateApp, View};
use crate::controller::provider_label;
use crate::icons::Icon;
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};

/// Сторона круглого аватара в шапке, px.
const AVATAR_SIZE: f32 = 96.0;
/// Сколько популярных треков показываем сверху (весь список лежит ниже, в «Все треки»).
const TOP_SHOWN: usize = 5;
/// Высота строки альбома, px.
const ALBUM_ROW_H: f32 = 64.0;
/// Сторона обложки-заглушки в строке альбома, px.
const ALBUM_COVER: f32 = 48.0;
/// Отступ содержимого строки альбома от её краёв, px.
const ALBUM_INSET: f32 = 8.0;
/// Прозрачность плашки под курсором (из 255), как у строк плейлистов.
const ALBUM_HOVER_ALPHA: u8 = 20;

/// Какой из двух списков треков на экране.
#[derive(Clone, Copy)]
enum ListKind {
    /// Популярное.
    Top,
    /// Все треки автора.
    All,
}

/// Что нажал пользователь на экране автора.
enum ArtistAction {
    /// Играть список с трека под этим номером.
    Play(ListKind, usize),
    /// Играть список вперемешку.
    Shuffle(ListKind),
    /// Открыть альбом или плейлист автора.
    Album(AlbumRef),
    /// Загрузить страницу заново после ошибки.
    Retry,
}

impl McrateApp {
    /// Экран автора. Что именно открыто, хранит `open_artist`, а данные загружает контроллер.
    pub(crate) fn artist_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(artist) = self.open_artist.clone() else {
            self.view = View::Home;
            return;
        };
        self.ctl.open_artist_page(&artist);
        let (back, action) = self.artist_screen(ui, theme, &artist);
        if back {
            self.navigate_up();
        }
        if let Some(action) = action {
            self.run_artist_action(action);
        }
    }

    /// Рисует весь экран. Возвращает, нажали ли «назад», и действие, если по чему-то кликнули.
    fn artist_screen(&self, ui: &mut Ui, theme: &Theme, artist: &ArtistRef) -> (bool, Option<ArtistAction>) {
        let (mut back, mut action) = (false, None);
        let Some(page) = self.ctl.artist_page() else { return (back, action) };
        centered_column(ui, f32::INFINITY, |ui| {
            back = back_header(ui, theme, &artist.name);
            ui.add_space(6.0);
            action = artist_head(ui, theme, page);
            ui.add_space(6.0);
            pane_scroll(ui, self.bleed.below_header(), ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
                    action = self.artist_sections(ui, theme, page).or(action.take());
                    scroll_end_padding(ui, self.bottom_inset);
                })
            });
        });
        (back, action)
    }

    /// Выполняет действие после кадра. Копия очереди делается только по клику, не каждый кадр.
    fn run_artist_action(&mut self, action: ArtistAction) {
        match action {
            ArtistAction::Play(kind, index) => {
                let tracks = self.artist_list(kind);
                self.ctl.play_list(tracks, index);
            }
            ArtistAction::Shuffle(kind) => {
                // «Перемешать» включает перемешивание, а не переключает его: повторное нажатие не должно его выключать.
                if !self.ctl.queue.shuffle() {
                    self.ctl.toggle_shuffle();
                }
                let tracks = self.artist_list(kind);
                self.ctl.play_list(tracks, 0);
            }
            ArtistAction::Album(album) => self.open_album(album),
            ArtistAction::Retry => self.ctl.reload_artist_page(),
        }
    }

    /// Копия одного из списков треков автора (пустая, если списка нет).
    fn artist_list(&self, kind: ListKind) -> Vec<Track> {
        let Some(page) = self.ctl.artist_page() else { return Vec::new() };
        let list = match kind {
            ListKind::Top => page.top.ready(),
            ListKind::All => page.tracks.ready(),
        };
        list.cloned().unwrap_or_default()
    }

    /// Содержимое под шапкой: пояснение, популярное, альбомы, все треки (или загрузка и пустое состояние).
    fn artist_sections(&self, ui: &mut Ui, theme: &Theme, page: &ArtistPage) -> Option<ArtistAction> {
        let mut action = notice(ui, theme, page);
        let top = page.top.ready().map(Vec::as_slice).unwrap_or_default();
        let all = page.tracks.ready().map(Vec::as_slice).unwrap_or_default();
        let albums = page.playlists.ready().map(Vec::as_slice).unwrap_or_default();

        if !top.is_empty() {
            section_title(ui, theme, "Популярное", None);
            let shown = &top[..top.len().min(TOP_SHOWN)];
            if let Some(i) = self.artist_track_rows(ui, theme, shown, "artist_top") {
                action = Some(ArtistAction::Play(ListKind::Top, i));
            }
            ui.add_space(14.0);
        }
        if !albums.is_empty() {
            section_title(ui, theme, "Альбомы и плейлисты", Some(albums.len()));
            for album in albums {
                if album_row(ui, theme, album) {
                    action = Some(ArtistAction::Album(album.to_ref()));
                }
            }
            ui.add_space(14.0);
        }
        if !all.is_empty() {
            section_title(ui, theme, if top.is_empty() { "Треки" } else { "Все треки" }, Some(all.len()));
            if let Some(i) = self.artist_track_rows(ui, theme, all, "artist_all") {
                action = Some(ArtistAction::Play(ListKind::All, i));
            }
        }
        if page.is_loading() {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                loading_indicator(ui, theme, 36.0);
            });
        } else if top.is_empty() && all.is_empty() && albums.is_empty() {
            let top_space = empty_state_top_space(ui.available_height(), self.bottom_inset);
            let (headline, text) = empty_texts(page.artist.provider);
            empty_state(ui, theme, top_space, Icon::Note, headline, text);
        }
        action
    }

    /// Строки треков (видимые, см. `rows_in_view`). `id`: у двух списков на одном экране разные номера областей,
    /// иначе один и тот же трек в «Популярном» и в «Всех треках» делил бы нажатие сам с собой.
    fn artist_track_rows(&self, ui: &mut Ui, theme: &Theme, items: &[Track], id: &str) -> Option<usize> {
        ui.push_id(id, |ui| {
            centered_column(ui, TRACK_LIST_MAX_WIDTH, |ui| {
                apply_list_gap(ui, theme);
                let current = self.ctl.now.as_ref().map(|t| (t.id.clone(), t.provider));
                let playing = self.ctl.is_playing();
                let is_current = |track: &Track| same_track_as(current.as_ref(), track);
                rows_in_view(ui, items.len(), theme.list_item_height(2), |ui, range| {
                    track_list(ui, theme, range.map(|i| (i, &items[i])), items.len(), is_current, playing)
                })
            })
        })
        .inner
    }
}

/// Шапка: круглый аватар, строка сведений и кнопки воспроизведения.
fn artist_head(ui: &mut Ui, theme: &Theme, page: &ArtistPage) -> Option<ArtistAction> {
    let mut action = None;
    let playable = main_list(page);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(AVATAR_SIZE), Sense::hover());
        avatar(ui, theme, rect, page);
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(subtitle(page)).color(theme.palette.on_surface_variant));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(playable.is_some(), |ui| {
                    let play = pill_button(ui, theme, "Слушать", Some(Icon::Play), ButtonKind::Filled).clicked();
                    let shuffle = pill_button(ui, theme, "Перемешать", Some(Icon::Shuffle), ButtonKind::Tonal).clicked();
                    if let Some(kind) = playable {
                        if play {
                            action = Some(ArtistAction::Play(kind, 0));
                        } else if shuffle {
                            action = Some(ArtistAction::Shuffle(kind));
                        }
                    }
                });
            });
        });
    });
    action
}

/// Список, который играют «Слушать» и «Перемешать»: все треки, а если их нет, популярное. `None`: играть нечего.
fn main_list(page: &ArtistPage) -> Option<ListKind> {
    if page.tracks.ready().is_some_and(|tracks| !tracks.is_empty()) {
        Some(ListKind::All)
    } else if page.top.ready().is_some_and(|tracks| !tracks.is_empty()) {
        Some(ListKind::Top)
    } else {
        None
    }
}

/// Круглый аватар. Фото авторов в данных нет (у сервиса есть лишь адрес, а загрузчик обложек знает только треки),
/// поэтому, как у карточек автора на главной, на нём обложка его первого трека; нет треков: цветная заглушка.
fn avatar(ui: &mut Ui, theme: &Theme, rect: Rect, page: &ArtistPage) {
    let first = page.top.ready().and_then(|t| t.first()).or_else(|| page.tracks.ready().and_then(|t| t.first()));
    let radius = AVATAR_SIZE / 2.0;
    match first {
        Some(track) => track_cover(ui, theme, rect, track, radius),
        None => cover_tile(ui, theme, rect, &page.artist.name, radius),
    }
}

/// «SoundCloud · 1 234 подписчика · 12 треков»: то, что известно об авторе.
fn subtitle(page: &ArtistPage) -> String {
    let mut parts = vec![provider_label(page.artist.provider).to_string()];
    let info = page.info.ready();
    if let Some(followers) = info.and_then(|i| i.followers) {
        parts.push(followers_text(followers));
    }
    // Число треков от сервиса точнее длины списка (список мог прийти не весь), но у своих файлов оно только из списка.
    let count = info.and_then(|i| i.track_count).map(|n| n as usize).or_else(|| page.tracks.ready().map(Vec::len));
    if let Some(count) = count {
        parts.push(tracks_count_text(count));
    }
    parts.join(" · ")
}

/// Пояснение над списками, если треки взяты не у сервиса. Возвращает «Повторить», когда это имеет смысл.
fn notice(ui: &mut Ui, theme: &Theme, page: &ArtistPage) -> Option<ArtistAction> {
    let problem = page.problem.as_ref()?;
    let (text, retry) = match problem {
        Problem::ServiceMissing => ("Сервис не подключён. Показаны треки автора, которые уже есть в приложении.".to_string(), false),
        Problem::Unsupported => ("Сервис не отдаёт треки автора. Показаны те, что уже есть в приложении.".to_string(), false),
        Problem::Failed(why) => (format!("Не удалось загрузить автора: {why}. Показаны треки, которые уже есть в приложении."), true),
    };
    ui.label(RichText::new(text).size(13.0).color(theme.palette.on_surface_variant));
    let mut action = None;
    if retry {
        ui.add_space(6.0);
        if pill_button(ui, theme, "Повторить", None, ButtonKind::Tonal).clicked() {
            action = Some(ArtistAction::Retry);
        }
    }
    ui.add_space(10.0);
    action
}

/// Заголовок раздела и, если задано, число элементов в нём.
fn section_title(ui: &mut Ui, theme: &Theme, title: &str, count: Option<usize>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(theme.text_size(TextRole::TitleLarge)).strong());
        if let Some(count) = count {
            ui.add_space(8.0);
            ui.label(RichText::new(count.to_string()).size(13.0).color(theme.palette.on_surface_variant));
        }
    });
    ui.add_space(8.0);
}

/// Что написать, когда у автора нет ни одного трека.
fn empty_texts(provider: ProviderKind) -> (&'static str, &'static str) {
    match provider {
        ProviderKind::Local => ("Треков не найдено", "Среди ваших файлов нет треков этого автора."),
        _ => ("Треков не найдено", "Сервис не вернул ни одного трека этого автора."),
    }
}

/// Строка альбома или плейлиста автора: плитка-заглушка, название и подпись. `true` при щелчке.
/// Обложка альбома пока заглушка: загрузчик обложек знает только треки (см. `covers.rs`).
fn album_row(ui: &mut Ui, theme: &Theme, album: &PlaylistInfo) -> bool {
    let p = &theme.palette;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ALBUM_ROW_H), Sense::click());
    let radius = theme.shape_radius(ShapeRole::Medium);
    if resp.hovered() && !resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(radius), with_alpha(p.on_surface, ALBUM_HOVER_ALPHA));
    }
    let cover = Rect::from_center_size(Pos2::new(rect.left() + ALBUM_INSET + ALBUM_COVER / 2.0, rect.center().y), Vec2::splat(ALBUM_COVER));
    cover_tile(ui, theme, cover, &album.id, f32::from(radius));
    let text_left = cover.right() + 14.0;
    let clip = Rect::from_min_max(Pos2::new(text_left, rect.top()), Pos2::new(rect.right() - ALBUM_INSET, rect.bottom()));
    let painter = ui.painter().with_clip_rect(clip);
    painter.text(
        Pos2::new(text_left, rect.center().y - 10.0),
        Align2::LEFT_CENTER,
        &album.title,
        FontId::proportional(theme.text_size(TextRole::TitleMedium)),
        p.on_surface,
    );
    painter.text(
        Pos2::new(text_left, rect.center().y + 12.0),
        Align2::LEFT_CENTER,
        album_caption(album),
        FontId::proportional(theme.text_size(TextRole::BodyMedium)),
        p.on_surface_variant,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// «Альбом · 12 треков» или «Плейлист · 3 трека».
fn album_caption(album: &PlaylistInfo) -> String {
    let kind = match album.kind {
        AlbumKind::Album => "Альбом",
        AlbumKind::Playlist => "Плейлист",
    };
    format!("{kind} · {}", tracks_count_text(album.track_count as usize))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcrate_providers::Part;

    fn page(artist: ArtistRef) -> ArtistPage {
        ArtistPage {
            artist,
            info: Part::Unsupported,
            top: Part::Unsupported,
            tracks: Part::Ready(Vec::new()),
            playlists: Part::Unsupported,
            from_known: true,
            problem: None,
        }
    }

    #[test]
    fn subtitle_of_local_artist_has_service_and_track_count_only() {
        let mut p = page(ArtistRef::new("Кино", ProviderKind::Local, None));
        p.tracks = Part::Ready(vec![Track::default(), Track::default()]);
        assert_eq!(subtitle(&p), "Свои файлы · 2 трека");
    }

    #[test]
    fn album_caption_names_kind_and_count() {
        let album = PlaylistInfo {
            provider: ProviderKind::SoundCloud,
            id: "1".into(),
            title: "Т".into(),
            kind: AlbumKind::Playlist,
            track_count: 3,
            cover_url: None,
        };
        assert_eq!(album_caption(&album), "Плейлист · 3 трека");
    }

    #[test]
    fn main_list_prefers_all_tracks_then_top_then_nothing() {
        let mut p = page(ArtistRef::new("А", ProviderKind::Local, None));
        assert!(main_list(&p).is_none(), "пустой список играть нельзя");
        p.top = Part::Ready(vec![Track::default()]);
        assert!(matches!(main_list(&p), Some(ListKind::Top)));
        p.tracks = Part::Ready(vec![Track::default()]);
        assert!(matches!(main_list(&p), Some(ListKind::All)));
    }
}
