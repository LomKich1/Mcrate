//! Экран «Сейчас играет».
//!
//! Аудиовизуализатор рисуется отдельным фоновым слоем у нижнего края — как в исходном экране,
//! но теперь это гладкая непрерывная линия спектра (слева низкие частоты, справа высокие) из mcrate-audio.
//! Поверх неё лежит ОДНА карточка на всю контентную панель (без отступов от краёв и без заголовка над ней);
//! в ней две области без зазора: трек и анимируемая панель текста, между ними тонкая линия.
//! Линию-разделитель можно тянуть мышью, меняя ширину областей друг относительно друга
//! (двойной клик возвращает исходное соотношение). Минимумы: `LEFT_MIN` и `RIGHT_MIN`.

use egui::{
    Align, CursorIcon, FontId, Id, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};

use super::anim::spring_step;
use super::autoscroll;
use super::column_resize::{handle, paint_grip, pixel_center};
use super::format::artists_text;
use super::layout::{cover_side, wheel_scroll_area};
use super::widgets::{
    ArtistLinks, ButtonKind, IconButton, LinkRequest, album_or_single, artist_links, icon_button, like_button, request_link, track_cover,
};
use super::window_layout::HANDLE_HIT;
use crate::app::{McrateApp, View};
use crate::controller::{Controller, LyricsStatus, provider_label};
use crate::icons::Icon;
use crate::theme::{Surface, Theme, with_alpha};

/// Отступ содержимого областей от краёв карточки.
const NP_PAD: f32 = 24.0;
/// Ширина полосы вокруг линии между областями, за которую можно тянуть.
const DIVIDER_HIT: f32 = HANDLE_HIT;
const LEFT_MIN: f32 = 280.0;
const RIGHT_MIN: f32 = 250.0;
/// Доля ширины области, которую занимает карточка текста, пока пользователь не двигал разделитель.
const DEFAULT_SPLIT: f32 = 0.55;
/// Идентификатор разделителя в памяти egui (один на приложение).
const SPLIT_ID: &str = "np_split_handle";
/// Кнопка «скрыть/показать текст» стоит в правом верхнем углу области страницы: при открытом тексте
/// это шапка карточки текста, при закрытом — угол карточки трека (место на экране одно и то же).
const TOGGLE_SIZE: f32 = 32.0;
/// Диаметр сердечка «Нравится» под названием трека.
const NP_LIKE_SIZE: f32 = 40.0;
const TOGGLE_INSET_RIGHT: f32 = 18.0;
const TOGGLE_INSET_TOP: f32 = 16.0;
/// Пружина двигает число от 0 до этого значения (а не до 1): у `spring_step` порог остановки
/// 0,05 задан для пикселей, и на шкале 0..1 пружина «замирала» бы, не дойдя 5% до цели.
const SPRING_SCALE: f32 = 100.0;

/// Где лежит карточка экрана и две её области в этом кадре.
/// Страница считает их один раз, а рисует либо сама (обычные темы), либо стеклянный слой
/// поверх страницы (Liquid Glass): стекло должно лежать НАД страницей, иначе ему нечего преломлять.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NpLayout {
    /// Вся карточка: контентная панель целиком.
    pub card: Rect,
    /// Область трека (обложка, название). Её размер плавно меняется, когда уезжает текст.
    pub left: Rect,
    /// Область текста уже со сдвигом вправо. Её размер НЕ меняется: она целиком выезжает за край карточки.
    pub lyrics: Rect,
    /// Узкое окно: области друг под другом (иначе рядом).
    pub stacked: bool,
    /// `false`, когда карточка текста уехала за правый край окна целиком (рисовать нечего).
    pub lyrics_visible: bool,
    /// Центр кнопки «скрыть/показать текст».
    pub toggle_center: Pos2,
    /// Полоса вокруг линии между областями, за которую можно тянуть. Есть только в раскладке «рядом» и когда
    /// текст открыт целиком: пока панель едет, разделителя нет.
    pub divider: Option<Rect>,
}

/// Состояние экрана. Лежит в `McrateApp`, а не во временной памяти egui: страница в Liquid Glass
/// рисуется дважды за кадр (на экран и за кадр), а стеклянный слой ещё и отдельно от неё.
#[derive(Clone, Debug)]
pub(crate) struct NowPlayingState {
    /// Хочет ли пользователь видеть панель текста (по умолчанию да).
    pub lyrics_open: bool,
    /// Положение панели на шкале 0..=`SPRING_SCALE` (0 спрятана, `SPRING_SCALE` показана).
    /// Двигает его пружина (см. `step_now_playing`), поэтому в пути оно слегка перелетает цель.
    pub lyrics_pos: f32,
    /// Скорость пружины. При повторном нажатии не обнуляется: панель разворачивается плавно.
    pub lyrics_vel: f32,
    /// Какую долю ширины области занимает карточка текста (двигается разделителем, живёт до закрытия приложения).
    pub split: f32,
    /// Раскладка этого кадра. Страница пишет её, стеклянный слой читает. Перед страницей стирается.
    pub layout: Option<NpLayout>,
}

impl Default for NowPlayingState {
    fn default() -> Self {
        Self { lyrics_open: true, lyrics_pos: SPRING_SCALE, lyrics_vel: 0.0, split: DEFAULT_SPLIT, layout: None }
    }
}

