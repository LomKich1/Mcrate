//! Обе темы используют Quicksand из Android-клиента. Для кириллицы подставляем Roboto.
//! Пользовательский файл имеет приоритет, но не вытесняет запасные шрифты и иконки.
//!
//! Сглаживание (antialiasing / hinting) для обеих тем:
//! - tessellation feathering включается в `Theme::apply`;
//! - здесь на каждый FontData ставим FontTweak с subpixel_binning;
//! - hinting выключен в обоих дизайнах: контуры букв не подгоняются под пиксели, поэтому форма не
//!   меняется с размером.
//!
//! Возвращаем именно набор `FontDefinitions`, а не ставим его в контекст: тот же набор нужно
//! отдать «закадровому» контексту стекла (egui_glass::LiveBackdrop), иначе текст и иконки
//! в преломлении нарисуются другими шрифтами.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{FontData, FontFamily, FontTweak, Id};
use serde::{Deserialize, Serialize};
use skrifa::prelude::{FontRef, LocationRef, MetadataProvider, Size};
use skrifa::raw::TableProvider;

use crate::settings::GraphicsSettings;
use crate::ui::settings::controls::{Row, Trailing, group_label, hint_text, settings_group};

/// Общие с Typography.kt файлы Quicksand 3.006. Для встраивания в exe не нужен Android SDK.
const QUICKSAND_REGULAR: &[u8] = include_bytes!("../../android/app/src/main/res/font/quicksand_regular.ttf");
/// Android выбирает Bold и для веса 600, поскольку отдельного Semibold в семействе нет.
const QUICKSAND_BOLD: &[u8] = include_bytes!("../../android/app/src/main/res/font/quicksand_bold.ttf");
/// Запасные начертания для символов, которых нет в Quicksand.
const ROBOTO_REGULAR: &[u8] = include_bytes!("../assets/fonts/Roboto-Regular.ttf");
/// Подписи и выделенные элементы навигации.
const ROBOTO_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Roboto-Medium.ttf");
/// Заголовки и текст песни.
const ROBOTO_BOLD: &[u8] = include_bytes!("../assets/fonts/Roboto-Bold.ttf");

/// Имя семейства для выделенного текста (выбранный пункт панели).
const SEMIBOLD_FAMILY: &str = "semibold";

/// Ограничиваем и размер файла, и фактическое чтение на случай смены файла после проверки.
const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;
/// Диалог и повторная загрузка принимают одинаковые форматы.
const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "ttc"];
/// Насыщенность выделенного текста и заголовков в переменном шрифте.
const SEMIBOLD_WEIGHT: f32 = 600.0;
/// Насыщенность текста песни в NowPlaying и крупных заголовков.
const BOLD_WEIGHT: f32 = 700.0;

/// В настройки попадает только путь. Копии темы разделяют байты уже проверенного файла.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct CustomFont {
    path: PathBuf,
    #[serde(skip)]
    data: Option<Arc<FontData>>,
}

impl CustomFont {
    /// При повторном запуске файл может пропасть: сохраняем возможность заменить или сбросить его.
    pub(crate) fn load(&mut self) {
        self.data = read_font(&self.path).map(Arc::new);
    }
}

fn read_font(path: &Path) -> Option<FontData> {
    let ext = path.extension()?.to_str()?;
    if !FONT_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)) || path.to_str().is_none() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FONT_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_FONT_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_FONT_BYTES && valid_font(&bytes)).then(|| font_from_owned(bytes))
}

/// Одной сигнатуры недостаточно: egui разбирает шрифт только при первом выводе текста.
/// Проверяем таблицы и метрики тем же парсером, включая первое начертание коллекции TTC.
fn valid_font(bytes: &[u8]) -> bool {
    let Ok(font) = FontRef::from_index(bytes, 0) else { return false };
    if font.table_directory().table_records().iter().any(|t| u64::from(t.offset()) + u64::from(t.length()) > bytes.len() as u64) {
        return false;
    }
    let metrics = font.metrics(Size::unscaled(), LocationRef::default());
    (16..=16384).contains(&metrics.units_per_em)
        && metrics.glyph_count > 0
        && metrics.ascent > metrics.descent
        && font.hmtx().is_ok()
        && font.charmap().has_map()
        && font.outline_glyphs().format().is_some()
}

