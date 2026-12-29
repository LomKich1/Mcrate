//! Окно настройки своего фона: кадр, поворот, цвет, затемнение и прозрачность панелей.

use std::ops::RangeInclusive;

use egui::{Align, Context, CursorIcon, Frame, Layout, Margin, Modal, RichText, ScrollArea, Sense, TextureHandle, Ui, vec2};
use mcrate_core::genres::now_secs;
use mcrate_core::paths;
use mcrate_providers::wallpaper;

use super::components::modal_card;
use super::settings::PICTURE_EXT;
use super::track_menu::m3_frame;
use super::widgets::{ButtonKind, pill_button, slider_bar};
use crate::app::McrateApp;
use crate::app_background::{BackgroundStyle, Picture, SOURCE_SIDE, paint, upload};
use crate::icons::Icon;
use crate::theme::{ShapeRole, TextRole, Theme};

/// Сторона картинки для предпросмотра: пересчитывается на каждое движение ползунка.
const PREVIEW_SIDE: u32 = 720;
const WIDTH: f32 = 520.0;

/// Что выбрал пользователь в окне.
#[derive(Clone, Copy)]
enum Choice {
    Apply,
    Cancel,
}

/// Черновик настроек, пока окно открыто.
pub(crate) struct BackgroundEditor {
    style: BackgroundStyle,
    source: Picture,
    /// Выбрана новая фотография: при «Применить» её надо сохранить.
    is_new: bool,
    small: image::RgbaImage,
    preview: Option<(wallpaper::Adjust, TextureHandle)>,
}

impl BackgroundEditor {
    fn new(source: Picture, style: BackgroundStyle, is_new: bool) -> Self {
        let small = wallpaper::shrink((*source).clone(), PREVIEW_SIDE);
        Self { style, source, is_new, small, preview: None }
    }
}

impl McrateApp {
    /// «Выбрать фото»: системный диалог, затем окно настройки.
    pub(crate) fn pick_background(&mut self) {
        let Some(file) = rfd::FileDialog::new().add_filter("Картинки", &PICTURE_EXT).pick_file() else { return };
        match wallpaper::load(&file, SOURCE_SIDE) {
            Ok(source) => {
                // Кадр и поворот относятся к прошлой фотографии, остальное оставляем.
                let old = self.settings.background.unwrap_or_default();
                let style = BackgroundStyle { zoom: 1.0, center: [0.5, 0.5], quarter_turns: 0, mirrored: false, ..old };
                self.background.editor = Some(BackgroundEditor::new(source.into(), style, true));
            }
            Err(error) => self.ctl.download_status = Some(format!("Не удалось открыть картинку: {error}")),
        }
    }

    pub(crate) fn edit_background(&mut self) {
        if let (Some(source), Some(style)) = (self.background.source.clone(), self.settings.background) {
            self.background.editor = Some(BackgroundEditor::new(source, style, false));
        }
    }

    pub(crate) fn show_background_editor(&mut self, ctx: &Context, theme: &Theme) {
        let Some(mut editor) = self.background.editor.take() else { return };
        let choice = if theme.glass_active() { glass_editor(ctx, theme, &mut editor) } else { m3_editor(ctx, theme, &mut editor) };
        match choice {
            None => self.background.editor = Some(editor),
            Some(Choice::Cancel) => {}
            Some(Choice::Apply) => self.apply_background(editor),
        }
    }

    fn apply_background(&mut self, editor: BackgroundEditor) {
        let mut style = editor.style;
        if editor.is_new {
            let saved = paths::background_file()
                .ok_or_else(|| "нет папки приложения".to_owned())
                .and_then(|path| wallpaper::save_png(&editor.source, &path));
            if let Err(error) = saved {
                self.ctl.download_status = Some(format!("Не удалось сохранить фон: {error}"));
                return;
            }
            style.stamp = now_secs().max(style.stamp + 1);
            self.background.accept(editor.source, style.stamp);
        }
        self.settings.background = Some(style);
    }
}

