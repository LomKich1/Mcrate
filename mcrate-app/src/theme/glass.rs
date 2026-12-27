//! Дизайн Liquid Glass. Стекло рисует крейт egui_glass (шейдер на wgpu: блюр + преломление
//! краёв + блик). LiveBackdrop рисует страницу (обои и содержимое без подложки) за кадром.
//! Боковые колонки плоские; плеер плавает над содержимым страницы. Раскладка собрана в
//! `app.rs` (glass_layout), здесь только материал и кирпичики фоновых поверхностей.

use egui::{Color32, ColorImage, Margin, Painter, Rect, Shape, TextureId, Ui, layers::ShapeIdx, pos2, vec2};
use egui_glass::{Glass, GlassStyle, LiveBackdropQuality};

use super::{Palette, Surface, Theme, material3, with_alpha};
use crate::settings::{GlassQuality, GraphicsSettings};

/// Боковой внутренний отступ мини-плеера: на нём стоит обложка.
const PLAYER_PAD_X: i8 = 24;
/// Скругление обложки в мини-плеере.
pub(crate) const PLAYER_COVER_RADIUS: f32 = 14.0;
/// Скругление мини-плеера. Концентрично обложке: внешний радиус = внутренний + отступ между краями.
const PLAYER_RADIUS: f32 = PLAYER_COVER_RADIUS + PLAYER_PAD_X as f32;

/// Скругление меню Liquid Glass.
pub(crate) const MENU_RADIUS: f32 = 20.0;
/// Скругление окон Liquid Glass: кнопка-таблетка (радиус 22) стоит в 24 точках от края.
pub(crate) const DIALOG_RADIUS: f32 = 46.0;
/// Непрозрачность плёнки у меню и окон: под ними чужой текст, он не должен спорить с их текстом.
const FLOATING_ALPHA: u8 = 224;

/// Размытие середины стекла относительно настройки «Размытие».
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

/// Ограничиваем и значения из файла: ползунки могут ни разу не открыться.
fn bounded(value: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    value.max(*range.start()).min(*range.end())
}

/// Общий материал всех стеклянных поверхностей: кромка из преломлённого фона и мягкая широкая тень,
/// без обводки. Размеры фаски и тени у мелких элементов уменьшает сам шейдер.
fn material(theme: &Theme, corner_radius: f32) -> GlassStyle {
    let s = &theme.settings;
    let p = &theme.palette;
    let quiet = s.glass_reduce_transparency;
    let mut style = GlassStyle {
        corner_radius,
        blur: bounded(s.blur_radius, GraphicsSettings::GLASS_BLUR) * BLUR_SCALE,
        refraction: bounded(s.refraction, GraphicsSettings::GLASS_REFRACTION) * BEND_SCALE,
        edge_width: BEVEL_WIDTH,
        chromatic: bounded(s.glass_chromatic, GraphicsSettings::GLASS_FRACTION),
        // Настройка «Плотность стекла»: при нуле остаётся чистый блюр, при единице стекло почти глухое.
        tint: with_alpha(p.surface_container_high, (bounded(s.glass_opacity, GraphicsSettings::GLASS_FRACTION) * 255.0) as u8),
        // На тёмной странице стекло чуть светлее фона, иначе оно с ним сливается.
        brightness: if p.dark { 1.10 } else { 1.04 },
        saturation: bounded(s.glass_saturation, GraphicsSettings::GLASS_FACTOR),
        edge_light: bounded(s.glass_edge_light, GraphicsSettings::GLASS_FACTOR) * if p.dark { 1.15 } else { 0.9 },
        edge_clarity: EDGE_CLARITY,
        adaptive_contrast: bounded(s.glass_contrast, GraphicsSettings::GLASS_FRACTION) * if p.dark { -1.0 } else { 1.0 },
        pointer_light: if s.reduce_motion { 0.0 } else { bounded(s.glass_pointer_light, GraphicsSettings::GLASS_FRACTION) },
        shadow: bounded(s.glass_shadow, GraphicsSettings::GLASS_FACTOR) * if p.dark { 0.40 } else { 0.16 },
        shadow_radius: SHADOW_RADIUS,
        shadow_offset: SHADOW_OFFSET,
        ..GlassStyle::regular()
    };
    if quiet {
        style.tint = with_alpha(p.surface_container_high, style.tint.a().max(236));
        style.refraction = 0.0;
        style.chromatic = 0.0;
        style.pointer_light = 0.0;
        style.edge_light *= 0.3;
    }
    style
}

#[cfg(test)]
mod material_tests {
    use super::*;
    use crate::settings::ThemePreset;

