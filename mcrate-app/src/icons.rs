//! Иконки приложения.
//!
//! Material 3 использует Material Symbols Rounded (Google, Apache-2.0), а Liquid Glass —
//! Fluent UI System Icons (Microsoft, MIT) через `iconflow`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use std::sync::Arc;

use egui::emath::TSTransform;
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, ColorImage, FontFamily, FontId, Galley, Painter, Pos2, Rect, Shape, TextureId, Vec2, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons as mi;
use iconflow::{IconRef, Pack, Size, Style, try_icon};

/// Семейство шрифта Fluent с масштабируемыми глифами: в нём лежат и Regular, и Filled при `Size::Regular`.
/// Остальные семейства (фиксированные 16/20/24/28/32/48 px, Light) нам не нужны и весят около 5 МБ.
const FLUENT_FAMILY: &str = "Fluent UI Regular Resizable";

use crate::theme::Theme;

#[repr(usize)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Shuffle,
    Repeat,
    RepeatOne,
    Volume,
    VolumeMute,
    Note,
    Lyrics,
    Queue,
    Settings,
    Plus,
    Folder,
    Home,
    /// Контурный дом: кнопка «Главная», когда открыт другой экран.
    HomeOutline,
    Search,
    Library,
    ChevronBack,
    ChevronForward,
    ChevronDown,
    ChevronUp,
    Checkmark,
    Close,
    /// Залитое сердце: лайк стоит.
    Heart,
    /// Пустое сердце: лайка нет.
    HeartOutline,
    /// Скачать онлайн-трек в постоянную папку.
    Download,
    /// Удалить трек или убрать его из коллекции.
    Trash,
    Pin,
    Edit,
    /// Три точки по вертикали: меню действий трека.
    MoreVertical,
    /// Две стрелки по кругу: синхронизация с аккаунтами.
    Sync,
    /// Поделиться.
    Share,
    /// Ссылка.
    Link,
    /// Повернуть картинку.
    Rotate,
    /// Отразить картинку.
    Flip,
    /// Вернуть настройки по умолчанию.
    Reset,
}

impl Icon {
    const COUNT: usize = 38;

    const ALL: [Self; Self::COUNT] = [
        Self::Play,
        Self::Pause,
        Self::Next,
        Self::Prev,
        Self::Shuffle,
        Self::Repeat,
        Self::RepeatOne,
        Self::Volume,
        Self::VolumeMute,
        Self::Note,
        Self::Lyrics,
        Self::Queue,
        Self::Settings,
        Self::Plus,
        Self::Folder,
        Self::Home,
        Self::HomeOutline,
        Self::Search,
        Self::Library,
        Self::ChevronBack,
        Self::ChevronForward,
        Self::ChevronDown,
        Self::ChevronUp,
        Self::Checkmark,
        Self::Close,
        Self::Heart,
        Self::HeartOutline,
        Self::Download,
        Self::Trash,
        Self::Pin,
        Self::Edit,
        Self::MoreVertical,
        Self::Sync,
        Self::Share,
        Self::Link,
        Self::Rotate,
        Self::Flip,
        Self::Reset,
    ];

