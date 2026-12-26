//! Правая панель: «Сейчас играет» (обложка, название, исполнители и две короткие карточки) и списки «Очередь» и
//! «Недавно прослушано» (режим `SidePanelMode`).
//!
//! Стоит напротив левой рейки (`rail.rs`) на той же поверхности (`Surface::SidePanel`): в Material 3 она сливается
//! с фоном окна, в Liquid Glass это такое же стекло. Размеры и место задаёт `window_layout`, а нарисовать её в обеих
//! раскладках просит `app.rs`. Сама панель ничего не знает ни про раскладку, ни про анимацию ширины.
//!
//! Данных здесь нет своих: трек берётся у контроллера, обложки и ссылки на авторов рисуют общие виджеты, лайк
//! идёт тем же путём, что в плеере. Если текст уже открыт на экране «Сейчас играет», его карточку здесь скрываем.

use egui::{
    Align, CornerRadius, CursorIcon, FontId, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2, pos2,
    scroll_area::ScrollBarVisibility, vec2,
};
use mcrate_core::Track;

use egui_material_icons::icons as mi;
use mcrate_core::{ArtistInfo, ArtistRef};
use mcrate_providers::Part;

use super::anim::{EMPHASIZED_DECELERATE, STANDARD, cubic_bezier};
use super::autoscroll;
use super::components::{Tab, fading_modal_card, same_track_as, tab_strip, track_list};
use super::format::{clamped_text, followers_text};
use super::layout::{rows_in_view, wheel_scroll_area};
use super::now_playing::{artists_row, hover_link, np_title};
use super::pager::{Pager, Slide};
use super::rounded_clip::rounded_clip;
use super::side_extra::{can_follow_artist, follow_button};
use super::side_lyrics::{CardBody, CardInput, card_body, paint_card_body};
use super::widgets::{
    ButtonKind, apply_list_gap, artist_avatar, artist_ref_for_name, like_button, pill_button, press_content, press_layout, press_rect,
    remote_cover, track_cover,
};
use crate::app::{McrateApp, View};
use crate::controller::provider_label;
use crate::theme::{ShapeRole, Surface, TextRole, Theme};

/// Высота шапки: как у шапки рейки, чтобы заголовки обеих панелей стояли на одной линии.
const HEADER_H: f32 = 44.0;
/// Верхний отступ перед шапкой: тот же, что у рейки.
const TOP_GAP: f32 = 4.0;
/// Отступ между шапкой и прокручиваемым содержимым: тот же, что между шапкой и пунктами рейки.
const HEADER_GAP: f32 = 14.0;
/// Размер названия трека, px.
const TITLE_SIZE: f32 = 22.0;
/// Диаметр сердечка «Нравится», как на экране «Сейчас играет».
const LIKE_SIZE: f32 = 40.0;
/// Зазор между текстом трека и сердечком.
const LIKE_GAP: f32 = 8.0;
/// Высота, которую можно занять блоку названия и исполнителей. Он растёт вниз сам; число лишь «потолок» для раскладки.
const TEXT_BLOCK_MAX_H: f32 = 400.0;
/// Расстояние между блоками панели (обложка, название, карточки).
const SECTION_GAP: f32 = 16.0;
/// Расстояние между карточками.
const CARD_GAP: f32 = 10.0;
/// Отступ содержимого карточки от её краёв.
pub(super) const CARD_PAD: i8 = 14;
/// Размер заголовка карточки, px.
pub(super) const CARD_TITLE_SIZE: f32 = 15.0;
/// Диаметр аватара исполнителя в карточке.
const AVATAR_SIZE: f32 = 48.0;
/// Расстояние от аватара до имени.
const AVATAR_GAP: f32 = 12.0;
/// Сторона кнопки-крестика в шапке списков, px.
const CLOSE_SIDE: f32 = 36.0;
/// Высота фото автора в карточке относительно её ширины (16:9).
const ARTIST_PHOTO_RATIO: f32 = 9.0 / 16.0;
/// Ширина окна «Об исполнителе», px.
const ARTIST_DIALOG_W: f32 = 420.0;
/// Сколько строк описания автора показывает карточка.
const ARTIST_BIO_ROWS: usize = 3;
/// Высота прокручиваемого описания автора в окне, px.
const ARTIST_BIO_MAX_H: f32 = 150.0;
/// Минимальная высота развёрнутой карточки текста, px.
const LYRICS_OPEN_MIN_H: f32 = 180.0;
/// Высота кнопки «Развернуть» / «Свернуть», px.
const LYRICS_BUTTON_H: f32 = 40.0;
/// Боковой отступ подписи внутри кнопки, px.
const LYRICS_BUTTON_PAD_X: f32 = 14.0;
/// Отступ кнопки от правого и нижнего краёв карточки, px.
const LYRICS_BUTTON_INSET: f32 = 10.0;
/// Сколько секунд окно «Об исполнителе» проявляется и гаснет.
const DIALOG_FADE_SECS: f32 = 0.2;
/// Сколько секунд кнопка «Развернуть» выезжает и уезжает.
const LYRICS_BUTTON_SECS: f32 = 0.28;
/// Сколько секунд карточка текста разворачивается и сворачивается.
const LYRICS_EXPAND_SECS: f32 = 0.32;
/// Прозрачность кнопки, пока на неё не навели курсор (0..=255): светлая заливка чуть приглушена, при наведении полная.
const LYRICS_BUTTON_REST_ALPHA: u8 = 235;

