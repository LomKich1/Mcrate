//! Поисковая строка, общая для всех экранов.

use super::press::press_button;
use crate::icons::{self, Icon};
use crate::theme::{ShapeRole, Theme, with_alpha};
use crate::ui::layout::Breakpoint;
use crate::ui::ripple;
use egui::{Align, Align2, CursorIcon, FontId, Frame, Layout, Margin, Rect, Response, Sense, Stroke, StrokeKind, TextStyle, Ui, UiBuilder, pos2, vec2};

/// Опорная строка для оси текста: две строчные буквы без выносных элементов (латиница: есть в любом шрифте, а высота
/// строчных у кириллицы та же).
const LIFT_REFERENCE: &str = "xo";

/// На сколько px поднять поле ввода, чтобы середина строчных букв стояла на одной оси с лупой.
/// Шрифт сажает буквы ниже середины строки, а на сколько, зависит от шрифта (Segoe UI в Windows, встроенный egui в других ОС),
/// поэтому считаем по самому шрифту, а не берём число с потолка. Меряем по опорной строке, а не по подсказке: у подсказки
/// с выносными элементами («play», «Поиск») середина рисунка уходила то выше, то ниже, и ось гуляла между языками и экранами.
/// (`margin` здесь не работает: при `Frame::NONE` он игнорируется.)
pub(super) fn text_lift(ui: &Ui) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(LIFT_REFERENCE.to_owned(), FontId::new(font.size, font.family), egui::Color32::WHITE);
    (galley.mesh_bounds.center().y - galley.rect.center().y).max(0.0)
}

/// Вся область поля отзывается на нажатие: редактор занимает только часть (без лупы и отступов), а кликнуть
/// хочется куда угодно внутри. Область регистрируется ДО редактора и крестика: они лежат выше и забирают свои нажатия себе.
/// Фокус при нажатии запрашивает `press_focus` ПОСЛЕ редактора: сам редактор, не найдя курсор над собой, отдаёт фокус,
/// и запрос, сделанный раньше, он бы тут же отменил (поле снимало выделение при клике по лупе и отступам).
pub(super) fn press_area(ui: &Ui, rect: Rect, edit_id: egui::Id) -> Response {
    ui.interact(rect, edit_id.with("area"), Sense::click()).on_hover_cursor(CursorIcon::Text)
}

/// Вторая половина `press_area`: вызывается после того, как редактор уже добавлен в этом кадре.
pub(super) fn press_focus(ui: &Ui, area: &Response, edit_id: egui::Id) {
    // И при нажатии, и при отпускании: в зависимости от настройки egui редактор отдаёт фокус на одном из двух.
    if area.clicked() || (area.hovered() && ui.input(|i| i.pointer.primary_pressed())) {
        ui.memory_mut(|m| m.request_focus(edit_id));
        ui.request_repaint();
    }
}

/// Высота поля поиска Material 3, px.
const M3_SEARCH_HEIGHT: f32 = 56.0;
/// Размытие тени вокруг поиска, px.
const SEARCH_SHADOW_BLUR: u8 = 22;
/// Сдвиг тени вниз, px: свет падает сверху, поэтому снизу тень гуще.
const SEARCH_SHADOW_DROP: i8 = 4;

/// Мягкая тень вокруг поиска Material 3. В Liquid Glass тени нет: поле прозрачное, и сквозь него виден уходящий под него список.
pub(crate) fn paint_search_shadow(ui: &Ui, theme: &Theme, slot: Rect) {
    if theme.glass_active() {
        return;
    }
    let rect = Rect::from_center_size(slot.center(), vec2(slot.width(), M3_SEARCH_HEIGHT));
    let alpha = if theme.palette.dark { 120 } else { 56 };
    let shadow = egui::Shadow { offset: [0, SEARCH_SHADOW_DROP], blur: SEARCH_SHADOW_BLUR, spread: 0, color: egui::Color32::from_black_alpha(alpha) };
    ui.painter().add(shadow.as_shape(rect, egui::CornerRadius::from(theme.shape_radius(ShapeRole::Full))));
}

/// Максимальная ширина поиска Material 3 в зависимости от размера окна.
const M3_SEARCH_MAX_WIDTH: f32 = 760.0;

/// Какое поле ввода держит текст поиска. Стеклянное поле рисуется не на странице, а поверх неё (см. `search_glass`),
/// поэтому страница не может отдать ему `&mut String`: оно находит свой текст в `McrateApp` по этому признаку.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SearchField {
    /// Поиск главной (`McrateApp::home_query`).
    Home,
    /// Поиск в коллекциях треков (`McrateApp::search`).
    Collection,
}

