//! Мини-плеер: трек слева, управление и перемотка по центру, экран и текст справа.

use super::artist_swap::{Direction, Pose, poses};
use egui::{Align, Align2, CursorIcon, FontId, Id, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use mcrate_audio::RepeatMode;
use mcrate_core::Track;

use super::format::{artists_text, fmt_time};
use super::layout::bar_columns;
use super::ripple;
use super::widgets::{
    ArtistLinks, ButtonKind, IconButton, TitleLink, album_or_single, artist_links, elided, icon_button, loading_outline, place_at,
    press_button, seek_bar, slider_bar, title_link, track_cover,
};
use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::theme::glass::PLAYER_COVER_RADIUS;
use crate::theme::{TextRole, Theme};

/// Высота содержимого панели: ряд кнопок + зазор + строка перемотки.
const CONTROLS_H: f32 = 52.0; // высота главной кнопки «играть»
const SEEK_H: f32 = 24.0; // высота слайдера (как в slider_bar)
const ROW_GAP: f32 = 4.0;
const BAR_H: f32 = CONTROLS_H + ROW_GAP + SEEK_H;
/// Зазор между кнопками управления. Задан явно, чтобы положение каждой кнопки считалось точно.
const BTN_GAP: f32 = 6.0;
const SIZES: [f32; 7] = [36.0, 36.0, 40.0, CONTROLS_H, 40.0, 36.0, 36.0];
const SIDE_BUTTON: f32 = 36.0;

fn control_row(rect: Rect) -> [Rect; 7] {
    let width = SIZES.iter().sum::<f32>() + BTN_GAP * 6.0;
    let mut x = rect.center().x - width * 0.5;
    SIZES.map(|d| {
        let center = pos2(x + d * 0.5, rect.top() + CONTROLS_H * 0.5);
        x += d + BTN_GAP;
        Rect::from_center_size(center, Vec2::splat(d))
    })
}

// Меняем только отрисовку: при наведении соседние цели не уезжают из-под мыши.
fn player_button(ui: &mut Ui, theme: &Theme, rect: Rect, spec: IconButton<'_>) -> egui::Response {
    place_at(ui, rect.center(), rect.width(), |ui| icon_button(ui, theme, spec.player()))
}

fn remember_volume_hold(ui: &Ui, id: Id, response: &egui::Response) {
    // has_focus() читает Context: внутри data_mut он уже заблокирован на запись.
    let held = response.is_pointer_button_down_on() || response.has_focus();
    ui.ctx().data_mut(|d| d.insert_temp(id.with("held"), held));
}

fn volume_width(speaker: Rect, limit: f32) -> f32 {
    (limit - speaker.right() - 4.0).clamp(32.0, 150.0)
}

/// Движок получает одну команду. Только каретка и подпись времени едут к цели.
#[derive(Default)]
pub(crate) enum SeekPreview {
    #[default]
    Idle,
    Drag(f32),
    Glide {
        from: f32,
        to: f32,
        start: f64,
    },
}

impl SeekPreview {
    fn fraction(&mut self, actual: f32, now: f64, reduced: bool) -> f32 {
        match *self {
            Self::Idle => actual,
            Self::Drag(v) => v,
            Self::Glide { from, to, start } => {
                let t = ((now - start) / 0.24).max(0.0) as f32;
                if reduced || t >= 1.0 {
                    *self = Self::Idle;
                    actual
                } else {
                    egui::lerp(from..=to, t * t * (3.0 - 2.0 * t))
                }
            }
        }
    }
}

/// Снимок уходящего трека нужен и после обновления состояния аудиодвижка.
#[derive(Default)]
pub(crate) struct TrackSlide {
    shown: Option<Track>,
    outgoing: Option<(Track, Direction, f64)>,
}

impl TrackSlide {
    fn step(&mut self, current: Option<&Track>, back: bool, now: f64, reduced: bool) -> (Pose, Pose) {
        let Some(track) = current else {
            *self = Self::default();
            return (Pose::REST, Pose::REST);
        };
        if self.shown.as_ref().is_none_or(|old| old.provider != track.provider || old.id != track.id) {
            let dir = if back { Direction::Backward } else { Direction::Forward };
            self.outgoing = self.shown.replace(track.clone()).map(|old| (old, dir, now));
        }
        if !reduced && let Some((_, direction, start)) = &self.outgoing {
            let progress = ((now - start) / 0.36).max(0.0) as f32;
            if progress < 1.0 {
                return poses(*direction, progress);
            }
        }
        self.outgoing = None;
        (Pose::REST, Pose::REST)
    }
}

impl McrateApp {
    pub(crate) fn player_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        let total = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        // Боковые колонки равны, центр точно посередине (правила и тесты в ui/layout.rs).
        let cols = bar_columns(total, gap);
        let (left_w, center_w, right_w) = (cols.side, cols.center, cols.side);

        // Одна общая область на всю панель, дальше режем её на три колонки ОДНОЙ высоты.
        // Так колонки не могут «поплыть» друг относительно друга по вертикали.
        let (full, _) = ui.allocate_exact_size(vec2(total, BAR_H), Sense::hover());
        let left = Rect::from_min_size(full.min, vec2(left_w, BAR_H));
        let center = Rect::from_min_size(pos2(full.left() + left_w + gap, full.top()), vec2(center_w, BAR_H));
        let right = Rect::from_min_max(pos2(full.right() - right_w, full.top()), full.max);

        if self.player_slide.shown.as_ref().map(|t| (&t.id, t.provider)) != self.ctl.now.as_ref().map(|t| (&t.id, t.provider)) {
            self.seek_preview = SeekPreview::Idle;
        }
        let (out, incoming) =
            self.player_slide.step(self.ctl.now.as_ref(), self.ctl.moved_back, self.frame_time, theme.settings.reduce_motion);
        if let Some((old, _, _)) = &self.player_slide.outgoing {
            ui.request_repaint();
            self.pb_track_info(ui, theme, left, Some(old.clone()), out, false);
        }
        self.pb_track_info(ui, theme, left, self.ctl.now.clone(), incoming, true);
        let row = control_row(center);
        self.pb_controls(ui, theme, row);
        self.pb_seek(ui, theme, center);
        let now_playing = self.view == View::NowPlaying;
        // Одна шкала времени для стрелки, громкости и кнопки текста, в том числе при смене направления.
        let secs = if theme.settings.reduce_motion { 0.0 } else { 0.30 };
        let t = ui.ctx().animate_bool_with_time(Id::unique("np_toggle_arrow"), now_playing, secs);
        let shown = t * t * (3.0 - 2.0 * t);
        let buttons = right.with_min_x(right.right() - SIDE_BUTTON - (SIDE_BUTTON + gap) * shown);
        self.pb_volume(ui, theme, row[6], buttons.left());
        let rtl = Layout::right_to_left(Align::Center);
        ui.scope_builder(UiBuilder::new().max_rect(buttons).layout(rtl), |ui| {
            self.pb_now_playing_toggle(ui, theme, shown);
            let alpha = egui::remap_clamp(t, 0.55..=1.0, 0.0..=1.0);
            if alpha > 0.0 {
                ui.multiply_opacity(alpha);
                let open = self.np.lyrics_open;
                let tip = if open { "Скрыть текст трека" } else { "Показать текст трека" };
                if icon_button(ui, theme, IconButton::new(Icon::Lyrics, SIDE_BUTTON, tip).active(open).player()).clicked() && now_playing {
                    self.toggle_lyrics(ui.ctx());
                }
            }
        });
    }

    fn pb_track_info(&mut self, ui: &mut Ui, theme: &Theme, slot: Rect, track: Option<Track>, pose: Pose, live: bool) {
        if pose.alpha <= 0.0 {
            return;
        }
        let width = slot.width();
        let area = slot.translate(vec2(pose.slide * width, 0.0));
        let mut child =
            ui.new_child(UiBuilder::new().id_salt(("player_info", live)).max_rect(area).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut child;
        ui.shrink_clip_rect(slot);
        ui.multiply_opacity(pose.alpha);
        let p = &theme.palette;
        match track {
            Some(t) => {
                let compact = width < 220.0;
                let cover_size = if compact { 40.0 } else { 52.0 };
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(cover_size), Sense::hover());
                // В стекле радиус один при любой ширине: он концентричен скруглению плеера.
                let cover_radius = if compact && !theme.glass_active() { 10.0 } else { PLAYER_COVER_RADIUS };
                track_cover(ui, theme, rect, &t, cover_radius);
                // Пока трек грузится или докачивается, по периметру обложки бежит контур (без чисел).
                if live && (self.ctl.is_loading() || self.ctl.download_percent().is_some()) {
                    let time = ui.input(|i| i.time);
                    loading_outline(ui, theme, rect, cover_radius, time);
                }
                // Текст по вертикали центрируется по обложке: считаем высоту блока по реальным строкам
                // и кладём его вровень с центром обложки (ui.vertical прижимал текст к верху колонки).
                let text_w = (width - cover_size - 14.0).max(1.0);
                let painter = ui.painter().clone();
                let title_font = FontId::new(if compact { 13.5 } else { 15.0 }, crate::fonts::bold());
                let title = elided(&painter, &t.title, title_font, p.on_surface, text_w);
                let artists = (!compact).then(|| {
                    elided(
                        &painter,
                        &artists_text(&t),
                        FontId::proportional(theme.text_size(TextRole::BodySmall)),
                        p.on_surface_variant,
                        text_w,
                    )
                });
                let gap = 3.0;
                let block_h = title.size().y + artists.as_ref().map_or(0.0, |a| gap + a.size().y);
                let x = rect.right() + 14.0;
                let mut y = rect.center().y - block_h * 0.5;
                // Название ведёт на экран альбома (у трека без альбома: на его сингл), поэтому оно не выделяется мышью,
                // как и исполнители: выделение и нажатие на одном тексте мешают друг другу.
                let clip = ui.clip_rect();
                let title_h = title.size().y;
                let spec = TitleLink { id: Id::unique("pb_track_title_link"), pos: pos2(x, y), color: p.on_surface, clip };
                if title_link(ui, spec, title, live) {
                    self.open_album(album_or_single(&t));
                }
                y += title_h + gap;
                // Исполнители кликабельны (клик открывает экран автора), поэтому не `selectable_galley`:
                // выделение мышью и нажатие на одном тексте мешают друг другу.
                if let Some(text) = artists {
                    if !live {
                        painter.galley(pos2(x, y), text, p.on_surface_variant);
                        return;
                    }
                    let spec = ArtistLinks {
                        id: Id::unique("pb_track_artists"),
                        pos: pos2(x, y),
                        max_w: text_w,
                        font: FontId::proportional(theme.text_size(TextRole::BodySmall)),
                        color: p.on_surface_variant,
                    };
                    if let Some(artist) = artist_links(ui, spec, &t) {
                        self.open_artist(artist);
                    }
                }
            }
            None => {
                ui.label(RichText::new("Ничего не играет").color(p.on_surface_variant));
            }
        }
    }

    fn pb_controls(&mut self, ui: &mut Ui, theme: &Theme, row: [Rect; 7]) {
        let liked = self.ctl.now.as_ref().is_some_and(|t| self.ctl.is_liked(t));
        if player_button(ui, theme, row[0], IconButton::like(theme, liked, SIZES[0])).clicked()
            && let Some(track) = self.ctl.now.clone()
        {
            crate::ui::track_menu::like_from_player(self, ui.ctx(), &track);
        }

        let shuffle = self.ctl.queue.shuffle();
        if player_button(ui, theme, row[1], IconButton::new(Icon::Shuffle, SIZES[1], "Перемешать").active(shuffle)).clicked() {
            self.ctl.toggle_shuffle();
        }
        if player_button(ui, theme, row[2], IconButton::new(Icon::Prev, SIZES[2], "Предыдущий")).clicked() {
            self.ctl.prev();
        }
        let (play_icon, tip) = if self.ctl.is_playing() { (Icon::Pause, "Пауза") } else { (Icon::Play, "Играть") };
        if player_button(ui, theme, row[3], IconButton::new(play_icon, SIZES[3], tip).kind(ButtonKind::Filled)).clicked() {
            self.ctl.toggle_pause();
        }
        if player_button(ui, theme, row[4], IconButton::new(Icon::Next, SIZES[4], "Следующий")).clicked() {
            self.ctl.next();
        }
        let (rep_icon, rep_active, rep_tip) = match self.ctl.repeat_mode() {
            RepeatMode::Off => (Icon::Repeat, false, "Повтор: выкл"),
            RepeatMode::All => (Icon::Repeat, true, "Повтор: все"),
            RepeatMode::One => (Icon::RepeatOne, true, "Повтор: один трек"),
        };
        if player_button(ui, theme, row[5], IconButton::new(rep_icon, SIZES[5], rep_tip).active(rep_active)).clicked() {
            self.ctl.cycle_repeat();
        }
    }

    /// Строка перемотки: время слева, полоса, длительность справа.
    fn pb_seek(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect) {
        let p = &theme.palette;
        let dur = self.ctl.now.as_ref().map(|t| t.duration_secs as f32).unwrap_or(0.0);
        let pos = self.ctl.position().as_secs_f32().min(dur.max(0.0));
        let actual = if dur > 0.0 { pos / dur } else { 0.0 };
        let frac = self.seek_preview.fraction(actual, self.frame_time, theme.settings.reduce_motion);
        if matches!(self.seek_preview, SeekPreview::Glide { .. }) {
            ui.request_repaint();
        }
        let shown = if matches!(self.seek_preview, SeekPreview::Idle) { pos } else { frac * dur };

        let seek = Rect::from_min_size(pos2(rect.left(), rect.top() + CONTROLS_H + ROW_GAP), vec2(rect.width(), SEEK_H));
        let time_w = 44.0;
        let font = FontId::proportional(12.0);
        // Время прижато к полосе: левое вправо, правое влево, поэтому ничего не «гуляет» от ширины цифр.
        ui.painter().text(
            pos2(seek.left() + time_w, seek.center().y),
            Align2::RIGHT_CENTER,
            fmt_time(shown as u64),
            font.clone(),
            p.on_surface_variant,
        );
        ui.painter().text(
            pos2(seek.right() - time_w, seek.center().y),
            Align2::LEFT_CENTER,
            fmt_time(dur as u64),
            font,
            p.on_surface_variant,
        );

        let bar_rect = Rect::from_min_max(pos2(seek.left() + time_w, seek.top()), pos2(seek.right() - time_w, seek.bottom()));
        // Пока онлайн-трек только скачивается, звука нет: волна стоит ровной.
        let playing = self.ctl.is_playing() && !self.ctl.is_loading();
        let state = (frac, dur > 0.0, playing);
        let out = ui.scope_builder(UiBuilder::new().max_rect(bar_rect), |ui| seek_bar(ui, theme, bar_rect.width(), state)).inner;
        // Не прыгать к курсору в момент нажатия: сначала отличаем щелчок от перетаскивания.
        if out.response.dragged() {
            if let Some(v) = out.value {
                self.seek_preview = SeekPreview::Drag(v);
            }
        } else if out.response.clicked() || out.response.drag_stopped() {
            let to = out.value.unwrap_or(frac);
            self.ctl.seek_to(to * dur);
            self.seek_preview = if out.response.clicked() && !theme.settings.reduce_motion {
                SeekPreview::Glide { from: frac, to, start: self.frame_time }
            } else {
                SeekPreview::Idle
            };
            ui.request_repaint();
        } else if !out.response.is_pointer_button_down_on()
            && out.response.has_focus()
            && let Some(v) = out.value
        {
            self.ctl.seek_to(v * dur);
            self.seek_preview = SeekPreview::Idle;
        } else if !out.response.is_pointer_button_down_on() && matches!(self.seek_preview, SeekPreview::Drag(_)) {
            self.seek_preview = SeekPreview::Idle;
        }
    }

    /// Стрелка «Сейчас играет»: ^ когда экран закрыт, v когда открыт; поворачивается плавно.
    /// Открытие запоминает текущий экран, закрытие возвращает на него.
    fn pb_now_playing_toggle(&mut self, ui: &mut Ui, theme: &Theme, shown: f32) {
        let p = &theme.palette;
        let open = self.view == View::NowPlaying;
        let (base_rect, resp) = ui.allocate_exact_size(Vec2::splat(SIDE_BUTTON), Sense::click());
        let (rect, scale) = press_button(ui, resp.id, &resp, base_rect); // кружок и стрелка сжимаются вместе
        ripple::state_layer(ui, theme, ui.painter(), &resp, rect, 18.0 * scale);
        let secs = if theme.settings.reduce_motion { 0.0 } else { 0.16 };
        let hover = ui.ctx().animate_bool_with_time(resp.id.with("player_hover"), resp.hovered(), secs);
        let scale = scale * (1.0 + 0.16 * hover);
        let (s, c) = (shown * std::f32::consts::PI).sin_cos();
        let pts: Vec<Pos2> = [vec2(-7.0, 3.5), vec2(0.0, -3.5), vec2(7.0, 3.5)]
            .iter()
            .map(|v| rect.center() + vec2(v.x * c - v.y * s, v.x * s + v.y * c) * scale)
            .collect();
        ui.painter().add(Shape::line(pts, Stroke::new(2.2, p.on_surface)));
        let resp = crate::ui::tooltip::tip(resp.on_hover_cursor(CursorIcon::PointingHand), theme, "Сейчас играет");
        if resp.clicked() {
            if open {
                self.view = self.view_before_np;
            } else {
                self.open_now_playing();
            }
        }
    }

    fn pb_volume(&mut self, ui: &mut Ui, theme: &Theme, speaker: Rect, limit: f32) {
        let icon = if self.ctl.volume.is_muted() { Icon::VolumeMute } else { Icon::Volume };
        let button = player_button(ui, theme, speaker, IconButton::new(icon, SIDE_BUTTON, "Громкость"));
        if button.clicked() {
            self.ctl.toggle_mute();
        }
        let width = volume_width(speaker, limit);
        let slider = Rect::from_min_size(speaker.right_center() - vec2(0.0, 12.0), vec2(width, 24.0));
        let id = button.id.with("volume_open");
        let was_open = ui.ctx().data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        let open = button.hovered()
            || button.has_focus()
            || button.is_pointer_button_down_on()
            || (was_open && ui.rect_contains_pointer(speaker.union(slider)));
        let secs = if theme.settings.reduce_motion { 0.0 } else { 0.18 };
        let held = ui.ctx().data(|d| d.get_temp::<bool>(id.with("held")).unwrap_or(false));
        let t = ui.ctx().animate_bool_with_time(id, open || held, secs);
        ui.ctx().data_mut(|d| d.insert_temp(id, open || held));
        if t <= 0.0 {
            return;
        }
        let out = ui
            .scope_builder(UiBuilder::new().max_rect(slider).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.multiply_opacity(t);
                ui.shrink_clip_rect(slider.expand(5.0).with_max_x(slider.left() + width * t));
                slider_bar(ui, theme, width, self.ctl.volume.level(), true, "Громкость")
            })
            .inner;
        remember_volume_hold(ui, id, &out.response);
        if let Some(v) = out.value {
            self.ctl.set_volume(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::GraphicsSettings;

    #[test]
    fn click_glides_from_current_display_and_drag_stays_direct() {
        let mut seek = SeekPreview::Glide { from: 0.1, to: 0.9, start: 1.0 };
        assert_eq!(seek.fraction(0.9, 1.0, false), 0.1);
        let mid = seek.fraction(0.9, 1.12, false);
        assert!((mid - 0.5).abs() < 0.001);
        seek = SeekPreview::Glide { from: mid, to: 0.0, start: 1.12 };
        assert_eq!(seek.fraction(0.0, 1.12, false), mid);
        assert_eq!(seek.fraction(0.0, 1.37, false), 0.0);
        assert!(matches!(seek, SeekPreview::Idle));
        assert_eq!(SeekPreview::Drag(0.8).fraction(0.0, 2.0, false), 0.8);
        assert_eq!(SeekPreview::Glide { from: 0.0, to: 0.8, start: 1.0 }.fraction(0.8, 1.0, true), 0.8);
    }

    #[test]
    fn track_slide_follows_queue_direction_and_ignores_restarts() {
        let a = Track { id: "a".into(), ..Default::default() };
        let b = Track { id: "b".into(), ..Default::default() };
        let mut slide = TrackSlide::default();
        slide.step(Some(&a), false, 0.0, false);
        assert!(slide.outgoing.is_none());
        slide.step(Some(&b), false, 1.0, false);
        let (out, incoming) = slide.step(Some(&b), false, 1.1, false);
        assert!(out.slide < 0.0 && incoming.slide > 0.0);
        assert_eq!(slide.step(Some(&b), false, 1.1, false), (out, incoming));
        slide.step(Some(&a), true, 1.2, false);
        let (out, incoming) = slide.step(Some(&a), true, 1.3, false);
        assert!(out.slide > 0.0 && incoming.slide < 0.0);
        slide.step(Some(&a), true, 2.0, false);
        assert!(slide.outgoing.is_none());
        slide.step(Some(&b), false, 3.0, true);
        assert!(slide.outgoing.is_none());
    }

    #[test]
    fn revealed_volume_slider_can_store_focus_without_relocking_context() {
        let theme = Theme::new(&GraphicsSettings::default());
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let slider = slider_bar(ui, &theme, 120.0, 0.5, true, "Громкость");
            let id = slider.response.id;
            remember_volume_hold(ui, id, &slider.response);
            assert_eq!(ctx.data(|d| d.get_temp::<bool>(id.with("held"))), Some(false));
            slider.response.request_focus();
            remember_volume_hold(ui, id, &slider.response);
            assert_eq!(ctx.data(|d| d.get_temp::<bool>(id.with("held"))), Some(true));
        });
        output.textures_delta.clear();
    }

    #[test]
    fn volume_moves_continuously_when_lyrics_button_appears() {
        let speaker = control_row(Rect::from_min_size(Pos2::ZERO, vec2(360.0, BAR_H)))[6];
        let mut previous = volume_width(speaker, 440.0);
        for step in 1..=100 {
            let width = volume_width(speaker, 440.0 - 44.0 * step as f32 / 100.0);
            assert!((0.0..0.5).contains(&(previous - width)));
            previous = width;
        }
    }

    #[test]
    fn now_playing_buttons_and_volume_fit_the_right_column() {
        let gap = 10.0;
        // Минимальный плеер Liquid Glass: 640 px минус два отступа по 24 px.
        for total in [592.0, 696.0, 860.0, 864.0, 1024.0, 1920.0] {
            let cols = bar_columns(total, gap);
            let row = control_row(Rect::from_min_size(pos2(cols.side + gap, 0.0), vec2(cols.center, BAR_H)));
            let limit = total - 2.0 * SIDE_BUTTON - gap;
            let width = volume_width(row[6], limit);
            assert!(row[6].right() + width < limit);
            assert!((54.0..=150.0).contains(&width));
        }
    }

    /// Кнопки разного диаметра должны стоять на одной горизонтальной оси,
    /// а весь ряд быть симметричным относительно центра колонки.
    #[test]
    fn controls_share_one_axis_and_are_centered() {
        let theme = Theme::new(&GraphicsSettings::default());
        let ctx = egui::Context::default();
        let column = Rect::from_min_size(pos2(300.0, 40.0), vec2(640.0, BAR_H));
        let icons = [Icon::HeartOutline, Icon::Shuffle, Icon::Prev, Icon::Play, Icon::Next, Icon::Repeat, Icon::Volume];
        let mut found: Vec<Rect> = Vec::new();

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (rect, icon) in control_row(column).into_iter().zip(icons) {
                let r = player_button(ui, &theme, rect, IconButton::new(icon, rect.width(), "t"));
                found.push(r.rect);
            }
        });
        output.textures_delta.clear(); // egui требует явно «погасить» результат прогона

        assert_eq!(found.len(), 7);
        assert_eq!(found[3].center().x, column.center().x);
        assert!(found.windows(2).all(|pair| pair[0].right() <= pair[1].left()));
        let cy0 = found[0].center().y;
        for r in &found {
            assert!((r.center().y - cy0).abs() < 0.01, "центры по вертикали разошлись: {found:?}");
        }
        let left = found.first().unwrap().left();
        let right = found.last().unwrap().right();
        assert!(((left + right) / 2.0 - column.center().x).abs() < 0.01, "ряд смещён от центра колонки");
    }
}
