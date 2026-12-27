//! Своя картинка фона приложения: загрузка, текстура и отрисовка. Редактор в `ui/background_editor.rs`.

use std::sync::Arc;

use egui::epaint::RectShape;
use egui::{Color32, ColorImage, Context, Id, Painter, Rect, TextureHandle, TextureOptions, pos2};
use mcrate_core::paths;
use mcrate_providers::wallpaper::{self, Adjust};
use serde::{Deserialize, Serialize};

/// Большая сторона хранимой картинки.
pub(crate) const SOURCE_SIDE: u32 = 1920;
/// Размер картинки для стекла Liquid Glass (под него же кадрируем).
const GLASS_SIZE: (u32, u32) = (1280, 800);

/// Настройки своего фона.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct BackgroundStyle {
    /// Меняется с каждой новой фотографией: по нему картинка перечитывается.
    pub stamp: u64,
    pub quarter_turns: u8,
    pub mirrored: bool,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub blur: f32,
    /// Затемнение поверх картинки, 0..1.
    pub dim: f32,
    pub zoom: f32,
    pub center: [f32; 2],
    /// Непрозрачность центральной панели над картинкой, 0..1.
    pub panel: f32,
}

impl Default for BackgroundStyle {
    fn default() -> Self {
        Self {
            stamp: 0,
            quarter_turns: 0,
            mirrored: false,
            brightness: 0.0,
            contrast: 0.0,
            saturation: 1.0,
            blur: 0.0,
            dim: 0.35,
            zoom: 1.0,
            center: [0.5, 0.5],
            panel: 0.6,
        }
    }
}

impl BackgroundStyle {
    pub(crate) fn adjust(&self) -> Adjust {
        Adjust {
            quarter_turns: self.quarter_turns,
            mirrored: self.mirrored,
            brightness: self.brightness,
            contrast: self.contrast,
            saturation: self.saturation,
            blur: self.blur,
        }
    }
}

pub(crate) type Picture = Arc<image::RgbaImage>;

pub(crate) fn upload(ctx: &Context, name: &str, picture: &image::RgbaImage) -> TextureHandle {
    let size = [picture.width() as usize, picture.height() as usize];
    ctx.load_texture(name, ColorImage::from_rgba_unmultiplied(size, picture.as_raw()), TextureOptions::LINEAR)
}

/// Рисует картинку в `rect` со скруглением `radius`: кадр и затемнение из `style`.
pub(crate) fn paint(painter: &Painter, (rect, radius): (Rect, f32), texture: &TextureHandle, style: &BackgroundStyle) {
    let (uv, tint) = photo_mapping(rect, texture, style);
    painter.add(RectShape::filled(rect, radius, tint).with_texture(texture.id(), uv));
}

fn photo_mapping(rect: Rect, texture: &TextureHandle, style: &BackgroundStyle) -> (Rect, Color32) {
    let [w, h] = texture.size();
    let [x0, y0, x1, y1] = wallpaper::crop((w as u32, h as u32), (rect.width(), rect.height()), style.zoom, style.center.into());
    let tint = Color32::from_gray((255.0 * (1.0 - style.dim.clamp(0.0, 1.0))) as u8);
    (Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), tint)
}

pub(crate) fn fade_photo_edges(ui: &egui::Ui, pane: Rect, window: Rect, style: &BackgroundStyle, fade_sides: bool) {
    if let Some(texture) = ui.ctx().data(|d| d.get_temp::<TextureHandle>(published_id())) {
        let (uv, tint) = photo_mapping(window, &texture, style);
        crate::ui::components::fade_to_wallpaper(ui, pane, window, Some((texture.id(), uv)), tint, fade_sides);
    }
}

fn published_id() -> Id {
    Id::unique("app_background_texture")
}

/// Рисует фон приложения, если картинка загружена.
pub(crate) fn paint_published(ctx: &Context, painter: &Painter, rect: Rect, style: &BackgroundStyle) {
    if let Some(texture) = ctx.data(|d| d.get_temp::<TextureHandle>(published_id())) {
        paint(painter, (rect, 0.0), &texture, style);
    }
}

