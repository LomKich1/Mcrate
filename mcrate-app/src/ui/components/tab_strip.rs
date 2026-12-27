//! Полоса вкладок с одним скользящим индикатором: «Все / Популярные / Альбомы» на экране автора
//! и «Все / SoundCloud / YouTube Music / Локальные» на экране «Понравившиеся». Один блок на оба места, чтобы вкладки выглядели одинаково.

use crate::ui::anim::{DEFAULT_SPATIAL, spring_to};
use egui::{Align, Align2, Context, CursorIcon, FontId, Id, Layout, Rect, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::theme::{TextRole, Theme, glass};

/// Высота полосы вкладок, px.
pub(in crate::ui) const TAB_HEIGHT: f32 = 42.0;
/// Отступ выбранной «таблетки» от краёв стеклянной капсулы, px.
const CAPSULE_PILL_INSET: f32 = 4.0;
/// Расстояние между вкладками, px.
const TAB_GAP: f32 = 4.0;
/// Скругление области ripple вкладки, px.
const TAB_RIPPLE_RADIUS: f32 = crate::theme::radius::SMALL as f32;
/// Боковой отступ индикатора выбранной вкладки, px.
const TAB_INDICATOR_INSET: f32 = 8.0;
/// Толщина индикатора выбранной вкладки Material 3, px.
const TAB_INDICATOR_STROKE: f32 = 2.0;
/// Толщина индикатора выбранной вкладки Liquid Glass, px.
const GLASS_TAB_INDICATOR_STROKE: f32 = 1.5;
/// Зазор индикатора от нижней границы вкладки, px.
const TAB_INDICATOR_BOTTOM: f32 = 1.0;
/// Длительность перемещения индикатора между вкладками, секунды.
const TAB_ANIMATION_SECONDS: f64 = 0.17;
/// Боковой запас текста вкладки, px: по нему считаем ширину вкладки из длины подписи.
const TAB_TEXT_PADDING: f32 = 18.0;

/// Вид полосы вкладок: обычное подчёркивание или стеклянная капсула для выбора сервиса.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TabLook {
    Underline,
    /// Капсула из настоящего стекла без фона (вкладки над колонкой треков).
    ClearCapsule,
}

/// Анимация индикатора: прямоугольники позволяют плавно менять и положение, и ширину линии.
#[derive(Clone, Copy)]
struct TabIndicatorAnimation {
    from: Rect,
    to: Rect,
    started_at: f64,
    target_index: usize,
}

/// `Default` нужен `remove_temp` у egui; значение по умолчанию нигде не читается.
impl Default for TabIndicatorAnimation {
    fn default() -> Self {
        Self { from: Rect::NOTHING, to: Rect::NOTHING, started_at: 0.0, target_index: 0 }
    }
}

/// Одна вкладка: подпись и ширина. Ширину задаёт вызывающий, чтобы полоса не прыгала при смене подписи.
#[derive(Clone, Copy)]
pub(in crate::ui) struct Tab<'a> {
    pub label: &'a str,
    pub width: f32,
}

impl<'a> Tab<'a> {
    /// Вкладка шириной по тексту подписи (для полос, где подписи заранее не измерены).
    pub fn fit(ui: &Ui, theme: &Theme, label: &'a str) -> Self {
        let font = FontId::proportional(theme.text_size(TextRole::TitleMedium));
        let text_w = ui.painter().layout_no_wrap(label.to_owned(), font, theme.palette.on_surface).size().x;
        Self { label, width: text_w + TAB_TEXT_PADDING * 2.0 }
    }
}

/// Рисует полосу вкладок и возвращает номер вкладки, по которой щёлкнули (не выбранной).
/// `salt` различает индикаторы разных полос на одном экране.
pub(in crate::ui) fn tab_strip(ui: &mut Ui, theme: &Theme, salt: &str, tabs: &[Tab], selected: usize) -> Option<usize> {
    tab_strip_with_look(ui, theme, (salt, TabLook::Underline, false), tabs, selected)
}

/// Полоса вкладок выбора сервиса по центру доступной ширины (над колонкой треков). В Liquid Glass — общая прозрачная
/// капсула с подсвеченной выбранной вкладкой.
fn scope_tab_strip_centered(ui: &mut Ui, theme: &Theme, salt: &str, tabs: &[Tab], selected: usize) -> Option<usize> {
    tab_strip_with_look(ui, theme, (salt, TabLook::ClearCapsule, true), tabs, selected)
}

