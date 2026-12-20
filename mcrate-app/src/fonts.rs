//! Шрифты. Шрифт зависит от дизайна:
//! - Material 3: Open Sans (как в Telegram Desktop / MawGram, есть кириллица). Он вшит в exe
//!   (`assets/fonts`, лицензия Apache 2.0), поэтому выглядит одинаково на любой ОС;
//! - Liquid Glass: системный Segoe UI (родной шрифт Windows 11, есть кириллица). Его в exe
//!   не вшиваем (лицензия Microsoft), читаем из папки Windows при запуске.
//!   Если файла нет (Linux/macOS), остаются встроенные шрифты egui.
//!
//! Сглаживание (antialiasing / hinting) для обеих тем:
//! - tessellation feathering включается в `Theme::apply`;
//! - здесь на каждый FontData ставим FontTweak с hinting + subpixel_binning,
//!   чтобы глифы Open Sans и Segoe UI выглядели мягко и ровно на любом DPI.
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

/// Имя семейства для выделенного текста (выбранный пункт панели).
const SEMIBOLD_FAMILY: &str = "semibold";

/// Tweak со включённым hinting и subpixel binning — сглаживание для обеих тем.
fn smooth_tweak() -> FontTweak {
    FontTweak {
        scale: 1.0,
        // Небольшой сдвиг вверх часто лучше смотрится с AA.
        y_offset_factor: -0.05,
        y_offset: 0.0,
        // Явно включаем хинтинг и субпиксельное биннинг (сглаживание).
        hinting: Some(true),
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

/// Набор шрифтов для выбранного дизайна. Вызывается при старте и при смене дизайна.
pub fn definitions(design: Design) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    match design {
        Design::Material3 => add_opensans(&mut fonts),
        Design::LiquidGlass => add_segoe(&mut fonts),
    }
    fonts
}

/// Open Sans первым в «Proportional» (встроенные шрифты egui остаются запасными для символов,
/// которых нет в Open Sans), Open Sans Medium: в полужирном семействе.
fn add_opensans(fonts: &mut egui::FontDefinitions) {
    fonts.font_data.insert("opensans".to_owned(), Arc::new(font_from_static(OPENSANS_REGULAR)));
    fonts.font_data.insert("opensans-medium".to_owned(), Arc::new(font_from_static(OPENSANS_MEDIUM)));
    if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        list.insert(0, "opensans".to_owned());
    }
    let mut medium = vec!["opensans-medium".to_owned()];
    if let Some(base) = fonts.families.get(&egui::FontFamily::Proportional) {
        medium.extend(base.iter().cloned());
    }
    fonts.families.insert(semibold(), medium);
}

fn add_segoe(fonts: &mut egui::FontDefinitions) {
    for path in [r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\SegoeUI.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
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
        if let Ok(bytes) = std::fs::read(path) {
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

    /// В Material 3 первым стоит Open Sans, а полужирное семейство определено (иначе egui падает).
    #[test]
    fn material3_uses_opensans_first() {
        let defs = definitions(Design::Material3);
        assert_eq!(defs.families[&egui::FontFamily::Proportional][0], "opensans");
        assert_eq!(defs.families[&semibold()][0], "opensans-medium");
    }

    /// Liquid Glass не получает Open Sans, но полужирное семейство есть и там.
    #[test]
    fn glass_has_no_opensans_but_has_semibold() {
        let defs = definitions(Design::LiquidGlass);
        assert!(!defs.font_data.contains_key("opensans"));
        assert!(defs.families.contains_key(&semibold()));
    }
}