    #[test]
    fn glass_shader_validates_with_interaction_uniforms() {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let source = include_str!("../../../vendor/egui_glass/src/glass.wgsl");
        let module = wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&module).unwrap();
    }

    #[test]
    fn lower_transparency_overrides_optics_without_changing_the_saved_values() {
        let mut theme = Theme::new(&GraphicsSettings { glass_reduce_transparency: true, ..Default::default() });
        let plain = material(&theme, 22.0);
        assert!(plain.tint.a() >= 236);
        assert_eq!((plain.refraction, plain.chromatic, plain.pointer_light), (0.0, 0.0, 0.0));
        theme.settings.glass_reduce_transparency = false;
        assert!(material(&theme, 22.0).refraction > 0.0);
    }

    #[test]
    fn reduced_motion_keeps_static_light_and_contrast() {
        let theme = Theme::new(&GraphicsSettings { reduce_motion: true, ..Default::default() });
        let s = material(&theme, 22.0);
        assert_eq!(s.pointer_light, 0.0);
        assert!(s.edge_light > 0.0 && s.adaptive_contrast.abs() > 0.0);
    }

    #[test]
    fn glass_material_scales_light_and_shadow_for_each_palette() {
        for (preset, light, shadow) in [(ThemePreset::Dark, 1.15, 0.40), (ThemePreset::Light, 0.9, 0.16)] {
            let mut theme = Theme::new(&GraphicsSettings { theme: preset, ..Default::default() });
            let base = material(&theme, MENU_RADIUS);
            assert_eq!((base.chromatic, base.saturation), (0.04, 1.35));
            assert_eq!((base.edge_light, base.shadow), (light, shadow));
            theme.settings.glass_edge_light = 0.5;
            theme.settings.glass_shadow = 1.5;
            theme.settings.glass_chromatic = 0.0;
            theme.settings.glass_saturation = 0.75;
            let custom = material(&theme, MENU_RADIUS);
            assert_eq!((custom.edge_light, custom.shadow), (light * 0.5, shadow * 1.5));
            assert_eq!((custom.chromatic, custom.saturation), (0.0, 0.75));
        }
    }

    #[test]
    fn glass_material_bounds_invalid_values_before_rendering() {
        let settings = GraphicsSettings {
            blur_radius: f32::INFINITY,
            refraction: -1.0,
            glass_opacity: 3.0,
            glass_chromatic: f32::NAN,
            glass_edge_light: f32::NEG_INFINITY,
            glass_shadow: 10.0,
            glass_saturation: 4.0,
            ..Default::default()
        };
        let style = material(&Theme::new(&settings), MENU_RADIUS);
        assert_eq!((style.blur, style.refraction), (48.0 * BLUR_SCALE, 0.0));
        assert_eq!(style.tint.a(), 255);
        assert_eq!((style.chromatic, style.edge_light), (0.0, 0.0));
        assert_eq!((style.shadow, style.saturation), (0.8, 2.0));
    }
}

/// Отдельная стеклянная кнопка в контенте (не поверх другого стекла: там элементы плоские).
/// Главное действие отличается только цветом плёнки.
pub fn control_style(theme: &Theme, prominent: bool, corner_radius: f32) -> GlassStyle {
    let p = &theme.palette;
    let base = material(theme, corner_radius);
    if prominent {
        // У акцентной кнопки цвет надписи — on_primary, а не on_surface.
        GlassStyle {
            tint: with_alpha(p.primary, if theme.settings.glass_reduce_transparency { 255 } else { 206 }),
            adaptive_contrast: -base.adaptive_contrast,
            ..base
        }
    } else {
        base
    }
}

/// Рельеф локальной кнопки: не подмешиваем изображение страницы сквозь диалог или плеер.
pub(crate) fn relief(ui: &Ui, theme: &Theme, rect: Rect, radius: f32, fill: Color32) {
    let p = ui.painter();
    let light = theme.settings.glass_edge_light.clamp(0.0, 2.0);
    let depth = theme.settings.glass_shadow.clamp(0.0, 2.0);
    let opacity = fill.a() as f32 / 255.0;
    let shade = |a: f32| Color32::from_black_alpha((a * depth * opacity) as u8);
    if depth > 0.0 {
        p.add(
            egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: shade(if theme.palette.dark { 56.0 } else { 28.0 }) }
                .as_shape(rect, radius),
        );
    }
    p.rect_filled(rect, radius, fill);
    let rim = |a: f32| Color32::from_white_alpha((a * light * opacity) as u8);
    p.rect_stroke(rect, radius, egui::Stroke::new(0.85, rim(47.0)), egui::StrokeKind::Inside);
    p.with_clip_rect(rect.with_max_y(rect.top() + rect.height() * 0.36).intersect(ui.clip_rect())).rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.15, rim(86.0)),
        egui::StrokeKind::Inside,
    );
    p.with_clip_rect(rect.with_min_y(rect.bottom() - rect.height() * 0.32).intersect(ui.clip_rect())).rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.0, shade(42.0)),
        egui::StrokeKind::Inside,
    );
}