/// Допустимая ширина области текста при ширине карточки `width`: не уже `RIGHT_MIN`, и области трека остаётся `LEFT_MIN`.
fn right_bounds(width: f32) -> (f32, f32) {
    (RIGHT_MIN, (width - LEFT_MIN).max(RIGHT_MIN))
}

/// Где лежит содержимое области `region`: с отступом `NP_PAD`, а у нижнего края карточки ещё и выше плеера,
/// который лежит поверх карточки (`bottom_inset` = сколько снизу закрыто плеером).
fn np_content_rect(card: Rect, region: Rect, bottom_inset: f32) -> Rect {
    let mut r = region.shrink(NP_PAD);
    if region.bottom() >= card.bottom() - 0.5 {
        r.max.y = (card.bottom() - bottom_inset).max(r.min.y + 120.0);
    }
    Rect::from_min_size(r.min, r.size().max(Vec2::ZERO))
}

/// Раскладка карточки `body` (вся контентная панель). `shown` = 0..1 (у пружины в пути чуть выходит за границы),
/// `window_right` = правый край окна (до него панель текста уезжает), `split` = доля ширины под область текста.
fn np_layout(body: Rect, shown: f32, window_right: f32, split: f32) -> NpLayout {
    let side_by_side = body.width() >= LEFT_MIN + RIGHT_MIN;
    let mut divider = None;
    // `final_lyrics` = где область текста стоит, когда открыта полностью. Размер всегда этот.
    let (left, final_lyrics) = if side_by_side {
        let (min_right, max_right) = right_bounds(body.width());
        let target_right = (body.width() * split).clamp(min_right, max_right);
        // Область трека занимает всё, что не заняла панель текста: между ними нет зазора.
        // `.clamp(..)` нужен из-за перелёта пружины: при закрытии `shown` кратко уходит ниже нуля.
        let left_width = (body.width() - target_right * shown).clamp(LEFT_MIN, body.width());
        let left = Rect::from_min_size(body.min, vec2(left_width, body.height()));
        let final_lyrics = Rect::from_min_max(pos2(body.right() - target_right, body.top()), body.max);
        // Разделитель — полоса по линии между областями, когда текст открыт целиком (пружина успокоилась).
        if (shown - 1.0).abs() < 0.01 {
            let x = final_lyrics.left();
            divider = Some(Rect::from_min_max(pos2(x - DIVIDER_HIT / 2.0, body.top()), pos2(x + DIVIDER_HIT / 2.0, body.bottom())));
        }
        (left, final_lyrics)
    } else {
        // Узкое окно: области друг под другом.
        let target_left = body.height() * 0.54;
        let target_right = (body.height() - target_left).max(0.0);
        let left_height = (body.height() - target_right * shown).clamp(0.0, body.height());
        (
            Rect::from_min_size(body.min, vec2(body.width(), left_height)),
            Rect::from_min_max(pos2(body.left(), body.bottom() - target_right), body.max),
        )
    };
    // Сдвиг вправо: при `shown = 1` нулевой, при `shown = 0` левый край области как раз у края окна.
    let shift = (1.0 - shown) * (window_right - final_lyrics.left()).max(0.0);
    let lyrics = final_lyrics.translate(vec2(shift, 0.0));
    // Кнопка текста. В обычной раскладке стоит в правом верхнем углу карточки. В узкой область текста
    // снизу, поэтому кнопка плавно ездит вместе с её открытием: от угла карточки к шапке области.
    let button_top = if side_by_side {
        body.top()
    } else {
        let t = shown.clamp(0.0, 1.0);
        body.top() + (final_lyrics.top() - body.top()) * t
    };
    let toggle_center = pos2(body.right() - TOGGLE_INSET_RIGHT - TOGGLE_SIZE / 2.0, button_top + TOGGLE_INSET_TOP + TOGGLE_SIZE / 2.0);
    NpLayout {
        card: body,
        left,
        lyrics,
        stacked: !side_by_side,
        lyrics_visible: lyrics.left() < window_right - 0.5 && lyrics.height() > 1.0,
        toggle_center,
        divider,
    }
}

