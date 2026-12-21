//! Страница с общей прокруткой и названием экрана в шапке, которое проявляется по мере прокрутки.
//!
//! Нужна экранам с крупной шапкой содержимого (коллекции): шапка с названием едет вместе со списком, а когда её
//! название уезжает за верх страницы, оно появляется в верхней строке. Верхняя строка рисуется раньше прокрутки,
//! поэтому смещение запоминается в памяти egui под ключом экрана и читается ею с прошлого кадра.

use egui::{Context, Id, ScrollArea, Ui};

use crate::ui::layout::{Bleed, pane_scroll_below, scroll_end_padding, top_margin_overflow};

/// Сколько пикселей прокрутки название проявляется от 0 до 1.
const TITLE_REVEAL_RANGE: f32 = 40.0;

/// Узкая страница: одна область прокрутки на всё содержимое `add`. `key`: уникальный ключ экрана (он же
/// `id_salt` прокрутки); по нему верхняя строка читает смещение через `title_shown_after`. `bar_top`: ниже какой координаты
/// экрана начинается полоса прокрутки (верх области закрыт шапкой и затемнением, полоса идёт под ними).
pub(in crate::ui) fn title_scroll_page(
    ui: &mut Ui,
    bleed: Bleed,
    (bottom_inset, bar_top): (f32, f32),
    key: &'static str,
    add: impl FnOnce(&mut Ui),
) {
    let area = ScrollArea::vertical().id_salt(key).auto_shrink([false, false]);
    let scroll = pane_scroll_below(ui, bleed, Some(bar_top), area, |area, ui| {
        area.show(ui, |ui| {
            ui.add_space(top_margin_overflow(bleed));
            add(ui);
            scroll_end_padding(ui, bottom_inset);
        })
    });
    remember_scroll_y(ui.ctx(), key, scroll.state.clamped_offset().y);
}

/// Насколько показывать название в верхней строке (0..1) у экрана с общей прокруткой `key`. `start`: с какого смещения (px)
/// оно начинает появляться; это высота, на которой название шапки уже уехало вверх. Полностью видно через
/// `TITLE_REVEAL_RANGE` px после `start`.
pub(in crate::ui) fn title_shown_after(ui: &Ui, key: &str, start: f32) -> f32 {
    title_reveal(scroll_y(ui.ctx(), key), start)
}

/// Под каким ключом хранится смещение прокрутки страницы `key`.
fn scroll_y_id(key: &str) -> Id {
    Id::unique(("page_scroll_y", key))
}

fn scroll_y(ctx: &Context, key: &str) -> f32 {
    ctx.data(|d| d.get_temp::<f32>(scroll_y_id(key))).unwrap_or(0.0)
}

/// Запоминает смещение; если оно изменилось, просит ещё кадр, чтобы шапка догнала прокрутку, когда та остановилась.
fn remember_scroll_y(ctx: &Context, key: &str, y: f32) {
    if (scroll_y(ctx, key) - y).abs() > 0.01 {
        ctx.data_mut(|d| d.insert_temp(scroll_y_id(key), y));
        ctx.request_repaint();
    }
}

/// Доля появления названия в верхней строке (0..1) по смещению прокрутки страницы и началу появления `start`.
fn title_reveal(scroll_y: f32, start: f32) -> f32 {
    ((scroll_y - start) / TITLE_REVEAL_RANGE).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_appears_only_after_the_header_title_scrolled_away() {
        const START: f32 = 160.0;
        assert_eq!(title_reveal(0.0, START), 0.0);
        assert_eq!(title_reveal(START, START), 0.0);
        assert!(title_reveal(START + TITLE_REVEAL_RANGE * 0.5, START) > 0.4);
        assert_eq!(title_reveal(START + TITLE_REVEAL_RANGE, START), 1.0);
        assert_eq!(title_reveal(5000.0, START), 1.0);
        // Монотонно: чем ниже прокрутили, тем виднее название.
        let mut prev = 0.0;
        for y in 0..400 {
            let v = title_reveal(y as f32, START);
            assert!(v >= prev);
            prev = v;
        }
    }

    #[test]
    fn scroll_offsets_are_remembered_per_screen() {
        let ctx = Context::default();
        remember_scroll_y(&ctx, "a", 120.0);
        assert_eq!(scroll_y(&ctx, "a"), 120.0);
        assert_eq!(scroll_y(&ctx, "b"), 0.0);
    }
}
