//! Аватарка профиля: берём картинку, которую выбрал владелец, обрезаем до квадрата по центру, уменьшаем
//! и сохраняем маленьким PNG. Оригинал не копируется и никуда не отправляется. Разбор общий с обложками (`covers`).

use std::path::Path;

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use mcrate_core::{ProviderError, ProviderResult};

use crate::covers::{CoverImage, decode_cover};

/// Сторона сохранённой аватарки в пикселях. Больше не нужно: на экране она до 96 точек, даже при масштабе 200% хватает 256.
pub const AVATAR_SIDE: u32 = 256;
/// Файлы больше этого размера (в байтах) не берём: SoundCloud просит до 2 МБ, Spotify до 4-10 МБ; 10 МБ хватает любому фото.
pub const MAX_AVATAR_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// Берёт картинку из `source`, готовит аватарку и сохраняет в `dest` (папку создаёт, запись атомарная).
/// Возвращает пиксели готовой аватарки. Старая остаётся нетронутой, если что-то не получилось.
pub fn import_avatar(source: &Path, dest: &Path) -> ProviderResult<CoverImage> {
    let size = std::fs::metadata(source).map_err(|e| ProviderError::LocalFile(format!("не удалось открыть файл: {e}")))?.len();
    if size > MAX_AVATAR_FILE_BYTES {
        return Err(ProviderError::LocalFile(format!("файл больше {} МБ", MAX_AVATAR_FILE_BYTES / 1024 / 1024)));
    }
    let bytes = std::fs::read(source).map_err(|e| ProviderError::LocalFile(format!("не удалось прочитать файл: {e}")))?;
    let image = decode_cover(&bytes, AVATAR_SIDE).map_err(|_| {
        ProviderError::LocalFile("это не картинка или такой формат не поддерживается (нужны JPEG, PNG или WebP)".to_string())
    })?;
    let png = encode_png(&image)?;
    write_atomic(dest, &png).map_err(|e| ProviderError::LocalFile(format!("не удалось сохранить аватарку: {e}")))?;
    Ok(image)
}

/// Читает сохранённую аватарку. `None`, если файла нет или он повреждён (тогда показывается буква имени).
pub fn load_avatar(path: &Path) -> Option<CoverImage> {
    let bytes = std::fs::read(path).ok()?;
    decode_cover(&bytes, AVATAR_SIDE).ok()
}

/// Удаляет сохранённую аватарку. Если её уже нет, это не ошибка.
pub fn remove_avatar(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Пиксели в PNG (без потерь: аватарка маленькая, JPEG ей не нужен).
fn encode_png(image: &CoverImage) -> ProviderResult<Vec<u8>> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&image.rgba, image.size[0] as u32, image.size[1] as u32, ExtendedColorType::Rgba8)
        .map_err(|e| ProviderError::LocalFile(format!("не удалось записать аватарку: {e}")))?;
    Ok(out)
}

/// Запись во временный файл и переименование: сбой посреди записи оставляет прежнюю аватарку целой.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Папка для файлов теста (в системной временной; имя своё у каждого теста).
    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mcrate-avatar-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// PNG нужного размера: левая половина красная, правая синяя.
    fn two_color_png(w: u32, h: u32) -> Vec<u8> {
        let mut rgba = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(if x < w / 2 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
            }
        }
        let image = CoverImage { size: [w as usize, h as usize], rgba };
        encode_png(&image).unwrap()
    }

    #[test]
    fn wide_photo_becomes_a_small_square_file() {
        let dir = temp_dir("square");
        let (source, dest) = (dir.join("photo.png"), dir.join("profile").join("avatar.png"));
        std::fs::write(&source, two_color_png(1000, 400)).unwrap();
        let image = import_avatar(&source, &dest).unwrap();
        assert_eq!(image.size, [AVATAR_SIDE as usize; 2]);
        assert!(dest.is_file() && !dest.with_extension("tmp").exists(), "файл записан, временного не осталось");
        let loaded = load_avatar(&dest).unwrap();
        assert_eq!(loaded.size, image.size);
        assert_eq!(loaded.rgba, image.rgba, "из файла читаются те же пиксели (PNG без потерь)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn small_picture_is_not_stretched() {
        let dir = temp_dir("small");
        let (source, dest) = (dir.join("tiny.png"), dir.join("avatar.png"));
        std::fs::write(&source, two_color_png(64, 64)).unwrap();
        assert_eq!(import_avatar(&source, &dest).unwrap().size, [64, 64]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn not_an_image_is_refused_and_keeps_the_old_avatar() {
        let dir = temp_dir("bad");
        let (good, bad, dest) = (dir.join("good.png"), dir.join("note.txt"), dir.join("avatar.png"));
        std::fs::write(&good, two_color_png(50, 50)).unwrap();
        std::fs::write(&bad, "это не картинка").unwrap();
        import_avatar(&good, &dest).unwrap();
        let before = std::fs::read(&dest).unwrap();
        let err = import_avatar(&bad, &dest).unwrap_err();
        assert!(matches!(err, ProviderError::LocalFile(_)), "{err}");
        assert_eq!(std::fs::read(&dest).unwrap(), before, "прежняя аватарка цела");
        assert!(import_avatar(&dir.join("нет такого.png"), &dest).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn huge_file_is_refused_before_reading() {
        let dir = temp_dir("huge");
        let (source, dest) = (dir.join("big.png"), dir.join("avatar.png"));
        let file = std::fs::File::create(&source).unwrap();
        file.set_len(MAX_AVATAR_FILE_BYTES + 1).unwrap(); // разреженный файл: места почти не занимает
        let err = import_avatar(&source, &dest).unwrap_err();
        assert!(err.to_string().contains("МБ"), "{err}");
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn removing_is_idempotent_and_broken_file_is_not_an_avatar() {
        let dir = temp_dir("remove");
        let dest = dir.join("avatar.png");
        remove_avatar(&dest).unwrap(); // файла нет: не ошибка
        std::fs::write(&dest, "повреждён").unwrap();
        assert!(load_avatar(&dest).is_none());
        remove_avatar(&dest).unwrap();
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
