//! Экран автора: шапка (аватар, сведения, «Слушать», «Перемешать» и «Подписаться»), популярное, альбомы и все треки.
//!
//! Один экран для всех источников. Данные приходят из `mcrate_providers::ArtistPages` (см. `Controller::open_artist_page`):
//! у автора сервиса это ответы сервиса по частям, у своих файлов и у сервиса без ответа это треки, которые приложение
//! уже знает. Если источник не предоставляет отдельный раздел (например, популярное у локальных файлов), экран
//! показывает понятное пустое состояние, не пытаясь самостоятельно строить эти данные в UI.
//!
//! Рисование только читает страницу (`&self`), а нажатия складываются в `ArtistAction` и выполняются после кадра:
//! страница лежит в контроллере, и менять его, пока она занята отрисовкой, нельзя.

use egui::{Align, FontId, Layout, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use mcrate_core::{AlbumKind, AlbumRef, ArtistRef, PlaylistInfo, ProviderKind, Track};
use mcrate_providers::{ArtistPage, Part, Problem};

use super::artist_swap::{Frame, Layer, Pose, Reach};
use super::components::{Tab, ease_in_out, same_track_as, tab_strip, track_list};
use super::format::{clamped_text, followers_text};
use super::home::{MediaCard, MediaCardInteraction, QUICK_CARD_HEIGHT, QUICK_CARD_WIDTH, media_card};
use super::layout::{Bleed, TRACK_LIST_MAX_WIDTH, centered_column, pane_scroll, rows_in_view, scroll_end_padding};
use super::library::{edge_fade_color, page_edge_fades};
use super::playlists::tracks_count_text;
use super::widgets::{
    ButtonKind, IconButton, apply_list_gap, artist_avatar, cover_tile, glass_icon_button, loading_indicator, pill_button, track_cover,
};
use crate::app::{McrateApp, View};
use crate::controller::provider_label;
use crate::icons::Icon;
use crate::theme::{TextRole, Theme};

/// Сторона круглого аватара в шапке, px.
const AVATAR_SIZE: f32 = 112.0;
/// Сколько строк описания автора показывает шапка (целиком оно в окне «Об исполнителе» правой панели).
const BIO_ROWS: usize = 2;
/// Ширина вкладок «Все», «Популярные», «Альбомы», px.
const TAB_WIDTHS: [f32; 3] = [62.0, 126.0, 92.0];
/// Отступ между шапкой автора и вкладками, px.
const HEAD_TABS_GAP: f32 = 10.0;
/// Отступ между вкладками и содержимым раздела, px.
const TABS_CONTENT_GAP: f32 = 8.0;
/// Верхний отступ перед сообщением пустого раздела, px.
const SECTION_MESSAGE_GAP: f32 = 24.0;
/// Верхний отступ перед индикатором загрузки раздела, px.
const SECTION_LOADING_GAP: f32 = 24.0;
/// Размер индикатора загрузки раздела, px.
const SECTION_LOADING_SIZE: f32 = 36.0;
/// Высота мини-шапки (кнопка «назад», аватар и ник), px.
const COMPACT_HEADER_HEIGHT: f32 = 56.0;
/// Пустое место сверху прокручиваемого содержимого: под ним лежит мини-шапка, пока большая шапка не прокручена, px.
const COMPACT_CONTENT_TOP: f32 = COMPACT_HEADER_HEIGHT + 6.0;
/// Радиус скругления правого нижнего угла мини-шапки (как у списка треков), px.
const COMPACT_PANEL_RADIUS: u8 = crate::theme::radius::LARGE;
/// Отступ справа от ника до края мини-шапки, px.
const COMPACT_PANEL_PADDING_END: f32 = 18.0;
/// Размер аватара в закреплённой строке автора, px.
const COMPACT_AVATAR_SIZE: f32 = 36.0;
/// Ширина фиксированной области кнопки «назад», px.
const COMPACT_HEADER_BACK_WIDTH: f32 = 48.0;
/// Участок прокрутки, на котором аватар успевает уменьшиться до размера мини-шапки и сдвинуться к своему месту, px.
/// Он короче пути подъёма, поэтому аватар становится маленьким ещё до того, как доберётся до строки с кнопкой «назад».
const DOCK_SCROLL_FACTOR: f32 = 2.5;
const COMPACT_AVATAR_SHRINK_DISTANCE: f32 = 110.0 * DOCK_SCROLL_FACTOR;
/// Участок прокрутки, на котором аватар доезжает до мини-шапки, px. Длиннее естественного пути подъёма (около 90 px):
/// аватар сначала идёт вместе с содержимым, а потом плавно тормозит у своего места, а не «щёлкает» в него.
const COMPACT_AVATAR_RISE_DISTANCE: f32 = 170.0 * DOCK_SCROLL_FACTOR;

/// Зазор между аватаром и ником в закреплённой строке, px.
const COMPACT_AVATAR_GAP: f32 = 10.0;

/// Выбранный раздел страницы автора. Это состояние представления: сами данные загружает `ArtistPages`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum ArtistSection {
    #[default]
    All,
    Popular,
    Albums,
}