    fn material_glyph(self) -> MaterialIcon {
        match self {
            Self::Play => mi::ICON_PLAY_ARROW,
            Self::Pause => mi::ICON_PAUSE,
            Self::Next => mi::ICON_SKIP_NEXT,
            Self::Prev => mi::ICON_SKIP_PREVIOUS,
            Self::Shuffle => mi::ICON_SHUFFLE,
            Self::Repeat => mi::ICON_REPEAT,
            Self::RepeatOne => mi::ICON_REPEAT_ONE,
            Self::Volume => mi::ICON_VOLUME_UP,
            Self::VolumeMute => mi::ICON_VOLUME_OFF,
            Self::Note => mi::ICON_MUSIC_NOTE,
            Self::Lyrics => mi::ICON_LYRICS,
            Self::Queue => mi::ICON_QUEUE_MUSIC,
            Self::Settings => mi::ICON_SETTINGS,
            Self::Plus => mi::ICON_ADD,
            Self::Folder => mi::ICON_FOLDER,
            Self::Home => mi::ICON_HOME.filled(),
            Self::HomeOutline => mi::ICON_HOME.outlined(),
            Self::Search => mi::ICON_SEARCH,
            Self::Library => mi::ICON_LIBRARY_MUSIC,
            Self::ChevronBack => mi::ICON_ARROW_BACK,
            Self::ChevronForward => mi::ICON_CHEVRON_RIGHT,
            Self::ChevronDown => mi::ICON_EXPAND_MORE,
            Self::ChevronUp => mi::ICON_EXPAND_LESS,
            Self::Checkmark => mi::ICON_CHECK,
            Self::Close => mi::ICON_CLOSE,
            Self::Heart => mi::ICON_FAVORITE.filled(),
            Self::HeartOutline => mi::ICON_FAVORITE.outlined(),
            Self::Download => mi::ICON_DOWNLOAD,
            Self::Trash => mi::ICON_DELETE,
            Self::Pin => mi::ICON_PUSH_PIN,
            Self::Edit => mi::ICON_EDIT,
            Self::MoreVertical => mi::ICON_MORE_VERT,
            Self::Sync => mi::ICON_SYNC,
            Self::Share => mi::ICON_SHARE,
            Self::Link => mi::ICON_LINK,
            Self::Rotate => mi::ICON_ROTATE_RIGHT,
            Self::Flip => mi::ICON_FLIP,
            Self::Reset => mi::ICON_RESTART_ALT,
        }
    }

    /// Имя глифа Fluent и его стиль. Всё залито: на стекле заливка читается лучше тонкого контура.
    /// Исключения: «повтор» (его состояние показывает цвет), пустое сердце (нет лайка) и контурный дом (не на главной).
    fn fluent_spec(self) -> (&'static str, Style) {
        match self {
            Self::Play => ("play", Style::Filled),
            Self::Pause => ("pause", Style::Filled),
            Self::Next => ("next", Style::Filled),
            Self::Prev => ("previous", Style::Filled),
            Self::Shuffle => ("arrow-shuffle", Style::Filled),
            Self::Repeat => ("arrow-repeat-all", Style::Regular),
            Self::RepeatOne => ("arrow-repeat-1", Style::Regular),
            Self::Volume => ("speaker-2", Style::Filled),
            Self::VolumeMute => ("speaker-mute", Style::Filled),
            Self::Note => ("music-note-2", Style::Filled),
            Self::Lyrics => ("comment-quote", Style::Filled),
            Self::Queue => ("text-bullet-list", Style::Filled),
            Self::Settings => ("settings", Style::Filled),
            Self::Plus => ("add", Style::Filled),
            Self::Folder => ("folder", Style::Filled),
            Self::Home => ("home", Style::Filled),
            Self::HomeOutline => ("home", Style::Regular),
            Self::Search => ("search", Style::Filled),
            Self::Library => ("library", Style::Filled),
            Self::ChevronBack => ("arrow-left", Style::Filled),
            Self::ChevronForward => ("chevron-right", Style::Filled),
            Self::ChevronDown => ("chevron-down", Style::Filled),
            Self::ChevronUp => ("chevron-up", Style::Filled),
            Self::Checkmark => ("checkmark", Style::Filled),
            Self::Close => ("dismiss", Style::Filled),
            Self::Heart => ("heart", Style::Filled),
            Self::HeartOutline => ("heart", Style::Regular),
            Self::Download => ("arrow-download", Style::Filled),
            Self::Trash => ("delete", Style::Filled),
            Self::Pin => ("pin", Style::Filled),
            Self::Edit => ("edit", Style::Filled),
            Self::MoreVertical => ("more-vertical", Style::Filled),
            Self::Sync => ("arrow-sync", Style::Filled),
            Self::Share => ("share", Style::Filled),
            Self::Link => ("link", Style::Filled),
            Self::Rotate => ("arrow-rotate-clockwise", Style::Filled),
            Self::Flip => ("flip-horizontal", Style::Filled),
            Self::Reset => ("arrow-reset", Style::Filled),
        }
    }

    /// Небольшая поправка оптического центра Material Symbols, измеренная по метрикам шрифта.
    fn material_nudge_up(self) -> f32 {
        match self {
            Self::Queue => 0.042,
            Self::VolumeMute => 0.029,
            Self::Home | Self::HomeOutline => 0.010,
            _ => 0.0,
        }
    }

