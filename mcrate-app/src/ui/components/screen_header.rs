//! Шапки экранов: «назад + заголовок» и «проявляющийся заголовок + кнопки».

use crate::icons::Icon;
use super::tab_strip::{TAB_HEIGHT, Tab, tabs_total_width};
use crate::theme::{TextRole, Theme};
use crate::ui::layout::Bleed;
use crate::ui::widgets::{IconButton, glass_icon_button};
use egui::{Align, FontId, Layout, Rect, RichText, Sense, Ui, UiBuilder, pos2, vec2};

/// Шапка подэкрана: круглая кнопка «назад» и заголовок. Возвращает `true`, если нажали «назад».
pub(in crate::ui) fn back_header(ui: &mut Ui, theme: &Theme, title: &str) -> bool {
    ui.horizontal(|ui| {
        let clicked = glass_icon_button(ui, theme, IconButton::new(Icon::ChevronBack, 40.0, "Назад")).clicked();
        ui.heading(title);
        clicked
    })
    .inner
}

/// Крупный заголовок экрана (как «Моя волна» на главной).
pub(in crate::ui) fn screen_title(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.add(egui::Label::new(RichText::new(title).size(theme.text_size(TextRole::DisplaySmall)).strong()).truncate());
}

/// Высота строки шапки, px.
pub(in crate::ui) const HEADER_ROW_H: f32 = 48.0;
const ROW_H: f32 = HEADER_ROW_H;
/// Зазор между заголовком и блоком кнопок справа, px.
const TRAILING_GAP: f32 = 12.0;

/// Наименьший зазор между названием и вкладками в одной строке, px.
const TITLE_TABS_GAP: f32 = 16.0;
/// Зазор между строкой названия и вкладками, когда рядом они не помещаются, px.
const TABS_BELOW_GAP: f32 = 6.0;

/// Где стоят вкладки при строке названия `row`: в ней самой, а в узком окне, где рядом с названием `title` им не хватает
/// места, строкой ниже. Возвращает область, по середине которой встанет полоса.
pub(in crate::ui) fn header_tabs_rect(ui: &Ui, theme: &Theme, row: Rect, title: &str, tabs: &[Tab]) -> Rect {
    let font = FontId::proportional(theme.text_size(TextRole::DisplaySmall));
    let title_w = ui.painter().layout_no_wrap(title.to_owned(), font, theme.palette.on_surface).size().x;
    match inline_tabs_offset(row.width(), title_w, tabs_total_width(ui, tabs)) {
        Some(offset) => {
            let top = row.center().y - TAB_HEIGHT / 2.0;
            Rect::from_min_max(pos2(row.left() + offset, top), pos2(row.right(), top + TAB_HEIGHT))
        }
        None => Rect::from_min_size(pos2(row.left(), row.bottom() + TABS_BELOW_GAP), vec2(row.width(), TAB_HEIGHT)),
    }
}

/// Отступ области вкладок от левого края строки шириной `width`. 0: полоса по центру всей строки не задевает название;
/// больше 0: по центру она налезла бы, поэтому центрируется в остатке справа от него. `None`: не помещается.
fn inline_tabs_offset(width: f32, title_w: f32, tabs_w: f32) -> Option<f32> {
    let after_title = title_w + TITLE_TABS_GAP;
    if (width - tabs_w) / 2.0 >= after_title {
        Some(0.0)
    } else if after_title + tabs_w <= width {
        Some(after_title)
    } else {
        None
    }
}

/// Что показывает шапка `title_row`.
#[derive(Clone, Copy)]
pub(in crate::ui) struct TitleRow<'a> {
    pub title: &'a str,
    /// Ширина блока кнопок справа; 0 = кнопок нет.
    pub trailing_w: f32,
    /// Насколько показан заголовок: 1 = как обычно, 0 = его нет, между ними он выезжает слева и проявляется.
    pub title_shown: f32,
}

/// Шапка с прокручиваемым под ней содержимым: заголовок и (если `trailing_w` > 0) блок кнопок справа, который рисует
/// `trailing`. Всё стоит в одной строке фиксированной высоты и центрируется по ней.
pub(in crate::ui) fn title_row(ui: &mut Ui, theme: &Theme, spec: &TitleRow, trailing: &mut dyn FnMut(&mut Ui)) {
    let TitleRow { title, trailing_w, title_shown } = *spec;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let right_edge = if trailing_w > 0.0 { row.right() - trailing_w - TRAILING_GAP } else { row.right() };

    let shown = title_shown.clamp(0.0, 1.0);
    if shown > 0.0 {
        let title_rect = Rect::from_min_size(row.min, vec2((right_edge - row.left()).max(0.0), ROW_H));
        reveal_title(ui, theme, title_rect, title, shown);
    }

    if trailing_w > 0.0 {
        let r = Rect::from_min_max(pos2(row.right() - trailing_w, row.top()), row.max);
        ui.scope_builder(UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)), |ui| trailing(ui));
    }
}

/// Заголовок в `title_rect`, по середине его высоты (на одной линии с кнопками справа). `shown` (0..1) < 1: заголовок выезжает слева и проявляется.
fn reveal_title(ui: &mut Ui, theme: &Theme, title_rect: Rect, title: &str, shown: f32) {
    ui.scope_builder(UiBuilder::new().max_rect(title_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
        if shown < 1.0 {
            let revealed = Rect::from_min_size(title_rect.min, vec2(title_rect.width() * shown, ROW_H));
            ui.set_clip_rect(ui.clip_rect().intersect(revealed));
            ui.multiply_opacity(shown); // умножаем, чтобы не затереть fade перехода между экранами
        }
        let text = RichText::new(title).size(theme.text_size(TextRole::DisplaySmall)).strong();
        ui.add(egui::Label::new(text).truncate());
    });
}

/// Резервирует место под прозрачную шапку и возвращает его прямоугольник. Саму шапку рисуют ПОСЛЕ прокручиваемого
/// содержимого (`draw_header_in`): содержимое уходит под неё до верха панели, а не обрезается жёсткой линией под шапкой.
pub(in crate::ui) fn reserve_header(ui: &mut Ui, height: f32) -> Rect {
    let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
    ui.allocate_rect(rect, Sense::hover());
    rect
}

/// Вылет прокрутки, расширенный вверх до верха шапки `header`: область прокрутки начинается у верха панели, а её содержимое
/// (поля вылета компенсируют расширение) стоит там же, где стояло бы под шапкой. Вызывать там же, где потом вызывают
/// прокрутку: курсор `ui` должен стоять на её верху. `bleed` передают вместе с верхней стороной (не `below_header`):
/// без неё прокрутка кончалась бы на верху страницы и содержимое обрезалось бы, не доходя до края панели.
pub(in crate::ui) fn bleed_under_header(ui: &Ui, bleed: Bleed, header: Rect) -> Bleed {
    Bleed { top: bleed.top + (ui.cursor().top() - header.top()).max(0.0), ..bleed }
}

/// Рисует шапку в зарезервированном `rect` дочерним `Ui` (поверх прокрутки; курсор родителя не двигается).
pub(in crate::ui) fn draw_header_in<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
    add(&mut child)
}