/// Стеклянная подложка меню и окон: то же стекло с плотной плёнкой. `slot` зарезервирован в слое
/// до содержимого (`Shape::Noop`), а `rect` известен только после него.
pub(crate) fn paint_floating(ui: &Ui, theme: &Theme, slot: ShapeIdx, rect: Rect, corner_radius: f32) {
    let base = material(theme, corner_radius);
    let style = GlassStyle { tint: with_alpha(theme.palette.surface_container_high, FLOATING_ALPHA.max(base.tint.a())), ..base };
    ui.painter().set(slot, egui_glass::glass_shape(ui, rect, &style));
}

/// Одна линза на весь переход: лёгкая в строке, более плотная под результатами.
pub(crate) fn search_surface(ui: &Ui, theme: &Theme, rect: Rect, radius: f32, reveal: f32) -> Shape {
    let mut style = material(theme, radius);
    let from = if theme.settings.glass_reduce_transparency { style.tint.a() } else { 0 };
    style.tint =
        with_alpha(theme.palette.surface_container, egui::lerp(from as f32..=FLOATING_ALPHA.max(style.tint.a()) as f32, reveal) as u8);
    style.shadow *= reveal;
    style.refraction *= 1.0 - 0.55 * reveal;
    egui_glass::glass_shape(ui, rect, &style)
}

/// У ручки ползунка два источника: живой фон окна и сама дорожка поверх него.
pub(crate) fn track_lens(ui: &Ui, theme: &Theme, lens: Rect, track: Rect, colors: (Color32, Color32), amount: f32) {
    if amount <= 0.001 || !lens.is_positive() || theme.settings.glass_reduce_transparency || !ui.is_rect_visible(lens) {
        return;
    }
    let mut style = material(theme, lens.height() * 0.5);
    style.edge_width = lens.height() * 0.34;
    style.refraction = (style.refraction * 0.25).min(lens.height() * 0.32);
    style.shadow_radius = 9.0;
    style.shadow_offset = 3.0;
    style.adaptive_contrast = 0.0;
    style.tint = with_alpha(theme.palette.surface_container_high, style.tint.a().max(95));
    ui.painter().add(egui_glass::track_lens_shape(ui, lens, &style, track, colors, amount));
}

/// Настоящее стекло без фона: преломление и блик у края, но ни плёнки, ни тени. Так выглядят поле поиска и вкладки над
/// колонкой треков: они стоят прямо на странице и не должны выглядеть отдельной карточкой.
pub(crate) fn clear_glass(ui: &Ui, theme: &Theme, rect: Rect, corner_radius: f32) -> Shape {
    let mut style = material(theme, corner_radius);
    style.shadow = 0.0;
    if !theme.settings.glass_reduce_transparency {
        style.tint = Color32::TRANSPARENT;
    }
    egui_glass::glass_shape(ui, rect, &style)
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
        let uv = wallpaper_uv(rect);
        // from_white_alpha = «премультипликативный» белый: так в egui задаётся прозрачность картинки
        painter.with_clip_rect(rect).image(id, rect, uv, Color32::from_white_alpha(alpha));
    }
}

pub(crate) fn wallpaper_uv(rect: Rect) -> Rect {
    let size = vec2(W as f32, H as f32);
    let scale = (rect.width() / size.x).max(rect.height() / size.y).max(f32::EPSILON);
    Rect::from_center_size(pos2(0.5, 0.5), rect.size() / (size * scale))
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
    // Медиатека и сведения — обычные колонки с теми же полями, что в Material 3.
    // Только плеер находится над основным слоем и преломляет его содержимое.
    if !theme.glass_active() || role != Surface::PlayerBar {
        return material3::surface(theme, ui, role, add);
    }

    let style = material(theme, PLAYER_RADIUS);

    // Не даём контейнеру стекла перезаписать палитру дочерних контролов приложения.
    Glass::new(style)
        .inner_margin(Margin::symmetric(PLAYER_PAD_X, 12))
        .preserve_theme(true)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}