/// Material 3: полоса по центру, закреплённая поверх прокрутки. «Щит» под вкладками не даёт щелчкам в промежутках
/// между ними достаться строкам списка, лежащим ниже. Фона у полосы нет.
pub(in crate::ui) fn floating_tab_strip(ui: &mut Ui, theme: &Theme, salt: &str, tabs: &[Tab], selected: usize) -> Option<usize> {
    let shield = centered_strip_rect(ui, ui.available_rect_before_wrap(), tabs);
    ui.interact(shield, ui.scope_id().with((salt, "shield")), Sense::click_and_drag());
    scope_tab_strip_centered(ui, theme, salt, tabs, selected)
}

/// Где стоит полоса по центру `area`: от левого края первой вкладки до правого края последней.
fn centered_strip_rect(ui: &Ui, area: Rect, tabs: &[Tab]) -> Rect {
    let total = tabs_total_width(ui, tabs);
    let left = area.left() + ((area.width() - total) * 0.5).max(0.0);
    Rect::from_min_size(pos2(left, area.top()), vec2(total, TAB_HEIGHT))
}

/// Полная ширина полосы с учётом промежутков между вкладками.
pub(in crate::ui) fn tabs_total_width(ui: &Ui, tabs: &[Tab]) -> f32 {
    let widths: f32 = tabs.iter().map(|tab| tab.width).sum();
    widths + tabs.len().saturating_sub(1) as f32 * (TAB_GAP + ui.spacing().item_spacing.x)
}

/// Общая отрисовка полос. В Material 3 оба варианта остаются обычными подчёркнутыми вкладками.
fn tab_strip_with_look(
    ui: &mut Ui,
    theme: &Theme,
    (salt, look, centered): (&str, TabLook, bool),
    tabs: &[Tab],
    selected: usize,
) -> Option<usize> {
    if tabs.is_empty() {
        return None;
    }
    let look = if theme.glass_active() { look } else { TabLook::Underline };
    let selected = selected.min(tabs.len() - 1);
    let mut rects = vec![Rect::NOTHING; tabs.len()];
    let mut clicked_index = None;
    // Резервируем слой до текста вкладок, чтобы контур капсулы оказался под ними.
    let glass_slot = (look == TabLook::ClearCapsule).then(|| ui.painter().add(Shape::Noop));
    ui.horizontal(|ui| {
        if centered {
            ui.add_space(((ui.available_width() - tabs_total_width(ui, tabs)) * 0.5).max(0.0));
        }
        for (index, tab) in tabs.iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(tab.width, TAB_HEIGHT), Sense::click());
            rects[index] = rect;
            let active = index == selected;
            if theme.glass_active() {
                paint_tab_glass(ui, theme, &response, rect, tab.label, active);
            } else {
                paint_tab_material3(ui, theme, &response, rect, tab.label, active);
            }
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, tab.label));
            if response.clicked() && !active {
                clicked_index = Some(index);
            }
            if index + 1 < tabs.len() {
                ui.add_space(TAB_GAP);
            }
        }
    });
    if let Some(slot) = glass_slot {
        let strip = Rect::from_min_max(rects[0].min, rects[rects.len() - 1].max);
        let radius = strip.height() * 0.5;
        let backing = glass::clear_glass(ui, theme, strip, radius);
        ui.painter().set(slot, backing);
    }
    paint_indicator(ui, theme, (salt, look), &rects, (selected, clicked_index));
    clicked_index
}