    fn fluent_glyph(self) -> IconRef {
        static GLYPHS: OnceLock<[IconRef; Icon::COUNT]> = OnceLock::new();
        GLYPHS.get_or_init(|| {
            Icon::ALL.map(|icon| {
                let (name, style) = icon.fluent_spec();
                try_icon(Pack::FluentUi, name, style, Size::Regular)
                    .unwrap_or_else(|error| panic!("Fluent glyph '{name}' ({style}) is missing: {error}"))
            })
        })[self as usize]
    }
}

/// Во сколько раз крупнее экрана растеризуется значок: готовая картинка уменьшается обратно, и каждый пиксель
/// экрана берёт среднее из четырёх. 1.0 возвращает обычную растеризацию (для сравнения).
const ICON_OVERSAMPLE: f32 = 2.0;

/// Зарегистрировать Material Symbols и Fluent в одном наборе шрифтов.
/// Оба набора загружаются при старте, чтобы переключение темы не требовало перезагрузки окна.
pub fn add_to_definitions(fonts: &mut egui::FontDefinitions) {
    use egui::epaint::text::FontPriority;

    // Залитый и контурный наборы: контурный нужен для пустого сердечка.
    for material in [egui_material_icons::font_insert(), egui_material_icons::font_insert_outlined()] {
        for family in &material.families {
            let list = fonts.families.entry(family.family.clone()).or_default();
            match family.priority {
                FontPriority::Highest => list.insert(0, material.name.clone()),
                FontPriority::Lowest => list.push(material.name.clone()),
            }
        }
        fonts.font_data.insert(material.name.clone(), std::sync::Arc::new(material.data));
    }

    // Fluent: берём только масштабируемое семейство (см. `FLUENT_FAMILY`), чтобы не грузить в egui лишние ~5 МБ шрифтов.
    let fallback_fonts: Vec<String> = fonts.font_data.keys().cloned().collect();
    for asset in iconflow::fonts().iter().filter(|asset| asset.family == FLUENT_FAMILY) {
        let name = asset.family.to_owned();
        fonts.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_static(asset.bytes)));
        let family = FontFamily::Name(asset.family.into());
        let family_fonts = fonts.families.entry(family).or_default();
        if !family_fonts.contains(&name) {
            family_fonts.insert(0, name);
        }
        for fallback in &fallback_fonts {
            if !family_fonts.contains(fallback) {
                family_fonts.push(fallback.clone());
            }
        }
    }
}

/// Нарисовать символ из набора, соответствующего активной теме.
/// Fluent используется только в Liquid Glass; Material 3 остаётся визуально неизменным.
pub fn paint(theme: &Theme, painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    if theme.glass_active() {
        let glyph = icon.fluent_glyph();
        let character = char::from_u32(glyph.codepoint).unwrap_or('?').to_string();
        let font = FontId::new(size, FontFamily::Name(glyph.family.into()));

        // У глифов Fluent отличается высота и положение относительно font metrics.
        // CENTER_CENTER центрирует строковый прямоугольник, из-за чего видимые контуры
        // разных иконок кажутся стоящими на разной высоте/ширине. Центрируем tight mesh
        // bounds самого глифа — так все иконки выравниваются по реальному рисунку.
        paint_glyph_centered(painter, character, font, center, color);
    } else {
        let glyph = icon.material_glyph();
        let shift_up = (0.05 + icon.material_nudge_up()) * size;
        let font = FontId::new(size, glyph.font_family());
        paint_glyph_in_line(painter, glyph.codepoint.to_owned(), font, center - vec2(0.0, shift_up), color);
    }
}

/// Как `paint`, но в обеих темах по `center` встаёт середина самого рисунка, а не строки шрифта.
/// Нужно там, где значок стоит в круге или на одной оси с текстом и сдвиг в пару пикселей виден.
pub fn paint_centered(theme: &Theme, painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    if theme.glass_active() {
        paint(theme, painter, icon, center, size, color); // Fluent уже центрируется по рисунку
        return;
    }
    let glyph = icon.material_glyph();
    paint_glyph_centered(painter, glyph.codepoint.to_owned(), FontId::new(size, glyph.font_family()), center, color);
}

