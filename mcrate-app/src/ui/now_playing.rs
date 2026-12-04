//! Экран «Сейчас играет».
//!
//! Аудиовизуализатор рисуется отдельным фоновым слоем у нижнего края — как в исходном экране,
//! но теперь это гладкая непрерывная линия спектра (слева низкие частоты, справа высокие) из mcrate-audio.
//! Поверх неё лежит ОДНА карточка на всю контентную панель (без отступов от краёв и без заголовка над ней);
//! в ней две области без зазора: трек и анимируемая панель текста, между ними тонкая линия.
//! Линию-разделитель можно тянуть мышью, меняя ширину областей друг относительно друга
//! (двойной клик возвращает исходное соотношение). Минимумы: `LEFT_MIN` и `RIGHT_MIN`.

use egui::{Align, CursorIcon, FontId, Id, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};

use super::anim::spring_step;
use super::format::artists_text;
use super::layout::{cover_side, wheel_scroll_area};
use super::widgets::{ArtistLinks, ButtonKind, IconButton, LinkRequest, album_or_single, artist_links, icon_button, like_button, request_link, track_cover};
use crate::app::{McrateApp, View};
use crate::controller::provider_label;
use crate::icons::Icon;
use crate::theme::{Surface, Theme, with_alpha};

/// Отступ содержимого областей от краёв карточки.
const NP_PAD: f32 = 24.0;
/// Ширина полосы вокруг линии между областями, за которую можно тянуть.
const DIVIDER_HIT: f32 = 14.0;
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

/// Ширина ручки разделителя в физических пикселях. Нечётная, чтобы у неё была своя средняя линия пикселей:
/// тогда ручка и тонкая линия-шов встают на одну ось (иначе они расходятся на полпикселя, а на масштабе 125–150 % и больше).
const GRIP_WIDTH_PX: f32 = 5.0;