/// Индикатор выбранной вкладки: скользит к новой вкладке после щелчка (без анимации при «уменьшении движения»).
fn paint_indicator(ui: &mut Ui, theme: &Theme, (salt, look): (&str, TabLook), rects: &[Rect], (selected, clicked): (usize, Option<usize>)) {
    let id: Id = ui.scope_id().with(salt);
    if !theme.glass_active() {
        // Material 3: края индикатора идут пружиной. Считаем от первой вкладки, чтобы сдвиг окна не анимировался.
        let origin = rects[0].left();
        let destination = tab_indicator_rect(rects[clicked.unwrap_or(selected)], look);
        let motion = (DEFAULT_SPATIAL, 0.1, theme.settings.reduce_motion);
        let left = origin + spring_to(ui.ctx(), id.with("left"), destination.left() - origin, motion);
        let right = origin + spring_to(ui.ctx(), id.with("right"), destination.right() - origin, motion);
        let y = destination.top();
        ui.painter().line_segment([pos2(left, y), pos2(right, y)], Stroke::new(TAB_INDICATOR_STROKE, theme.palette.primary));
        return;
    }
    let now = ui.input(|input| input.time);
    let mut animation = ui.ctx().data_mut(|data| data.get_temp::<TabIndicatorAnimation>(id));
    if animation.is_some_and(|state| state.target_index != selected) {
        animation = None;
        ui.ctx().data_mut(|data| data.remove_temp::<TabIndicatorAnimation>(id));
    }

    let mut indicator = tab_indicator_rect(rects[selected], look);
    if let Some(state) = animation {
        let progress = ((now - state.started_at) / TAB_ANIMATION_SECONDS).clamp(0.0, 1.0) as f32;
        indicator = interpolate_rect(state.from, state.to, ease_in_out(progress));
        if progress >= 1.0 {
            ui.ctx().data_mut(|data| data.remove_temp::<TabIndicatorAnimation>(id));
        } else {
            ui.ctx().request_repaint();
        }
    }

    if let Some(index) = clicked {
        let destination = tab_indicator_rect(rects[index], look);
        if theme.settings.reduce_motion {
            ui.ctx().data_mut(|data| data.remove_temp::<TabIndicatorAnimation>(id));
        } else {
            ui.ctx().data_mut(|data| {
                data.insert_temp(id, TabIndicatorAnimation { from: indicator, to: destination, started_at: now, target_index: index });
            });
            ui.ctx().request_repaint();
        }
    }

    if look == TabLook::ClearCapsule {
        ui.painter().rect_filled(indicator, indicator.height() * 0.5, theme.hover_lift(1.0));
        return;
    }
    let color = if theme.glass_active() { theme.palette.on_surface } else { theme.palette.primary };
    let width = if theme.glass_active() { GLASS_TAB_INDICATOR_STROKE } else { TAB_INDICATOR_STROKE };
    ui.painter().line_segment([indicator.min, indicator.max], Stroke::new(width, color));
}

/// Прямоугольник индикатора: линия под вкладкой или подсветка-«таблетка» внутри капсулы.
fn tab_indicator_rect(tab: Rect, look: TabLook) -> Rect {
    if look == TabLook::ClearCapsule {
        return tab.shrink(CAPSULE_PILL_INSET);
    }
    let y = tab.bottom() - TAB_INDICATOR_BOTTOM;
    Rect::from_min_max(pos2(tab.left() + TAB_INDICATOR_INSET, y), pos2(tab.right() - TAB_INDICATOR_INSET, y))
}

/// Плавное перемещение с медленным стартом и финишем и максимальной скоростью в середине.
pub(in crate::ui) fn ease_in_out(progress: f32) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Линейно смешивает геометрию двух линий; сглаживание уже применено к `progress`.
fn interpolate_rect(from: Rect, to: Rect, progress: f32) -> Rect {
    Rect::from_min_max(from.min.lerp(to.min, progress), from.max.lerp(to.max, progress))
}

/// Вкладка Liquid Glass: спокойный текст без M3-заливки.
fn paint_tab_glass(ui: &Ui, theme: &Theme, response: &egui::Response, rect: Rect, label: &str, active: bool) {
    let color = if active || response.hovered() { theme.palette.on_surface } else { theme.palette.on_surface_variant };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(theme.text_size(TextRole::TitleMedium)), color);
}

/// Вкладка Material 3: слой нажатия и текст.
fn paint_tab_material3(ui: &Ui, theme: &Theme, response: &egui::Response, rect: Rect, label: &str, active: bool) {
    let color = if active || response.hovered() { theme.palette.on_surface } else { theme.palette.on_surface_variant };
    crate::ui::ripple::state_layer(ui, theme, ui.painter(), response, rect, TAB_RIPPLE_RADIUS);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(theme.text_size(TextRole::TitleMedium)), color);
}

/// Какую полосу вкладок нарисовал оверлей: по ней он знает, кому передать щелчок.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum TabsField {
    /// Сервисы на экране «Понравившиеся» (`McrateApp::liked_scope_pick`).
    LikedScope,
}

impl TabsField {
    /// Ключ индикатора: у разных полос на одном экране он разный.
    fn salt(self) -> &'static str {
        match self {
            Self::LikedScope => "liked_scope_indicator",
        }
    }
}