/// Как `paint`, но для значка под вдавливанием: `size` обычный размер, `scale` во сколько значок сейчас сжат (1.0 в покое).
/// Размер шрифта на лету менять нельзя: каждый кадр это другая растеризация, а egui ещё и округляет положение текста до
/// целого пикселя, поэтому края значка при сжатии прыгали в разное время (то сверху, то справа). Здесь символ всегда
/// рисуется обычного размера, а при `scale < 1` его сетка сжимается вокруг центра как картинка: все края идут плавно.
pub fn paint_scaled(theme: &Theme, painter: &Painter, icon: Icon, center: Pos2, (size, scale): (f32, f32), color: Color32) {
    paint_scaled_impl(theme, painter, (icon, false), center, (size, scale), color);
}

/// Как `paint_scaled`, но по `center` встаёт середина самого рисунка в обеих темах (см. `paint_centered`).
pub fn paint_scaled_centered(theme: &Theme, painter: &Painter, icon: Icon, center: Pos2, (size, scale): (f32, f32), color: Color32) {
    paint_scaled_impl(theme, painter, (icon, true), center, (size, scale), color);
}

/// Общая часть `paint_scaled` и `paint_scaled_centered`. `centered`: ставить по середине рисунка, а не строки шрифта.
fn paint_scaled_impl(
    theme: &Theme,
    painter: &Painter,
    (icon, centered): (Icon, bool),
    center: Pos2,
    (size, scale): (f32, f32),
    color: Color32,
) {
    let (galley, anchor, shift_up) = icon_layout(theme, painter, (icon, centered), size, color);
    // Куда в итоге встанет точка `anchor` значка: сдвиг вверх тоже сжимается вместе со значком.
    let target = center - vec2(0.0, shift_up * scale);
    add_glyph(painter, galley, target - anchor, (target, scale.min(1.0)), color);
}

/// Раскладка значка крупнее в `ICON_OVERSAMPLE` раз.
fn layout_glyph(painter: &Painter, character: String, font: FontId, color: Color32) -> Arc<Galley> {
    painter.layout_no_wrap(character, FontId::new(font.size * ICON_OVERSAMPLE, font.family), color)
}

/// Кладёт раскладку из `layout_glyph` в обычном размере: левый верхний угол в `top_left` (на целом физическом
/// пикселе), затем сжатие в `scale` раз вокруг `pivot`. Всё это уже после тесселяции, поэтому сжатие плавное.
fn add_glyph(painter: &Painter, galley: Arc<Galley>, top_left: Pos2, (pivot, scale): (Pos2, f32), color: Color32) {
    let ppp = painter.ctx().pixels_per_point();
    let origin = pos2((top_left.x * ppp).round() / ppp, (top_left.y * ppp).round() / ppp);
    let shrink = TSTransform::from_scaling(ICON_OVERSAMPLE.recip());
    let press = TSTransform::new(pivot.to_vec2() * (1.0 - scale), scale);
    let index = painter.add(Shape::galley((origin.to_vec2() * ICON_OVERSAMPLE).to_pos2(), galley, color));
    painter.ctx().graphics_mut(|layers| {
        layers.entry(painter.layer_id()).mutate_shape(index, |shape| shape.transform_after_tessellation = press * shrink);
    });
}

/// Значок серединой строки шрифта в `center` (как `painter.text` с `CENTER_CENTER`).
fn paint_glyph_in_line(painter: &Painter, character: String, font: FontId, center: Pos2, color: Color32) {
    let galley = layout_glyph(painter, character, font, color);
    let top_left = center - galley.size() * (0.5 / ICON_OVERSAMPLE);
    add_glyph(painter, galley, top_left, (center, 1.0), color);
}

/// Символ Material Symbols по центру точки, с поправкой вверх на 5% размера (как в `paint`).
pub(crate) fn paint_material(painter: &Painter, icon: MaterialIcon, center: Pos2, size: f32, color: Color32) {
    let font = FontId::new(size, icon.font_family());
    paint_glyph_in_line(painter, icon.codepoint.to_owned(), font, center - vec2(0.0, 0.05 * size), color);
}