fn selection_id() -> Id {
    Id::unique("custom_font_selection")
}

/// Смена проходит через настройки приложения, чтобы не менять шрифты посреди отрисовки.
pub(crate) fn apply_selection(ctx: &egui::Context, settings: &mut GraphicsSettings) {
    if let Some(selection) = ctx.data_mut(|d| d.remove_temp::<Option<CustomFont>>(selection_id())) {
        settings.custom_font = selection;
        ctx.request_repaint();
    }
}

fn select_font(ctx: &egui::Context, path: Option<PathBuf>) {
    let mut selection = path.map(|path| CustomFont { path, data: None });
    if let Some(font) = &mut selection {
        font.load();
        if font.data.is_none() {
            ctx.data_mut(|d| d.insert_temp(selection_id(), true));
            return;
        }
    }
    ctx.data_mut(|d| {
        d.remove::<bool>(selection_id());
        d.insert_temp(selection_id(), selection);
    });
}

/// Общий для обоих дизайнов блок настроек. Отмена диалога не меняет текущий выбор.
pub(crate) fn font_settings(ui: &mut egui::Ui, theme: &crate::theme::Theme) {
    let current = theme.settings.custom_font.as_ref();
    let name = current.and_then(|font| font.path.file_name()?.to_str()).unwrap_or("Quicksand");
    group_label(ui, theme, "Шрифт");
    let mut rows = vec![Row::plain("Выбрать файл шрифта", Trailing::Chevron).with_subtitle(name)];
    if current.is_some() {
        rows.push(Row::plain("Сбросить шрифт", Trailing::Action));
    }
    match settings_group(ui, theme, "custom_font", rows) {
        Some(0) => {
            if let Some(path) = rfd::FileDialog::new().add_filter("Шрифты", FONT_EXTENSIONS).pick_file() {
                select_font(ui.ctx(), Some(path));
            }
        }
        Some(1) => select_font(ui.ctx(), None),
        _ => {}
    }
    if ui.ctx().data(|d| d.get_temp::<bool>(selection_id())).unwrap_or(false) {
        hint_text(ui, theme, "Не удалось открыть шрифт. Выберите исправный файл TTF, OTF или TTC до 32 МБ.");
    } else if current.is_some_and(|font| font.data.is_none()) {
        hint_text(ui, theme, "Сохранённый шрифт недоступен. Используется шрифт темы.");
    }
}

/// Tweak с subpixel binning и без hinting — сглаживание для обоих дизайнов.
fn smooth_tweak() -> FontTweak {
    FontTweak {
        scale: 1.0,
        // Небольшой сдвиг вверх часто лучше смотрится с AA.
        y_offset_factor: -0.05,
        y_offset: 0.0,
        hinting: Some(false),
        hinting_target: Default::default(),
        subpixel_binning: Some(true),
        ..Default::default()
    }
}

fn font_from_static(bytes: &'static [u8]) -> FontData {
    FontData::from_static(bytes).tweak(smooth_tweak())
}

fn font_from_owned(bytes: Vec<u8>) -> FontData {
    FontData::from_owned(bytes).tweak(smooth_tweak())
}

/// Семейство для выделенного текста в обеих темах.
pub(crate) fn semibold() -> egui::FontFamily {
    egui::FontFamily::Name(SEMIBOLD_FAMILY.into())
}

/// Общий шрифт текста песни и заголовков: `RichText::strong()` меняет только цвет.
pub(crate) fn bold() -> egui::FontFamily {
    egui::FontFamily::Name("bold".into())
}