/// Что показывает правая панель.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum SidePanelMode {
    /// Играющий трек: обложка, название, карточки.
    #[default]
    NowPlaying,
    /// Очередь: играющий трек и ближайшие после него (`Controller::upcoming`).
    Queue,
    /// Недавно прослушанные треки (история прослушивания).
    Recent,
}

/// Страница правой панели: играющий трек или списки (очередь и история). Между ними панель листается.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum SidePage {
    NowPlaying,
    Lists,
}

/// Вкладка списков. «Очередь» стоит левее «Недавно прослушано».
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum SideTab {
    Queue,
    Recent,
}

impl McrateApp {
    /// Рисует правую панель в `rect`. Звать один раз за кадр, вне страницы Liquid Glass: её замыкание выполняется дважды.
    pub(crate) fn side_panel(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect) {
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            // Прозрачный «щит», как у рейки и плеера: без него клики и прокрутка проваливались бы в страницу под панелью.
            ui.interact(rect, Id::unique("side_panel_shield"), Sense::click_and_drag());
            theme.surface(ui, Surface::SidePanel, |ui| self.side_panel_view(ui, theme));
        });
    }

    /// Панель целиком: страница «Сейчас играет» или страница списков. Смена одной на другую листается (`pager.rs`):
    /// при входе в списки «Сейчас играет» уезжает вверх, а списки приезжают снизу, при выходе наоборот.
    fn side_panel_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let (now, animate) = (ui.input(|i| i.time), !theme.settings.reduce_motion);
        let target = if self.side_mode == SidePanelMode::NowPlaying { SidePage::NowPlaying } else { SidePage::Lists };
        if target == SidePage::Lists && *self.side_page.shown() == SidePage::NowPlaying {
            // Списки только появляются: вкладка встаёт на место сразу, без собственного листания внутри.
            self.side_tab = Pager::new(if self.side_mode == SidePanelMode::Recent { SideTab::Recent } else { SideTab::Queue });
        }
        if self.side_mode != SidePanelMode::Queue {
            self.side_now = None; // вернёмся в очередь позже: играющий трек встанет без листания от давно показанного
        }
        let mut page = self.side_page.clone();
        page.go(target, if target == SidePage::Lists { Slide::Up } else { Slide::Down }, now, animate);
        let rect = ui.available_rect_before_wrap();
        page.show(ui, rect, |ui, which| match which {
            SidePage::NowPlaying => self.side_now_page(ui, theme),
            SidePage::Lists => self.side_lists_page(ui, theme),
        });
        self.side_page = page;
    }

    /// Страница «Сейчас играет»: шапка и прокручиваемое содержимое (трек или пустое состояние).
    fn side_now_page(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.add_space(TOP_GAP);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), HEADER_H), Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(2.0);
            ui.label(RichText::new("Сейчас играет").size(theme.text_size(TextRole::TitleLarge)).strong());
        });
        ui.add_space(HEADER_GAP);

        let track = self.ctl.now.clone();
        let rect = ui.available_rect_before_wrap();
        rounded_clip(ui, theme, rect, list_clip_radius(theme), |ui| {
            wheel_scroll_area(
                ui,
                "side_panel",
                ScrollArea::vertical().auto_shrink([false, false]).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden),
                |area, ui| {
                    area.show(ui, |ui| {
                        autoscroll::apply_to_area(ui);
                        match track.as_ref() {
                            Some(track) => self.side_track(ui, theme, track),
                            None => side_empty(ui),
                        }
                    })
                },
            );
        });
    }

    /// Страница списков: вкладки с крестиком вверху и список под ними. Крестик возвращает панель к «Сейчас играет».
    /// Вкладки листаются вбок: «Очередь» левее «Недавно прослушано», поэтому к ней список приезжает слева.
    fn side_lists_page(&mut self, ui: &mut Ui, theme: &Theme) {
        let (now, animate) = (ui.input(|i| i.time), !theme.settings.reduce_motion);
        match self.side_mode {
            SidePanelMode::Queue => self.side_tab.go(SideTab::Queue, Slide::Right, now, animate),
            SidePanelMode::Recent => self.side_tab.go(SideTab::Recent, Slide::Left, now, animate),
            SidePanelMode::NowPlaying => {} // страница уезжает: вкладка остаётся той, что была
        }
        ui.add_space(TOP_GAP);
        // Шапка занимает ровно ширину панели: вкладки и крестик стоят в заранее вычисленных прямоугольниках и раздвинуть её
        // не могут. Иначе узкая панель выталкивала крестик за край, а раз у egui переполнение расширяет и доступную
        // ширину родителя, список под шапкой становился шире панели и обрезался справа.
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::hover());
        let (strip, close_rect) = list_header_rects(header);
        // Подпись второй вкладки сокращается, если обе вкладки целиком не помещаются рядом с крестиком.
        let full = [Tab::fit(ui, theme, "Очередь"), Tab::fit(ui, theme, "Недавно прослушано")];
        let tabs = if full.iter().map(|tab| tab.width).sum::<f32>() <= strip.width() {
            full
        } else {
            [Tab::fit(ui, theme, "Очередь"), Tab::fit(ui, theme, "Недавно")]
        };
        let selected = usize::from(*self.side_tab.shown() == SideTab::Recent);
        let mut strip_ui = ui.new_child(UiBuilder::new().max_rect(strip).layout(Layout::left_to_right(Align::Center)));
        strip_ui.set_clip_rect(strip.intersect(ui.clip_rect()));
        if let Some(i) = tab_strip(&mut strip_ui, theme, "side_list_tabs", &tabs, selected) {
            self.side_mode = if i == 0 { SidePanelMode::Queue } else { SidePanelMode::Recent };
        }
        if super::toast::close_button(ui, theme, close_rect) {
            self.side_mode = SidePanelMode::NowPlaying;
            return;
        }
        ui.add_space(HEADER_GAP);
        let mut tab = self.side_tab.clone();
        let rect = ui.available_rect_before_wrap();
        // Строки уходят за верх и низ области со скруглённым срезом (`rounded_clip`), а не острым прямым углом.
        rounded_clip(ui, theme, rect, list_clip_radius(theme), |ui| {
            tab.show(ui, rect, |ui, which| match which {
                SideTab::Recent => self.side_recent_list(ui, theme),
                SideTab::Queue => self.side_queue_list(ui, theme),
            });
        });
        self.side_tab = tab;
    }

    /// Список «Недавно прослушано»: свежие сверху, играющий подсвечен. Строки общие с остальными списками приложения
    /// (`components::track_list`: меню трека, эквалайзер, скачивание), а на узкой ширине они сами убирают лишние колонки.
    /// Рисуются только видимые строки (в истории их сотни). Клик включает трек, а очередью становится вся история с этого
    /// места, как на странице «Библиотеки».
    fn side_recent_list(&mut self, ui: &mut Ui, theme: &Theme) {
        let items = self.ctl.history.items();
        if items.is_empty() {
            ui.label(RichText::new("Пока пусто: включите любой трек.").size(13.0).color(theme.palette.on_surface_variant));
            return;
        }
        let current = self.ctl.now.as_ref().map(|t| (t.id.clone(), t.provider));
        let playing = self.ctl.is_playing();
        let is_current = |track: &Track| same_track_as(current.as_ref(), track);
        let clicked = wheel_scroll_area(
            ui,
            "side_recent",
            ScrollArea::vertical().auto_shrink([false, false]).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden),
            |area, ui| {
                area.show(ui, |ui| {
                    autoscroll::apply_to_area(ui);
                    apply_list_gap(ui, theme);
                    let picked = rows_in_view(ui, items.len(), theme.list_item_height(2), |ui, range| {
                        track_list(ui, theme, range.map(|i| (i, &items[i])), items.len(), is_current, playing)
                    });
                    ui.add_space(SECTION_GAP);
                    picked
                })
            },
        )
        .inner;
        if let Some(i) = clicked {
            // Копия очереди делается только по клику, не каждый кадр.
            let queue = self.ctl.history.items().to_vec();
            self.ctl.play_list(queue, i);
        }
    }

    /// Всё про играющий трек: обложка, название с сердечком, затем карточки.
    fn side_track(&mut self, ui: &mut Ui, theme: &Theme, track: &Track) {
        let side = ui.available_width();
        let (cover, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
        track_cover(ui, theme, cover, track, f32::from(theme.pane_radius()));
        ui.add_space(SECTION_GAP);

        self.side_title_row(ui, theme, track);
        ui.add_space(SECTION_GAP);

        let main_lyrics = self.view == View::NowPlaying && self.np.lyrics_open;
        side_lyrics_slot(ui, theme, !main_lyrics, |ui| {
            let position_ms = self.ctl.position().as_millis().min(u128::from(u64::MAX)) as u64;
            let source = CardInput {
                status: self.ctl.lyrics_status(),
                lyrics: self.ctl.lyrics(),
                timed: self.ctl.lyrics_lines(),
                position_ms,
                track_id: &track.id,
            };
            let body = card_body(&source, self.side_lyrics_open);
            side_lyrics_card(ui, theme, body, &mut self.side_lyrics_open);
        });
        self.side_artist_card(ui, theme, track);
        ui.add_space(CARD_GAP);
        self.side_credits_card(ui, theme, track);
        ui.add_space(CARD_GAP);
        self.side_next_card(ui, theme);
        ui.add_space(SECTION_GAP);
    }

    /// Название и исполнители слева, сердечко справа по центру блока. Высоту текста (название может переноситься на строки)
    /// узнаём, только нарисовав его, поэтому сердечко ставим после, по измеренному прямоугольнику.
    fn side_title_row(&mut self, ui: &mut Ui, theme: &Theme, track: &Track) {
        let row_w = ui.available_width();
        let origin = ui.cursor().min;
        let text_rect = Rect::from_min_size(origin, vec2((row_w - LIKE_SIZE - LIKE_GAP).max(0.0), TEXT_BLOCK_MAX_H));
        let used = ui
            .scope_builder(UiBuilder::new().max_rect(text_rect).layout(Layout::top_down(Align::Min)), |ui| {
                np_title(ui, track, TITLE_SIZE);
                ui.add_space(2.0);
                artists_row(ui, theme, track, (Align::Min, Id::unique("side_track_artists")));
            })
            .response
            .rect;

        // `new_child` не двигает курсор родителя: сердечко лежит поверх уже занятой строки, а не под ней.
        let center = pos2(origin.x + row_w - LIKE_SIZE / 2.0, used.center().y);
        let like_rect = Rect::from_center_size(center, Vec2::splat(LIKE_SIZE));
        let mut like_ui = ui.new_child(UiBuilder::new().max_rect(like_rect).layout(Layout::top_down(Align::Min)));
        if like_button(&mut like_ui, theme, self.ctl.is_liked(track), LIKE_SIZE).clicked() {
            crate::ui::track_menu::like_from_player(self, ui.ctx(), track);
        }
    }

    /// Карточка «Об исполнителе»: надпись-ссылка, фото, имя с галочкой, подписчики и начало описания. Нажимается только
    /// надпись (с тем же подчёркиванием при наведении, что у названия трека): она открывает окно со сведениями.
    /// Сведения берёт у сервиса отдельный лёгкий запрос контроллера (`Controller::side_artist`): открытая страница автора
    /// не подменяется. Пока ответа нет (или сервиса нет, как у своих файлов), вместо фото аватар-заглушка с буквой.
    fn side_artist_card(&mut self, ui: &mut Ui, theme: &Theme, track: &Track) {
        let Some(name) = track.artists.first() else { return };
        let Some(artist) = artist_ref_for_name(track, name) else { return };
        let info = self.ctl.side_artist(&artist).and_then(Part::ready).cloned();
        let profile = info.or_else(|| self.ctl.subscription_profile(&artist).cloned());
        let muted = theme.palette.on_surface_variant;

        let follow = can_follow_artist(&artist).then(|| self.ctl.is_subscribed(&artist));
        let (mut open_dialog, mut toggle_follow) = (false, false);
        card_frame(ui, theme, |ui| {
            let title_color = ui.visuals().strong_text_color();
            let title = RichText::new("Об исполнителе").size(CARD_TITLE_SIZE).strong();
            open_dialog = hover_link(ui, title, title_color).clicked();
            ui.add_space(10.0);
            let photo = profile.as_ref().and_then(artist_photo_url);
            if let Some(url) = photo {
                let width = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(vec2(width, width * ARTIST_PHOTO_RATIO), Sense::hover());
                remote_cover(ui, theme, rect, url, &artist.name, card_inner_radius(theme));
                ui.add_space(10.0);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = AVATAR_GAP;
                if photo.is_none() {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(AVATAR_SIZE), Sense::hover());
                    let avatar = profile.as_ref().and_then(|i| i.avatar_url.as_deref());
                    artist_avatar(ui, theme, rect, avatar, &artist.name, AVATAR_SIZE / 2.0);
                }
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add(egui::Label::new(RichText::new(&artist.name).size(CARD_TITLE_SIZE).strong()).truncate());
                        if profile.as_ref().is_some_and(|i| i.details.verified) {
                            ui.label(mi::ICON_VERIFIED.rich_text().size(16.0).color(theme.palette.primary));
                        }
                    });
                    let subtitle = profile
                        .as_ref()
                        .and_then(|i| i.followers)
                        .map_or_else(|| provider_label(track.provider).to_owned(), followers_text);
                    ui.add(egui::Label::new(RichText::new(subtitle).size(12.5).color(muted)).truncate());
                });
            });
            if let Some(text) = profile.as_ref().and_then(|i| i.details.description.as_deref()) {
                ui.add_space(8.0);
                // Не больше `ARTIST_BIO_ROWS` строк, остальное обрезается многоточием; целиком описание в окне.
                ui.label(clamped_text(text, (13.0, muted), ui.available_width(), ARTIST_BIO_ROWS));
            }
            if let Some(subscribed) = follow {
                ui.add_space(10.0);
                toggle_follow = follow_button(ui, theme, subscribed, None);
            }
        });
        if toggle_follow {
            self.ctl.toggle_subscription(&artist);
        }
        if open_dialog {
            self.side_artist_dialog = true;
        }
    }

    /// Окно «Об исполнителе» поверх приложения: большое фото, имя, подписчики и город, описание целиком и ссылки автора.
    /// Закрывается крестиком, Esc и щелчком по затемнению. И появляется, и закрывается плавно: пока оно гаснет, ещё
    /// рисуется, но щелчки и Esc уже не читаются. Звать каждый кадр из `app.rs`.
    pub(crate) fn show_side_artist_dialog(&mut self, ctx: &egui::Context, theme: &Theme) {
        let fade = dialog_fade(ctx, theme, "side_artist", self.side_artist_dialog);
        if fade <= 0.0 {
            return; // закрыто и уже погасло
        }
        let Some(track) = self.ctl.now.clone() else {
            self.side_artist_dialog = false; // трек закончился и очередь пуста: показывать больше нечего
            return;
        };
        let Some(artist) = track.artists.first().and_then(|name| artist_ref_for_name(&track, name)) else {
            self.side_artist_dialog = false;
            return;
        };
        let profile =
            self.ctl.side_artist(&artist).and_then(Part::ready).cloned().or_else(|| self.ctl.subscription_profile(&artist).cloned());
        let body = |ui: &mut Ui| artist_dialog_body(ui, theme, &artist, profile.as_ref());
        let out = fading_modal_card(ctx, theme, ("side_artist_info", ARTIST_DIALOG_W), fade, body);
        if !self.side_artist_dialog {
            return; // окно гаснет: повторные щелчки и Esc ему уже не нужны
        }
        match out.inner {
            Some(DialogAction::OpenPage) => {
                self.side_artist_dialog = false;
                self.open_artist(artist);
            }
            Some(DialogAction::Close) => self.side_artist_dialog = false,
            None if out.dismissed => self.side_artist_dialog = false,
            None => {}
        }
    }
}