/// Раскладка символа значка: сама раскладка, точка внутри неё, которая должна встать в центр, и сдвиг вверх (px) для
/// шрифтового (не `centered`) Material, у которого глифы стоят чуть ниже середины строки.
fn icon_layout(theme: &Theme, painter: &Painter, (icon, centered): (Icon, bool), size: f32, color: Color32) -> (Arc<Galley>, Vec2, f32) {
    if theme.glass_active() {
        let glyph = icon.fluent_glyph();
        let character = char::from_u32(glyph.codepoint).unwrap_or('?').to_string();
        let galley = layout_glyph(painter, character, FontId::new(size, FontFamily::Name(glyph.family.into())), color);
        let anchor = galley.mesh_bounds.center().to_vec2() / ICON_OVERSAMPLE;
        return (galley, anchor, 0.0);
    }
    let glyph = icon.material_glyph();
    let galley = layout_glyph(painter, glyph.codepoint.to_owned(), FontId::new(size, glyph.font_family()), color);
    if centered {
        let anchor = galley.mesh_bounds.center().to_vec2() / ICON_OVERSAMPLE;
        (galley, anchor, 0.0)
    } else {
        let anchor = galley.size() * (0.5 / ICON_OVERSAMPLE);
        (galley, anchor, (0.05 + icon.material_nudge_up()) * size)
    }
}

/// Меш символа, сжатый в `scale` раз вокруг `pivot`. `origin`: куда ставится левый верхний угол раскладки. Повторяет то,
/// что делает тесселятор egui с текстом (позиции строк, нормализация UV по размеру атласа), но не округляет положение
/// до пикселя и не меняет размер шрифта, поэтому сжатие идёт плавно.
fn scaled_mesh(galley: &Galley, (origin, pivot, scale): (Pos2, Pos2, f32), uv_normalizer: Vec2) -> Mesh {
    let mut mesh = Mesh::with_texture(TextureId::default()); // атлас шрифтов
    for row in &galley.rows {
        let source = &row.visuals.mesh;
        if source.is_empty() {
            continue;
        }
        let first = mesh.vertices.len() as u32;
        mesh.indices.extend(source.indices.iter().map(|i| i + first));
        mesh.vertices.extend(source.vertices.iter().map(|v| {
            // anchor и origin уже в логических координатах, а глиф набран с запасом разрешения.
            let world = origin + (row.pos.to_vec2() + v.pos.to_vec2()) / ICON_OVERSAMPLE;
            Vertex { pos: pivot + (world - pivot) * scale, uv: (v.uv.to_vec2() * uv_normalizer).to_pos2(), color: v.color }
        }));
    }
    mesh
}

/// Рисует символ так, что середина его видимого контура (`mesh_bounds`) совпадает с `center`.
fn paint_glyph_centered(painter: &Painter, character: String, font: FontId, center: Pos2, color: Color32) {
    let galley = layout_glyph(painter, character, font, color);
    let top_left = center - galley.mesh_bounds.center().to_vec2() / ICON_OVERSAMPLE;
    add_glyph(painter, galley, top_left, (center, 1.0), color);
}

/// Середина видимого рисунка в прямоугольнике текселей `[min, max)` атласа шрифтов, в текселях от `min`.
/// `None`, если прямоугольник вне картинки или в нём нет ни одного закрашенного пикселя.
fn ink_center(image: &ColorImage, (min, max): ([usize; 2], [usize; 2])) -> Option<Vec2> {
    if max[0] > image.width() || max[1] > image.height() || max[0] <= min[0] || max[1] <= min[1] {
        return None;
    }
    // Профиль по каждой оси: наибольшее покрытие среди пикселей линии.
    let mut columns = vec![0.0_f32; max[0] - min[0]];
    let mut rows = vec![0.0_f32; max[1] - min[1]];
    for y in min[1]..max[1] {
        for x in min[0]..max[0] {
            let coverage = f32::from(image.pixels[y * image.width() + x].a()) / 255.0;
            columns[x - min[0]] = columns[x - min[0]].max(coverage);
            rows[y - min[1]] = rows[y - min[1]].max(coverage);
        }
    }
    Some(vec2(span_center(&columns)?, span_center(&rows)?))
}

/// Середина отрезка, который занимает рисунок, по профилю покрытия. Крайние пиксели закрашены не целиком: край рисунка
/// лежит внутри такого пикселя на долю его покрытия, поэтому середина получается точнее целого пикселя.
fn span_center(profile: &[f32]) -> Option<f32> {
    let first = profile.iter().position(|&coverage| coverage > 0.0)?;
    let last = profile.iter().rposition(|&coverage| coverage > 0.0)?;
    let start = first as f32 + (1.0 - profile[first]);
    let end = last as f32 + profile[last];
    Some((start + end) / 2.0)
}