/// Окно Material 3: крупный предпросмотр, действия с кадром, ползунки в тональных карточках, кнопки справа внизу.
fn m3_editor(ctx: &Context, theme: &Theme, editor: &mut BackgroundEditor) -> Option<Choice> {
    let screen = ctx.content_rect();
    let p = &theme.palette;
    let width = WIDTH.min(screen.width() - 96.0);
    let out = modal_card(ctx, theme, ("background_editor", width), |ui| {
        ui.label(RichText::new("Фон приложения").size(theme.text_size(TextRole::HeadlineSmall)).color(p.on_surface));
        ui.add_space(4.0);
        let hint = "Перетащите картинку, чтобы выбрать кадр";
        ui.label(RichText::new(hint).size(theme.text_size(TextRole::BodyMedium)).color(p.on_surface_variant));
        ui.add_space(16.0);
        // Заголовок, кнопки и поля окна занимают около 210 точек, остальное отдаём прокрутке.
        ScrollArea::vertical().max_height((screen.height() - 210.0).max(120.0)).show(ui, |ui| {
            let radius = f32::from(theme.shape_radius(ShapeRole::Large));
            // Справа остаётся место под полосу прокрутки, чтобы она не лежала на содержимом.
            Frame::new().inner_margin(Margin { right: 14, ..Margin::ZERO }).show(ui, |ui| {
                let height = (screen.height() * 0.3).clamp(150.0, 300.0);
                preview(ui, editor, screen.width() / screen.height().max(1.0), (height, radius));
                ui.add_space(12.0);
                m3_controls(ui, theme, &mut editor.style);
            });
        });
        ui.add_space(24.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // В right_to_left первой рисуется самая правая кнопка.
            if pill_button(ui, theme, "Применить", None, ButtonKind::Filled).clicked() {
                return Some(Choice::Apply);
            }
            pill_button(ui, theme, "Отмена", None, ButtonKind::Plain).clicked().then_some(Choice::Cancel)
        })
        .inner
    });
    out.inner.or(out.dismissed.then_some(Choice::Cancel))
}

fn m3_controls(ui: &mut Ui, theme: &Theme, style: &mut BackgroundStyle) {
    ui.horizontal_wrapped(|ui| {
        if pill_button(ui, theme, "Повернуть", Some(Icon::Rotate), ButtonKind::Tonal).clicked() {
            rotate(style);
        }
        if pill_button(ui, theme, "Отразить", Some(Icon::Flip), ButtonKind::Tonal).clicked() {
            style.mirrored = !style.mirrored;
        }
        if pill_button(ui, theme, "Сбросить", Some(Icon::Reset), ButtonKind::Outlined).clicked() {
            reset(style);
        }
    });
    m3_group(ui, theme, "Кадр и эффекты", |ui| {
        m3_slider(ui, theme, "Приближение", &mut style.zoom, 1.0..=4.0, |v| format!("{v:.1}×"));
        m3_slider(ui, theme, "Размытие", &mut style.blur, 0.0..=20.0, |v| format!("{v:.0}"));
        m3_slider(ui, theme, "Затемнение", &mut style.dim, 0.0..=0.8, percent);
        m3_slider(ui, theme, "Плотность панели", &mut style.panel, 0.2..=1.0, percent);
    });
    m3_group(ui, theme, "Цвет", |ui| {
        m3_slider(ui, theme, "Яркость", &mut style.brightness, -0.5..=0.5, signed_percent);
        m3_slider(ui, theme, "Контраст", &mut style.contrast, -0.5..=0.5, signed_percent);
        m3_slider(ui, theme, "Насыщенность", &mut style.saturation, 0.0..=2.0, percent);
    });
}

/// Тональная карточка с подзаголовком.
fn m3_group(ui: &mut Ui, theme: &Theme, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(12.0);
    let frame =
        Frame::new().fill(theme.palette.surface_container_highest).corner_radius(theme.shape_radius(ShapeRole::Large)).inner_margin(16);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).size(theme.text_size(TextRole::TitleSmall)).color(theme.palette.primary));
        add(ui);
    });
}

/// Подпись и значение в строку, под ними ползунок M3 Expressive.
fn m3_slider(ui: &mut Ui, theme: &Theme, label: &str, value: &mut f32, range: RangeInclusive<f32>, show: fn(f32) -> String) {
    let p = &theme.palette;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(theme.text_size(TextRole::BodyMedium)).color(p.on_surface));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(show(*value)).size(theme.text_size(TextRole::LabelMedium)).color(p.on_surface_variant));
        });
    });
    let (min, max) = (*range.start(), *range.end());
    let frac = (*value - min) / (max - min);
    if let Some(frac) = slider_bar(ui, theme, ui.available_width(), frac, true, label).value {
        *value = min + (max - min) * frac;
    }
}

fn percent(value: f32) -> String {
    format!("{:.0}%", value * 100.0)
}