/// Что выбрали в окне «Об исполнителе».
pub(super) enum DialogAction {
    Close,
    OpenPage,
}

/// Лучшая картинка автора для карточки: широкая шапка профиля, а если её нет, аватар.
fn artist_photo_url(info: &ArtistInfo) -> Option<&str> {
    info.details.header_url.as_deref().or(info.avatar_url.as_deref())
}

/// Содержимое окна «Об исполнителе». Чего у автора нет (описания, города, ссылок), того не рисуем.
fn artist_dialog_body(ui: &mut Ui, theme: &Theme, artist: &ArtistRef, info: Option<&ArtistInfo>) -> Option<DialogAction> {
    let muted = theme.palette.on_surface_variant;
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Об исполнителе").size(theme.text_size(TextRole::TitleLarge)).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if close_button(ui, theme) {
                action = Some(DialogAction::Close);
            }
        });
    });
    ui.add_space(8.0);
    if let Some(url) = info.and_then(artist_photo_url) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, width * ARTIST_PHOTO_RATIO), Sense::hover());
        remote_cover(ui, theme, rect, url, &artist.name, f32::from(theme.shape_radius(ShapeRole::Large)));
        ui.add_space(12.0);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new(&artist.name).size(22.0).strong());
        if info.is_some_and(|i| i.details.verified) {
            ui.label(mi::ICON_VERIFIED.rich_text().size(20.0).color(theme.palette.primary));
        }
    });
    let facts = artist_facts(info);
    if !facts.is_empty() {
        ui.add_space(2.0);
        ui.label(RichText::new(facts.join(" · ")).size(13.0).color(muted));
    }
    if let Some(text) = info.and_then(|i| i.details.description.as_deref()) {
        ui.add_space(10.0);
        let area = ScrollArea::vertical().max_height(ARTIST_BIO_MAX_H).id_salt("side_artist_bio");
        area.show(ui, |ui| {
            autoscroll::apply_to_area(ui);
            ui.add(egui::Label::new(RichText::new(text).size(14.0)).wrap());
        });
    }
    if let Some(links) = info.map(|i| &i.details.links).filter(|l| !l.is_empty()) {
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            for link in links {
                if pill_button(ui, theme, &link.title, None, ButtonKind::Tonal).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&link.url));
                }
            }
        });
    }
    ui.add_space(14.0);
    if pill_button(ui, theme, "Открыть страницу исполнителя", None, ButtonKind::Filled).clicked() {
        action = Some(DialogAction::OpenPage);
    }
    action
}

