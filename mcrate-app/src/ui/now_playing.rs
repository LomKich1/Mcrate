//! «Сейчас играет»: обложка поднимается, освобождая место для текста вместо названия и авторов.

use egui::{Align, CursorIcon, FontId, Id, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use mcrate_core::Track;

use super::format::artists_text;
use super::layout::{cover_side, wheel_scroll_area};
use super::lyrics_scroll::{LyricsScroll, lyrics_scroll};
use super::widgets::{ArtistLinks, LinkRequest, album_or_single, artist_links, request_link, track_cover};
use crate::app::{McrateApp, View};
use crate::controller::LyricsStatus;
use crate::theme::Theme;

const SPRING_SCALE: f32 = 100.0;

#[derive(Default)]
pub(crate) struct NowPlayingState {
    pub lyrics_open: bool,
    lyrics_pos: f32,
    lyrics_vel: f32,
    clock: LyricClock,
}

/// Движок публикует позицию с интервалом около 100 мс. Между снимками ведём
/// отдельные часы от времени кадра, без дополнительных запросов к аудиопотоку.
#[derive(Default)]
struct LyricClock {
    sample: u64,
    seen: f64,
    frame: f64,
    ms: f64,
    playing: bool,
    track: Option<Id>,
}

impl LyricClock {
    fn advance(&mut self, track: Option<Id>, sample: u64, now: f64, playing: bool) {
        let dt = (now - self.frame).max(0.0);
        let changed = self.sample != sample;
        let jump = self.track != track || self.sample.abs_diff(sample) > 260 || dt > 0.3;
        if !playing || !self.playing || jump || sample < self.sample {
            self.ms = sample as f64;
            self.seen = now;
        } else {
            if changed { self.seen = now; }
            let predicted = sample as f64 + ((now - self.seen) * 1000.0).clamp(0.0, 140.0);
            let step = dt * 1000.0;
            let error = predicted - self.ms - step;
            let speed = 1.0 + (error / 240.0).clamp(-0.25, 0.25);
            self.ms = (self.ms + step * speed).min(sample as f64 + 140.0);
        }
        self.sample = sample;
        self.playing = playing;
        self.frame = now;
        self.track = track;
    }
}

/// Критическое затухание без перелёта. Точное решение сохраняет скорость при смене направления.
fn cover_step(value: &mut f32, velocity: &mut f32, target: f32, dt: f32) -> bool {
    const RATE: f32 = 12.0;
    let time = dt.clamp(0.0, 0.1);
    let distance = *value - target;
    let impulse = *velocity + RATE * distance;
    let decay = (-RATE * time).exp();
    *value = target + (distance + impulse * time) * decay;
    *velocity = (*velocity - RATE * impulse * time) * decay;
    if (*value - target).abs() < 0.05 && velocity.abs() < 0.6 {
        *value = target;
        *velocity = 0.0;
        return false;
    }
    true
}

/// Обложка остаётся одного размера в обоих режимах. Отсчёт от центра всей панели,
/// но подписи и строки всегда заканчиваются над плавающим плеером.
fn cover_rect(pane: Rect, bottom_inset: f32, shown: f32) -> Rect {
    let height = (pane.height() - bottom_inset).max(0.0);
    let side = cover_side(pane.width(), height);
    let top = pane.top() + (height * 0.07).min(54.0);
    let available = (height - side).max(0.0);
    let resting = pane.top() + ((pane.height() - side) * 0.5 - 22.0).clamp(0.0, (available - 86.0).max(0.0));
    let y = egui::lerp(resting..=top.min(resting), shown.clamp(0.0, 1.0));
    Rect::from_center_size(pos2(pane.center().x, y + side * 0.5), vec2(side, side))
}

impl McrateApp {
    pub(crate) fn open_now_playing(&mut self) {
        if self.view != View::NowPlaying {
            self.view_before_np = self.view;
            self.view = View::NowPlaying;
        }
    }

    pub(crate) fn toggle_lyrics(&mut self, ctx: &egui::Context) {
        self.np.lyrics_open = !self.np.lyrics_open;
        ctx.request_repaint();
    }

    /// Один шаг за кадр, даже когда страница повторно рисуется в текстуру размытия.
    pub(crate) fn step_now_playing(&mut self, ctx: &egui::Context) {
        let track = self.ctl.now.as_ref().map(|t| Id::unique((t.provider, &t.id)));
        let playing = self.np.lyrics_open && self.ctl.is_playing() && !self.ctl.is_loading();
        self.np.clock.advance(track, self.ctl.position().as_millis() as u64, ctx.input(|i| i.time), playing);
        let target = if self.np.lyrics_open { SPRING_SCALE } else { 0.0 };
        if self.theme.settings.reduce_motion {
            self.np.lyrics_pos = target;
            self.np.lyrics_vel = 0.0;
        } else if cover_step(&mut self.np.lyrics_pos, &mut self.np.lyrics_vel, target, ctx.input(|i| i.stable_dt)) {
            ctx.request_repaint();
        }
    }

    pub(crate) fn now_playing_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let pane = self.bleed.expand(ui.available_rect_before_wrap());
        let shown = (self.np.lyrics_pos / SPRING_SCALE).clamp(0.0, 1.0);
        let Some(track) = self.ctl.now.as_ref() else {
            ui.centered_and_justified(|ui| ui.label("Сейчас ничего не играет"));
            return;
        };
        let cover = cover_rect(pane, self.bottom_inset, shown);
        if !cover.is_positive() {
            return;
        }
        track_cover(ui, theme, cover, track, cover.width() * 0.08);
        let width = (pane.width() - 32.0).clamp(1.0, 680.0);
        let gap = egui::lerp(20.0..=50.0, shown) * (cover.width() / 306.0).min(1.0);
        let top = cover.bottom() + gap;
        let bottom = pane.bottom() - self.bottom_inset;
        let rect = Rect::from_min_max(pos2(pane.center().x - width * 0.5, top), pos2(pane.center().x + width * 0.5, bottom));
        if rect.is_positive() {
            let mut body = ui.new_child(UiBuilder::new().id_salt("np_body").max_rect(rect).layout(Layout::top_down(Align::Center)));
            body.shrink_clip_rect(rect);
            if shown < 0.5 {
                body.multiply_opacity(1.0 - shown * 2.0);
                body.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                np_title(&mut body, track, 22.0);
                body.add_space(4.0);
                artists_row(&mut body, theme, track, (Align::Center, Id::unique("np_track_artists")));
            } else {
                body.multiply_opacity(shown * 2.0 - 1.0);
                if let Some(ms) = self.lyrics_panel(&mut body, theme, track) {
                    self.ctl.seek_to(ms as f32 / 1000.0);
                }
            }
        }
        if theme.page_blur_active() {
            egui_glass::paint_edge_blur(ui, pane.with_min_y(bottom), 24.0, true);
        }
    }

    fn recognition_progress(&self, ui: &mut Ui, theme: &Theme) {
        let state = &self.ctl.recognition;
        let (label, fraction) = state.progress().unwrap_or_else(|| (state.message.unwrap_or("Анализ…").to_owned(), 0.0));
        let text = if fraction > 0.0 { format!("{label} · {:.0}%", fraction * 100.0) } else { label };
        ui.label(RichText::new(text).size(15.0).color(theme.palette.on_surface_variant));
        let width = ui.available_width().min(320.0);
        if fraction > 0.0 {
            ui.add(egui::ProgressBar::new(fraction).desired_width(width).desired_height(6.0).fill(theme.palette.primary));
        } else {
            super::widgets::loading_indicator(ui, theme, 28.0);
        }
    }

    fn local_text(&self, ui: &mut Ui, theme: &Theme, track: &Track) -> Option<u64> {
        let state = &self.ctl.recognition;
        if state.lines.is_empty() {
            if state.running() {
                self.recognition_progress(ui, theme);
                return None;
            }
            if let Some(message) = state.message {
                ui.label(RichText::new(message).size(15.0).color(theme.palette.on_surface_variant));
            }
            if super::widgets::dialog_button(ui, theme, "Распознать на ПК", None, super::widgets::ButtonKind::Tonal).clicked() {
                state.manual.set(true);
                ui.ctx().request_repaint();
            }
            return None;
        }
        let position = self.np.clock.ms as u64;
        let id = Id::unique(("local_lyrics", track.provider, &track.id));
        let mut view = LyricsScroll::main(id, &state.lines, position);
        if self.prefs.word_lyrics {
            view.words = state.words();
        }
        lyrics_scroll(ui, theme, ui.available_rect_before_wrap(), view)
    }

    fn lyrics_panel(&self, ui: &mut Ui, theme: &Theme, track: &Track) -> Option<u64> {
        if self.ctl.use_recognition(&self.prefs) {
            let state = &self.ctl.recognition;
            if !state.aligning() || !state.lines.is_empty() {
                return self.local_text(ui, theme, track);
            }
            // Пока разметка не готова, сохраняем исходный текст на экране.
            if state.running() {
                self.recognition_progress(ui, theme);
            } else if super::widgets::dialog_button(ui, theme, "Синхронизировать текст", None, super::widgets::ButtonKind::Tonal).clicked() {
                state.manual.set(true);
                ui.request_repaint();
            }
            if !state.running() && let Some(message) = state.message { ui.label(message); }
        }
        let identity = (track.provider, &track.id);
        let message = match (self.ctl.lyrics_status(), self.ctl.lyrics()) {
            (LyricsStatus::Loading, _) => {
                if theme.glass_active() {
                    ui.spinner();
                } else {
                    let size = ui.available_height().min(ui.available_width()).min(96.0);
                    super::widgets::loading_indicator(ui, theme, size);
                }
                return None;
            }
            (LyricsStatus::Loaded, Some(lyrics)) if lyrics.instrumental => "Инструментальная композиция".to_owned(),
            (LyricsStatus::Loaded, Some(lyrics)) => {
                let lines = self.ctl.lyrics_lines();
                if !lines.is_empty() {
                    let rect = ui.available_rect_before_wrap();
                    let position_ms = self.np.clock.ms as u64;
                    let mut view = LyricsScroll::main(Id::unique(("np_lyrics_scroll", identity)), lines, position_ms);
                    if self.prefs.word_lyrics {
                        view.words = self.ctl.lyrics_words();
                    }
                    return lyrics_scroll(ui, theme, rect, view);
                }
                if let Some(text) = lyrics.text(mcrate_lyrics::LyricsTextKind::Plain) {
                    let scroll = ScrollArea::vertical().id_salt(identity).auto_shrink([false, false]);
                    wheel_scroll_area(ui, "np_lyrics_plain", scroll, |area, ui| {
                        area.show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.spacing_mut().item_spacing.y = 9.0;
                                for line in text.lines() {
                                    ui.label(RichText::new(line).size(15.0));
                                }
                            });
                        })
                    });
                    return None;
                }
                "Источник вернул пустой текст.".to_owned()
            }
            (LyricsStatus::NotFound, _) => "Текст не найден".to_owned(),
            (LyricsStatus::MissingMetadata, _) => "Для поиска нужны название трека и исполнитель.".to_owned(),
            (LyricsStatus::Unavailable, _) => self.ctl.lyrics_startup_error().unwrap_or("Нет доступных источников текстов.").to_owned(),
            (LyricsStatus::Error(message), _) => format!("Не удалось загрузить текст: {message}"),
            (LyricsStatus::Idle, _) => "Подготовка поиска текста…".to_owned(),
            (LyricsStatus::Loaded, None) => "Текст не получен.".to_owned(),
        };
        ui.label(RichText::new(message).size(15.0).color(theme.palette.on_surface_variant));
        None
    }
}

