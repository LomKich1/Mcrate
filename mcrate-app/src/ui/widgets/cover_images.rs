//! Настоящие картинки обложек в egui: превращение пикселей из хаба (`crate::covers`) в текстуры и рисование.
//!
//! Главное, что надо знать: у приложения два контекста egui. Основной рисует рейку и плеер, а в Liquid Glass
//! весь экран со списками рисуется ещё раз в закадровом («близнеце», см. `app.rs::glass_layout`) со своим рендерером.
//! Номера управляемых текстур в двух контекстах начинаются с нуля независимо, поэтому текстуру, созданную в одном,
//! другой покажет как чужую или пустую. Поэтому у КАЖДОГО контекста свой кэш текстур, а пиксели (`Arc<CoverImage>`)
//! общие: каждый контекст загружает себе копию сам, когда впервые рисует обложку.
//!
//! Текстура делается под размер места на экране (Lanczos3, `screen_pixels`): видеокарта уменьшает без mip-уровней,
//! и при сжатии в 2-3 раза на краях обложки появляется рябь.
//!
//! Кэш нельзя класть в `ctx.data`: стекло каждый кадр копирует память основного контекста в закадровый
//! (`vendor/egui_glass/src/live.rs`). Близнец получал чужой кэш и терял свой, отчего приложение падало
//! на запуске («Texture ... destroyed»).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use egui::epaint::RectShape;
use egui::{Color32, ColorImage, Context, CornerRadius, Rect, TextureHandle, TextureId, TextureOptions, Ui, pos2};
use image::imageops::{self, FilterType};
use image::{ImageBuffer, Rgba, RgbaImage};
use mcrate_core::Track;
use mcrate_providers::{CoverImage, CoverSize};

use crate::covers::{CoverHub, CoverState};

/// Сколько текстур обложек держит один контекст. Маленькая около 100 КБ видеопамяти, большая около 1 МБ (их мало).
const MAX_TEXTURES: usize = 400;
/// До этой стороны (физические пиксели) текстура делается точно под место.
const EXACT_SIDE_MAX: u32 = 256;
/// Крупнее сторона округляется вверх до этого шага: при изменении размера окна не плодятся сотни текстур.
const SIDE_STEP: u32 = 16;
/// У размытой копии нет мелких деталей: достаточно одной миниатюры на все размеры карточки.
const BLUR_SIDE: u32 = 64;
/// Стандартное отклонение размытия в пикселях миниатюры (около 6 пикселей на карточке 184 × 184).
const BLUR_SIGMA: f32 = 2.0;

/// Хаб обложек, общий для всего приложения. Глобальный, потому что рисуют обложки десятки мест
/// (строки, карточки, плеер) в двух контекстах, и тянуть хаб через все их параметры незачем.
static HUB: OnceLock<Arc<CoverHub>> = OnceLock::new();

/// Подключает хаб (один раз при запуске окна). До этого, и если хаба нет, везде рисуются заглушки.
pub(crate) fn install(hub: Arc<CoverHub>) {
    let _ = HUB.set(hub);
}

/// Одна текстура в кэше контекста.
struct Entry {
    /// Держим пиксели: пока запись жива, адрес `Arc` не может достаться другой картинке (по адресу ищем).
    image: Arc<CoverImage>,
    texture: TextureHandle,
    /// Номер последнего показа (по нему вытесняем).
    used: u64,
}

/// Наведение не входит в ключ: анимация смешивает две готовые текстуры.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Variant {
    Sharp(u32),
    Blurred,
}

type TextureKey = (usize, Variant);

/// Кэш текстур одного контекста. `Clone` дешёвый (общий `Arc`).
#[derive(Clone, Default)]
struct TextureCache(Arc<Mutex<HashMap<TextureKey, Entry>>>);