/// Короткие факты об авторе для строки под именем: подписчики, число треков, откуда он.
fn artist_facts(info: Option<&ArtistInfo>) -> Vec<String> {
    let Some(info) = info else { return Vec::new() };
    let mut facts = Vec::new();
    if let Some(n) = info.followers {
        facts.push(followers_text(n));
    }
    if let Some(n) = info.track_count {
        facts.push(format!("{n} {}", super::format::plural_ru(u64::from(n), "трек", "трека", "треков")));
    }
    if let Some(place) = info.details.location.as_deref() {
        facts.push(place.to_owned());
    }
    facts
}

/// Кнопка-крестик (закрыть) в шапке списков и окна. Рисует общий крестик (`toast::close_button`): значок по центру круга,
/// вдавливание и подсветка как у остальных кнопок приложения. `true` по щелчку.
pub(super) fn close_button(ui: &mut Ui, theme: &Theme) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(CLOSE_SIDE), Sense::hover());
    super::toast::close_button(ui, theme, rect)
}

/// Заголовок карточки текста и подпись её кнопки для свёрнутого (`open == false`) и развёрнутого вида.
fn lyrics_card_texts(open: bool) -> (&'static str, &'static str) {
    if open { ("Текст", "Свернуть") } else { ("Предпросмотр трека", "Развернуть") }
}

