//! Шапки экранов: «назад + заголовок» и «заголовок + поиск + кнопки».

use crate::icons::Icon;
use crate::theme::{TextRole, Theme};
use crate::ui::layout::Bleed;
use crate::ui::widgets::{IconButton, elided, glass_icon_button, icon_button, SearchSpec, paint_search_shadow, search_bar, search_bar_fixed};
use egui::{Align, Layout, Rect, Response, RichText, Sense, Ui, UiBuilder, pos2, vec2};

/// Шапка подэкрана: круглая кнопка «назад» и заголовок. Возвращает `true`, если нажали «назад».
pub(in crate::ui) fn back_header(ui: &mut Ui, theme: &Theme, title: &str) -> bool {
    ui.horizontal(|ui| {
        let clicked = glass_icon_button(ui, theme, IconButton::new(Icon::ChevronBack, 40.0, "Назад")).clicked();
        ui.heading(title);
        clicked
    })
    .inner
}

/// Кнопка «назад» без подложки: в Liquid Glass `glass_icon_button` рисует под стрелкой стеклянный круг,
/// а шапке библиотечных экранов нужна только сама стрелка на прозрачном фоне.
fn flat_back_button(ui: &mut Ui, theme: &Theme) -> Response {
    icon_button(ui, theme, IconButton::new(Icon::ChevronBack, 40.0, "Назад"))
}

/// Прозрачная шапка подэкрана: стрелка «назад» без подложки и заголовок. Возвращает `true`, если нажали «назад».
pub(in crate::ui) fn flat_back_header(ui: &mut Ui, theme: &Theme, title: &str) -> bool {
    ui.horizontal(|ui| {
        let clicked = flat_back_button(ui, theme).clicked();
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
pub(in crate::ui) const HEADER_ROW_H: f32 = 60.0;
const ROW_H: f32 = HEADER_ROW_H;
/// Ширина места под кнопку «назад», px.
const BACK_W: f32 = 48.0;
/// Зазор между заголовком и полем поиска, px.
const GAP: f32 = 16.0;

/// Что показывает шапка `title_search_row`.
#[derive(Clone, Copy)]
pub(in crate::ui) struct TitleRow<'a> {
    pub title: &'a str,
    /// Рисовать перед заголовком кнопку «назад».
    pub back: bool,
    /// Подсказка в пустом поле поиска и то, чей текст оно редактирует.
    pub search: SearchSpec<'a>,
    /// Ширина блока кнопок справа; 0 = кнопок нет.
    pub trailing_w: f32,
    /// Насколько показан заголовок: 1 = как обычно, 0 = его нет (поиск встаёт сразу за «назад»),
    /// между ними заголовок выезжает слева и проявляется, а поиск плавно уступает ему место.
    pub title_shown: f32,
}

/// Общая шапка экранов: слева заголовок (при `back` перед ним кнопка «назад»),
/// правее поиск, а справа (если `trailing_w` > 0) блок кнопок, который рисует `trailing`.
/// Всё стоит в одной строке фиксированной высоты и центрируется по ней: так «назад», заголовок,
/// поиск и кнопки лежат на одной линии. Возвращает ответ поля поиска и признак нажатия «назад».
pub(in crate::ui) fn title_search_row(
    ui: &mut Ui,
    theme: &Theme,
    row_spec: &TitleRow,
    value: &mut String,
    trailing: &mut dyn FnMut(&mut Ui),
) -> (Response, bool) {
    let TitleRow { title, back, search: search_spec, trailing_w, title_shown } = *row_spec;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let right_edge = if trailing_w > 0.0 { row.right() - trailing_w - 12.0 } else { row.right() };
    let centered = Layout::left_to_right(Align::Center);
    let mut back_clicked = false;

    let mut x = row.left();
    if back {
        back_clicked = back_button(ui, theme, row);
        x += BACK_W;
    }
    let title_w = ((right_edge - x) * 0.45).clamp(80.0, 360.0);
    let shown = title_shown.clamp(0.0, 1.0);
    if shown > 0.0 {
        let title_rect = Rect::from_min_size(pos2(x, row.top()), vec2(title_w, ROW_H));
        reveal_title(ui, theme, title_rect, title, shown);
    }
    x += (title_w + GAP) * shown;

    let search_rect = Rect::from_min_max(pos2(x.min(right_edge), row.top()), pos2(right_edge, row.bottom()));
    let search = ui.scope_builder(UiBuilder::new().max_rect(search_rect).layout(centered), |ui| search_bar(ui, theme, value, search_spec)).inner;

    if trailing_w > 0.0 {
        let r = Rect::from_min_max(pos2(row.right() - trailing_w, row.top()), row.max);
        ui.scope_builder(UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)), |ui| trailing(ui));
    }
    (search, back_clicked)
}

