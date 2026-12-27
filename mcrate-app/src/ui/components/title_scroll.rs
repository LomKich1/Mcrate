//! Общая прокрутка шапки и списка треков на страницах плейлистов и коллекций.

use egui::{ScrollArea, Ui};

use crate::ui::layout::{Bleed, pane_scroll_below, scroll_end_padding, top_margin_overflow};

/// Возвращает результат раскладки и смещение именно того кадра, в котором она рассчитана.
/// После обработки ввода `ScrollArea` уже может сообщить другое смещение: с ним обложка дрожала бы при прокрутке.
/// `bar_top` ограничивает только верх дорожки прокрутки под закреплёнными кнопками и вкладками.
pub(in crate::ui) fn title_scroll_page<R>(
    ui: &mut Ui,
    bleed: Bleed,
    (bottom_inset, bar_top): (f32, Option<f32>),
    key: &str,
    add: impl FnOnce(&mut Ui, f32) -> R,
) -> (R, f32) {
    let area = ScrollArea::vertical().id_salt(key).auto_shrink([false, false]);
    pane_scroll_below(ui, bleed, bar_top, area, |area, ui| {
        area.show_viewport(ui, |ui, viewport| {
            let offset = viewport.top().max(0.0);
            ui.add_space(top_margin_overflow(bleed));
            let result = add(ui, offset);
            scroll_end_padding(ui, bottom_inset);
            (result, offset)
        })
    })
    .inner
}