#[derive(Default)]
pub(crate) struct AppBackground {
    pub(crate) source: Option<Picture>,
    loaded: Option<u64>,
    rendered: Option<(u64, Adjust)>,
    picture: Option<image::RgbaImage>,
    /// У закадрового контекста свой набор текстур, даже когда память egui скопирована.
    live_texture: Option<TextureHandle>,
    /// Растёт при каждом изменении картинки (стеклу надо обновить обои).
    pub(crate) revision: u64,
    pub(crate) editor: Option<crate::ui::BackgroundEditor>,
}

impl AppBackground {
    /// Принимает только что выбранную фотографию (она уже сохранена).
    pub(crate) fn accept(&mut self, source: Picture, stamp: u64) {
        self.source = Some(source);
        self.loaded = Some(stamp);
    }

    /// Каждый кадр: читает картинку и пересчитывает её, когда настройки поменялись.
    /// `false`: файл не читается, настройку надо убрать.
    pub(crate) fn update(&mut self, ctx: &Context, style: Option<&BackgroundStyle>) -> bool {
        let Some(style) = style else {
            if self.rendered.take().is_some() {
                self.picture = None;
                self.live_texture = None;
                self.revision += 1;
                ctx.data_mut(|d| d.remove::<TextureHandle>(published_id()));
            }
            return true;
        };
        if self.loaded != Some(style.stamp) {
            let loaded = paths::background_file().and_then(|path| wallpaper::load(&path, SOURCE_SIDE).ok());
            let Some(source) = loaded else { return false };
            self.accept(Arc::new(source), style.stamp);
        }
        let wanted = (style.stamp, style.adjust());
        if self.rendered != Some(wanted)
            && let Some(source) = &self.source
        {
            let picture = wallpaper::render(source, &wanted.1);
            // Текстуру создаём до `data_mut`: внутри него контекст уже заблокирован, и `load_texture` зависнет.
            let texture = upload(ctx, "app_background", &picture);
            ctx.data_mut(|d| d.insert_temp(published_id(), texture));
            self.picture = Some(picture);
            self.live_texture = None;
            self.rendered = Some(wanted);
            self.revision += 1;
            ctx.request_repaint();
        }
        true
    }

    /// Повторяет кадрирование и затемнение основного фона в снимке страницы Material 3.
    pub(crate) fn paint_live(&mut self, painter: &Painter, rect: Rect, style: &BackgroundStyle) {
        let Some(picture) = &self.picture else { return };
        let texture = self.live_texture.get_or_insert_with(|| upload(painter.ctx(), "live_background", picture));
        paint(painter, (rect, 0.0), texture, style);
    }

    /// Обои для стекла из своей картинки: кадрированные и затемнённые.
    pub(crate) fn glass_image(&self, style: &BackgroundStyle) -> Option<ColorImage> {
        let picture = self.picture.as_ref()?;
        let size = (GLASS_SIZE.0 as f32, GLASS_SIZE.1 as f32);
        let [x0, y0, x1, y1] = wallpaper::crop(picture.dimensions(), size, style.zoom, style.center.into());
        let (w, h) = (picture.width() as f32, picture.height() as f32);
        let part = image::imageops::crop_imm(picture, (x0 * w) as u32, (y0 * h) as u32, ((x1 - x0) * w) as u32, ((y1 - y0) * h) as u32);
        let mut out = image::imageops::resize(&*part, GLASS_SIZE.0, GLASS_SIZE.1, image::imageops::FilterType::Triangle);
        for pixel in out.pixels_mut() {
            for channel in &mut pixel.0[..3] {
                *channel = (f32::from(*channel) * (1.0 - style.dim)) as u8;
            }
        }
        Some(ColorImage::from_rgba_unmultiplied([GLASS_SIZE.0 as usize, GLASS_SIZE.1 as usize], out.as_raw()))
    }
}