/// Гасим карточку вместе с её отступом, не меняя развёрнутое состояние и переносы строк.
fn side_lyrics_slot(ui: &mut Ui, theme: &Theme, visible: bool, paint: impl FnOnce(&mut Ui)) {
    let secs = if theme.settings.reduce_motion { 0.0 } else { LYRICS_EXPAND_SECS };
    let shown = expand_curve(ui.ctx().animate_bool_with_time(Id::unique("side_lyrics_visible"), visible, secs));
    let mut card = ui.new_child(UiBuilder::new().id_salt("side_lyrics_slot"));
    if shown <= 0.0 {
        return;
    }
    if shown < 1.0 {
        // До отрисовки полную высоту знаем только по предыдущему кадру. Саму карточку всегда верстаем целиком.
        let height = card.response().rect.height().max(0.0);
        let mut clip = card.clip_rect();
        clip.max.y = clip.bottom().min(card.cursor().top() + height * shown);
        card.set_clip_rect(clip);
        card.multiply_opacity(shown);
    }
    paint(&mut card);
    ui.add_space((card.min_rect().height() + ui.spacing().item_spacing.y + CARD_GAP) * shown);
}

/// Карточка текста: свёрнутая «Предпросмотр трека», развёрнутая «Текст». Кнопка смены вида выезжает снизу из-под карточки,
/// пока на ней курсор. Разворот и сворачивание идут плавно. Что именно показать, решает `side_lyrics::card_body`.
/// `open` хранится в `McrateApp`.
fn side_lyrics_card(ui: &mut Ui, theme: &Theme, body: CardBody<'_>, open: &mut bool) {
    let (title, button) = lyrics_card_texts(*open);
    // Доля разворота 0..=1: egui сам ведёт значение по времени и применяет кривую `expand_curve`.
    let secs = if theme.settings.reduce_motion { 0.0 } else { LYRICS_EXPAND_SECS };
    let grown = ui.ctx().animate_bool_with_time_and_easing(Id::unique("side_lyrics_expand"), *open, secs, expand_curve);
    let (rect, _) = card_frame(ui, theme, |ui| {
        ui.set_min_height(LYRICS_OPEN_MIN_H * grown); // растёт и сжимается вместе с долей разворота
        ui.label(RichText::new(title).size(CARD_TITLE_SIZE).strong());
        ui.add_space(4.0);
        paint_card_body(ui, theme, body, grown);
        // Место под кнопку занято всегда: иначе карточка прыгала бы по высоте, когда кнопка появляется и исчезает.
        ui.add_space(LYRICS_BUTTON_H + LYRICS_BUTTON_INSET);
    });
    let hovered = ui.rect_contains_pointer(rect);
    let secs = if theme.settings.reduce_motion { 0.0 } else { LYRICS_BUTTON_SECS };
    let shown = ui.ctx().animate_bool_with_time_and_easing(Id::unique("side_lyrics_button_show"), hovered, secs, button_curve);
    if shown > 0.0 && card_pill(ui, theme, rect, (button, shown), hovered) {
        *open = !*open;
    }
}