pub(super) fn np_title(ui: &mut Ui, track: &Track, size: f32) {
    let color = ui.visuals().strong_text_color();
    if hover_link(ui, RichText::new(&track.title).size(size).family(crate::fonts::bold()).strong(), color).clicked() {
        request_link(ui.ctx(), LinkRequest::Album(album_or_single(track)));
    }
}

/// Надпись-ссылка с подчёркиванием каждой строки при наведении.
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

/// Ряд авторов: у каждого имени свой переход на экран автора.
pub(super) fn artists_row(ui: &mut Ui, theme: &Theme, track: &Track, (align, id): (Align, Id)) {
    let p = &theme.palette;
    let size = if align == Align::Center { 14.0 } else { 15.0 };
    let font = FontId::proportional(size);
    if track.artists.is_empty() {
        ui.label(RichText::new(artists_text(track)).size(size).color(p.on_surface_variant));
        return;
    }
    let line = ui.painter().layout_no_wrap(artists_text(track), font.clone(), p.on_surface_variant).size();
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), line.y), Sense::hover());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyric_clock_interpolates_but_does_not_run_through_stalls_or_seeks() {
        let mut clock = LyricClock::default();
        clock.advance(None, 1000, 0.0, true);
        for i in 1..=24 {
            let prev = clock.ms;
            clock.advance(None, 1000 + (i / 12) * 100, i as f64 / 120.0, true);
            assert!((7.0..10.0).contains(&(clock.ms - prev)));
        }
        clock.advance(None, 1200, 0.45, true);
        assert!(clock.ms <= 1340.0);
        clock.advance(None, 8000, 0.46, true);
        assert_eq!(clock.ms, 8000.0);
        clock.advance(None, 500, 0.48, false);
        assert_eq!(clock.ms, 500.0);
    }

    #[test]
    fn cover_lifts_smoothly_without_overshoot() {
        let (mut pos, mut vel) = (0.0, 0.0);
        for frame in 1..=60 {
            let previous = pos;
            cover_step(&mut pos, &mut vel, SPRING_SCALE, 1.0 / 60.0);
            assert!((previous..=SPRING_SCALE).contains(&pos));
            if frame == 12 {
                assert!((60.0..75.0).contains(&pos));
            }
        }
        assert_eq!(pos, SPRING_SCALE);
        assert_eq!(vel, 0.0);
    }

    #[test]
    fn cover_moves_up_without_resizing_or_crossing_player() {
        for (width, height) in [(1625.0, 907.0), (420.0, 480.0), (280.0, 350.0)] {
            let pane = Rect::from_min_size(pos2(100.0, 30.0), vec2(width, height));
            let closed = cover_rect(pane, 110.0, 0.0);
            let open = cover_rect(pane, 110.0, 1.0);
            assert!(open.top() < closed.top());
            assert!(closed.bottom() + 80.0 <= pane.bottom() - 110.0);
            for step in 0..=10 {
                let cover = cover_rect(pane, 110.0, step as f32 / 10.0);
                assert_eq!(cover.center().x, pane.center().x);
                assert!((cover.height() - closed.height()).abs() < 0.01);
                assert!(pane.contains_rect(cover));
            }
        }
    }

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
            assert!(lines.iter().all(|[a, b]| a.y == b.y && b.x > a.x));
        });
        output.textures_delta.clear();
        assert!(found.0 > 1);
        assert_eq!(found.0, found.1);
    }
}
