//! Дизайн Liquid Glass. Стекло рисует крейт egui_glass (шейдер на wgpu: блюр + преломление
//! краёв + блик). LiveBackdrop рисует страницу (обои и содержимое без подложки) за кадром.
//! Рейка плавает над обоями; плеер — над содержимым страницы. Раскладка собрана в
//! `app.rs` (glass_layout), здесь только материал и кирпичики фоновых поверхностей.

use egui::{
    Color32, ColorImage, Margin, Painter, Rect, Shape, Stroke, StrokeKind, TextureId, Ui, epaint::Shadow, layers::ShapeIdx, pos2, vec2,
};
use egui_glass::{Glass, GlassStyle, LiveBackdropQuality};

use super::{Palette, Surface, Theme, material3, with_alpha};
use crate::settings::GlassQuality;

/// Боковой внутренний отступ мини-плеера: на нём стоит обложка.
const PLAYER_PAD_X: i8 = 24;
/// Скругление обложки в мини-плеере.
pub(crate) const PLAYER_COVER_RADIUS: f32 = 14.0;
/// Скругление мини-плеера. Концентрично обложке: внешний радиус = внутренний + отступ между краями.
const PLAYER_RADIUS: f32 = PLAYER_COVER_RADIUS + PLAYER_PAD_X as f32;

/// Скругление больших поверхностей: рейки, контентной панели и карточек «Сейчас играет».
/// Концентрично содержимому рейки: пункт меню (радиус 24) стоит в 12 точках от края.
pub(crate) const PANE_RADIUS: f32 = 36.0;
/// Скругление меню Liquid Glass.
pub(crate) const MENU_RADIUS: f32 = 20.0;
/// Скругление окон Liquid Glass: кнопка-таблетка (радиус 22) стоит в 24 точках от края.
pub(crate) const DIALOG_RADIUS: f32 = 46.0;
/// Насколько плёнка выбранного пункта сдвинута к белому.
const SELECTION_LIFT: f32 = 0.25;
/// Непрозрачность плёнки у меню и окон: под ними чужой текст, он не должен спорить с их текстом.
const FLOATING_ALPHA: u8 = 224;

/// Толщина тонкого контура: кромка плитки иконки.
const OUTLINE_WIDTH: f32 = 1.0;
/// Размытие тени плитки иконки в рейке, точки.
const TILE_SHADOW_BLUR: u8 = 8;

/// Размытие середины стекла относительно настройки «Радиус блюра».
const BLUR_SCALE: f32 = 0.8;
/// Смещение фона у самого края на единицу настройки «Преломление», точки.
const BEND_SCALE: f32 = 4.4;
/// Ширина фаски, внутри которой гнётся фон, точки.
const BEVEL_WIDTH: f32 = 22.0;
/// Насколько размытие слабеет к краю (см. `GlassStyle::edge_clarity`).
const EDGE_CLARITY: f32 = 0.8;
/// Радиус мягкой тени и её сдвиг вниз, точки.
const SHADOW_RADIUS: f32 = 36.0;
const SHADOW_OFFSET: f32 = 12.0;

/// Общий материал всех стеклянных поверхностей: кромка из преломлённого фона и мягкая широкая тень,
/// без обводки. Размеры фаски и тени у мелких элементов уменьшает сам шейдер.
fn material(theme: &Theme, corner_radius: f32) -> GlassStyle {
    let s = &theme.settings;
    let p = &theme.palette;
    GlassStyle {
        corner_radius,
        blur: s.blur_radius * BLUR_SCALE,
        refraction: s.refraction * BEND_SCALE,
        edge_width: BEVEL_WIDTH,
        chromatic: 0.12,
        // Настройка «Плотность стекла»: при нуле остаётся чистый блюр, при единице стекло почти глухое.
        tint: with_alpha(p.surface_container_high, (s.glass_opacity.clamp(0.0, 1.0) * 255.0) as u8),
        // На тёмной странице стекло чуть светлее фона, иначе оно с ним сливается.
        brightness: if p.dark { 1.10 } else { 1.04 },
        saturation: 1.35,
        edge_light: if p.dark { 1.15 } else { 0.9 },
        edge_clarity: EDGE_CLARITY,
        shadow: if p.dark { 0.40 } else { 0.16 },
        shadow_radius: SHADOW_RADIUS,
        shadow_offset: SHADOW_OFFSET,
        ..GlassStyle::regular()
    }
}