/// На сколько настоящая середина рисунка глифа (по пикселям в атласе) сдвинута от середины его прямоугольника
/// (`mesh_bounds`), в пунктах. Битмап глифа обрезан по целым пикселям, поэтому середина его рамки может отличаться от
/// середины рисунка почти на пиксель; если крутить значок вокруг рамки, он ходит по маленькому кругу.
/// Считается по картинке атласа один раз для каждого значка, размера и масштаба экрана: сдвиг внутри битмапа от места
/// глифа в атласе не зависит.
fn ink_correction(painter: &Painter, galley: &Galley, (icon, size): (Icon, f32)) -> Vec2 {
    static CACHE: OnceLock<Mutex<HashMap<(usize, u32, u32), Vec2>>> = OnceLock::new();
    let ppp = painter.ctx().pixels_per_point();
    let key = (icon as usize, size.to_bits(), ppp.to_bits());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(known) = cache.lock().ok().and_then(|cache| cache.get(&key).copied()) {
        return known;
    }
    let measured = (|| {
        let uv = galley.rows.first()?.row.glyphs.first()?.uv_rect;
        let (min, max) = (uv.min.map(usize::from), uv.max.map(usize::from));
        let image = painter.ctx().fonts(|fonts| fonts.image());
        let ink = ink_center(&image, (min, max))?;
        let rect_center = vec2((max[0] - min[0]) as f32, (max[1] - min[1]) as f32) * 0.5;
        Some((ink - rect_center) / (ppp * ICON_OVERSAMPLE))
    })();
    // Не нашли (глиф ещё не в атласе): поправки нет, и пробуем снова в следующем кадре.
    let Some(correction) = measured else { return Vec2::ZERO };
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, correction);
    }
    correction
}

/// Как `paint_centered`, но значок повёрнут на `angle` радиан (по часовой стрелке) вокруг середины рисунка.
/// Рисуется мешем и в покое тоже: так в конце вращения значок не перескакивает на другой способ отрисовки.
pub fn paint_rotated(theme: &Theme, painter: &Painter, icon: Icon, center: Pos2, (size, angle): (f32, f32), color: Color32) {
    let (galley, anchor, _) = icon_layout(theme, painter, (icon, true), size, color);
    let anchor = anchor + ink_correction(painter, &galley, (icon, size)); // крутим вокруг середины рисунка, а не рамки битмапа
    // egui ставит текст на целый физический пиксель; повторяем это, чтобы неподвижный значок был таким же чётким.
    let ppp = painter.ctx().pixels_per_point();
    let raw = center - anchor;
    let origin = pos2((raw.x * ppp).round() / ppp, (raw.y * ppp).round() / ppp);
    let pivot = origin + anchor;
    let [w, h] = painter.ctx().fonts(|fonts| fonts.font_image_size());
    let mut mesh = scaled_mesh(&galley, (Pos2::ZERO, Pos2::ZERO, 1.0), vec2(1.0 / w as f32, 1.0 / h as f32));
    let rotation = egui::emath::Rot2::from_angle(angle);
    for vertex in &mut mesh.vertices {
        vertex.pos = pivot + rotation * (origin + vertex.pos.to_vec2() - pivot);
    }
    painter.add(Shape::mesh(mesh));
}