/// Круглая кнопка «назад» в левом краю строки `row`. Возвращает `true`, если нажали.
fn back_button(ui: &mut Ui, theme: &Theme, row: Rect) -> bool {
    let r = Rect::from_min_max(pos2(row.left(), row.top()), pos2(row.left() + BACK_W, row.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center)), |ui| {
        flat_back_button(ui, theme).clicked()
    })
    .inner
}

/// Заголовок в `title_rect`, по середине его высоты (на одной линии с «назад» и поиском). `shown` (0..1) < 1: заголовок выезжает и проявляется,
/// его обрезает по ширине, которую уже уступило соседнее поле.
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



/// «Назад» в левом краю `row` и заголовок, середина которого стоит на `title_center_x` (например, на середине обложки
/// под ним). Без фона: на той же строке справа лежит поиск (`column_search_row`). Заголовок не заезжает на стрелку
/// и не выходит за правый край строки (длинный обрезается многоточием).
/// Рисуется в дочернем `Ui` и НЕ сдвигает курсор родителя: страница ниже начинается с того же верха, поэтому её колонки
/// сами оставляют под эту строку место (`HEADER_ROW_H`). Возвращает `true`, если нажали «назад».
pub(in crate::ui) fn corner_title(ui: &mut Ui, theme: &Theme, row: Rect, title: (&str, f32)) -> bool {
    let (title, title_center_x) = title;
    // `new_child`, а не `scope_builder`: scope сдвинул бы курсор родителя на высоту строки.
    let mut child = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));
    let back = flat_back_button(&mut child, theme).clicked();

    let color = theme.palette.on_surface;
    let font = egui::TextStyle::Heading.resolve(ui.style());
    let left_bound = row.left() + BACK_W;
    let galley = elided(ui.painter(), title, font, color, (row.right() - left_bound).max(1.0));
    let half = galley.size().x * 0.5;
    // Середину держим на `title_center_x`, но не дальше границ строки.
    let center = title_center_x.clamp(left_bound + half, (row.right() - half).max(left_bound + half));
    ui.painter().galley(pos2(center - half, row.center().y - galley.size().y * 0.5), galley, color);
    back
}

/// Поле поиска на всю ширину текущей колонки (оно заполняет её от левого края до правого, за вычетом блока кнопок
/// справа, если `trailing_w` > 0). Колонка задаёт границы сама, поэтому поиск встаёт ровно над плашками треков.
pub(in crate::ui) fn column_search_row(
    ui: &mut Ui,
    theme: &Theme,
    spec: SearchSpec,
    value: &mut String,
    trailing_w: f32,
    trailing: &mut dyn FnMut(&mut Ui),
) -> Response {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let right_edge = if trailing_w > 0.0 { row.right() - trailing_w - 12.0 } else { row.right() };
    let search_rect = Rect::from_min_max(row.min, pos2(right_edge, row.bottom()));
    let layout = Layout::left_to_right(Align::Center);
    // Поиск лежит поверх уходящего под него списка: тень отделяет поле от строк.
    paint_search_shadow(ui, theme, search_rect);
    let search = ui.scope_builder(UiBuilder::new().max_rect(search_rect).layout(layout), |ui| {
        search_bar_fixed(ui, theme, value, spec, search_rect.width())
    });
    if trailing_w > 0.0 {
        let r = Rect::from_min_max(pos2(row.right() - trailing_w, row.top()), row.max);
        ui.scope_builder(UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)), |ui| trailing(ui));
    }
    search.inner
}

/// Высота шапки «назад + заголовок» (стрелка 40 px и запас), px.
pub(in crate::ui) const FLAT_HEADER_H: f32 = 44.0;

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