/// Отдельная стеклянная кнопка в контенте (не поверх другого стекла: там элементы плоские).
/// Главное действие отличается только цветом плёнки.
pub fn control_style(theme: &Theme, prominent: bool, corner_radius: f32) -> GlassStyle {
    let p = &theme.palette;
    let base = material(theme, corner_radius);
    if prominent { GlassStyle { tint: with_alpha(p.primary, if p.dark { 136 } else { 120 }), ..base } } else { base }
}

/// Выбранный пункт рейки: то же стекло, плёнка того же веса, но чуть светлее, чем у рейки под ним.
/// Без плёнки пункт показывал бы голые обои, и на светлом пятне пропадала бы подпись.
pub fn selection_style(theme: &Theme, corner_radius: f32) -> GlassStyle {
    let base = material(theme, corner_radius);
    let lighter = theme.palette.surface_container_high.lerp_to_gamma(Color32::WHITE, SELECTION_LIFT);
    GlassStyle { tint: with_alpha(lighter, base.tint.a()), ..base }
}

/// Стеклянная подложка меню и окон: то же стекло с плотной плёнкой. `slot` зарезервирован в слое
/// до содержимого (`Shape::Noop`), а `rect` известен только после него.
pub(crate) fn paint_floating(ui: &Ui, theme: &Theme, slot: ShapeIdx, rect: Rect, corner_radius: f32) {
    let base = material(theme, corner_radius);
    let style = GlassStyle { tint: with_alpha(theme.palette.surface_container_high, FLOATING_ALPHA), ..base };
    ui.painter().set(slot, egui_glass::glass_shape(ui, rect, &style));
}

/// Настоящее стекло без фона: преломление и блик у края, но ни плёнки, ни тени. Так выглядят поле поиска и вкладки над
/// колонкой треков: они стоят прямо на странице и не должны выглядеть отдельной карточкой.
pub(crate) fn clear_glass(ui: &Ui, theme: &Theme, rect: Rect, corner_radius: f32) -> Shape {
    let style = GlassStyle { tint: Color32::TRANSPARENT, shadow: 0.0, ..material(theme, corner_radius) };
    egui_glass::glass_shape(ui, rect, &style)
}

/// Мягкая тень под небольшой плиткой (обложка плейлиста в рейке, плитка иконки). Рисуется до самой плитки. В Material 3
/// у рейки плоский вид, там тени нет.
pub(crate) fn paint_tile_shadow(theme: &Theme, painter: &Painter, rect: Rect, corner_radius: f32) {
    if !theme.glass_active() {
        return;
    }
    let alpha = if theme.palette.dark { 90 } else { 40 };
    let shadow = Shadow { offset: [0, 2], blur: TILE_SHADOW_BLUR, spread: 0, color: Color32::from_black_alpha(alpha) };
    painter.add(shadow.as_shape(rect, corner_radius));
}

/// Плитка под иконкой пункта рейки: тень, плотная скруглённая подложка и тонкая светлая кромка. Пункт стоит на стекле,
/// поэтому плитка рисуется обычными фигурами, без второго слоя стекла.
pub(crate) fn paint_icon_tile(theme: &Theme, painter: &Painter, rect: Rect, corner_radius: f32) {
    let p = &theme.palette;
    paint_tile_shadow(theme, painter, rect, corner_radius);
    painter.rect_filled(rect, corner_radius, with_alpha(p.surface_container_highest, 235));
    let rim = with_alpha(Color32::WHITE, if p.dark { 26 } else { 110 });
    painter.rect_stroke(rect, corner_radius, Stroke::new(OUTLINE_WIDTH, rim), StrokeKind::Inside);
}

/// Наши настройки качества -> перечисление библиотеки.
pub fn lib_quality(q: GlassQuality) -> LiveBackdropQuality {
    match q {
        GlassQuality::Full => LiveBackdropQuality::Full,
        GlassQuality::Balanced => LiveBackdropQuality::Balanced,
        GlassQuality::Performance => LiveBackdropQuality::Performance,
    }
}

/// Нарисовать обои на весь `rect` (с обрезкой по краям, как `background-size: cover`).
/// Вызывается внутри страницы живого фона, поэтому картинку берём по `TextureId`, который
/// вернул `set_backdrop`: закадровый контекст знает эти текстуры, а вот состояние
/// `show_backdrop` в нём не хранится.
/// `translucent`: включён Mica/Acrylic. Тогда обои полупрозрачные и без сплошной подложки,
/// и системный материал виден сквозь них.
pub fn paint_wallpaper(painter: &Painter, rect: Rect, tex: Option<TextureId>, base: Color32, translucent: bool) {
    let alpha = if translucent { 110 } else { 255 };
    if !translucent {
        painter.rect_filled(rect, 0.0, base);
    }
    if let Some(id) = tex {
        let size = vec2(W as f32, H as f32);
        let scale = (rect.width() / size.x).max(rect.height() / size.y);
        let img = Rect::from_center_size(rect.center(), size * scale);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        // from_white_alpha = «премультипликативный» белый: так в egui задаётся прозрачность картинки
        painter.with_clip_rect(rect).image(id, img, uv, Color32::from_white_alpha(alpha));
    }
}