/// Кэши всех контекстов. Ключ: адрес менеджера текстур контекста. Пока в кэше есть хоть одна `TextureHandle`,
/// она держит этот менеджер, поэтому адрес не достанется другому контексту. Контекстов два на всё приложение,
/// и живут они до выхода, так что чистить таблицу незачем.
static CACHES: LazyLock<Mutex<HashMap<usize, TextureCache>>> = LazyLock::new(Default::default);

/// Кэш именно этого контекста (создаётся при первом обращении).
fn cache_of(ctx: &Context) -> TextureCache {
    let key = Arc::as_ptr(&ctx.tex_manager()) as usize;
    let mut caches = CACHES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    caches.entry(key).or_default().clone()
}

/// Текстура обложки трека для `rect`. `None`, если картинки (пока) нет: вызывающий рисует заглушку.
fn track_texture(ui: &Ui, rect: Rect, track: &Track) -> Option<TextureId> {
    let hub = HUB.get()?;
    let ctx = ui.ctx();
    let size = CoverSize::for_pixels(rect.width().max(rect.height()) * ctx.pixels_per_point());
    let image = match hub.get(track, size) {
        CoverState::Ready(image) => Some(image),
        // Большая ещё грузится, а маленькая (из списка) уже есть: лучше чуть мягкая картинка, чем пустая заглушка.
        _ if size == CoverSize::Large => hub.peek(track, CoverSize::Small),
        _ => None,
    };
    let image = image?;
    Some(texture_id(ctx, &image, screen_pixels(ctx, rect, &image)))
}

/// Цвета правого края обложки сверху вниз (четыре полосы): из них растекается фон карточки. `None`: картинки пока нет.
pub(crate) fn edge_colors(track: &Track) -> Option<[Color32; 4]> {
    let image = HUB.get()?.peek(track, CoverSize::Small).or_else(|| HUB.get()?.peek(track, CoverSize::Large))?;
    Some(right_edge(&image))
}

/// Средний цвет правой восьмой части картинки в каждой из четырёх горизонтальных полос.
fn right_edge(image: &CoverImage) -> [Color32; 4] {
    let [width, height] = image.size;
    let from = width - (width / 8).max(1);
    std::array::from_fn(|band| {
        let rows = band * height / 4..((band + 1) * height / 4).max(band * height / 4 + 1).min(height);
        let (mut sum, mut count) = ([0u32; 3], 0u32);
        for (x, y) in rows.flat_map(|y| (from..width).map(move |x| (x, y))) {
            if let Some(pixel) = image.rgba.get((y * width + x) * 4..(y * width + x) * 4 + 3) {
                sum.iter_mut().zip(pixel).for_each(|(s, p)| *s += u32::from(*p));
                count += 1;
            }
        }
        let [r, g, b] = sum.map(|s| (s / count.max(1)) as u8);
        Color32::from_rgb(r, g, b)
    })
}

/// Рисует картинку обложки трека в `rect` с заданными радиусами углов.
/// `false`, если картинки (пока) нет: вызывающий рисует заглушку.
pub(crate) fn paint_track_image(ui: &Ui, rect: Rect, track: &Track, radius: CornerRadius) -> bool {
    let Some(texture) = track_texture(ui, rect, track) else { return false };
    ui.painter().add(RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, cover_uv(rect)));
    true
}

/// Рисует обложку альбома или плейлиста по адресу из `PlaylistInfo`.
pub(crate) fn paint_remote_image(ui: &Ui, rect: Rect, url: &str, radius: CornerRadius) -> bool {
    let Some(hub) = HUB.get() else { return false };
    let ctx = ui.ctx();
    let size = CoverSize::for_pixels(rect.width().max(rect.height()) * ctx.pixels_per_point());
    let image = match hub.get_url(url, size) {
        CoverState::Ready(image) => Some(image),
        _ if size == CoverSize::Large => hub.peek_url(url, CoverSize::Small),
        _ => None,
    };
    let Some(image) = image else { return false };
    let texture = texture_id(ctx, &image, screen_pixels(ctx, rect, &image));
    ui.painter().add(RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, cover_uv(rect)));
    true
}