impl McrateApp {
    /// Двигает панель текста той же пружиной, что и пилюлю выделения в рейке (`spring_step`):
    /// небольшой перелёт и остановка, а при повторном нажатии посреди пути скорость сохраняется.
    /// Вызывать РОВНО раз за кадр из `McrateApp::ui` (а не из страницы: её замыкание выполняется
    /// дважды за кадр, и время шло бы вдвое быстрее).
    pub(crate) fn step_now_playing(&mut self, ctx: &egui::Context) {
        let target = if self.np.lyrics_open { SPRING_SCALE } else { 0.0 };
        if self.theme.settings.reduce_motion {
            // «Уменьшить анимацию»: без пружины, сразу на месте.
            self.np.lyrics_pos = target;
            self.np.lyrics_vel = 0.0;
            return;
        }
        // `stable_dt` = сглаженная длительность кадра в секундах. Верхний предел такой же, как у
        // пилюли: долгий кадр не должен «взрывать» пружину.
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.064);
        if spring_step(&mut self.np.lyrics_pos, &mut self.np.lyrics_vel, target, dt) {
            ctx.request_repaint(); // следующий кадр сразу, не ждём события мыши
        }
    }

    /// Страница экрана: волна и раскладка. Саму карточку она рисует только без Liquid Glass;
    /// в Liquid Glass её рисует `now_playing_glass_cards` поверх страницы.
    /// Карточка занимает всю контентную панель: вылет страницы (`bleed`) возвращает отступы, а заголовка над ней нет.
    pub(crate) fn now_playing_view(&mut self, ui: &mut Ui, theme: &Theme) {
        // Волна рисуется первой: карточка и надписи останутся поверх неё.
        self.paint_background_wave(ui, theme);

        let pane = self.bleed.expand(ui.available_rect_before_wrap());
        let window_right = ui.ctx().viewport_rect().right();
        let shown = self.np.lyrics_pos / SPRING_SCALE;
        let layout = np_layout(pane, shown, window_right, self.np.split);
        self.np.layout = Some(layout);

        // Liquid Glass: карточку нарисует стеклянный слой (он лежит над страницей и преломляет её).
        if !theme.glass_active() && self.draw_np_cards(ui, theme, layout, false) {
            self.toggle_lyrics(ui.ctx());
        }
    }

    /// Разделитель между областями: тянем мышью, двойной клик возвращает `DEFAULT_SPLIT`.
    /// Положение считаем по курсору (а не накоплением сдвигов), поэтому у границы минимума область не «уплывает»
    /// от курсора. Смещение точки захвата относительно линии запоминаем, чтобы при нажатии не было скачка.
    /// Возвращает `(доля изменилась, насколько «горячая» ручка 0..1)`; саму ручку рисует `draw_np_cards` уже поверх карточки.
    fn np_divider(&mut self, ui: &mut Ui, theme: &Theme, divider: Rect, body: Rect) -> (bool, f32) {
        let out = handle(ui, theme, egui::Id::unique(SPLIT_ID), divider);
        let mut changed = false;

        if let Some(line_x) = out.edge_x {
            // Линия стоит под курсором (с поправкой на захват): справа от неё ширина области текста.
            let right = body.right() - line_x;
            let (min_right, max_right) = right_bounds(body.width());
            let split = right.clamp(min_right, max_right) / body.width();
            if (split - self.np.split).abs() > 1e-4 {
                self.np.split = split;
                changed = true;
            }
        }
        if out.reset && (self.np.split - DEFAULT_SPLIT).abs() > 1e-4 {
            self.np.split = DEFAULT_SPLIT;
            changed = true;
        }
        (changed, out.hot)
    }

    /// Стеклянная карточка «Сейчас играет» (только Liquid Glass). Вызывается из `glass_layout`
    /// ПОСЛЕ страницы, как рейка и плеер: стекло берёт картинку страницы за собой.
    pub(crate) fn now_playing_glass_cards(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.view != View::NowPlaying {
            return;
        }
        if let Some(layout) = self.np.layout
            && self.draw_np_cards(ui, theme, layout, true)
        {
            self.toggle_lyrics(ui.ctx());
        }
    }

    /// Открывает экран «Сейчас играет», запомнив текущий: стрелка в плеере при закрытии вернёт на него.
    /// Повторный вызов на самом экране ничего не делает, чтобы «вернуться» не вело обратно на «Сейчас играет».
    pub(crate) fn open_now_playing(&mut self) {
        if self.view != View::NowPlaying {
            self.view_before_np = self.view;
            self.view = View::NowPlaying;
        }
    }

    fn toggle_lyrics(&mut self, ctx: &egui::Context) {
        self.np.lyrics_open = !self.np.lyrics_open;
        ctx.request_repaint(); // чтобы анимация началась в следующем кадре без задержки
    }

    /// Нарисовать карточку с обеими областями. `shield` = поставить невидимый щит под карточкой, чтобы клики и
    /// прокрутка не проваливались в страницу под стеклом (как у рейки и плеера).
    /// Кнопка «скрыть/показать текст» рисуется поверх карточки; `true` = её нажали.
    fn draw_np_cards(&mut self, ui: &mut Ui, theme: &Theme, layout: NpLayout, shield: bool) -> bool {
        let track = self.ctl.now.clone();

        if shield {
            ui.interact(layout.card, egui::Id::unique("np_card_shield"), Sense::click_and_drag());
        }
        // Разделитель регистрируется ПОСЛЕ щита, чтобы тянуться за него можно было и под стеклом.
        // Если доля изменилась, раскладку пересчитываем сразу: области идут за курсором без отставания.
        let mut layout = layout;
        let mut grip_hot = 0.0;
        if let Some(divider) = layout.divider {
            let (changed, hot) = self.np_divider(ui, theme, divider, layout.card);
            grip_hot = hot;
            if changed {
                let shown = self.np.lyrics_pos / SPRING_SCALE;
                layout = np_layout(layout.card, shown, ui.ctx().viewport_rect().right(), self.np.split);
                self.np.layout = Some(layout);
            }
        }

        let bottom_inset = self.bottom_inset;
        let mut card_ui =
            ui.new_child(UiBuilder::new().id_salt("now-playing-card").max_rect(layout.card).layout(Layout::top_down(Align::Min)));
        card_ui.set_clip_rect(layout.card.intersect(card_ui.clip_rect()));
        theme.surface(&mut card_ui, Surface::Dialog, |ui| {
            ui.set_min_size(ui.available_size());
            let clip = layout.card.intersect(ui.clip_rect());

            let left_rect = np_content_rect(layout.card, layout.left, bottom_inset);
            let mut left_ui =
                ui.new_child(UiBuilder::new().id_salt("now-playing-left").max_rect(left_rect).layout(Layout::top_down(Align::Min)));
            left_ui.set_clip_rect(clip.intersect(left_rect.expand(NP_PAD)));
            self.track_panel(&mut left_ui, theme, track.as_ref());

            if layout.lyrics_visible {
                let lyrics_rect = np_content_rect(layout.card, layout.lyrics, bottom_inset);
                let mut lyrics_ui =
                    ui.new_child(UiBuilder::new().id_salt("now-playing-lyrics").max_rect(lyrics_rect).layout(Layout::top_down(Align::Min)));
                lyrics_ui.set_clip_rect(clip.intersect(lyrics_rect.expand(NP_PAD)));
                self.lyrics_panel(&mut lyrics_ui, theme, track.as_ref());

                // Тонкая линия между областями (едет вместе с панелью текста).
                let seam = Stroke::new(1.0, with_alpha(theme.palette.outline_variant, 120));
                let inset = NP_PAD * 0.75;
                let line = if layout.stacked {
                    let y = layout.lyrics.top();
                    [pos2(layout.card.left() + inset, y), pos2(layout.card.right() - inset, y)]
                } else {
                    // Та же ось, что у ручки (см. ниже): шов и ручка стоят строго друг над другом.
                    let x = pixel_center(layout.lyrics.left(), ui.ctx().pixels_per_point());
                    [pos2(x, layout.card.top() + inset), pos2(x, lyrics_rect.bottom())]
                };
                ui.painter().with_clip_rect(clip).line_segment(line, seam);
            }
        });

        // Ручка разделителя: на карточке, а не под ней (под стеклом её бы размыло).
        if let Some(divider) = layout.divider {
            paint_grip(ui, theme, divider.center(), grip_hot);
        }

        let lyrics_open = self.np.lyrics_open;
        let mut toggle_ui = ui.new_child(
            UiBuilder::new()
                .id_salt("now-playing-lyrics-toggle")
                .max_rect(Rect::from_center_size(layout.toggle_center, vec2(TOGGLE_SIZE, TOGGLE_SIZE)))
                .layout(Layout::top_down(Align::Min)),
        );
        icon_button(
            &mut toggle_ui,
            theme,
            IconButton::new(Icon::Note, TOGGLE_SIZE, if lyrics_open { "Скрыть текст трека" } else { "Показать текст трека" })
                .kind(ButtonKind::Tonal),
        )
        .clicked()
    }

    /// Область трека. Поверхности у неё нет: фон даёт общая карточка, отступы задаёт `np_content_rect`.
    fn track_panel(&mut self, ui: &mut Ui, theme: &Theme, track: Option<&mcrate_core::Track>) {
        let p = &theme.palette;
        {
            ui.set_min_size(ui.available_size());
            // Заголовок экрана теперь внутри карточки, в левом верхнем углу.
            ui.heading("Сейчас играет");
            ui.add_space(6.0);
            wheel_scroll_area(ui, "np_track", ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
                area.show(ui, |ui| {
                    autoscroll::apply_to_area(ui);
                    if let Some(track) = track {
                        ui.vertical_centered(|ui| {
                            let compact = ui.available_height() < 560.0;
                            let side = cover_side(ui.available_width(), ui.available_height(), compact).min(340.0);
                            let (cover, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                            track_cover(ui, theme, cover, track, 28.0);
                            ui.add_space(18.0);
                            np_title(ui, track, if compact { 21.0 } else { 25.0 });
                            ui.add_space(4.0);
                            np_artists(ui, theme, track);
                            ui.add_space(10.0);
                            if like_button(ui, theme, self.ctl.is_liked(track), NP_LIKE_SIZE).clicked() {
                                crate::ui::track_menu::like_from_player(self, ui.ctx(), track);
                            }
                            ui.add_space(10.0);
                            let queue_count = self.ctl.queue.len();
                            let queue_position = if queue_count > 0 {
                                format!("В очереди · {} из {queue_count}", self.ctl.queue.index().saturating_add(1).min(queue_count))
                            } else {
                                "Очередь пуста".to_owned()
                            };
                            ui.label(
                                RichText::new(format!("{}  ·  {queue_position}", provider_label(track.provider)))
                                    .size(12.5)
                                    .color(p.on_surface_variant),
                            );
                        });
                    } else {
                        ui.vertical_centered(|ui| {
                            ui.add_space(60.0);
                            ui.label(RichText::new("Сейчас ничего не играет").size(20.0).strong());
                        });
                    }
                })
            });
        }
    }

    /// Область текста. Сетевые запросы и выбор лучшего источника обслуживает Controller.
    fn lyrics_panel(&mut self, ui: &mut Ui, theme: &Theme, track: Option<&mcrate_core::Track>) {
        let p = &theme.palette;
        ui.set_min_size(ui.available_size());

        ui.horizontal(|ui| {
            ui.label(RichText::new("Текст трека").size(18.0).strong());
        });

        let lyrics = self.ctl.lyrics().cloned();
        let status = self.ctl.lyrics_status().clone();
        let startup_error = self.ctl.lyrics_startup_error().map(str::to_owned);
        let track_identity = track.map(|track| format!("{:?}:{}", track.provider, track.id)).unwrap_or_default();
        ui.add_space(8.0);
        if let Some(track) = track {
            ui.label(RichText::new(&track.title).size(15.0).strong());
            ui.label(RichText::new(artists_text(track)).size(12.5).color(p.on_surface_variant));
            ui.add_space(14.0);
        }

        match (&status, lyrics.as_ref()) {
            (LyricsStatus::Loading, _) => {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    ui.spinner();
                    ui.add_space(10.0);
                    ui.label(RichText::new("Ищем текст…").size(14.0).color(p.on_surface_variant));
                });
            }
            (LyricsStatus::Loaded, Some(lyrics)) if lyrics.instrumental => {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(RichText::new("Инструментальная композиция").size(15.0).strong());
                });
            }
            (LyricsStatus::Loaded, Some(lyrics)) => {
                if let Some(synced) = lyrics.synced.as_deref() {
                    let parsed_id = ui.make_persistent_id(("np-lyrics-parsed", lyrics.source.key(), &lyrics.title, &track_identity, synced));
                    let timed_lines = ui.ctx().data_mut(|data| data.get_temp::<Vec<mcrate_lyrics::TimedLyricLine>>(parsed_id));
                    let timed_lines = timed_lines.unwrap_or_else(|| {
                        let parsed = mcrate_lyrics::parse_lrc(synced);
                        ui.ctx().data_mut(|data| data.insert_temp(parsed_id, parsed.clone()));
                        parsed
                    });
                    if !timed_lines.is_empty() {
                        paint_synced_lyrics(
                            ui,
                            theme,
                            &timed_lines,
                            self.ctl.position().as_millis().min(u64::MAX as u128) as u64,
                            theme.settings.reduce_motion,
                            lyrics.source.key(),
                            &lyrics.title,
                            &track_identity,
                        );
                    } else if let Some(text) = lyrics.text(mcrate_lyrics::LyricsTextKind::Plain) {
                        ui.label(RichText::new(text).size(14.0));
                    } else {
                        ui.label(RichText::new("Источник вернул пустой текст.").color(p.on_surface_variant));
                    }
                } else if let Some(text) = lyrics.text(mcrate_lyrics::LyricsTextKind::Plain) {
                    wheel_scroll_area(ui, "np_lyrics_plain", ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
                        area.show(ui, |ui| ui.label(RichText::new(text).size(14.0)))
                    });
                } else {
                    ui.label(RichText::new("Источник вернул пустой текст.").color(p.on_surface_variant));
                }
            }
            (LyricsStatus::NotFound, _) => {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(RichText::new("Текст не найден").size(15.0).strong());
                    ui.add_space(6.0);
                    ui.label(RichText::new("Проверены NetEase Cloud Music и LRCLIB.").size(13.0).color(p.on_surface_variant));
                });
            }
            (LyricsStatus::MissingMetadata, _) => {
                ui.label(RichText::new("Для поиска нужны название трека и исполнитель.").size(13.0).color(p.on_surface_variant));
            }
            (LyricsStatus::Unavailable, _) => {
                let message = startup_error.as_deref().unwrap_or("Нет доступных источников текстов.");
                ui.label(RichText::new(message).size(13.0).color(p.on_surface_variant));
            }
            (LyricsStatus::Error(message), _) => {
                ui.label(RichText::new(format!("Не удалось загрузить текст: {message}")).size(13.0).color(p.on_surface_variant));
            }
            (LyricsStatus::Idle, _) => {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    if track.is_some() {
                        ui.label(RichText::new("Подготовка поиска текста…").size(13.0).color(p.on_surface_variant));
                    } else {
                        ui.label(RichText::new("Сейчас ничего не играет").size(15.0).strong());
                        ui.add_space(6.0);
                        ui.label(RichText::new("Запусти трек, чтобы найти его текст.").size(13.0).color(p.on_surface_variant));
                    }
                });
            }
            (LyricsStatus::Loaded, None) => {
                ui.label(RichText::new("Текст не получен.").size(13.0).color(p.on_surface_variant));
            }
        }
    }

    /// Гладкая линия спектра из mcrate-audio (форма стоит на месте и пульсирует, вбок не едет). Рисуется у нижней кромки всей страницы,
    /// позади обложки и панели текста. Никакой прогресс трека здесь не отображается.
    fn paint_background_wave(&self, ui: &mut Ui, theme: &Theme) {
        let rect = ui.max_rect();
        if rect.width() < 80.0 || rect.height() < 80.0 {
            return;
        }

        let target = &self.ctl.visualizer().samples;
        let id = ui.make_persistent_id("now-playing-wave-smoothing");
        let mut smooth = ui.ctx().data_mut(|d| d.get_temp::<Vec<f32>>(id)).unwrap_or_else(|| vec![0.0; target.len()]);
        if smooth.len() != target.len() {
            smooth.resize(target.len(), 0.0);
        }

        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.05);
        let mut moving = false;
        if theme.settings.reduce_motion {
            smooth.copy_from_slice(target);
        } else {
            for (current, &goal) in smooth.iter_mut().zip(target.iter()) {
                let speed = if goal > *current { 15.0 } else { 5.5 };
                *current += (goal - *current) * (1.0 - (-dt * speed).exp());
                moving |= (goal - *current).abs() > 0.002;
            }
        }

        // Одна непрерывная линия без заливки, подложки и второй параллельной дорожки.
        // Низкая амплитуда остаётся у нижнего края, пики поднимаются вверх.
        let baseline = rect.bottom() - 8.0;
        let max_height = (rect.height() * 0.34).clamp(80.0, 260.0);
        let segments = (target.len() * 3).max(192);
        let mut wave = Vec::with_capacity(segments + 1);

        for i in 0..=segments {
            let x = i as f32 / segments as f32;
            let index = x * (smooth.len() - 1) as f32;
            let left = index.floor() as usize;
            let right = (left + 1).min(smooth.len() - 1);
            let t = index - left as f32;
            let level = smooth[left] + (smooth[right] - smooth[left]) * t;
            let y = baseline - level.clamp(0.0, 1.0) * max_height;
            wave.push(pos2(rect.left() + rect.width() * x, y));
        }

        let p = &theme.palette;
        let painter = ui.painter().with_clip_rect(rect);
        let line = with_alpha(p.primary, if theme.glass_active() { 190 } else { 205 });
        painter.add(Shape::line(wave, Stroke::new(2.2, line)));

        ui.ctx().data_mut(|d| d.insert_temp(id, smooth));
        // Перерисовываем, пока волна живёт (играет трек) или ещё догоняет цель.
        let live = self.ctl.is_playing() && !self.ctl.is_loading();
        if !theme.settings.reduce_motion && (live || moving) {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Перенесённое название подчёркивается по строке на каждую строку раскладки, а не одной чертой снизу.
    #[test]
    fn wrapped_title_gets_an_underline_per_row() {
        let ctx = egui::Context::default();
        let mut found = (0, 0);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let galley = ui.painter().layout(
                "Очень длинное название трека которое не помещается".to_owned(),
                FontId::proportional(22.0),
                egui::Color32::WHITE,
                120.0,
            );
            let lines = row_underlines(pos2(10.0, 10.0), &galley);
            found = (galley.rows.len(), lines.len());
            assert!(lines.iter().all(|[a, b]| a.y == b.y && b.x > a.x), "черта идёт слева направо по одной высоте");
        });
        output.textures_delta.clear();
        assert!(found.0 > 1, "название должно было перенестись, строк: {}", found.0);
        assert_eq!(found.0, found.1);
    }

    fn body(w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(20.0, 20.0), vec2(w, h))
    }

    #[test]
    fn lyrics_card_keeps_its_size_while_sliding() {
        // Главное требование: карточка текста не сжимается, а только едет.
        for (w, h) in [(1100.0, 600.0), (420.0, 700.0)] {
            let open = np_layout(body(w, h), 1.0, 1300.0, DEFAULT_SPLIT).lyrics;
            for shown in [0.0, 0.25, 0.5, 0.75] {
                let moving = np_layout(body(w, h), shown, 1300.0, DEFAULT_SPLIT).lyrics;
                assert!((moving.width() - open.width()).abs() < 0.01);
                assert!((moving.height() - open.height()).abs() < 0.01);
            }
        }
    }

    #[test]
    fn lyrics_card_leaves_through_the_right_window_edge() {
        let open = np_layout(body(1100.0, 600.0), 1.0, 1300.0, DEFAULT_SPLIT);
        assert!(open.lyrics_visible);
        let hidden = np_layout(body(1100.0, 600.0), 0.0, 1300.0, DEFAULT_SPLIT);
        assert!(!hidden.lyrics_visible);
        assert!(hidden.lyrics.left() >= 1300.0 - 0.5);
    }

    #[test]
    fn areas_touch_and_fill_the_whole_card() {
        for (w, h) in [(1100.0, 600.0), (420.0, 700.0)] {
            let b = body(w, h);
            let l = np_layout(b, 1.0, 1300.0, DEFAULT_SPLIT);
            assert_eq!(l.card, b);
            if l.stacked {
                assert!((l.left.bottom() - l.lyrics.top()).abs() < 0.01);
            } else {
                assert!((l.left.right() - l.lyrics.left()).abs() < 0.01);
            }
            assert_eq!(l.left.min, b.min);
            assert_eq!(l.lyrics.max, b.max);
        }
    }

    #[test]
    fn content_stays_above_the_player_only_at_the_card_bottom() {
        let card = body(1100.0, 600.0);
        let l = np_layout(card, 1.0, 1300.0, DEFAULT_SPLIT);
        let inset = 130.0;
        assert!((np_content_rect(card, l.left, inset).bottom() - (card.bottom() - inset)).abs() < 0.01);
        let stacked = np_layout(body(420.0, 700.0), 1.0, 1300.0, DEFAULT_SPLIT);
        let top_area = np_content_rect(stacked.card, stacked.left, inset);
        assert!((top_area.bottom() - (stacked.left.bottom() - NP_PAD)).abs() < 0.01);
    }

    #[test]
    fn track_card_takes_the_freed_space() {
        let open = np_layout(body(1100.0, 600.0), 1.0, 1300.0, DEFAULT_SPLIT);
        let closed = np_layout(body(1100.0, 600.0), 0.0, 1300.0, DEFAULT_SPLIT);
        assert!(closed.left.width() > open.left.width());
        assert!((closed.left.width() - 1100.0).abs() < 0.01);
    }

    #[test]
    fn divider_exists_only_when_side_by_side_and_fully_open() {
        let open = np_layout(body(1100.0, 600.0), 1.0, 1300.0, DEFAULT_SPLIT);
        let gap = open.divider.expect("при открытом тексте разделитель есть");
        assert!((gap.center().x - open.lyrics.left()).abs() < 0.01);
        assert!((gap.width() - DIVIDER_HIT).abs() < 0.01);
        assert!(np_layout(body(1100.0, 600.0), 0.5, 1300.0, DEFAULT_SPLIT).divider.is_none()); // панель едет
        assert!(np_layout(body(1100.0, 600.0), 0.0, 1300.0, DEFAULT_SPLIT).divider.is_none()); // текст скрыт
        assert!(np_layout(body(420.0, 700.0), 1.0, 1300.0, DEFAULT_SPLIT).divider.is_none()); // узкое окно: карточки друг под другом
    }

    #[test]
    fn split_changes_widths_and_respects_minimums() {
        let narrow = np_layout(body(1100.0, 600.0), 1.0, 1300.0, 0.3);
        let wide = np_layout(body(1100.0, 600.0), 1.0, 1300.0, 0.7);
        assert!(wide.lyrics.width() > narrow.lyrics.width());
        assert!(wide.left.width() < narrow.left.width());
        // Ширины двух областей без зазора всегда дают всю карточку.
        for l in [narrow, wide] {
            assert!((l.left.width() + l.lyrics.width() - 1100.0).abs() < 0.01);
        }
        // Крайние значения упираются в минимумы.
        let tiny = np_layout(body(1100.0, 600.0), 1.0, 1300.0, 0.0);
        assert!((tiny.lyrics.width() - RIGHT_MIN).abs() < 0.01);
        let huge = np_layout(body(1100.0, 600.0), 1.0, 1300.0, 1.0);
        assert!((huge.left.width() - LEFT_MIN).abs() < 0.01);
    }

    #[test]
    fn spring_opens_with_a_small_overshoot_and_settles_exactly() {
        // Как у пилюли: пружина чуть перелетает цель и останавливается ровно на ней.
        let (mut pos, mut vel) = (0.0_f32, 0.0_f32);
        let (mut max, mut settled) = (0.0_f32, false);
        for _ in 0..600 {
            let moving = spring_step(&mut pos, &mut vel, SPRING_SCALE, 1.0 / 60.0);
            max = max.max(pos);
            if !moving {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert_eq!(pos, SPRING_SCALE);
        assert!(max > SPRING_SCALE && max < SPRING_SCALE * 1.06, "перелёт {max}");
    }

    #[test]
    fn overshoot_never_breaks_the_layout() {
        // Перелёт в обе стороны: карточка трека остаётся в пределах области, размер текста прежний.
        let reference = np_layout(body(1100.0, 600.0), 1.0, 1300.0, DEFAULT_SPLIT).lyrics;
        for shown in [-0.05, 0.0, 1.0, 1.05] {
            let l = np_layout(body(1100.0, 600.0), shown, 1300.0, DEFAULT_SPLIT);
            assert!(l.left.width() <= 1100.0 && l.left.width() >= LEFT_MIN);
            assert!((l.lyrics.width() - reference.width()).abs() < 0.01);
        }
    }
}

/// Рисует LRC-строки вокруг текущей позиции. Индекс активной строки следует за аудиопозицией,
/// а визуальная позиция пружинно догоняет его, создавая плавную построчную прокрутку.
fn paint_synced_lyrics(
    ui: &mut Ui,
    theme: &Theme,
    lines: &[mcrate_lyrics::TimedLyricLine],
    position_ms: u64,
    reduce_motion: bool,
    source_key: &str,
    title: &str,
    track_identity: &str,
) {
    if lines.is_empty() {
        return;
    }

    let active = lines.partition_point(|line| line.timestamp_ms <= position_ms).saturating_sub(1);
    let target = active as f32;
    let animation_id = ui.make_persistent_id(("np-lyrics-active-line", source_key, title, track_identity));
    let mut animated = ui.ctx().data_mut(|data| data.get_temp::<f32>(animation_id)).unwrap_or(target);
    if reduce_motion {
        animated = target;
    } else {
        let dt = ui.input(|input| input.stable_dt).clamp(0.0, 0.064);
        let blend = 1.0 - (-dt * 13.0).exp();
        animated += (target - animated) * blend;
        if (target - animated).abs() > 0.01 {
            ui.ctx().request_repaint();
        } else {
            animated = target;
        }
    }
    ui.ctx().data_mut(|data| data.insert_temp(animation_id, animated));

    let available = ui.available_rect_before_wrap();
    let height = available.height().clamp(260.0, 900.0);
    let (rect, _) = ui.allocate_exact_size(vec2(available.width(), height), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let pitch = 58.0;
    let radius = ((rect.height() / pitch * 0.5).ceil() as isize + 1).clamp(2, 8);
    let center = animated.round() as isize;
    let first = (center - radius).max(0) as usize;
    let last = (center + radius).min(lines.len() as isize - 1).max(0) as usize;

    for index in first..=last {
        let distance = index as f32 - animated;
        let absolute = distance.abs();
        let y = rect.center().y + distance * pitch;
        if y < rect.top() - pitch || y > rect.bottom() + pitch {
            continue;
        }
        let color = if absolute < 0.42 {
            theme.palette.on_surface
        } else {
            let alpha = (205.0 - absolute * 43.0).clamp(38.0, 190.0) as u8;
            with_alpha(theme.palette.on_surface_variant, alpha)
        };
        let size = if absolute < 0.42 { 19.0 } else { (17.0 - absolute * 0.35).clamp(14.0, 16.5) };
        let galley = painter.layout_no_wrap(
            lines[index].text.clone(),
            FontId::proportional(size),
            color,
        );
        let x = rect.center().x - galley.size().x * 0.5;
        let top = y - galley.size().y * 0.5;
        painter.galley(pos2(x, top), galley, color);
    }
}

/// Название трека. Оно ведёт на экран альбома (у трека без альбома: на его сингл), с подчёркиванием и рукой при наведении.
/// Выравнивание задаёт раскладка вызывающего: по центру на экране «Сейчас играет», от левого края в правой панели.
pub(super) fn np_title(ui: &mut Ui, track: &mcrate_core::Track, size: f32) {
    let color = ui.visuals().strong_text_color();
    if hover_link(ui, RichText::new(&track.title).size(size).strong(), color).clicked() {
        request_link(ui.ctx(), LinkRequest::Album(album_or_single(track)));
    }
}

/// Надпись-ссылка: область нажатия весь блок текста, курсор-«рука», при наведении подчёркиваются все строки (если надпись
/// перенеслась). Так выделяются название трека и «Об исполнителе» в правой панели; имена авторов рисует `artists_row`.
/// `layout_in_ui` раскладывает текст и ставит область нажатия, но сам ничего не рисует: строки нужны нам, чтобы
/// подчеркнуть каждую (обычный `Label` отдаёт только общий прямоугольник, а он подчёркивает одну нижнюю строку).
pub(super) fn hover_link(ui: &mut Ui, text: RichText, color: egui::Color32) -> egui::Response {
    let (pos, galley, resp) = egui::Label::new(text).sense(Sense::click()).layout_in_ui(ui);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if ui.is_rect_visible(resp.rect) {
        ui.painter().galley(pos, galley.clone(), color);
        if resp.hovered() {
            let stroke = Stroke::new(1.0, color);
            for [from, to] in row_underlines(pos, &galley) {
                ui.painter().line_segment([from, to], stroke);
            }
        }
    }
    resp
}

/// Отрезки подчёркивания по одному на каждую строку раскладки `galley`, поставленной в точку `origin`.
/// Края берём по первому и последнему видимому символу строки: пробел на конце переноса не должен удлинять черту.
fn row_underlines(origin: Pos2, galley: &egui::Galley) -> Vec<[Pos2; 2]> {
    galley
        .rows
        .iter()
        .filter_map(|placed| {
            let mut visible = placed.glyphs.iter().filter(|g| !g.chr.is_whitespace());
            let first = visible.next()?;
            let last = visible.last().unwrap_or(first);
            let y = origin.y + placed.pos.y + placed.size.y - 1.0;
            let x = origin.x + placed.pos.x;
            Some([pos2(x + first.pos.x, y), pos2(x + last.max_x(), y)])
        })
        .collect()
}

/// Размер шрифта строки авторов на экране «Сейчас играет».
const NP_ARTIST_SIZE: f32 = 15.0;

/// Авторы по центру экрана «Сейчас играет» (см. `artists_row`).
fn np_artists(ui: &mut Ui, theme: &Theme, track: &mcrate_core::Track) {
    artists_row(ui, theme, track, (Align::Center, Id::unique("np_track_artists")));
}

/// Ряд авторов: у каждого имени свой переход на экран автора (`widgets/track_links.rs`). `align`: по центру области
/// (`Align::Center`) или от её левого края (`Align::Min`). `id` у каждого места свой: экран «Сейчас играет» и правая
/// панель могут стоять в одном кадре, пока панель уезжает, а одинаковые id у разных областей egui считает ошибкой.
/// Центрируем вручную: ширину считаем по той же строке «А, Б», которую рисует `artist_links`.
pub(super) fn artists_row(ui: &mut Ui, theme: &Theme, track: &mcrate_core::Track, (align, id): (Align, Id)) {
    let p = &theme.palette;
    let font = FontId::proportional(NP_ARTIST_SIZE);
    if track.artists.is_empty() {
        ui.label(RichText::new(artists_text(track)).size(NP_ARTIST_SIZE).color(p.on_surface_variant));
        return;
    }
    let line = ui.painter().layout_no_wrap(artists_text(track), font.clone(), p.on_surface_variant).size();
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), line.y), Sense::hover());
    // От левого края ряду можно занять всю ширину (длинное имя обрежется многоточием), по центру только свою.
    let (x, max_w) = if align == Align::Min {
        (area.left(), area.width())
    } else {
        let width = line.x.min(area.width());
        (area.center().x - width * 0.5, width)
    };
    let spec = ArtistLinks { id, pos: pos2(x, area.top()), max_w, font, color: p.on_surface_variant };
    if let Some(artist) = artist_links(ui, spec, track) {
        request_link(ui.ctx(), LinkRequest::Artist(artist));
    }
}
