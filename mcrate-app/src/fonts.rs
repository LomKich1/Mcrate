//! Шрифты. Шрифт зависит от дизайна:
//! - Material 3: Open Sans (как в Telegram Desktop / MawGram, есть кириллица). Он вшит в exe
//!   (`assets/fonts`, лицензия Apache 2.0), поэтому выглядит одинаково на любой ОС;
//! - Liquid Glass: системный Segoe UI (родной шрифт Windows 11, есть кириллица). Его в exe
//!   не вшиваем (лицензия Microsoft), читаем из папки Windows при запуске.
//!   Если файла нет (Linux/macOS), остаются встроенные шрифты egui.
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

use std::sync::Arc;

use egui::{FontData, FontTweak};

use crate::settings::Design;

/// Open Sans Regular: основной текст Material 3 (веса Regular, 400).
const OPENSANS_REGULAR: &[u8] = include_bytes!("../assets/fonts/OpenSans-Regular.ttf");
/// Open Sans Medium: выделенный текст Material 3 (вес 500 используют роли Label и Title).
const OPENSANS_MEDIUM: &[u8] = include_bytes!("../assets/fonts/OpenSans-Medium.ttf");

/// Roboto (шрифт шкалы M3): те же начертания, для сравнения с Open Sans.
const ROBOTO_REGULAR: &[u8] = include_bytes!("../assets/fonts/Roboto-Regular.ttf");
const ROBOTO_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Roboto-Medium.ttf");
/// Roboto Bold (700): крупный текст песни.
const ROBOTO_BOLD: &[u8] = include_bytes!("../assets/fonts/Roboto-Bold.ttf");
/// Шрифт Material 3: `true` Roboto, `false` Open Sans.
const M3_USE_ROBOTO: bool = true;

/// Имя семейства для выделенного текста (выбранный пункт панели).
const SEMIBOLD_FAMILY: &str = "semibold";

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

/// Семейство полужирного шрифта. Определено всегда (см. `definitions`), поэтому использовать его безопасно и без Segoe UI.
pub fn semibold() -> egui::FontFamily {
    egui::FontFamily::Name(SEMIBOLD_FAMILY.into())
}

/// Семейство жирного шрифта для текста песни. Определено всегда, как и полужирное.
pub fn bold() -> egui::FontFamily {
    egui::FontFamily::Name("bold".into())
}

/// Roboto Bold в обоих дизайнах; обычные шрифты запасными для отсутствующих в нём знаков.
fn add_bold(fonts: &mut egui::FontDefinitions) {
    let mut list = vec!["roboto-bold".to_owned()];
    fonts.font_data.insert("roboto-bold".to_owned(), Arc::new(font_from_static(ROBOTO_BOLD)));
    if let Some(base) = fonts.families.get(&egui::FontFamily::Proportional) {
        list.extend(base.iter().cloned());
    }
    fonts.families.insert(bold(), list);
}

/// Набор шрифтов для выбранного дизайна. Вызывается при старте и при смене дизайна.
pub fn definitions(design: Design) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    match design {
        Design::Material3 => add_opensans(&mut fonts),
        Design::LiquidGlass => add_segoe(&mut fonts),
    }
    add_bold(&mut fonts);
    fonts
}

/// Open Sans первым в «Proportional» (встроенные шрифты egui остаются запасными для символов,
/// которых нет в Open Sans), Open Sans Medium: в полужирном семействе.
fn add_opensans(fonts: &mut egui::FontDefinitions) {
    // Ключи «opensans» в `add_opensans_from` это имена мест под основной шрифт M3, какой бы файл в них ни лежал.
    let (regular, medium) = if M3_USE_ROBOTO { (ROBOTO_REGULAR, ROBOTO_MEDIUM) } else { (OPENSANS_REGULAR, OPENSANS_MEDIUM) };
    add_opensans_from(fonts, regular, medium);
}

/// `add_opensans` для заданных файлов шрифта. Повреждённый файл (не TTF/OTF) пропускается: egui при первом же тексте
/// с таким шрифтом аварийно завершает программу, а без Medium полужирный текст просто рисуется обычным начертанием.
fn add_opensans_from(fonts: &mut egui::FontDefinitions, regular: &'static [u8], medium_bytes: &'static [u8]) {
    if is_font_file(regular) {
        fonts.font_data.insert("opensans".to_owned(), Arc::new(font_from_static(regular)));
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            list.insert(0, "opensans".to_owned());
        }
    } else {
        eprintln!("Шрифт Open Sans Regular повреждён (assets/fonts/OpenSans-Regular.ttf), используется встроенный шрифт egui");
    }
    let mut medium = Vec::new();
    if is_font_file(medium_bytes) {
        fonts.font_data.insert("opensans-medium".to_owned(), Arc::new(font_from_static(medium_bytes)));
        medium.push("opensans-medium".to_owned());
    } else {
        eprintln!("Шрифт Open Sans Medium повреждён (assets/fonts/OpenSans-Medium.ttf), полужирный текст рисуется обычным начертанием");
    }
    if let Some(base) = fonts.families.get(&egui::FontFamily::Proportional) {
        medium.extend(base.iter().cloned());
    }
    fonts.families.insert(semibold(), medium);
}