/// Рисует готовую картинку (аватарку профиля) в `rect`. Картинка должна жить в одном и том же `Arc`: по его адресу ищется
/// текстура в кэше контекста, а новый `Arc` на каждый кадр загружал бы текстуру заново.
pub(crate) fn paint_image(ui: &Ui, rect: Rect, image: &Arc<CoverImage>, radius: CornerRadius) {
    let texture = texture_id(ui.ctx(), image, screen_pixels(ui.ctx(), rect, image));
    ui.painter().add(RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, cover_uv(rect)));
}

/// Сторона текстуры для места `rect` в физических пикселях.
fn screen_pixels(ctx: &Context, rect: Rect, image: &CoverImage) -> u32 {
    texture_side(rect.width().max(rect.height()) * ctx.pixels_per_point(), image.size[0])
}

/// Сторона текстуры для места в `pixels` пикселей из картинки со стороной `source`: больше исходника не растягиваем.
fn texture_side(pixels: f32, source: usize) -> u32 {
    let wanted = pixels.round().max(1.0) as u32;
    let wanted = if wanted > EXACT_SIDE_MAX { wanted.next_multiple_of(SIDE_STEP) } else { wanted };
    wanted.min(source as u32)
}

/// Квадратная картинка, уменьшенная до стороны `side`.
fn scaled(image: &CoverImage, side: u32) -> ColorImage {
    let [width, height] = image.size;
    if (side as usize) < width
        && let Some(source) = ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(width as u32, height as u32, image.rgba.as_slice())
    {
        let small = imageops::resize(&source, side, side, FilterType::Lanczos3);
        return ColorImage::from_rgba_unmultiplied([side as usize; 2], small.as_raw());
    }
    ColorImage::from_rgba_unmultiplied(image.size, &image.rgba)
}

/// Текстура для картинки со стороной `side` в этом контексте: из кэша, а если нет, загружаем.
fn texture_id(ctx: &Context, image: &Arc<CoverImage>, side: u32) -> TextureId {
    cached_texture(ctx, image, Variant::Sharp(side))
}

/// Берём только фото из кэша данного контекста: значки и чужие текстуры размывать нельзя.
pub(super) fn blurred_texture(ctx: &Context, sharp: TextureId) -> Option<TextureId> {
    let cache = cache_of(ctx);
    let image = {
        let entries = cache.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(&entries.values().find(|entry| entry.texture.id() == sharp)?.image)
    };
    Some(cached_texture(ctx, &image, Variant::Blurred))
}

/// Сначала берём пробы по всей обложке, затем размываем только небольшую сетку. Число проб не зависит
/// от разрешения исходника. Умножаем цвет на альфу до фильтра, чтобы прозрачные пиксели не дали ореол.
fn blurred(image: &CoverImage) -> ColorImage {
    let [w, h] = image.size;
    let sample = |index: u32, size: usize| ((2 * index + 1) as usize * size) / (2 * BLUR_SIDE as usize);
    let small = RgbaImage::from_fn(BLUR_SIDE, BLUR_SIDE, |x, y| {
        let i = (sample(y, h) * w + sample(x, w)) * 4;
        let [r, g, b, a] = image.rgba[i..i + 4].try_into().unwrap();
        Rgba(Color32::from_rgba_unmultiplied(r, g, b, a).to_array())
    });
    let soft = imageops::fast_blur(&small, BLUR_SIGMA);
    ColorImage::from_rgba_premultiplied([BLUR_SIDE as usize; 2], soft.as_raw())
}