/// Середина физического пикселя, в который попадает `x` (в логических единицах egui).
fn pixel_center(x: f32, pixels_per_point: f32) -> f32 {
    ((x * pixels_per_point).floor() + 0.5) / pixels_per_point
}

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
        let id = egui::Id::unique(SPLIT_ID);
        let resp = ui.interact(divider, id, Sense::click_and_drag());
        let mut changed = false;

        if resp.drag_started()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            ui.ctx().data_mut(|d| d.insert_temp(id.with("grab"), pos.x - divider.center().x));
        }
        if resp.dragged()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let grab: f32 = ui.ctx().data_mut(|d| d.get_temp(id.with("grab"))).unwrap_or(0.0);
            // Линия стоит под курсором (с поправкой на захват): справа от неё ширина области текста.
            let right = body.right() - (pos.x - grab);
            let (min_right, max_right) = right_bounds(body.width());
            let split = right.clamp(min_right, max_right) / body.width();
            if (split - self.np.split).abs() > 1e-4 {
                self.np.split = split;
                changed = true;
            }
        }
        if resp.double_clicked() && (self.np.split - DEFAULT_SPLIT).abs() > 1e-4 {
            self.np.split = DEFAULT_SPLIT;
            changed = true;
        }

        // При наведении и перетаскивании ручка вытягивается и цветнеет.
        let hot = resp.hovered() || resp.dragged();
        let t = if theme.settings.reduce_motion {
            if hot { 1.0 } else { 0.0 }
        } else {
            ui.ctx().animate_bool_with_time(id.with("hot"), hot, 0.12)
        };
        let _ = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
        (changed, t)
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
            let p = &theme.palette;
            let color = with_alpha(p.on_surface_variant.lerp_to_gamma(p.primary, grip_hot), (110.0 + 110.0 * grip_hot) as u8);
            let ppp = ui.ctx().pixels_per_point();
            let axis = pixel_center(divider.center().x, ppp);
            let grip = Rect::from_center_size(pos2(axis, divider.center().y), vec2(GRIP_WIDTH_PX / ppp, 36.0 + 20.0 * grip_hot));
            ui.painter().rect_filled(grip, GRIP_WIDTH_PX / ppp / 2.0, color);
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
            wheel_scroll_area(ui, "np_track", ScrollArea::vertical().auto_shrink([false, false]), |area, ui| area.show(ui, |ui| {
                ui.add_space(4.0);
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
                        ui.add_space(8.0);
                        ui.label(RichText::new("Выберите трек в библиотеке или найдите на главной").color(p.on_surface_variant));
                    });
                }
            }));
        }
    }

    /// Область текста. Как и область трека, без собственной поверхности.
    fn lyrics_panel(&self, ui: &mut Ui, theme: &Theme, track: Option<&mcrate_core::Track>) {
        let p = &theme.palette;
        {
            ui.set_min_size(ui.available_size());
            ui.label(RichText::new("Текст трека").size(18.0).strong());
            ui.add_space(8.0);
            wheel_scroll_area(ui, "np_lyrics", ScrollArea::vertical().auto_shrink([false, false]), |area, ui| area.show(ui, |ui| {
                ui.add_space(18.0);
                if let Some(track) = track {
                    ui.label(RichText::new(&track.title).size(15.0).strong());
                    ui.label(RichText::new(artists_text(track)).size(12.5).color(p.on_surface_variant));
                    ui.add_space(32.0);
                }
                ui.vertical_centered(|ui| {
                    ui.add_space(24.0);
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
                    crate::icons::paint(theme, ui.painter(), Icon::Note, icon_rect.center(), 38.0, p.on_surface_variant);
                    ui.add_space(14.0);
                    ui.label(RichText::new("Текст пока недоступен").size(16.0).strong());
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("В текущем бэкенде ещё нет источника и API для получения текстов песен.")
                            .size(13.0)
                            .color(p.on_surface_variant),
                    );
                });
            }));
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
    fn grip_and_seam_share_one_pixel_axis() {
        // Ось лежит на середине пикселя, а ручка в нечётное число пикселей шириной: её края ложатся ровно на границы пикселей.
        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            for x in [700.0_f32, 700.3, 700.5, 700.9] {
                let axis = pixel_center(x, ppp);
                assert!((axis - x).abs() <= 0.5 / ppp + 1e-4, "ось уехала от разделителя");
                let left_px = (axis - GRIP_WIDTH_PX / ppp / 2.0) * ppp;
                assert!((left_px - left_px.round()).abs() < 1e-3, "край ручки не на границе пикселя: ppp {ppp}, x {x}");
            }
        }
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

/// Название трека по центру. Оно ведёт на экран альбома (у трека без альбома: на его сингл), с подчёркиванием и рукой при наведении.
fn np_title(ui: &mut Ui, track: &mcrate_core::Track, size: f32) {
    let text = RichText::new(&track.title).size(size).strong();
    // `Label` с нажатием: переносит длинное название на строки, как обычный.
    let resp = ui.add(egui::Label::new(text).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand);
    if resp.hovered() {
        let y = resp.rect.bottom() - 1.0;
        let stroke = Stroke::new(1.0, ui.visuals().strong_text_color());
        ui.painter().line_segment([pos2(resp.rect.left(), y), pos2(resp.rect.right(), y)], stroke);
    }
    if resp.clicked() {
        request_link(ui.ctx(), LinkRequest::Album(album_or_single(track)));
    }
}

/// Размер шрифта строки авторов на экране «Сейчас играет».
const NP_ARTIST_SIZE: f32 = 15.0;

/// Авторы по центру, у каждого имени свой переход на экран автора (`widgets/track_links.rs`).
/// Ряд кладётся по центру вручную: ширину считаем по той же строке «А, Б», которую рисует `artist_links`.
fn np_artists(ui: &mut Ui, theme: &Theme, track: &mcrate_core::Track) {
    let p = &theme.palette;
    let font = FontId::proportional(NP_ARTIST_SIZE);
    if track.artists.is_empty() {
        ui.label(RichText::new(artists_text(track)).size(NP_ARTIST_SIZE).color(p.on_surface_variant));
        return;
    }
    let line = ui.painter().layout_no_wrap(artists_text(track), font.clone(), p.on_surface_variant).size();
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), line.y), Sense::hover());
    let width = line.x.min(area.width());
    let spec = ArtistLinks {
        id: Id::unique("np_track_artists"),
        pos: pos2(area.center().x - width * 0.5, area.top()),
        max_w: width,
        font,
        color: p.on_surface_variant,
    };
    if let Some(artist) = artist_links(ui, spec, track) {
        request_link(ui.ctx(), LinkRequest::Artist(artist));
    }
}