/// Прямоугольники шапки списков внутри `header`: слева полоса вкладок, справа по центру по высоте кнопка-крестик.
/// Вместе они ровно покрывают шапку и не перекрываются, как бы ни была узка панель.
fn list_header_rects(header: Rect) -> (Rect, Rect) {
    let close = Rect::from_center_size(pos2(header.right() - CLOSE_SIDE / 2.0, header.center().y), Vec2::splat(CLOSE_SIDE));
    let strip = Rect::from_min_max(header.min, pos2(close.left().max(header.left()), header.bottom()));
    (strip, close)
}

/// Доля показа окна от 0 до 1: растёт, пока окно открыто (`open`), и падает после закрытия. Окно рисуют, пока доля больше нуля.
/// `key` у каждого окна свой, чтобы доли не смешивались. При «уменьшить анимацию» окно появляется и пропадает сразу.
pub(super) fn dialog_fade(ctx: &egui::Context, theme: &Theme, key: &str, open: bool) -> f32 {
    let secs = if theme.settings.reduce_motion { 0.0 } else { DIALOG_FADE_SECS };
    ctx.animate_bool_with_time_and_easing(Id::unique(("side_dialog_fade", key)), open, secs, expand_curve)
}

/// Кривая разворота карточки: Material «standard», плавный старт и финиш.
fn expand_curve(t: f32) -> f32 {
    cubic_bezier(STANDARD, t)
}