/// Подсказка в пустом поле и то, чей текст оно редактирует.
#[derive(Clone, Copy)]
pub(crate) struct SearchSpec<'a> {
    pub hint: &'a str,
    pub field: SearchField,
}

impl<'a> SearchSpec<'a> {
    pub(crate) const fn new(hint: &'a str, field: SearchField) -> Self {
        Self { hint, field }
    }
}

/// Высота стеклянного поля поиска, px.
const GLASS_SEARCH_HEIGHT: f32 = 52.0;

/// Поисковая строка с заголовком в одной шапке (узкое окно): на всю свободную ширину. Геометрия общая, экран задаёт
/// подсказку и обработку Enter. В Liquid Glass это стекло без фона поверх страницы (см. `search_glass`).
pub(crate) fn search_bar(ui: &mut Ui, theme: &Theme, value: &mut String, spec: SearchSpec) -> Response {
    let max_width = match Breakpoint::from_width(ui.ctx().viewport_rect().width()) {
        Breakpoint::Compact => 560.0,
        Breakpoint::Medium => M3_SEARCH_MAX_WIDTH,
        Breakpoint::Expanded => 1120.0,
    };
    if theme.glass_active() {
        let width = ui.available_width();
        search_bar_glass(ui, spec, width)
    } else {
        search_bar_m3(ui, theme, value, spec.hint, (max_width, false))
    }
}

/// Поле поиска ровно заданной ширины, прижатое к левому краю свободного места (а не растянутое до правого).
/// Так шапки ставят его в одну колонку со списком треков под ним.
pub(crate) fn search_bar_fixed(ui: &mut Ui, theme: &Theme, value: &mut String, spec: SearchSpec, width: f32) -> Response {
    if theme.glass_active() {
        let width = width.min(ui.available_width());
        search_bar_glass(ui, spec, width)
    } else {
        search_bar_m3(ui, theme, value, spec.hint, (width, true))
    }
}

/// Liquid Glass: страница только резервирует место и запоминает прямоугольник поля. Рисует его `search_glass` ПОСЛЕ страницы:
/// страница не может преломлять саму себя, а стекло должно преломлять уходящие под него треки.
/// Ответ здесь пустой (нажатий и фокуса у него нет): настоящий ответ поля получает тот, кто рисует его поверх страницы.
fn search_bar_glass(ui: &mut Ui, spec: SearchSpec, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, GLASS_SEARCH_HEIGHT), Sense::hover());
    super::search_glass::register(ui, spec, rect);
    response
}

/// Material 3: SearchBar собственной геометрии (поле 56 px, общая ось у лупы и редактора).
/// `(max_width, exact)`: `exact = false` растягивает поле на всё свободное место и центрирует; `true` кладёт ровно `max_width` слева.
fn search_bar_m3(ui: &mut Ui, theme: &Theme, value: &mut String, hint: &str, (max_width, exact): (f32, bool)) -> Response {
    let p = &theme.palette;

    // Поле фиксированной высоты 56 px, общая ось у лупы и редактора, заметная обводка при фокусе
    // и кнопка очистки.
    let available_width = ui.available_width();
    let width = available_width.min(max_width);
    let (layout_rect, _) = ui.allocate_exact_size(vec2(if exact { width } else { available_width }, 56.0), Sense::hover());
    let rect = Rect::from_center_size(layout_rect.center(), vec2(width, 56.0));
    let radius = theme.shape_radius(ShapeRole::Full);
    if !exact {
        // Шапка «заголовок + поиск» (узкое окно) лежит поверх уходящего под неё списка, как и остальные шапки с
        // `search_bar_fixed`, тень которых рисует вызывающий. Здесь реальную ширину знает только само поле.
        paint_search_shadow(ui, theme, rect);
    }
    let edit_id = ui.make_persistent_id(("mcrate_search_field", hint));
    let focused_before = ui.memory(|memory| memory.has_focus(edit_id));
    // Не `Response::hovered`: редактор и крестик лежат поверх поля и забирали бы наведение себе.
    let hovered = ui.rect_contains_pointer(rect);
    ui.painter().rect_filled(rect, radius, p.surface_container_high);
    let area = press_area(ui, rect, edit_id);

    // Лупа по середине своего рисунка, текст по середине своих букв: обе на оси поля.
    let icon_center = pos2(rect.left() + 32.0, rect.center().y);
    icons::paint_centered(theme, ui.painter(), Icon::Search, icon_center, 24.0, p.on_surface_variant);

    let show_clear = !value.is_empty();
    let clear_space = if show_clear { 40.0 } else { 0.0 };
    let field_left = rect.left() + 56.0;
    let field_right = (rect.right() - 20.0 - clear_space).max(field_left + 32.0);
    // Редактор центрируем по геометрии поля (без скрытого смещения); оптическая ось считается в `text_lift`.
    let field_rect = Rect::from_min_size(
        pos2(field_left, rect.center().y - 18.0 - text_lift(ui)),
        vec2((field_right - field_left).max(32.0), 36.0),
    );
    let response = ui
        .scope_builder(UiBuilder::new().max_rect(field_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.add_sized(
                field_rect.size(),
                egui::TextEdit::singleline(value)
                    .id(edit_id)
                    .frame(Frame::NONE)
                    .hint_text(hint)
                    .desired_width(field_rect.width())
                    .margin(Margin::ZERO)
                    .align(Align2::LEFT_CENTER),
            )
        })
        .inner
        .accessible_name(hint);
    press_focus(ui, &area, edit_id);

    if show_clear {
        m3_clear_button(ui, theme, rect, hint, value);
    }

    let focused = focused_before || response.has_focus();
    paint_m3_search_border(ui, theme, (rect, radius), (focused, hovered));
    response
}