impl ArtistSection {
    /// Разделы в порядке полосы вкладок. По этому порядку `artist_swap` выбирает сторону, куда едет смена.
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::Popular, Self::Albums];

    /// Номер раздела в `ALL` (он же номер вкладки).
    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

#[derive(Clone, Copy)]
enum ListKind {
    Top,
    All,
}

enum ArtistAction {
    Play(ListKind, usize),
    Shuffle(ListKind),
    SelectSection(ArtistSection),
    Album(AlbumRef),
    /// Переключить подписку на автора (звать `Controller::toggle_subscription` после кадра).
    ToggleFollow(ArtistRef),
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
        // Шаг времени смены разделов делаем тут (нужен `&mut self`); повторный вызов в том же кадре, как у Liquid Glass, ничего не двигает.
        let frame =
            self.artist_swap.step(artist_scope(&artist), self.artist_section.index(), self.frame_time, !theme.settings.reduce_motion);
        let (back, action) = self.artist_screen(ui, theme, &artist, frame);
        if back {
            self.navigate_up();
        }
        if let Some(action) = action {
            self.run_artist_action(action);
        }
    }

    /// Рисует страницу: одна прокручиваемая область на всю высоту и маленькая мини-шапка поверх неё.
    fn artist_screen(&self, ui: &mut Ui, theme: &Theme, artist: &ArtistRef, frame: Frame) -> (bool, Option<ArtistAction>) {
        let (mut back, mut action) = (false, None);
        let Some(page) = self.ctl.artist_page() else { return (back, action) };
        // Состояние подписки читаем до отрисовки: внутри замыканий `ui` держим только `bool`, а не `self.ctl`.
        let is_subscribed = self.ctl.is_subscribed(artist);
        centered_column(ui, f32::INFINITY, |ui| {
            // Мини-шапка рисуется поверх прокручиваемой области в её левом верхнем углу и места в раскладке не занимает:
            // вся высота колонки отдана содержимому, как у списка треков на всю страницу.
            let sticky_rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), COMPACT_HEADER_HEIGHT));

            let scroll =
                ScrollArea::vertical().id_salt(("artist_section", &artist.name, artist.provider, &artist.id)).auto_shrink([false, false]);
            // Где в этом кадре лежит большой аватар. Сам он в содержимом не рисуется: его рисует мини-шапка
            // и по мере прокрутки уменьшает и переносит на своё место, так что это один и тот же аватар.
            let mut head_avatar = Rect::NOTHING;
            let output = pane_scroll(ui, self.bleed, scroll, |area, ui| {
                area.show_viewport(ui, |ui, viewport| {
                    let offset = viewport.top().max(0.0);
                    // Под мини-шапкой в начале прокрутки оставляем место, чтобы она не закрывала большую шапку.
                    ui.add_space(COMPACT_CONTENT_TOP);
                    action = artist_head(ui, theme, page, is_subscribed, &mut head_avatar);
                    ui.add_space(HEAD_TABS_GAP);
                    action = artist_tabs(ui, theme, self.artist_section).or(action.take());
                    ui.add_space(TABS_CONTENT_GAP);
                    action = self.artist_sections_swap(ui, theme, page, frame).or(action.take());
                    scroll_end_padding(ui, self.bottom_inset);
                    offset
                })
            });

            // То же затемнение, что на «Понравившихся»: сверху под мини-шапкой, снизу над плеером.
            let panel_top = sticky_rect.top() - self.bleed.top;
            page_edge_fades(ui, theme, self.bleed, (panel_top, sticky_rect.bottom()), self.bottom_inset);
            let offset = output.inner;
            let dock = DockInput { head_avatar, offset, bleed: self.bleed };
            back = artist_sticky_header(ui, theme, (&artist.name, page), dock, sticky_rect);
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
            ArtistAction::SelectSection(section) => self.artist_section = section,
            ArtistAction::ToggleFollow(artist) => self.ctl.toggle_subscription(&artist),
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

    /// Содержимое под вкладками со сменой разделов (`artist_swap.rs`): уходящий и приходящий слои едут по горизонтали
    /// одновременно. Шапка и вкладки выше стоят на месте.
    ///
    /// Прокрутка: одна область на страницу, смещение разделов не запоминается. Смена вкладки считается новым посещением
    /// (`scroll_visits`), и область сразу встаёт наверх. Уходящий слой рисуется в той же системе координат, то есть тоже
    /// сверху; он лишь уезжает и исчезает. Высоту отводим по большему из двух слоёв: смещение остаётся допустимым
    /// и посередине смены прокрутка не дёргается.
    fn artist_sections_swap(&self, ui: &mut Ui, theme: &Theme, page: &ArtistPage, frame: Frame) -> Option<ArtistAction> {
        let rect = ui.available_rect_before_wrap();
        let clip = ui.clip_rect();
        let reach = Reach::new(rect.left(), rect.width(), clip.left(), clip.right());
        // Слоёв ВСЕГДА два слота (нижний: уходящий или пустой; верхний: текущий или приходящий): от числа созданных слоёв
        // зависят автоматические id виджетов, и они не должны прыгать при смене (как в `search_host.rs`).
        let (action, height) = match frame {
            Frame::Still(index) => {
                ui.skip_ahead_auto_ids(1);
                self.artist_section_layer(ui, theme, page, rect, (Layer { index, pose: Pose::REST }, reach))
            }
            Frame::Swapping { out, inc } => {
                ui.ctx().request_repaint(); // пока идёт смена, перерисовываем каждый кадр
                // Нажатия по уходящему слою не нужны: его действие отбрасываем, а «щит» не пускает клики к виджетам под ним.
                let (_, out_height) = self.artist_section_layer(ui, theme, page, rect, (out, reach));
                let shield = Rect::from_min_size(rect.min + vec2(reach.shift(out.pose.slide), 0.0), vec2(rect.width(), out_height));
                ui.interact(shield, ui.scope_id().with("artist_swap_shield"), Sense::click_and_drag());
                let (action, inc_height) = self.artist_section_layer(ui, theme, page, rect, (inc, reach));
                (action, out_height.max(inc_height))
            }
        };
        ui.advance_cursor_after_rect(Rect::from_min_size(rect.min, vec2(rect.width(), height)));
        action
    }

    /// Один слой: раздел `layer.index`, сдвинутый по горизонтали и с прозрачностью позы. Возвращает действие и высоту слоя.
    /// За пределы панели слой не вылезает: рисование обрезает clip rect области прокрутки.
    fn artist_section_layer(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        page: &ArtistPage,
        rect: Rect,
        at: (Layer, Reach),
    ) -> (Option<ArtistAction>, f32) {
        let (layer, reach) = at;
        let dx = reach.shift(layer.pose.slide);
        // Ключ слоя зависит от раздела, а не от роли слоя: у раздела состояние виджетов не обнуляется, когда он доезжает до места.
        let mut child = ui.new_child(
            UiBuilder::new().id_salt(("artist_section_body", layer.index)).max_rect(rect.translate(vec2(dx, 0.0))).layout(*ui.layout()),
        );
        // `multiply_opacity`, не `set_opacity`: второй затирает прозрачность родителя (переход между экранами).
        child.multiply_opacity(layer.pose.alpha);
        let section = ArtistSection::ALL[layer.index.min(ArtistSection::ALL.len() - 1)];
        let action = self.artist_sections(&mut child, theme, page, section);
        (action, child.min_rect().height())
    }

    /// Показывает один раздел (явно заданный: уходящий слой смены рисуется со своим разделом, а не с выбранным сейчас);
    /// все три набора данных уже подготовлены `ArtistPages`.
    fn artist_sections(&self, ui: &mut Ui, theme: &Theme, page: &ArtistPage, section: ArtistSection) -> Option<ArtistAction> {
        let mut action = if section == ArtistSection::All { notice(ui, theme, page) } else { None };
        match section {
            ArtistSection::All => match &page.tracks {
                Part::Ready(tracks) if !tracks.is_empty() => {
                    section_title(ui, theme, "Все треки", Some(tracks.len()));
                    action =
                        self.artist_track_rows(ui, theme, tracks, "artist_all").map(|i| ArtistAction::Play(ListKind::All, i)).or(action);
                }
                Part::Ready(_) => section_message(ui, theme, "Треков пока нет."),
                part => {
                    action =
                        section_part_status(ui, theme, part, "Для этого автора нет доступных треков.", "Треки пока не найдены").or(action);
                }
            },
            ArtistSection::Popular => match &page.top {
                Part::Ready(tracks) if !tracks.is_empty() => {
                    section_title(ui, theme, "Популярные треки", Some(tracks.len()));
                    action =
                        self.artist_track_rows(ui, theme, tracks, "artist_top").map(|i| ArtistAction::Play(ListKind::Top, i)).or(action);
                }
                Part::Ready(_) => section_message(ui, theme, "Популярных треков пока нет."),
                part => {
                    let unavailable = if page.artist.provider == ProviderKind::Local {
                        "Для локальных файлов популярные треки не определяются."
                    } else {
                        "Этот сервис не предоставляет список популярных треков."
                    };
                    action = section_part_status(ui, theme, part, unavailable, "Популярные треки пока не найдены").or(action);
                }
            },
            ArtistSection::Albums => match &page.playlists {
                Part::Ready(albums) if !albums.is_empty() => {
                    section_title(ui, theme, "Альбомы и плейлисты", Some(albums.len()));
                    action = artist_album_cards(ui, theme, albums).map(|index| ArtistAction::Album(albums[index].to_ref())).or(action);
                }
                Part::Ready(_) => section_message(ui, theme, "Альбомов пока нет."),
                part => {
                    let unavailable = if page.artist.provider == ProviderKind::Local {
                        "Альбомы локальных файлов пока не формируются."
                    } else {
                        "Этот сервис не предоставляет список альбомов."
                    };
                    action = section_part_status(ui, theme, part, unavailable, "Альбомы пока не найдены").or(action);
                }
            },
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

/// Что нужно мини-шапке от страницы: где большой аватар, как далеко прокручено и какой вылет у панели.
#[derive(Clone, Copy)]
struct DockInput {
    head_avatar: Rect,
    offset: f32,
    bleed: Bleed,
}

/// Признак открытого автора для `ArtistSwap`: у другого автора страница открывается сразу на своей вкладке, без смены.
/// Хэшируется то же, что входит в `id_salt` прокрутки.
fn artist_scope(artist: &ArtistRef) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (&artist.name, artist.provider, &artist.id).hash(&mut hasher);
    hasher.finish()
}

/// Мини-шапка: «назад», аватар и ник. Это не полоса на всю ширину, а небольшая панель в левом верхнем углу: сверху и слева
/// она прилегает к краям области содержимого, скруглён только правый нижний угол. Панель непрозрачная, поэтому всё,
/// что заезжает под неё при прокрутке (например, сетка альбомов), скрывается, а не просвечивает сквозь ник.
///
/// Аватар здесь один: `head_avatar` — место большого аватара в шапке автора в этом кадре. Пока страница наверху, аватар
/// лежит ровно там; при прокрутке он уменьшается, сдвигается вправо и поднимается на своё место рядом с ником
/// (прогресс привязан к прокрутке, как пальцем), а ник и ширина панели уступают ему место.
fn artist_sticky_header(ui: &mut Ui, theme: &Theme, who: (&str, &ArtistPage), dock: DockInput, row: Rect) -> bool {
    let (title, page) = who;
    let DockInput { head_avatar, offset, bleed } = dock;
    let (shrink, rise) = avatar_dock_progress(offset, theme.settings.reduce_motion);
    let name_size = theme.text_size(TextRole::TitleMedium);
    let name_width =
        ui.painter().layout_no_wrap(title.to_owned(), FontId::proportional(name_size), theme.palette.on_surface).size().x.ceil();
    let avatar_slot = (COMPACT_AVATAR_SIZE + COMPACT_AVATAR_GAP) * shrink;
    let panel_width = (COMPACT_HEADER_BACK_WIDTH + avatar_slot + name_width + COMPACT_PANEL_PADDING_END).min(row.width());
    let panel = Rect::from_min_size(row.min, vec2(panel_width, row.height()));

    // Фон уходит за внутренний отступ содержимого на весь вылет панели (`Bleed` экрана): прокрутка тоже доходит до края панели,
    // и без этого строки были бы видны над мини-шапкой и слева от неё.
    let paint_rect = Rect::from_min_max(panel.min - vec2(bleed.left, bleed.top), panel.max);
    // Где есть общее затемнение, своей подложки у мини-шапки нет. Иначе (Liquid Glass, Mica) строки были бы видны
    // сквозь неё, и плашка остаётся.
    let blocked = if edge_fade_color(theme).is_some() {
        Rect::from_min_max(paint_rect.min, pos2(row.right() + bleed.right, paint_rect.bottom()))
    } else {
        let radius = egui::CornerRadius { nw: 0, ne: 0, sw: 0, se: COMPACT_PANEL_RADIUS };
        ui.painter().rect_filled(paint_rect, radius, ui.visuals().panel_fill);
        paint_rect
    };
    // Нажатия по шапке не должны доходить до строк, которые лежат под ней.
    ui.interact(blocked, ui.scope_id().with("artist_compact_panel"), Sense::click());

    let details_left = row.left() + COMPACT_HEADER_BACK_WIDTH;

    // Аватар рисуется поверх панели, но под кнопкой «назад» и ником: на подъёме он может ненадолго зайти под них.
    if head_avatar != Rect::NOTHING {
        let target = pos2(details_left + COMPACT_AVATAR_SIZE * 0.5, row.center().y);
        let from = head_avatar.center();
        // Высоту считаем от места аватара в покое (`+ offset` возвращает его на место до прокрутки), а не от места в этом кадре:
        // подъём растянут на `COMPACT_AVATAR_RISE_DISTANCE` и не привязан к тому, как далеко уехало содержимое.
        let rest_y = from.y + offset;
        let size = head_avatar.width() + (COMPACT_AVATAR_SIZE - head_avatar.width()) * shrink;
        let center = pos2(from.x + (target.x - from.x) * shrink, rest_y + (target.y - rest_y) * rise);
        avatar(ui, theme, Rect::from_center_size(center, Vec2::splat(size)), page);
    }

    let back_rect = Rect::from_min_size(row.min, vec2(COMPACT_HEADER_BACK_WIDTH, row.height()));
    let back = ui
        .scope_builder(UiBuilder::new().max_rect(back_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            glass_icon_button(ui, theme, IconButton::new(Icon::ChevronBack, 40.0, "Назад")).clicked()
        })
        .inner;

    // Ник: прижат влево и уезжает вправо вместе с аватаром, освобождая ему место.
    let name_rect =
        Rect::from_min_max(pos2(details_left + avatar_slot, row.top()), pos2(panel.right() - COMPACT_PANEL_PADDING_END, row.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(name_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.add(egui::Label::new(RichText::new(title).size(name_size).strong()).truncate());
    });
    back
}

/// Прогресс «стыковки» аватара с мини-шапкой по прокрутке: `(уменьшение и сдвиг вправо, подъём в строку)`, оба от 0 до 1.
/// Уменьшение завершается раньше подъёма (`COMPACT_AVATAR_SHRINK_DISTANCE` короче `COMPACT_AVATAR_RISE_DISTANCE`), чтобы
/// маленький аватар поднимался к строке, а не большой наезжал на «назад». Уменьшение плавное с обоих концов, а подъём
/// сначала почти равен скорости прокрутки (аватар идёт вместе с содержимым), потом тормозит у места.
/// При включённом «уменьшении движения» состояния переключаются сразу, без промежуточных кадров.
pub(super) fn avatar_dock_progress(offset: f32, reduce_motion: bool) -> (f32, f32) {
    let shrink = (offset / COMPACT_AVATAR_SHRINK_DISTANCE).clamp(0.0, 1.0);
    let rise = (offset / COMPACT_AVATAR_RISE_DISTANCE).clamp(0.0, 1.0);
    if reduce_motion {
        let docked = if rise >= 0.5 { 1.0 } else { 0.0 };
        return (docked, docked);
    }
    (ease_in_out(shrink), 1.0 - (1.0 - rise) * (1.0 - rise))
}

/// Переключатель разделов автора: «Все», «Популярные», «Альбомы» (рисует общая полоса `tab_strip`).
fn artist_tabs(ui: &mut Ui, theme: &Theme, selected: ArtistSection) -> Option<ArtistAction> {
    let sections = ArtistSection::ALL;
    let labels = ["Все", "Популярные", "Альбомы"];
    let tabs: Vec<Tab> = labels.iter().zip(TAB_WIDTHS).map(|(label, width)| Tab { label, width }).collect();
    let selected_index = sections.iter().position(|s| *s == selected).unwrap_or(0);
    tab_strip(ui, theme, "artist_tab_indicator", &tabs, selected_index).map(|index| ArtistAction::SelectSection(sections[index]))
}

/// Короткое состояние пустого раздела без отдельной карточки.
fn section_message(ui: &mut Ui, theme: &Theme, message: &str) {
    ui.add_space(SECTION_MESSAGE_GAP);
    ui.label(RichText::new(message).color(theme.palette.on_surface_variant));
}

/// Отображает состояние части страницы, которую ещё грузят, которую источник не поддерживает или которая завершилась ошибкой.
fn section_part_status<T>(ui: &mut Ui, theme: &Theme, part: &Part<T>, unsupported: &str, empty: &str) -> Option<ArtistAction> {
    match part {
        Part::Loading => {
            ui.vertical_centered(|ui| {
                ui.add_space(SECTION_LOADING_GAP);
                loading_indicator(ui, theme, SECTION_LOADING_SIZE);
            });
            None
        }
        Part::Ready(_) => {
            section_message(ui, theme, empty);
            None
        }
        Part::Unsupported => {
            section_message(ui, theme, unsupported);
            None
        }
        Part::Failed(error) => {
            section_message(ui, theme, &format!("Не удалось загрузить раздел: {error}"));
            if pill_button(ui, theme, "Повторить", None, ButtonKind::Tonal).clicked() { Some(ArtistAction::Retry) } else { None }
        }
    }
}

/// Шапка: место под круглый аватар, строка сведений, кнопки воспроизведения и подписки.
/// `is_subscribed`: локальное состояние подписки (источник — `Controller::is_subscribed`).
fn artist_head(ui: &mut Ui, theme: &Theme, page: &ArtistPage, is_subscribed: bool, avatar_rect: &mut Rect) -> Option<ArtistAction> {
    let mut action = None;
    let playable = main_list(page);
    ui.horizontal(|ui| {
        // Аватар только занимает место: рисует его мини-шапка (см. `artist_sticky_header`), чтобы он мог переехать в неё.
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(AVATAR_SIZE), Sense::hover());
        *avatar_rect = rect;
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(subtitle(page)).color(theme.palette.on_surface_variant));
            if let Some(text) = page.info.ready().and_then(|i| i.details.description.as_deref()) {
                ui.add_space(4.0);
                ui.label(clamped_text(text, (13.0, theme.palette.on_surface_variant), ui.available_width(), BIO_ROWS));
            }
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
                // Подписка сейчас есть только у SoundCloud и только когда сервис знает id автора.
                if page.artist.provider == ProviderKind::SoundCloud && page.artist.id.is_some() {
                    let (label, kind) = if is_subscribed {
                        ("Вы подписаны", ButtonKind::Tonal)
                    } else {
                        ("Подписаться", ButtonKind::Outlined)
                    };
                    if pill_button(ui, theme, label, None, kind).clicked() {
                        action = Some(ArtistAction::ToggleFollow(page.artist.clone()));
                    }
                }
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

/// Круглый аватар. Сначала фото профиля с сервиса (`ArtistInfo::avatar_url` через `artist_avatar`);
/// UI сам вызывает загрузку. Без URL — обложка первого известного трека, как запасной превью;
/// нет треков: цветная заглушка по имени.
fn avatar(ui: &mut Ui, theme: &Theme, rect: Rect, page: &ArtistPage) {
    let radius = rect.width().min(rect.height()) * 0.5;
    let url = page.info.ready().and_then(|info| info.avatar_url.as_deref());
    if url.is_some() {
        artist_avatar(ui, theme, rect, url, &page.artist.name, radius);
        return;
    }
    let first = page.top.ready().and_then(|t| t.first()).or_else(|| page.tracks.ready().and_then(|t| t.first()));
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
    if let Some(place) = info.and_then(|i| i.details.location.as_deref()) {
        parts.push(place.to_owned());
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

/// Альбомы автора раскладываются общей медиакарточкой главной в сетку без отдельной горизонтальной прокрутки.
fn artist_album_cards(ui: &mut Ui, theme: &Theme, albums: &[PlaylistInfo]) -> Option<usize> {
    let mut selected = None;
    let time = ui.input(|input| input.time);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 16.0);
        for (index, album) in albums.iter().enumerate() {
            let caption = album_caption(album);
            let card = MediaCard {
                seed: &album.id,
                track: None,
                cover_url: album.cover_url.as_deref(),
                title: &album.title,
                subtitle: Some(&caption),
                round: false,
                artist_link: None,
                interaction: MediaCardInteraction::Card,
                track_links: false,
                show_play_overlay: false,
                shelf_hover: false,
                m3_container: true,
                w: QUICK_CARD_WIDTH,
                h: QUICK_CARD_HEIGHT,
            };
            if media_card(ui, theme, &card, false, false, time).clicked() {
                selected = Some(index);
            }
        }
    });
    selected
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
    fn subtitle_ends_with_the_place_when_the_service_knows_it() {
        let mut p = page(ArtistRef::new("Кино", ProviderKind::SoundCloud, Some("1".into())));
        p.info = Part::Ready(mcrate_core::ArtistInfo {
            provider: ProviderKind::SoundCloud,
            id: "1".into(),
            name: "Кино".into(),
            avatar_url: None,
            followers: Some(5),
            track_count: Some(3),
            details: mcrate_core::ArtistDetails { location: Some("Minsk, BY".into()), ..Default::default() },
        });
        assert!(subtitle(&p).ends_with(" · Minsk, BY"), "{}", subtitle(&p));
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

    #[test]
    fn section_index_matches_tab_order() {
        for (i, section) in ArtistSection::ALL.iter().enumerate() {
            assert_eq!(section.index(), i);
        }
        assert_eq!(ArtistSection::default().index(), 0, "по умолчанию открыта первая вкладка «Все»");
    }

    #[test]
    fn artist_scope_differs_by_artist() {
        let a = ArtistRef::new("А", ProviderKind::Local, None);
        let b = ArtistRef::new("Б", ProviderKind::Local, None);
        assert_eq!(artist_scope(&a), artist_scope(&a.clone()));
        assert_ne!(artist_scope(&a), artist_scope(&b));
    }

    #[test]
    fn tab_indicator_easing_is_slow_at_both_ends() {
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(0.5), 0.5);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert!(ease_in_out(0.1) < 0.1);
        assert!(ease_in_out(0.9) > 0.9);
    }

    #[test]
    fn avatar_docks_into_the_header_while_scrolling() {
        assert_eq!(avatar_dock_progress(0.0, false), (0.0, 0.0));
        assert_eq!(avatar_dock_progress(500.0, false), (1.0, 1.0));
        let (shrink, rise) = avatar_dock_progress(COMPACT_AVATAR_SHRINK_DISTANCE, false);
        assert_eq!(shrink, 1.0, "к концу участка уменьшения аватар уже маленький");
        assert!(rise < 1.0, "а подъём ещё идёт: он длиннее уменьшения");
        assert_eq!(avatar_dock_progress(COMPACT_AVATAR_RISE_DISTANCE, false).1, 1.0);
        // Подъём монотонный: аватар не откатывается назад при прокрутке вниз.
        let mut prev = 0.0;
        for y in 0..=(COMPACT_AVATAR_RISE_DISTANCE as i32) {
            let (_, rise) = avatar_dock_progress(y as f32, false);
            assert!(rise >= prev);
            prev = rise;
        }
    }

    #[test]
    fn only_docking_uses_the_extended_scroll_range() {
        assert_eq!(avatar_dock_progress(137.5, false).0, 0.5);
        assert!(avatar_dock_progress(110.0, false).0 < 1.0);
        assert_eq!(avatar_dock_progress(275.0, false).0, 1.0);
        assert_eq!(avatar_dock_progress(425.0, false).1, 1.0);
    }

    #[test]
    fn avatar_docks_at_once_when_motion_is_reduced() {
        assert_eq!(avatar_dock_progress(10.0, true), (0.0, 0.0));
        assert_eq!(avatar_dock_progress(COMPACT_AVATAR_RISE_DISTANCE * 0.6, true), (1.0, 1.0));
    }
}
