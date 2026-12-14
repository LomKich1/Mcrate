//! Стеклянное поле поиска Liquid Glass.
//!
//! Страница живого фона рисуется дважды за кадр (на экран и за кадр, как картинка для стекла) и не может преломлять саму
//! себя: стекло внутри неё давало бы лишь прозрачную подложку. Поэтому страница только резервирует место и записывает
//! прямоугольник поля в `Context::data` (`register`), а `McrateApp::search_glass_overlays` рисует само поле ПОСЛЕ страницы,
//! как рейку и плеер: стекло берёт картинку страницы за собой и преломляет уходящие под него треки.

use super::press::press_button;
use super::search::{SearchField, SearchSpec, press_area, press_focus, text_lift};
use crate::icons::{self, Icon};
use crate::theme::glass::clear_glass;
use crate::theme::{ShapeRole, Theme, with_alpha};
use crate::ui::ripple;
use egui::{Align, Align2, Context, Frame, Id, Layout, Margin, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, vec2};

/// Поле поиска, которое страница заказала в этом кадре.
#[derive(Clone)]
pub(crate) struct GlassSearchSlot {
    /// Где поле стоит на экране (с учётом сдвига слоя при смене экрана).
    pub rect: Rect,
    pub hint: String,
    /// Чей текст редактирует поле.
    pub field: SearchField,
    /// Прозрачность слоя страницы: при смене экрана слой проявляется или растворяется, поле идёт вместе с ним.
    pub opacity: f32,
}

impl GlassSearchSlot {
    pub(crate) fn new(rect: Rect, spec: SearchSpec) -> Self {
        Self { rect, hint: spec.hint.to_owned(), field: spec.field, opacity: 1.0 }
    }
}

/// Запоминает поле, нарисованное страницей. Вызывается из страницы, то есть дважды за кадр (на экран и в закадровом
/// контексте): у каждого контекста свои данные, поэтому записи основного контекста не двоятся.
pub(super) fn register(ui: &Ui, spec: SearchSpec, rect: Rect) {
    let slot = GlassSearchSlot { opacity: ui.opacity(), ..GlassSearchSlot::new(rect, spec) };
    ui.ctx().data_mut(|d| {
        let slots = d.get_temp_mut_or_default::<Vec<GlassSearchSlot>>(Id::NULL);
        // Во время перехода два слоя могут заказать поле с одной подсказкой (две коллекции подряд): у них один Id поля,
        // и два редактора в кадре столкнулись бы. Побеждает заказанный позже, то есть приходящий экран.
        slots.retain(|s| s.hint != slot.hint);
        slots.push(slot);
    });
}

/// Забывает поля прошлого кадра. Вызывать до страницы: поля уходящего экрана иначе остались бы висеть над новым.
pub(crate) fn clear_slots(ctx: &Context) {
    ctx.data_mut(|d| d.remove_temp::<Vec<GlassSearchSlot>>(Id::NULL));
}

/// Забирает поля, которые страница заказала в этом кадре.
pub(crate) fn take_slots(ctx: &Context) -> Vec<GlassSearchSlot> {
    ctx.data_mut(|d| d.remove_temp::<Vec<GlassSearchSlot>>(Id::NULL)).unwrap_or_default()
}

/// Стеклянное поле поверх страницы: «щит», стекло без фона, поверх него лупа, редактор и крестик.
/// Щит идёт ДО содержимого и не даёт кликам и прокрутке проваливаться в список под полем; лупа, редактор и крестик
/// лежат выше щита и забирают свои нажатия себе. Id редактора постоянный (`make_persistent_id` от подсказки),
/// поэтому фокус и текст переживают кадры.
pub(crate) fn paint_glass_search(ui: &mut Ui, theme: &Theme, slot: &GlassSearchSlot, value: &mut String) -> Response {
    let p = &theme.palette;
    let rect = slot.rect;
    let hint = slot.hint.as_str();
    // Тот же полный радиус, что у поиска Material 3 (`ShapeRole::Full`): капсула. Не больше половины высоты, иначе
    // стекло с радиусом больше капсулы рисуется криво.
    let radius = (theme.shape_radius(ShapeRole::Full) as f32).min(rect.height() / 2.0);
    // `new_child`: курсор родителя не двигаем, поле лежит над страницей и в раскладку не входит.
    let mut host = ui.new_child(UiBuilder::new().id_salt(("glass_search", hint)).max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    host.set_opacity(slot.opacity);
    let ui = &mut host;

    ui.interact(rect, ui.scope_id().with("shield"), Sense::click_and_drag());
    let edit_id = ui.make_persistent_id(("mcrate_search_field", hint));
    let focused_before = ui.memory(|memory| memory.has_focus(edit_id));
    ui.painter().add(clear_glass(ui, theme, rect, radius));
    let area = press_area(ui, rect, edit_id);
    let lift = text_lift(ui);

    // Фиксированная геометрия: одинаковый вертикальный центр у лупы, текста и clear-кнопки.
    let response = ui
        .scope_builder(UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 3.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (icon_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            icons::paint(theme, ui.painter(), Icon::Search, icon_rect.center(), 20.0, p.on_surface_variant);
            ui.add_space(12.0);

            let show_clear = !value.is_empty();
            let clear_width = if show_clear { 28.0 } else { 0.0 };
            let field_width = (ui.available_width() - clear_width - if show_clear { 8.0 } else { 0.0 }).max(40.0);
            let (slot_rect, _) = ui.allocate_exact_size(vec2(field_width, 36.0), Sense::hover());
            let edit = ui.put(
                slot_rect.translate(vec2(0.0, -lift)),
                egui::TextEdit::singleline(value)
                    .id(edit_id)
                    .frame(Frame::NONE)
                    .hint_text(hint)
                    .desired_width(field_width)
                    .margin(Margin::ZERO)
                    .align(Align2::LEFT_CENTER),
            );

            if show_clear {
                glass_clear_button(ui, theme, value);
            }
            edit
        })
        .inner;
    press_focus(ui, &area, edit_id);

    // Обводка только как знак фокуса.
    if focused_before || response.has_focus() {
        let ring = Stroke::new(1.4, with_alpha(p.primary, if p.dark { 150 } else { 135 }));
        ui.painter().rect_stroke(rect, radius, ring, StrokeKind::Inside);
    }
    response.accessible_name(hint)
}

/// Кнопка очистки справа в поле поиска Liquid Glass (круглая подсветка при наведении и нажатии).
fn glass_clear_button(ui: &mut Ui, theme: &Theme, value: &mut String) {
    let p = &theme.palette;
    ui.add_space(8.0);
    let (clear_base, clear_resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let (clear_rect, scale) = press_button(ui, clear_resp.id, &clear_resp, clear_base);
    let color = if clear_resp.hovered() { p.on_surface } else { p.on_surface_variant };
    if clear_resp.hovered() && !clear_resp.is_pointer_button_down_on() {
        ui.painter().circle_filled(clear_rect.center(), 12.0 * scale, theme.hover_lift(1.0));
    }
    ripple::state_layer(ui, theme, ui.painter(), &clear_resp, clear_rect, 14.0 * scale);
    icons::paint_scaled(theme, ui.painter(), Icon::Close, clear_rect.center(), (16.0, scale), color);
    if clear_resp.clicked() {
        value.clear();
    }
}