/// Закреплённая полоса вкладок, которую страница заказала в этом кадре. Страница не может
/// преломлять саму себя, поэтому стеклянную полосу рисует оверлей поверх неё.
#[derive(Clone)]
pub(in crate::ui) struct GlassTabsSlot {
    /// Сама капсула: от левого края первой вкладки до правого края последней.
    pub rect: Rect,
    pub field: TabsField,
    /// Подпись и ширина каждой вкладки.
    pub tabs: Vec<(String, f32)>,
    pub selected: usize,
    /// Расстояние между соседними вкладками, px (с учётом промежутка `Ui`): считает страница, чтобы оверлей не гадал.
    pub gap: f32,
    /// Прозрачность слоя страницы при смене экрана.
    pub opacity: f32,
}

/// Страница: резервирует место под закреплённую стеклянную полосу и запоминает её. Полоса стоит по центру доступной ширины.
pub(in crate::ui) fn pinned_tab_strip(ui: &mut Ui, field: TabsField, tabs: &[Tab], selected: usize) {
    if tabs.is_empty() {
        return;
    }
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), TAB_HEIGHT), Sense::hover());
    let slot = GlassTabsSlot {
        rect: centered_strip_rect(ui, area, tabs),
        field,
        tabs: tabs.iter().map(|tab| (tab.label.to_owned(), tab.width)).collect(),
        selected: selected.min(tabs.len() - 1),
        gap: TAB_GAP + ui.spacing().item_spacing.x,
        opacity: ui.opacity(),
    };
    ui.ctx().data_mut(|d| {
        let slots = d.get_temp_mut_or_default::<Vec<GlassTabsSlot>>(Id::NULL);
        // Два слоя перехода с одной полосой: побеждает заказавший позже (приходящий экран).
        slots.retain(|s| s.field != slot.field);
        slots.push(slot);
    });
}

/// Забывает полосы прошлого кадра. Вызывать до страницы.
pub(in crate::ui) fn clear_tab_slots(ctx: &Context) {
    ctx.data_mut(|d| d.remove_temp::<Vec<GlassTabsSlot>>(Id::NULL));
}

/// Забирает полосы, которые страница заказала в этом кадре.
pub(in crate::ui) fn take_tab_slots(ctx: &Context) -> Vec<GlassTabsSlot> {
    ctx.data_mut(|d| d.remove_temp::<Vec<GlassTabsSlot>>(Id::NULL)).unwrap_or_default()
}

/// Оверлей: стеклянная капсула без фона, вкладки и скользящая «таблетка» выбранной. «Щит» стоит до содержимого, чтобы клики
/// и прокрутка не проваливались в список под полосой. Возвращает номер вкладки, по которой щёлкнули (не выбранной).
pub(in crate::ui) fn paint_glass_tab_strip(ui: &mut Ui, theme: &Theme, slot: &GlassTabsSlot) -> Option<usize> {
    let rect = slot.rect;
    let salt = slot.field.salt();
    // `new_child`: полоса лежит над страницей и в раскладку не входит.
    let mut host = ui.new_child(UiBuilder::new().id_salt(("glass_tabs", salt)).max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    host.set_opacity(slot.opacity);
    let ui = &mut host;

    ui.interact(rect, ui.scope_id().with("shield"), Sense::click_and_drag());
    ui.painter().add(glass::clear_glass(ui, theme, rect, rect.height() * 0.5));

    let mut rects = Vec::with_capacity(slot.tabs.len());
    let mut x = rect.left();
    for (_, width) in &slot.tabs {
        rects.push(Rect::from_min_size(pos2(x, rect.top()), vec2(*width, TAB_HEIGHT)));
        x += width + slot.gap;
    }
    let clicked =
        crate::ui::liquid_selector::selector(ui, theme, ui.scope_id().with(salt), &rects, slot.selected, |i| Some(slot.tabs[i].0.as_str()));
    for (index, ((label, _), tab_rect)) in slot.tabs.iter().zip(&rects).enumerate() {
        let active = index == clicked.unwrap_or(slot.selected);
        let fg = if active || ui.rect_contains_pointer(*tab_rect) { theme.palette.on_surface } else { theme.palette.on_surface_variant };
        let size = theme.text_size(TextRole::TitleMedium);
        let font = if active { FontId::new(size, crate::fonts::semibold()) } else { FontId::proportional(size) };
        let text = crate::ui::widgets::elided(ui.painter(), label, font, fg, (tab_rect.width() - 4.0).max(1.0));
        ui.painter().galley(tab_rect.center() - text.size() * 0.5, text, fg);
    }
    clicked
}
