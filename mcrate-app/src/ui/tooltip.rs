//! Подсказки при наведении. В Material 3 это плашка-«таблетка» с мелким текстом. Цвета берутся из палитры выбранной
//! темы: самая яркая тональная поверхность и обычный цвет текста (у тёмных тем плашка тёмная, у светлых светлая),
//! тонкий контур отделяет её от фона. Раскрывается сверху вниз без пружины:
//! высота плавно растёт от нуля до полной, текст проявляется вместе с ней. В Liquid Glass остаётся подсказка egui.
//!
//! Свою подсказку рисуем сами, потому что `Response::on_hover_text` берёт общий вид всплывающих окон egui
//! (тот же, что у меню) и не даёт ни сменить заливку, ни анимировать появление.

use std::time::Duration;

use egui::{Align2, Area, Order, Pos2, Response, Sense, Stroke, StrokeKind, Vec2, vec2};

use crate::settings::Design;
use crate::theme::{TextRole, Theme};
use crate::ui::anim::{STANDARD, cubic_bezier};
use crate::ui::track_menu::reveal_radius;

/// Сколько курсор должен постоять на элементе, прежде чем покажется подсказка, секунды.
const SHOW_DELAY: f64 = 0.5;
/// Зазор между элементом и подсказкой (Material 3: 4 px).
const ANCHOR_GAP: f32 = 4.0;
/// Отступы текста внутри плашки: по бокам 12 px, сверху и снизу 6 px.
const PADDING: Vec2 = vec2(12.0, 6.0);
/// Минимальная высота плашки.
const MIN_HEIGHT: f32 = 28.0;
/// Скругление «с запасом»: `reveal_radius` обрезает его до половины меньшей стороны, поэтому плашка всегда таблетка.
const PILL_RADIUS: f32 = 999.0;
/// Толщина контура плашки.
const OUTLINE_WIDTH: f32 = 1.0;
/// Самая большая ширина текста: длинные подсказки (например, полный текст уведомления) переносятся.
const MAX_TEXT_WIDTH: f32 = 240.0;
/// Сколько длится раскрытие, секунды. Кривая Material «standard»: без перелёта.
const REVEAL_DURATION: f32 = 0.2;

/// Подсказка `text` для `response`. Возвращает тот же `Response`, чтобы можно было продолжать цепочку.
/// Вызывать нужно каждый кадр, пока элемент рисуется: так подсказка следит за наведением.
pub(crate) fn tip(response: Response, theme: &Theme, text: &str) -> Response {
    if theme.design() != Design::Material3 {
        return response.on_hover_text(text);
    }
    let ctx = response.ctx.clone();
    let key = response.id.with("m3_tip_hover_start");
    // Нажатие по элементу прячет подсказку, как и уход курсора.
    if !response.hovered() || response.is_pointer_button_down_on() {
        ctx.data_mut(|d| d.remove::<f64>(key));
        return response;
    }
    let now = ctx.input(|i| i.time);
    let start = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || now));
    let shown_at = start + SHOW_DELAY;
    if now < shown_at {
        ctx.request_repaint_after(Duration::from_secs_f64(shown_at - now));
        return response;
    }
    let elapsed = (now - shown_at) as f32;
    if elapsed < REVEAL_DURATION {
        ctx.request_repaint();
    }
    show(&response, theme, text, elapsed);
    response
}

/// Рисует подсказку под элементом (или над ним, если снизу нет места). `elapsed`: секунд с её появления.
fn show(response: &Response, theme: &Theme, text: &str, elapsed: f32) {
    let ctx = &response.ctx;
    let anchor = response.rect;
    // Высота плашки известна до раскладки текста с точностью до строки: этого хватает, чтобы выбрать сторону.
    let below = anchor.bottom() + ANCHOR_GAP + MIN_HEIGHT <= ctx.content_rect().bottom();
    let (at, pivot) = if below {
        (Pos2::new(anchor.center().x, anchor.bottom() + ANCHOR_GAP), Align2::CENTER_TOP)
    } else {
        (Pos2::new(anchor.center().x, anchor.top() - ANCHOR_GAP), Align2::CENTER_BOTTOM)
    };
    let progress = if theme.settings.reduce_motion { 1.0 } else { cubic_bezier(STANDARD, elapsed / REVEAL_DURATION) };
    let fade = progress;
    let palette = &theme.palette;

    Area::new(response.id.with("m3_tip_area")).order(Order::Tooltip).interactable(false).pivot(pivot).fixed_pos(at).show(ctx, |ui| {
        let font = egui::FontId::proportional(theme.text_size(TextRole::BodySmall));
        let galley = ui.painter().layout(text.to_owned(), font, palette.on_surface.gamma_multiply(fade), MAX_TEXT_WIDTH);
        let size = vec2(galley.size().x + 2.0 * PADDING.x, (galley.size().y + 2.0 * PADDING.y).max(MIN_HEIGHT));
        let (full, _) = ui.allocate_exact_size(size, Sense::hover());
        // Верхний край стоит на месте, нижний опускается: плашка раскрывается сверху вниз.
        let rect = egui::Rect::from_min_size(full.min, vec2(full.width(), full.height() * progress));
        let radius = reveal_radius(rect, PILL_RADIUS, 1.0);
        ui.painter().rect_filled(rect, radius, palette.surface_container_highest);
        ui.painter().rect_stroke(rect, radius, Stroke::new(OUTLINE_WIDTH, palette.outline_variant), StrokeKind::Inside);
        let text_pos = Pos2::new(full.left() + PADDING.x, full.center().y - galley.size().y / 2.0);
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(text_pos, galley, palette.on_surface);
    });
}
