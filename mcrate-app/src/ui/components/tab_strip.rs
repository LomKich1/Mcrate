//! Полоса вкладок с одним скользящим индикатором: «Все / Популярные / Альбомы» на экране автора
//! и «Все / SoundCloud / Spotify / …» в выборе сервиса для поиска. Один блок на оба места, чтобы вкладки выглядели одинаково.

use egui::{Align2, CursorIcon, FontId, Id, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::theme::{TextRole, Theme};

/// Высота полосы вкладок, px.
const TAB_HEIGHT: f32 = 42.0;
/// Расстояние между вкладками, px.
const TAB_GAP: f32 = 4.0;
/// Скругление области ripple вкладки, px.
const TAB_RIPPLE_RADIUS: f32 = 8.0;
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
    if tabs.is_empty() {
        return None;
    }
    let selected = selected.min(tabs.len() - 1);
    let mut rects = vec![Rect::NOTHING; tabs.len()];
    let mut clicked_index = None;
    ui.horizontal(|ui| {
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
    paint_indicator(ui, theme, salt, &rects, selected, clicked_index);
    clicked_index
}

/// Индикатор под выбранной вкладкой: скользит к новой вкладке после щелчка (без анимации при «уменьшении движения»).
fn paint_indicator(ui: &mut Ui, theme: &Theme, salt: &str, rects: &[Rect], selected: usize, clicked: Option<usize>) {
    let id: Id = ui.scope_id().with(salt);
    let now = ui.input(|input| input.time);
    let mut animation = ui.ctx().data_mut(|data| data.get_temp::<TabIndicatorAnimation>(id));
    if animation.is_some_and(|state| state.target_index != selected) {
        animation = None;
        ui.ctx().data_mut(|data| data.remove_temp::<TabIndicatorAnimation>(id));
    }

    let mut indicator = tab_indicator_rect(rects[selected]);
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
        let destination = tab_indicator_rect(rects[index]);
        if theme.settings.reduce_motion {
            ui.ctx().data_mut(|data| data.remove_temp::<TabIndicatorAnimation>(id));
        } else {
            ui.ctx().data_mut(|data| {
                data.insert_temp(id, TabIndicatorAnimation { from: indicator, to: destination, started_at: now, target_index: index });
            });
            ui.ctx().request_repaint();
        }
    }

    let color = if theme.glass_active() { theme.palette.on_surface } else { theme.palette.primary };
    let width = if theme.glass_active() { GLASS_TAB_INDICATOR_STROKE } else { TAB_INDICATOR_STROKE };
    ui.painter().line_segment([indicator.min, indicator.max], Stroke::new(width, color));
}

/// Прямоугольник линии под названием вкладки.
fn tab_indicator_rect(tab: Rect) -> Rect {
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