fn cached_texture(ctx: &Context, image: &Arc<CoverImage>, variant: Variant) -> TextureId {
    let cache = cache_of(ctx);
    let mut entries = cache.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let used = ctx.cumulative_pass_nr();
    let key = (Arc::as_ptr(image) as usize, variant);
    if let Some(entry) = entries.get_mut(&key) {
        entry.used = used;
        return entry.texture.id();
    }
    let color = match variant {
        Variant::Sharp(side) => scaled(image, side),
        Variant::Blurred => blurred(image),
    };
    let texture = ctx.load_texture("cover", color, TextureOptions::LINEAR);
    let id = texture.id();
    entries.insert(key, Entry { image: Arc::clone(image), texture, used });
    evict_oldest(&mut entries, MAX_TEXTURES, key);
    id
}

/// Пока записей больше `cap`, выбрасывает самую давно показанную (кроме `keep`). Выброшенная текстура освобождается сама.
fn evict_oldest(entries: &mut HashMap<TextureKey, Entry>, cap: usize, keep: TextureKey) {
    while entries.len() > cap {
        let Some(victim) = entries.iter().filter(|(key, _)| **key != keep).min_by_key(|(_, e)| e.used).map(|(key, _)| *key) else { break };
        entries.remove(&victim);
    }
}