/// Кривая появления кнопки: та же, что у сообщения над плеером (`toast.rs`), быстрый выезд с мягкой остановкой.
fn button_curve(t: f32) -> f32 {
    cubic_bezier(EMPHASIZED_DECELERATE, t)
}

/// Кнопка-«таблетка» у правого нижнего угла карточки. `shown` (0..=1): сколько её видно. Она выезжает снизу из-под
/// карточки и проявляется: пока `shown` меньше единицы, она сдвинута вниз и обрезана краем карточки, поэтому виден только
/// кусок внутри неё. Цвета перевёрнуты (светлая на тёмной теме и наоборот): так она читается и на прозрачной карточке
/// Material 3, и на стеклянной подложке. Нажимается, только пока курсор на карточке (`active`). `true` по щелчку.
fn card_pill(ui: &mut Ui, theme: &Theme, card: Rect, (label, shown): (&str, f32), active: bool) -> bool {
    let p = &theme.palette;
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(13.0), p.surface);
    let size = vec2(galley.size().x + 2.0 * LYRICS_BUTTON_PAD_X, LYRICS_BUTTON_H);
    let resting = Rect::from_min_size(card.right_bottom() - size - Vec2::splat(LYRICS_BUTTON_INSET), size);
    let rect = resting.translate(vec2(0.0, (1.0 - shown) * (LYRICS_BUTTON_H + LYRICS_BUTTON_INSET)));
    if active {
        let id = Id::unique("side_lyrics_button");
        let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        // Вдавливание, как у остальных кнопок: клик ловится по исходному прямоугольнику, рисуется сжатый.
        let drawn = press_rect(ui, id, &resp, rect);
        let (area, shift) = press_layout(theme, rect, drawn);
        let hovered = resp.hovered();
        press_content(ui, shift, |ui| {
            paint_pill(&ui.painter().with_clip_rect(card), (area, galley), (p.on_surface, p.surface), (shown, hovered));
        });
        resp.clicked()
    } else {
        paint_pill(&ui.painter().with_clip_rect(card), (rect, galley), (p.on_surface, p.surface), (shown, false));
        false
    }
}

/// Рисует «таблетку»: заливка и подпись с прозрачностью `shown`; в покое чуть приглушена, под курсором полная.
fn paint_pill(
    painter: &egui::Painter,
    (rect, galley): (Rect, std::sync::Arc<egui::Galley>),
    (fill, text): (egui::Color32, egui::Color32),
    (shown, hot): (f32, bool),
) {
    let rest = if hot { 1.0 } else { f32::from(LYRICS_BUTTON_REST_ALPHA) / 255.0 };
    painter.rect_filled(rect, CornerRadius::same(255), fill.gamma_multiply(shown * rest));
    painter.galley(rect.center() - galley.size() * 0.5, galley, text.gamma_multiply(shown));
}

/// Панель, пока ничего не играет.
fn side_empty(ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space(40.0);
        ui.label(RichText::new("Сейчас ничего не играет").size(18.0).strong());
    });
}

/// Радиус скругления среза у прокручиваемых областей правой панели: тот же, что у карточек в ней
/// и у главного окна (`Theme::pane_radius`), чтобы углы во всём окне были одной формы.
fn list_clip_radius(theme: &Theme) -> f32 {
    f32::from(theme.pane_radius())
}

/// Радиус фото внутри карточки: углы карточки минус её внутренний отступ, чтобы вложенные углы шли параллельно внешним.
fn card_inner_radius(theme: &Theme) -> f32 {
    (f32::from(theme.pane_radius()) - f32::from(CARD_PAD)).max(0.0)
}