/// Отклонение от исходного: со знаком, ноль без него.
fn signed_percent(value: f32) -> String {
    match (value * 100.0).round() as i32 {
        0 => "0%".to_owned(),
        v => format!("{v:+}%"),
    }
}

fn rotate(style: &mut BackgroundStyle) {
    style.quarter_turns = (style.quarter_turns + 1) % 4;
}

fn reset(style: &mut BackgroundStyle) {
    *style = BackgroundStyle { stamp: style.stamp, ..BackgroundStyle::default() };
}

/// Окно Liquid Glass (прежний вид).
fn glass_editor(ctx: &Context, theme: &Theme, editor: &mut BackgroundEditor) -> Option<Choice> {
    let screen = ctx.content_rect();
    let mut done = None;
    let modal = Modal::new(egui::Id::unique("background_editor")).frame(m3_frame(theme).inner_margin(20)).show(ctx, |ui| {
        ui.set_width(WIDTH.min(screen.width() - 80.0));
        ui.label(RichText::new("Фон приложения").size(theme.text_size(TextRole::TitleLarge)).strong());
        ScrollArea::vertical().max_height(screen.height() - 200.0).show(ui, |ui| {
            preview(ui, editor, screen.width() / screen.height().max(1.0), (300.0, 0.0));
            glass_controls(ui, theme, &mut editor.style);
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if pill_button(ui, theme, "Применить", None, ButtonKind::Filled).clicked() {
                done = Some(Choice::Apply);
            }
            if pill_button(ui, theme, "Отмена", None, ButtonKind::Tonal).clicked() {
                done = Some(Choice::Cancel);
            }
        });
    });
    done.or(modal.should_close().then_some(Choice::Cancel))
}

/// Кадр в пропорциях окна: картинку можно двигать мышью.
fn preview(ui: &mut Ui, editor: &mut BackgroundEditor, aspect: f32, (max_height, radius): (f32, f32)) {
    let width = ui.available_width();
    let size = vec2(width, (width / aspect).min(max_height));
    let (area, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    let frame = egui::Rect::from_center_size(area.center(), vec2(size.y * aspect, size.y).min(size));
    let resp = ui.interact(frame, ui.scope_id().with("background_crop"), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
    let adjust = editor.style.adjust();
    if editor.preview.as_ref().is_none_or(|(shown, _)| *shown != adjust) {
        let picture = wallpaper::render(&editor.small, &adjust);
        editor.preview = Some((adjust, upload(ui.ctx(), "background_preview", &picture)));
    }
    let Some((_, texture)) = &editor.preview else { return };
    let [w, h] = texture.size();
    let style = &mut editor.style;
    let [x0, y0, x1, y1] = wallpaper::crop((w as u32, h as u32), (frame.width(), frame.height()), style.zoom, style.center.into());
    if resp.dragged() {
        // Картинка идёт за мышью, поэтому кадр сдвигается в обратную сторону.
        let delta = resp.drag_delta() / frame.size() * vec2(x1 - x0, y1 - y0);
        style.center = [(x0 + x1) / 2.0 - delta.x, (y0 + y1) / 2.0 - delta.y];
    }
    paint(&ui.painter().with_clip_rect(frame.intersect(ui.clip_rect())), (frame, radius), texture, style);
}

fn glass_controls(ui: &mut Ui, theme: &Theme, style: &mut BackgroundStyle) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if pill_button(ui, theme, "Повернуть", None, ButtonKind::Tonal).clicked() {
            rotate(style);
        }
        if pill_button(ui, theme, "Отразить", None, ButtonKind::Tonal).clicked() {
            style.mirrored = !style.mirrored;
        }
        if pill_button(ui, theme, "Сбросить", None, ButtonKind::Tonal).clicked() {
            reset(style);
        }
    });
    ui.add_space(6.0);
    let mut slider = |label: &str, value: &mut f32, range: RangeInclusive<f32>| {
        ui.horizontal(|ui| {
            super::widgets::setting_bar(ui, theme, label, value, range);
            ui.label(label);
        });
    };
    slider("Приближение", &mut style.zoom, 1.0..=4.0);
    slider("Яркость", &mut style.brightness, -0.5..=0.5);
    slider("Контраст", &mut style.contrast, -0.5..=0.5);
    slider("Насыщенность", &mut style.saturation, 0.0..=2.0);
    slider("Размытие", &mut style.blur, 0.0..=20.0);
    slider("Затемнение", &mut style.dim, 0.0..=0.8);
    slider("Плотность панели", &mut style.panel, 0.2..=1.0);
}