/// Какую часть квадратной картинки показать в `rect`: у неквадратной плитки (половинки коллажа) берём середину, а не сплющиваем.
fn cover_uv(rect: Rect) -> Rect {
    let (w, h) = (rect.width(), rect.height());
    if w <= 0.0 || h <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let (inset_x, inset_y) = if w < h { ((1.0 - w / h) / 2.0, 0.0) } else { (0.0, (1.0 - h / w) / 2.0) };
    Rect::from_min_max(pos2(inset_x, inset_y), pos2(1.0 - inset_x, 1.0 - inset_y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    fn image(shade: u8) -> Arc<CoverImage> {
        Arc::new(CoverImage { size: [2, 2], rgba: vec![shade; 16] })
    }

    #[test]
    fn square_tile_shows_the_whole_picture() {
        let uv = cover_uv(Rect::from_min_size(pos2(5.0, 5.0), vec2(40.0, 40.0)));
        assert_eq!((uv.min, uv.max), (pos2(0.0, 0.0), pos2(1.0, 1.0)));
    }

    #[test]
    fn tall_tile_shows_the_middle_columns() {
        // Половинка коллажа 25 на 50: видна половина ширины картинки, строго по центру, высота целиком.
        let uv = cover_uv(Rect::from_min_size(pos2(0.0, 0.0), vec2(25.0, 50.0)));
        assert_eq!((uv.min, uv.max), (pos2(0.25, 0.0), pos2(0.75, 1.0)));
    }

    #[test]
    fn wide_tile_shows_the_middle_rows() {
        let uv = cover_uv(Rect::from_min_size(pos2(0.0, 0.0), vec2(50.0, 25.0)));
        assert_eq!((uv.min, uv.max), (pos2(0.0, 0.25), pos2(1.0, 0.75)));
    }

    #[test]
    fn degenerate_rect_does_not_divide_by_zero() {
        let uv = cover_uv(Rect::from_min_size(pos2(0.0, 0.0), vec2(0.0, 10.0)));
        assert!(uv.min.x.is_finite() && uv.max.x.is_finite());
    }

    #[test]
    fn texture_follows_the_screen_size() {
        assert_eq!(texture_side(48.0, 160), 48);
        assert_eq!(texture_side(300.0, 512), 304);
        assert_eq!(texture_side(200.0, 160), 160, "маленький исходник не растягиваем");
        assert_eq!(scaled(&image(9), 1).size, [1, 1]);
    }

    #[test]
    fn each_context_has_its_own_textures() {
        // Это и есть причина кэша «на контекст»: основной контекст и закадровый не делят номера текстур.
        let (main, twin) = (Context::default(), Context::default());
        let pic = image(7);
        let _ = texture_id(&main, &pic, 2);
        assert_eq!(cached(&main), 1);
        assert_eq!(cached(&twin), 0, "в другом контексте текстуры нет, пока он сам её не загрузит");
        let _ = texture_id(&twin, &pic, 2);
        assert_eq!(cached(&twin), 1);
    }

    /// Сколько текстур в кэше контекста.
    fn cached(ctx: &Context) -> usize {
        cache_of(ctx).0.lock().unwrap().len()
    }

    /// То, что делает стекло каждый кадр: память основного контекста целиком копируется в закадровый.
    fn copy_memory(from: &Context, to: &Context) {
        let memory = from.memory(|m| m.clone());
        to.memory_mut(|m| *m = memory);
    }

    #[test]
    fn memory_copy_does_not_move_textures_between_contexts() {
        let (main, twin) = (Context::default(), Context::default());
        let pic = image(3);
        // Близнец успел загрузить свою текстуру раньше основного (картинка пришла между двумя проходами).
        let own = texture_id(&twin, &pic, 2);
        let _ = texture_id(&main, &pic, 2);
        let _ = texture_id(&main, &image(4), 2);
        copy_memory(&main, &twin);
        assert_eq!(cached(&twin), 1, "копия памяти не должна подменять кэш близнеца");
        assert_eq!(texture_id(&twin, &pic, 2), own, "близнец продолжает рисовать своей текстурой");
        assert!(twin.tex_manager().read().meta(own).is_some(), "его текстура не освобождена");
    }

    #[test]
    fn same_picture_reuses_its_texture() {
        let ctx = Context::default();
        let pic = image(1);
        assert_eq!(texture_id(&ctx, &pic, 2), texture_id(&ctx, &pic, 2));
        assert_ne!(texture_id(&ctx, &pic, 2), texture_id(&ctx, &image(2), 2));
    }

    #[test]
    fn blurred_softens_a_hard_edge_without_leaking_transparent_rgb() {
        let row = [255, 0, 0, 0, 0, 0, 255, 255];
        let soft = blurred(&CoverImage { size: [2, 2], rgba: row.repeat(2) });
        let mid = BLUR_SIDE as usize / 2;
        let left = soft[(mid - 1, mid)];
        let right = soft[(mid, mid)];
        assert!(0 < left.a() && left.a() < right.a() && right.a() < 255);
        assert_eq!(left.b(), left.a());
        assert_eq!(right.b(), right.a());
        assert!(soft.pixels.iter().all(|color| color.r() == 0));
    }

    #[test]
    fn blurred_texture_is_lazy_shared_between_sizes_and_local_to_context() {
        let (main, twin) = (Context::default(), Context::default());
        let pic = image(123);
        let sharp = texture_id(&main, &pic, 2);
        assert_eq!(cached(&main), 1);
        let soft = blurred_texture(&main, sharp).unwrap();
        assert_ne!(soft, sharp);
        assert_eq!(blurred_texture(&main, sharp), Some(soft));
        let smaller = texture_id(&main, &pic, 1);
        assert_eq!(blurred_texture(&main, smaller), Some(soft));
        assert_eq!(cached(&main), 3);
        copy_memory(&main, &twin);
        assert_eq!(blurred_texture(&twin, sharp), None);
        let twin_sharp = texture_id(&twin, &pic, 2);
        assert!(blurred_texture(&twin, twin_sharp).is_some());
        assert_eq!(cached(&twin), 2);
    }

    #[test]
    fn eviction_drops_oldest_but_keeps_the_new_one() {
        let ctx = Context::default();
        let mut entries = HashMap::new();
        for (key, used) in [(1usize, 10u64), (2, 5), (3, 20)] {
            let texture = ctx.load_texture("t", ColorImage::example(), TextureOptions::LINEAR);
            entries.insert((key, Variant::Sharp(1)), Entry { image: image(0), texture, used });
        }
        evict_oldest(&mut entries, 2, (2, Variant::Sharp(1))); // самая давняя (2) сохраняется как «только что пришедшая»
        let mut left: Vec<usize> = entries.keys().map(|key| key.0).collect();
        left.sort();
        assert_eq!(left, [2, 3], "из остальных выброшена давняя (1)");
    }
}