/// В конце каждой цепочки оставляем встроенные шрифты egui для редких символов и эмодзи.
fn add_family(fonts: &mut egui::FontDefinitions, family: FontFamily, faces: &[(&str, &'static [u8])]) {
    let mut list = Vec::new();
    for &(name, bytes) in faces {
        if !fonts.font_data.contains_key(name) {
            if !valid_font(bytes) {
                eprintln!("Повреждён шрифт {name}, используется запасной");
                continue;
            }
            fonts.font_data.insert(name.into(), Arc::new(font_from_static(bytes)));
        }
        list.push(name.to_owned());
    }
    list.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
    fonts.families.insert(family, list);
}

/// Сначала ищем нужное начертание, затем обычное. Смена дизайна не меняет метрики текста.
pub(crate) fn definitions(custom: Option<&CustomFont>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    add_family(&mut fonts, FontFamily::Proportional, &[("quicksand", QUICKSAND_REGULAR), ("roboto", ROBOTO_REGULAR)]);
    add_family(&mut fonts, semibold(), &[("quicksand-bold", QUICKSAND_BOLD), ("roboto-medium", ROBOTO_MEDIUM)]);
    add_family(&mut fonts, bold(), &[("quicksand-bold", QUICKSAND_BOLD), ("roboto-bold", ROBOTO_BOLD)]);
    if let Some(data) = custom.and_then(|font| font.data.as_ref()) {
        add_custom(&mut fonts, data);
    }
    fonts
}

/// Если у файла нет жирного начертания, сохраняем контраст заголовков за счёт Quicksand и Roboto.
/// Отсутствующие в нём символы сначала ищем в пользовательском шрифте, потом в шрифтах темы.
fn add_custom(fonts: &mut egui::FontDefinitions, data: &Arc<FontData>) {
    let Ok(font) = FontRef::from_index(data.bytes(), 0) else { return };
    let axis = font.axes().get_by_tag(skrifa::Tag::new(b"wght"));
    fonts.font_data.insert("custom".into(), data.clone());
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "custom".into());
    for (family, name, weight) in [(semibold(), "custom-semibold", SEMIBOLD_WEIGHT), (bold(), "custom-bold", BOLD_WEIGHT)] {
        let list = fonts.families.entry(family).or_default();
        if let Some(axis) = axis.as_ref().filter(|a| a.min_value() <= weight && weight <= a.max_value()) {
            let mut face = data.as_ref().clone();
            face.tweak.coords.push(axis.tag(), weight);
            fonts.font_data.insert(name.into(), Arc::new(face));
            list.insert(0, name.into());
        } else {
            let index = if font.attributes().weight.value() < weight {
                list.iter().take_while(|name| matches!(name.as_str(), "quicksand-bold" | "roboto-medium" | "roboto-bold")).count()
            } else {
                0
            };
            list.insert(index, "custom".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Design;

    const OPENSANS_REGULAR: &[u8] = include_bytes!("../assets/fonts/OpenSans-Regular.ttf");

    const FAKE_TTF: &[u8] = &[0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0];
    const NEWLINES: &[u8] = &[0x0A; 64];

    #[test]
    fn android_faces_and_cyrillic_fallback_cover_each_weight() {
        let defs = definitions(None);
        for (family, latin, russian) in [
            (FontFamily::Proportional, QUICKSAND_REGULAR, ROBOTO_REGULAR),
            (semibold(), QUICKSAND_BOLD, ROBOTO_MEDIUM),
            (bold(), QUICKSAND_BOLD, ROBOTO_BOLD),
        ] {
            let faces = &defs.families[&family];
            for (text, expected) in [("Mcrate 123", latin), ("МузыкаЁёЯя", russian)] {
                for ch in text.chars() {
                    let selected = faces
                        .iter()
                        .map(|name| defs.font_data[name].bytes())
                        .find(|bytes| FontRef::from_index(bytes, 0).unwrap().charmap().map(ch).is_some());
                    assert!(selected == Some(expected), "{family:?}: {ch}");
                }
            }
        }
    }

    #[test]
    fn corrupt_faces_keep_builtin_fonts() {
        let mut defs = egui::FontDefinitions::default();
        let base = defs.families[&FontFamily::Proportional].clone();
        add_family(&mut defs, semibold(), &[("bad", FAKE_TTF), ("empty", NEWLINES)]);
        assert_eq!(defs.families[&semibold()], base);
        assert!(!defs.font_data.contains_key("bad"));
    }

    #[test]
    fn font_signature_is_recognised_only_with_valid_tables() {
        assert!(valid_font(OPENSANS_REGULAR));
        assert!(valid_font(ROBOTO_BOLD));
        for bytes in [FAKE_TTF, b"OTTO....", b"ttcf....", &[], b"<htm", &ROBOTO_REGULAR[..ROBOTO_REGULAR.len() / 2]] {
            assert!(!valid_font(bytes));
        }
    }

    #[test]
    fn oversized_font_is_rejected_even_when_its_tables_are_valid() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("mcrate-large-font-{}.ttf", std::process::id()));
        let mut file = std::fs::File::create_new(&path).unwrap();
        file.write_all(ROBOTO_REGULAR).unwrap();
        file.set_len(MAX_FONT_BYTES + 1).unwrap();
        drop(file);
        let loaded = read_font(&path);
        std::fs::remove_file(path).unwrap();
        assert!(loaded.is_none());
    }

    #[test]
    fn invalid_selection_keeps_previous_font_and_reset_restores_theme() {
        let ctx = egui::Context::default();
        let mut settings = GraphicsSettings::default();
        let path = PathBuf::from("assets/fonts/OpenSans-Regular.ttf");
        select_font(&ctx, Some(path.clone()));
        apply_selection(&ctx, &mut settings);
        let previous = settings.custom_font.clone().unwrap();
        assert_eq!(previous.data.as_ref().unwrap().bytes(), OPENSANS_REGULAR);
        select_font(&ctx, Some(path.with_file_name("missing.ttf")));
        apply_selection(&ctx, &mut settings);
        assert_eq!(settings.custom_font.as_ref(), Some(&previous));
        assert_eq!(ctx.data(|d| d.get_temp::<bool>(selection_id())), Some(true));
        select_font(&ctx, None);
        apply_selection(&ctx, &mut settings);
        assert!(settings.custom_font.is_none());
        assert_eq!(ctx.data(|d| d.get_temp::<bool>(selection_id())), None);
    }

    #[test]
    fn custom_font_preserves_theme_fallbacks_and_now_playing_weight() {
        let mut custom = CustomFont { path: "assets/fonts/OpenSans-Regular.ttf".into(), data: None };
        custom.load();
        for design in [Design::Material3, Design::LiquidGlass] {
            let base = definitions(None);
            let mut defs = definitions(Some(&custom));
            let body = &defs.families[&FontFamily::Proportional];
            assert_eq!(body[0], "custom");
            assert_eq!(body[1..], base.families[&FontFamily::Proportional]);
            assert_eq!(defs.families[&bold()][..3], ["quicksand-bold", "roboto-bold", "custom"]);
            assert_eq!(defs.families[&FontFamily::Monospace], base.families[&FontFamily::Monospace]);
            crate::icons::add_to_definitions(&mut defs);
            let ctx = egui::Context::default();
            ctx.set_fonts(defs);
            let theme = crate::theme::Theme::new(&GraphicsSettings { design, custom_font: Some(custom.clone()), ..Default::default() });
            theme.apply(&ctx);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(ui.style().text_styles[&egui::TextStyle::Heading].family, bold());
                ui.heading("Заголовок");
                font_settings(ui, &theme);
            });
            output.textures_delta.clear();
        }
    }

    #[derive(Default)]
    struct TestStorage(Option<String>);

    impl eframe::Storage for TestStorage {
        fn get_string(&self, _: &str) -> Option<String> {
            self.0.clone()
        }
        fn set_string(&mut self, _: &str, value: String) {
            self.0 = Some(value);
        }
        fn remove_string(&mut self, _: &str) {
            self.0 = None;
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn settings_store_only_path_and_missing_file_uses_defaults() {
        let mut store = TestStorage::default();
        let path = PathBuf::from("assets/fonts/Roboto-Bold.ttf");
        let mut font = CustomFont { path: path.clone(), data: None };
        font.load();
        let defs = definitions(Some(&font));
        assert_eq!(defs.families[&bold()][0], "custom");
        let settings = GraphicsSettings { custom_font: Some(font), ..Default::default() };
        eframe::set_value(&mut store, crate::settings::STORAGE_KEY, &settings);
        let saved: GraphicsSettings = eframe::get_value(&store, crate::settings::STORAGE_KEY).unwrap();
        let mut restored = saved.custom_font.unwrap();
        assert_eq!(restored.path, path);
        assert!(restored.data.is_none());
        restored.load();
        assert_eq!(restored.data.as_ref().unwrap().bytes(), ROBOTO_BOLD);
        restored.path.set_file_name("missing.ttf");
        restored.load();
        assert_eq!(definitions(Some(&restored)), definitions(None));
    }
}
