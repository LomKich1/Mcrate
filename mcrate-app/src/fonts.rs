//! Шрифты. В Windows подключаем системный Segoe UI (родной шрифт Windows 11, есть кириллица).
//! В exe шрифт не вшиваем (лицензия Microsoft), читаем из папки Windows при запуске.
//! Если файла нет (Linux/macOS), остаются встроенные шрифты egui.
//!
//! Возвращаем именно набор `FontDefinitions`, а не ставим его в контекст: тот же набор нужно
//! отдать «закадровому» контексту стекла (egui_glass::LiveBackdrop), иначе текст и иконки
//! в преломлении нарисуются другими шрифтами.

use std::sync::Arc;

/// Имя семейства для выделенного текста (выбранный пункт панели).
const SEMIBOLD_FAMILY: &str = "semibold";

/// Семейство полужирного шрифта. Определено всегда (см. `definitions`), поэтому использовать его безопасно и без Segoe UI.
pub fn semibold() -> egui::FontFamily {
    egui::FontFamily::Name(SEMIBOLD_FAMILY.into())
}

pub fn definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    for path in [r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\SegoeUI.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("segoe-ui".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            // insert(0, ..) = ставим первым в списке «Proportional», остальные остаются запасными
            if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                list.insert(0, "segoe-ui".to_owned());
            }
            break;
        }
    }
    add_semibold(&mut fonts);
    fonts
}

/// Полужирное семейство: Segoe UI Semibold (или Bold) из папки Windows, а запасными стоят шрифты обычного текста.
/// Семейство регистрируется даже без файла: egui падает, если запрошено семейство, которого нет в наборе.
fn add_semibold(fonts: &mut egui::FontDefinitions) {
    let mut list = Vec::new();
    for path in [r"C:\Windows\Fonts\seguisb.ttf", r"C:\Windows\Fonts\segoeuib.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("segoe-ui-semibold".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            list.push("segoe-ui-semibold".to_owned());
            break;
        }
    }
    if let Some(base) = fonts.families.get(&egui::FontFamily::Proportional) {
        list.extend(base.iter().cloned());
    }
    fonts.families.insert(semibold(), list);
}