const W: usize = 512;
const H: usize = 320;

/// Переменная окружения с путём к тестовому фону стекла: сырые байты RGBA размером `W`×`H`.
const TEST_BG_ENV: &str = "MCRATE_TEST_BG";

/// Только отладочная сборка: картинка для `tools/screenshot.sh`, на ней видно, как стекло преломляет
/// пёстрый фон. Сама картинка в репозитории не лежит, скрипт рисует её во временной папке.
/// `None`: переменная не задана, файл не читается или не того размера.
pub fn test_background() -> Option<ColorImage> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let bytes = std::fs::read(std::env::var_os(TEST_BG_ENV)?).ok()?;
    (bytes.len() == W * H * 4).then(|| ColorImage::from_rgba_unmultiplied([W, H], &bytes))
}

/// Процедурные обои: приглушённые цветовые пятна на нейтральной основе.
/// Фон поддерживает оптический эффект, но не перетягивает внимание с контента.
pub fn wallpaper(p: &Palette) -> ColorImage {
    let base = p.surface_container_lowest;
    // (x, y, радиус, цвет, сила), координаты в долях от размера картинки
    let blobs = [
        (0.18_f32, 0.28_f32, 0.55_f32, p.primary, 0.38_f32),
        (0.82, 0.22, 0.50, p.tertiary_container, 0.42),
        (0.55, 0.88, 0.60, p.secondary_container, 0.36),
        (0.92, 0.80, 0.35, p.primary_container, 0.30),
    ];
    let mut img = ColorImage::filled([W, H], base);
    for y in 0..H {
        for x in 0..W {
            let (fx, fy) = (x as f32 / W as f32, y as f32 / H as f32);
            let mut col = base;
            for (bx, by, r, color, strength) in blobs {
                // Расстояние учитывает соотношение сторон, чтобы пятна были круглыми.
                let d = (((fx - bx) * 1.6).powi(2) + (fy - by).powi(2)).sqrt() / r;
                if d < 1.0 {
                    let t = 1.0 - d;
                    let falloff = t * t * (3.0 - 2.0 * t); // smoothstep: плавный спад к краю
                    col = col.lerp_to_gamma(color, falloff * strength);
                }
            }
            img[(x, y)] = col;
        }
    }
    img
}

/// Фон окна, когда стекло НЕ активно (блюр выключен): обычный фон Material 3.
/// Активное стекло рисует фон само, внутри живой страницы (см. `app.rs`, glass_layout).
pub fn paint_background(theme: &Theme, ui: &mut Ui, rect: egui::Rect) {
    material3::paint_background(theme, ui, rect);
}

pub fn surface<R>(theme: &Theme, ui: &mut Ui, role: Surface, add: impl FnOnce(&mut Ui) -> R) -> R {
    // Контентный слой никогда не становится стеклянным: это сохраняет читаемость
    // больших списков и экранов настроек. Остальные поверхности используют материал.
    if !theme.glass_active() || role == Surface::Content {
        return material3::surface(theme, ui, role, add);
    }

    let radius = match role {
        Surface::PlayerBar => PLAYER_RADIUS,
        // Правая панель стоит рядом с контентной (она рисуется как M3 с `pane_radius`), поэтому углы у них одни.
        Surface::SidePanel => f32::from(theme.pane_radius()),
        _ => PANE_RADIUS,
    };
    let style = material(theme, radius);
    let margin = glass_margin(role);

    // Не даём контейнеру стекла перезаписать палитру дочерних контролов приложения.
    Glass::new(style)
        .inner_margin(margin)
        .preserve_theme(true)
        .show(ui, |ui| {
            match role {
                Surface::Rail | Surface::SidePanel | Surface::Content => ui.set_min_size(ui.available_size()),
                Surface::PlayerBar => ui.set_min_width(ui.available_width()),
                Surface::Dialog => {}
            }
            add(ui)
        })
        .inner
}

/// Внутренние отступы стеклянной поверхности `role`.
fn glass_margin(role: Surface) -> Margin {
    match role {
        Surface::Rail | Surface::SidePanel => Margin::symmetric(12, 14),
        Surface::Content => Margin::same(20),
        Surface::PlayerBar => Margin::symmetric(PLAYER_PAD_X, 12),
        Surface::Dialog => Margin::ZERO,
    }
}
