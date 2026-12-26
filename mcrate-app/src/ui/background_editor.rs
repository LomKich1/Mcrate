//! Окно настройки своего фона: кадр, поворот, цвет, затемнение и прозрачность панелей.

use egui::{Context, CursorIcon, Modal, RichText, ScrollArea, Sense, Slider, TextureHandle, Ui, vec2};
use mcrate_core::genres::now_secs;
use mcrate_core::paths;
use mcrate_providers::wallpaper;

use super::settings::PICTURE_EXT;
use super::track_menu::m3_frame;
use super::widgets::{ButtonKind, pill_button};
use crate::app::McrateApp;
use crate::app_background::{BackgroundStyle, Picture, SOURCE_SIDE, paint, upload};
use crate::theme::{TextRole, Theme};

/// Сторона картинки для предпросмотра: пересчитывается на каждое движение ползунка.
const PREVIEW_SIDE: u32 = 720;
const WIDTH: f32 = 520.0;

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
        let screen = ctx.content_rect();
        let mut done = None;
        let modal = Modal::new(egui::Id::unique("background_editor")).frame(m3_frame(theme).inner_margin(20)).show(ctx, |ui| {
            ui.set_width(WIDTH.min(screen.width() - 80.0));
            ui.label(RichText::new("Фон приложения").size(theme.text_size(TextRole::TitleLarge)).strong());
            ScrollArea::vertical().max_height(screen.height() - 200.0).show(ui, |ui| {
                preview(ui, &mut editor, screen.width() / screen.height().max(1.0));
                controls(ui, theme, &mut editor.style);
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if pill_button(ui, theme, "Применить", None, ButtonKind::Filled).clicked() {
                    done = Some(true);
                }
                if pill_button(ui, theme, "Отмена", None, ButtonKind::Tonal).clicked() {
                    done = Some(false);
                }
            });
        });
        if modal.should_close() {
            done = done.or(Some(false));
        }
        match done {
            None => self.background.editor = Some(editor),
            Some(false) => {}
            Some(true) => self.apply_background(editor),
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

/// Кадр в пропорциях окна: картинку можно двигать мышью.
fn preview(ui: &mut Ui, editor: &mut BackgroundEditor, aspect: f32) {
    let width = ui.available_width();
    let size = vec2(width, (width / aspect).min(300.0));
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
    paint(&ui.painter().with_clip_rect(frame.intersect(ui.clip_rect())), frame, texture, style);
}

fn controls(ui: &mut Ui, theme: &Theme, style: &mut BackgroundStyle) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if pill_button(ui, theme, "Повернуть", None, ButtonKind::Tonal).clicked() {
            style.quarter_turns = (style.quarter_turns + 1) % 4;
        }
        if pill_button(ui, theme, "Отразить", None, ButtonKind::Tonal).clicked() {
            style.mirrored = !style.mirrored;
        }
        if pill_button(ui, theme, "Сбросить", None, ButtonKind::Tonal).clicked() {
            *style = BackgroundStyle { stamp: style.stamp, ..BackgroundStyle::default() };
        }
    });
    ui.add_space(6.0);
    let mut slider = |label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>| {
        ui.add(Slider::new(value, range).text(label).show_value(false));
    };
    slider("Приближение", &mut style.zoom, 1.0..=4.0);
    slider("Яркость", &mut style.brightness, -0.5..=0.5);
    slider("Контраст", &mut style.contrast, -0.5..=0.5);
    slider("Насыщенность", &mut style.saturation, 0.0..=2.0);
    slider("Размытие", &mut style.blur, 0.0..=20.0);
    slider("Затемнение", &mut style.dim, 0.0..=0.8);
    slider("Плотность панели", &mut style.panel, 0.2..=1.0);
}
