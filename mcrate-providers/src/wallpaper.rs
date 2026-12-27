//! Своя картинка фона: чтение, поворот и цветокоррекция, кадрирование под окно. Без интерфейса.

use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgba, RgbaImage, imageops};

/// Ширина, до которой уменьшаем картинку перед размытием: мелкие детали всё равно пропадут, а считать намного быстрее.
const BLUR_SIDE: u32 = 640;

/// Правки, меняющие сами точки картинки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adjust {
    /// Поворотов по 90° по часовой стрелке.
    pub quarter_turns: u8,
    pub mirrored: bool,
    /// От -1 до 1.
    pub brightness: f32,
    /// От -1 до 1.
    pub contrast: f32,
    /// 0: чёрно-белая, 1: как есть, 2: вдвое насыщеннее.
    pub saturation: f32,
    /// Сила размытия в точках уменьшенной картинки.
    pub blur: f32,
}

/// Уменьшает так, чтобы большая сторона не превышала `max_side`.
pub fn shrink(image: RgbaImage, max_side: u32) -> RgbaImage {
    let (w, h) = image.dimensions();
    if w.max(h) <= max_side {
        return image;
    }
    let scale = f64::from(max_side) / f64::from(w.max(h));
    let side = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    imageops::thumbnail(&image, side(w), side(h))
}

/// Читает PNG, JPEG или WebP с учётом поворота из EXIF (снимки с телефона).
pub fn load(path: &Path, max_side: u32) -> Result<RgbaImage, String> {
    let text = |e: image::ImageError| e.to_string();
    let reader = ImageReader::open(path).and_then(ImageReader::with_guessed_format).map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(text)?;
    let orientation = decoder.orientation().map_err(text)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(text)?;
    image.apply_orientation(orientation);
    Ok(shrink(image.into_rgba8(), max_side))
}

pub fn save_png(image: &RgbaImage, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    image.save_with_format(path, ImageFormat::Png).map_err(|e| e.to_string())
}

/// Отсутствие файла — обычный профиль без баннера, а повреждённую картинку можно убрать или заменить.
pub fn load_profile_banner(path: &Path, max_side: u32) -> Result<Option<RgbaImage>, String> {
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    load(path, max_side).map(Some)
}

/// Сохраняем свою копию: изменение или удаление исходного фото не должно менять шапку профиля.
/// До успешного переименования прежний баннер остаётся на месте.
pub fn import_profile_banner(source: &Path, dest: &Path, max_side: u32) -> Result<RgbaImage, String> {
    let image = load(source, max_side).map_err(|e| format!("Не удалось открыть изображение баннера: {e}"))?;
    let tmp = dest.with_extension("tmp");
    let saved = save_png(&image, &tmp).and_then(|()| std::fs::rename(&tmp, dest).map_err(|e| e.to_string()));
    if let Err(error) = saved {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Не удалось сохранить баннер: {error}"));
    }
    Ok(image)
}

/// Повторное удаление безопасно, даже если файл уже убрали вручную.
pub fn remove_profile_banner(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Не удалось убрать баннер: {e}")),
        _ => Ok(()),
    }
}

/// Картинка с применёнными правками.
pub fn render(source: &RgbaImage, adjust: &Adjust) -> RgbaImage {
    let blurred = adjust.blur > 0.0;
    let base = if blurred { shrink(source.clone(), BLUR_SIDE) } else { source.clone() };
    let mut image = match adjust.quarter_turns % 4 {
        1 => imageops::rotate90(&base),
        2 => imageops::rotate180(&base),
        3 => imageops::rotate270(&base),
        _ => base,
    };
    if adjust.mirrored {
        imageops::flip_horizontal_in_place(&mut image);
    }
    let contrast = 1.0 + adjust.contrast;
    for pixel in image.pixels_mut() {
        let Rgba([r, g, b, a]) = *pixel;
        let luma = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
        let channel = |v: u8| {
            let saturated = luma + (f32::from(v) - luma) * adjust.saturation;
            ((saturated - 128.0) * contrast + 128.0 + adjust.brightness * 255.0).clamp(0.0, 255.0) as u8
        };
        *pixel = Rgba([channel(r), channel(g), channel(b), a]);
    }
    if blurred { imageops::fast_blur(&image, adjust.blur) } else { image }
}

/// Какую часть картинки показать в окне: `[левый, верхний, правый, нижний]` в долях картинки. Картинка заполняет окно
/// целиком; `zoom` от 1 приближает, `center` двигает кадр и не даёт ему выйти за край.
pub fn crop(image: (u32, u32), window: (f32, f32), zoom: f32, center: (f32, f32)) -> [f32; 4] {
    let image_aspect = image.0.max(1) as f32 / image.1.max(1) as f32;
    let window_aspect = window.0.max(1.0) / window.1.max(1.0);
    let w = (window_aspect / image_aspect).min(1.0) / zoom.max(1.0);
    let h = (image_aspect / window_aspect).min(1.0) / zoom.max(1.0);
    let x = center.0.clamp(w / 2.0, 1.0 - w / 2.0);
    let y = center.1.clamp(h / 2.0, 1.0 - h / 2.0);
    [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Adjust = Adjust { quarter_turns: 0, mirrored: false, brightness: 0.0, contrast: 0.0, saturation: 1.0, blur: 0.0 };

    #[test]
    fn untouched_picture_stays_and_turning_swaps_sides() {
        let source = RgbaImage::from_pixel(4, 2, Rgba([10, 120, 250, 255]));
        assert_eq!(render(&source, &PLAIN), source);
        assert_eq!(render(&source, &Adjust { quarter_turns: 1, ..PLAIN }).dimensions(), (2, 4));
        let grey = render(&source, &Adjust { saturation: 0.0, ..PLAIN });
        let Rgba([r, g, b, _]) = *grey.get_pixel(0, 0);
        assert!(r == g && g == b);
    }

    #[test]
    fn profile_banner_survives_restart_and_failed_replacement() {
        let dir = std::env::temp_dir().join(format!("mcrate-banner-{}", std::process::id()));
        let source = dir.join("source.png");
        let dest = dir.join("profile").join("profile_banner.png");
        save_png(&RgbaImage::from_pixel(12, 4, Rgba([10, 120, 250, 255])), &source).unwrap();
        let first = import_profile_banner(&source, &dest, 6).unwrap();
        assert_eq!(first.dimensions(), (6, 2));
        let banner = RgbaImage::from_pixel(4, 2, Rgba([250, 120, 10, 255]));
        save_png(&banner, &source).unwrap();
        assert_eq!(import_profile_banner(&source, &dest, 6).unwrap(), banner);
        std::fs::write(&source, "не картинка").unwrap();
        assert!(import_profile_banner(&source, &dest, 6).is_err());
        assert_eq!(load_profile_banner(&dest, 6).unwrap(), Some(banner));
        assert!(!dest.with_extension("tmp").exists());
        remove_profile_banner(&dest).unwrap();
        remove_profile_banner(&dest).unwrap();
        assert_eq!(load_profile_banner(&dest, 6).unwrap(), None);
        assert!(source.is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crop_fills_the_window_and_stays_inside() {
        let [x0, y0, x1, y1] = crop((200, 100), (100.0, 100.0), 1.0, (0.0, 0.5));
        assert_eq!((x0, y0, x1, y1), (0.0, 0.0, 0.5, 1.0));
        let zoomed = crop((100, 100), (100.0, 100.0), 2.0, (1.0, 1.0));
        assert_eq!(zoomed, [0.5, 0.5, 1.0, 1.0]);
    }
}