/// Анимированный «эквалайзер» для играющего трека. `t` = время в секундах.
/// Это не иконка из набора, а анимация из трёх полосок, поэтому рисуется кодом.
pub fn paint_equalizer(painter: &Painter, center: Pos2, size: f32, color: Color32, t: f64, animate: bool) {
    let w = size * 0.18;
    let gap = size * 0.12;
    for i in 0..3 {
        let phase = if animate { ((t * 5.0 + i as f64 * 1.7).sin() * 0.5 + 0.5) as f32 } else { 0.5 };
        let h = size * (0.3 + 0.7 * phase);
        let x = center.x + (i as f32 - 1.0) * (w + gap);
        let rect = Rect::from_min_max(pos2(x - w / 2.0, center.y + size / 2.0 - h), pos2(x + w / 2.0, center.y + size / 2.0));
        painter.rect_filled(rect, w / 2.0, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Design, GraphicsSettings};

    /// Середина рисунка считается по долям покрытия крайних пикселей, а не по целым пикселям рамки.
    #[test]
    fn ink_center_uses_partial_coverage_of_edge_pixels() {
        let mut image = ColorImage::filled([8, 8], Color32::TRANSPARENT);
        for y in 2..=4 {
            for x in 1..=3 {
                image.pixels[y * 8 + x] = Color32::from_white_alpha(255);
            }
            image.pixels[y * 8 + 4] = Color32::from_white_alpha(128); // правый край закрашен наполовину
        }
        let center = ink_center(&image, ([0, 0], [8, 8])).unwrap();
        assert!((center.x - (1.0 + 4.0 + 128.0 / 255.0) / 2.0).abs() < 1e-4, "x: {}", center.x);
        assert!((center.y - 3.5).abs() < 1e-4, "y: {}", center.y);
        assert!(ink_center(&ColorImage::filled([4, 4], Color32::TRANSPARENT), ([0, 0], [4, 4])).is_none(), "пустой битмап");
        assert!(ink_center(&image, ([0, 0], [9, 8])).is_none(), "прямоугольник вне картинки");
    }

    #[test]
    fn heart_is_filled_when_liked_and_outlined_when_not() {
        use egui_material_icons::IconStyle;
        assert_eq!(Icon::Heart.material_glyph().style, IconStyle::Filled);
        assert_eq!(Icon::HeartOutline.material_glyph().style, IconStyle::Outlined);
        assert_eq!(Icon::Heart.material_glyph().codepoint, Icon::HeartOutline.material_glyph().codepoint, "тот же символ, разный стиль");
    }

    /// Сжатый значок остаётся ровно вокруг своего центра на любом масштабе (иначе края «плавали» бы), а размер падает плавно.
    #[test]
    fn scaled_icon_shrinks_around_its_center_without_jumps() {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        add_to_definitions(&mut defs);
        ctx.set_fonts(defs);
        let theme = Theme::new(&GraphicsSettings { design: Design::Material3, ..GraphicsSettings::default() });
        let center = pos2(100.3, 80.7); // нарочно не на целом пикселе
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let (galley, anchor, _) = icon_layout(&theme, ui.painter(), (Icon::Close, true), 24.0, Color32::WHITE);
            let origin = center - anchor;
            let mut last_width: Option<f32> = None;
            for step in 0..=20 {
                let scale = 1.0 - 0.16 * step as f32 / 20.0;
                let mesh = scaled_mesh(&galley, (origin, center, scale), vec2(1.0, 1.0));
                let bounds = mesh.calc_bounds();
                assert!((bounds.center() - center).length() < 0.05, "масштаб {scale}: центр {:?} уехал от {center:?}", bounds.center());
                if let Some(last) = last_width {
                    assert!(bounds.width() <= last + 1e-3 && last - bounds.width() < 0.5, "размер должен убывать плавно");
                }
                last_width = Some(bounds.width());
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn both_icon_packs_render_every_shared_icon() {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        add_to_definitions(&mut defs);
        ctx.set_fonts(defs);

        for design in [Design::Material3, Design::LiquidGlass] {
            let theme = Theme::new(&GraphicsSettings { design, ..GraphicsSettings::default() });
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                for icon in Icon::ALL {
                    paint(&theme, ui.painter(), icon, pos2(64.0, 64.0), 24.0, Color32::WHITE);
                }
                if design == Design::LiquidGlass {
                    for icon in Icon::ALL {
                        let glyph = icon.fluent_glyph();
                        let galley = ui.painter().layout_no_wrap(
                            char::from_u32(glyph.codepoint).unwrap_or('?').to_string(),
                            FontId::new(24.0, FontFamily::Name(glyph.family.into())),
                            Color32::WHITE,
                        );
                        assert!(galley.size().x >= 1.0 && galley.size().y >= 1.0, "{icon:?}: Fluent glyph did not render");
                        assert!(
                            galley.mesh_bounds.width() > 0.0 && galley.mesh_bounds.height() > 0.0,
                            "{icon:?}: Fluent glyph has no visible mesh bounds"
                        );
                    }
                }
            });
            output.textures_delta.clear();
        }
    }
}