/// Похож ли набор байтов на файл шрифта: у TrueType, OpenType (CFF) и коллекций первые четыре байта задают тип.
fn is_font_file(bytes: &[u8]) -> bool {
    matches!(bytes.get(..4), Some([0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"ttcf"))
}

fn add_segoe(fonts: &mut egui::FontDefinitions) {
    for path in [r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\SegoeUI.ttf"] {
        if let Some(bytes) = std::fs::read(path).ok().filter(|bytes| is_font_file(bytes)) {
            fonts.font_data.insert("segoe-ui".to_owned(), Arc::new(font_from_owned(bytes)));
            // insert(0, ..) = ставим первым в списке «Proportional», остальные остаются запасными
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                list.insert(0, "segoe-ui".to_owned());
            }
            break;
        }
    }
    add_semibold(fonts);
}

/// Полужирное семейство: Segoe UI Semibold (или Bold) из папки Windows, а запасными стоят шрифты обычного текста.
/// Семейство регистрируется даже без файла: egui падает, если запрошено семейство, которого нет в наборе.
fn add_semibold(fonts: &mut egui::FontDefinitions) {
    let mut list = Vec::new();
    for path in [r"C:\Windows\Fonts\seguisb.ttf", r"C:\Windows\Fonts\segoeuib.ttf"] {
        if let Some(bytes) = std::fs::read(path).ok().filter(|bytes| is_font_file(bytes)) {
            fonts.font_data.insert("segoe-ui-semibold".to_owned(), Arc::new(font_from_owned(bytes)));
            list.push("segoe-ui-semibold".to_owned());
            break;
        }
    }
    if let Some(base) = fonts.families.get(&egui::FontFamily::Proportional) {
        list.extend(base.iter().cloned());
    }
    fonts.families.insert(semibold(), list);
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE_TTF: &[u8] = &[0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0];
    const NEWLINES: &[u8] = &[0x0A; 64];

    /// В Material 3 первым стоит Open Sans, а полужирное семейство определено (иначе egui падает).
    #[test]
    fn material3_uses_opensans_first() {
        let mut defs = egui::FontDefinitions::default();
        add_opensans_from(&mut defs, FAKE_TTF, FAKE_TTF);
        assert_eq!(defs.families[&egui::FontFamily::Proportional][0], "opensans");
        assert_eq!(defs.families[&semibold()][0], "opensans-medium");
    }

    /// Повреждённый Medium не роняет программу: полужирное семейство остаётся, но без этого файла.
    #[test]
    fn corrupt_medium_is_skipped_and_semibold_falls_back_to_regular() {
        let mut defs = egui::FontDefinitions::default();
        add_opensans_from(&mut defs, FAKE_TTF, NEWLINES);
        assert!(!defs.font_data.contains_key("opensans-medium"));
        assert_eq!(defs.families[&semibold()][0], "opensans");
    }

    /// Оба файла повреждены: остаются встроенные шрифты egui, семейства определены.
    #[test]
    fn corrupt_regular_keeps_builtin_fonts() {
        let mut defs = egui::FontDefinitions::default();
        add_opensans_from(&mut defs, NEWLINES, NEWLINES);
        assert!(!defs.font_data.contains_key("opensans"));
        assert!(!defs.families[&semibold()].is_empty());
    }

    #[test]
    fn font_signature_is_recognised() {
        assert!(is_font_file(FAKE_TTF) && is_font_file(b"OTTO....") && is_font_file(b"ttcf...."));
        assert!(!is_font_file(NEWLINES) && !is_font_file(&[]) && !is_font_file(b"<htm"));
        // Вшитый Regular обязан быть настоящим шрифтом: иначе Material 3 останется без Open Sans.
        assert!(is_font_file(OPENSANS_REGULAR));
    }

    /// Liquid Glass не получает Open Sans, но полужирное семейство есть и там.
    #[test]
    fn glass_has_no_opensans_but_has_semibold() {
        let defs = definitions(Design::LiquidGlass);
        assert!(!defs.font_data.contains_key("opensans"));
        assert!(defs.families.contains_key(&semibold()));
    }
}