/// Карточка на всю ширину панели с заливкой темы, без нажатия. Возвращает занятый прямоугольник и радиус углов.
pub(super) fn card_frame(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui)) -> (Rect, CornerRadius) {
    let radius = CornerRadius::same(theme.pane_radius());
    let frame = Frame::new().fill(theme.side_card_fill()).corner_radius(radius).inner_margin(Margin::same(CARD_PAD));
    let rect = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        })
        .response
        .rect;
    (rect, radius)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Design, GraphicsSettings};

    /// Карточка занимает всю ширину панели и имеет высоту по содержимому в обеих темах.
    #[test]
    fn card_fills_the_panel_width_in_both_designs() {
        for design in [Design::Material3, Design::LiquidGlass] {
            let theme = Theme::new(&GraphicsSettings { design, ..GraphicsSettings::default() });
            let ctx = egui::Context::default();
            let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(248.0, 600.0));
            let mut size = Vec2::ZERO;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
                    let before = ui.cursor().min;
                    card_frame(ui, &theme, |ui| {
                        ui.label("Текст трека");
                    });
                    size = vec2(ui.min_rect().width(), ui.cursor().min.y - before.y);
                });
            });
            output.textures_delta.clear(); // egui требует явно «погасить» результат прогона
            assert!((size.x - panel.width()).abs() < 0.5, "{design:?}: ширина карточки {}", size.x);
            assert!(size.y > f32::from(CARD_PAD) * 2.0, "{design:?}: высота карточки {}", size.y);
        }
    }

    #[test]
    fn side_lyrics_slot_fades_and_collapses_with_its_gap() {
        for design in [Design::Material3, Design::LiquidGlass] {
            let ctx = egui::Context::default();
            let draw = |visible, reduce_motion| {
                let theme = Theme::new(&GraphicsSettings { design, reduce_motion, ..GraphicsSettings::default() });
                let mut opacity = None;
                let mut height = 0.0;
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let top = ui.cursor().top();
                    ui.multiply_opacity(0.5);
                    side_lyrics_slot(ui, &theme, visible, |ui| {
                        opacity = Some(ui.opacity());
                        ui.set_min_height(200.0);
                    });
                    height = ui.cursor().top() - top;
                });
                output.textures_delta.clear();
                (height, opacity)
            };
            let full = draw(true, false);
            assert_eq!(full.1, Some(0.5));
            let (height, opacity) = draw(false, false);
            assert!(height > 0.0 && height < full.0);
            assert!(opacity.is_some_and(|a| a > 0.0 && a < 0.5));
            assert_eq!(draw(false, true), (0.0, None));
            assert_eq!(draw(true, true), full);
        }
    }

    /// Свёрнутая и развёрнутая карточка текста называются и подписывают кнопку по-разному.
    #[test]
    fn lyrics_card_texts_follow_the_state() {
        assert_eq!(lyrics_card_texts(false), ("Предпросмотр трека", "Развернуть"));
        assert_eq!(lyrics_card_texts(true), ("Текст", "Свернуть"));
    }

    /// Обе кривые начинаются в нуле и заканчиваются в единице: иначе карточка и кнопка скакали бы в начале и в конце.
    #[test]
    fn animation_curves_run_from_zero_to_one() {
        for curve in [expand_curve, button_curve] {
            assert!(curve(0.0).abs() < 1e-3 && (curve(1.0) - 1.0).abs() < 1e-3);
            assert!(curve(0.5) > 0.0 && curve(0.5) <= 1.01);
        }
    }

    /// Шапка списков не выходит за свою ширину ни при какой ширине панели: крестик виден, вкладки не заходят под него.
    #[test]
    fn list_header_never_overflows_a_narrow_panel() {
        for width in [120.0, 244.0, 272.0, 400.0] {
            let header = Rect::from_min_size(pos2(80.0, 10.0), vec2(width, HEADER_H));
            let (strip, close) = list_header_rects(header);
            assert!(header.contains_rect(close), "{width}: крестик вне шапки");
            assert!(header.contains_rect(strip), "{width}: вкладки вне шапки");
            assert!(strip.right() <= close.left() + 1e-3, "{width}: вкладки заходят под крестик");
        }
    }

    /// Панель открывается на «Сейчас играет»: списки включают только явным действием.
    #[test]
    fn panel_starts_on_now_playing() {
        assert_eq!(SidePanelMode::default(), SidePanelMode::NowPlaying);
    }

    /// Строка фактов об авторе: только то, что есть; без сведений пусто, число треков склоняется.
    #[test]
    fn artist_facts_list_only_what_is_known() {
        use mcrate_core::{ArtistDetails, ProviderKind};
        assert!(artist_facts(None).is_empty());
        let mut info = ArtistInfo {
            provider: ProviderKind::SoundCloud,
            id: "1".into(),
            name: "А".into(),
            avatar_url: None,
            followers: None,
            track_count: Some(2),
            details: ArtistDetails::default(),
        };
        assert_eq!(artist_facts(Some(&info)), ["2 трека"]);
        info.followers = Some(1000);
        info.details.location = Some("Minsk, BY".into());
        let facts = artist_facts(Some(&info));
        assert_eq!(facts.len(), 3);
        assert_eq!(facts[2], "Minsk, BY");
        assert_eq!(artist_photo_url(&info), None);
        info.avatar_url = Some("https://a".into());
        info.details.header_url = Some("https://h".into());
        assert_eq!(artist_photo_url(&info), Some("https://h"), "шапка важнее аватара");
    }

    /// Разные кнопки панели не делят `Id::unique`: пустая заглушка не может «забрать» клик чужой.
    #[test]
    fn side_panel_ids_are_distinct() {
        assert_ne!(Id::unique("side_lyrics_button"), Id::unique("side_panel_shield"));
        assert_ne!(Id::unique("side_track_artists"), Id::unique("np_track_artists"));
    }
}