/// Кнопка очистки (крестик) справа в поле поиска Material 3. `rect`: всё поле поиска.
fn m3_clear_button(ui: &mut Ui, theme: &Theme, rect: Rect, hint: &str, value: &mut String) {
    let p = &theme.palette;
    let clear_rect = Rect::from_center_size(pos2(rect.right() - 32.0, rect.center().y), vec2(28.0, 28.0));
    let clear_resp = ui.interact(clear_rect, ui.make_persistent_id(("mcrate_search_clear", hint)), Sense::click());
    let (clear_rect, scale) = press_button(ui, clear_resp.id, &clear_resp, clear_rect);
    let color = if clear_resp.hovered() { p.on_surface } else { p.on_surface_variant };
    ripple::state_layer(ui, theme, ui.painter(), &clear_resp, clear_rect, 14.0 * scale);
    let c = clear_rect.center();
    let d = 4.0 * scale;
    ui.painter().line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], Stroke::new(1.6, color));
    ui.painter().line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], Stroke::new(1.6, color));
    if clear_resp.clicked() {
        value.clear();
    }
    clear_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Очистить поиск"));
    crate::ui::tooltip::tip(clear_resp, theme, "Очистить поиск");
}

/// Обводка поля поиска Material 3: толще и ярче при фокусе, тонкая при наведении, без обводки в покое.
fn paint_m3_search_border(ui: &Ui, theme: &Theme, (rect, radius): (Rect, u8), (focused, hovered): (bool, bool)) {
    let p = &theme.palette;
    let border = if focused {
        p.primary
    } else if hovered {
        p.outline
    } else {
        with_alpha(p.outline_variant, 0)
    };
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(
            if focused {
                2.0
            } else if hovered {
                1.0
            } else {
                0.0
            },
            border,
        ),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::widgets::search_glass::{self, GlassSearchSlot};
    use crate::settings::{Design, GraphicsSettings};
    use egui::{Event, PointerButton, RawInput};

    /// Нажатие мыши по лупе (вне редактора) ставит фокус в поле, а не снимает его, в обоих оформлениях.
    /// В Liquid Glass поле рисуется поверх страницы, поэтому проверяем сразу его.
    #[test]
    fn press_on_the_icon_focuses_the_field() {
        for design in [Design::Material3, Design::LiquidGlass] {
            let ctx = egui::Context::default();
            let theme = Theme::new(&GraphicsSettings { design, ..GraphicsSettings::default() });
            let mut text = String::new();
            let spec = SearchSpec::new("Поиск", SearchField::Home);
            let mut frame = |events: Vec<Event>| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 300.0))),
                    events,
                    ..RawInput::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    if matches!(design, Design::LiquidGlass) {
                        let slot = GlassSearchSlot::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 52.0)), spec);
                        search_glass::paint_glass_search(ui, &theme, &slot, &mut text);
                    } else {
                        search_bar_fixed(ui, &theme, &mut text, spec, 600.0);
                    }
                });
                output.textures_delta.clear(); // egui требует явно отбросить текстуры шрифта
            };
            let icon = pos2(14.0, 30.0); // у самого левого края поля: лупа и отступ, до редактора далеко
            frame(vec![Event::PointerMoved(icon)]);
            frame(vec![Event::PointerButton { pos: icon, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
            frame(vec![]);
            frame(vec![Event::PointerButton { pos: icon, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
            frame(vec![]);
            assert!(ctx.memory(|m| m.focused()).is_some(), "{design:?}: фокус не встал в поле после нажатия по лупе");
        }
    }
}
