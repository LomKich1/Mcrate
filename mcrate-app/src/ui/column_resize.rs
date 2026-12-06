//! Ручки ширины боковых колонок: левой рейки и правой панели «Сейчас играет».
//!
//! Устроены так же, как разделитель экрана «Сейчас играет» (`now_playing.rs`), и он ходит через те же функции:
//! полоса вдоль границы на всю высоту панелей, курсор «двусторонняя стрелка», положение считается по курсору
//! (а не накоплением сдвигов), двойной щелчок возвращает ширину по умолчанию, а «таблетка» на границе
//! вытягивается и синеет при наведении. Геометрия полос и пределы ширины лежат в `window_layout`.

use egui::{Context, CursorIcon, Id, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::side_panel::MIN_DRAW_WIDTH;
use super::window_layout::{
    clamp_rail_wish, clamp_side_panel_wish, rail_handle_rect, rail_width_at, side_handle_rect, side_panel_rect, side_panel_width_at,
};
use crate::app::McrateApp;
use crate::theme::{Theme, with_alpha};

/// Ширина «таблетки» в физических пикселях. Нечётная, чтобы у неё была своя средняя линия пикселей:
/// тогда «таблетка» и тонкая линия-шов встают на одну ось (иначе они расходятся на полпикселя, а на масштабе 125–150 % и больше).
pub(super) const GRIP_WIDTH_PX: f32 = 5.0;
/// Высота «таблетки» в покое и насколько она вытягивается при наведении, px.
const GRIP_HEIGHT: f32 = 36.0;
const GRIP_STRETCH: f32 = 20.0;
/// За сколько секунд «таблетка» вытягивается и цветнеет.
const GRIP_HOT_SECS: f32 = 0.12;
/// За сколько секунд колонка доезжает до новой ширины (смена размера окна, выезд правой панели).
const FOLLOW_SECS: f32 = 0.18;

/// Что узнали о ручке за кадр.
pub(super) struct HandleOutcome {
    /// Где сейчас стоит линия границы (по курсору с поправкой на захват), пока ручку тянут.
    pub edge_x: Option<f32>,
    /// Ручку дважды щёлкнули: вернуть ширину по умолчанию.
    pub reset: bool,
    /// Насколько «горячая» «таблетка», 0..1.
    pub hot: f32,
    /// Ручку сейчас тянут.
    pub dragging: bool,
}

/// Середина физического пикселя, в который попадает `x` (в логических единицах egui).
pub(super) fn pixel_center(x: f32, pixels_per_point: f32) -> f32 {
    ((x * pixels_per_point).floor() + 0.5) / pixels_per_point
}

/// Ручка в полосе `strip`. Смещение точки захвата относительно линии запоминаем при нажатии, чтобы граница не прыгала
/// под курсор, а у предела ширины область не «уплывала» от курсора. `id` у каждой ручки свой (`Id::unique`).
/// Саму «таблетку» рисует `paint_grip`: вызывающий решает, на каком слое и после чего.
pub(super) fn handle(ui: &mut Ui, theme: &Theme, id: Id, strip: Rect) -> HandleOutcome {
    let resp = ui.interact(strip, id, Sense::click_and_drag());
    if resp.drag_started()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        ui.ctx().data_mut(|d| d.insert_temp(id.with("grab"), pos.x - strip.center().x));
    }
    let edge_x = if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let grab: f32 = ui.ctx().data_mut(|d| d.get_temp(id.with("grab"))).unwrap_or(0.0);
        Some(pos.x - grab)
    } else {
        None
    };
    let hot = resp.hovered() || resp.dragged();
    let t = if theme.settings.reduce_motion {
        if hot { 1.0 } else { 0.0 }
    } else {
        ui.ctx().animate_bool_with_time(id.with("hot"), hot, GRIP_HOT_SECS)
    };
    let outcome = HandleOutcome { edge_x, reset: resp.double_clicked(), hot: t, dragging: resp.dragged() };
    let _ = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    outcome
}

/// «Таблетка» на границе: по центру `center` по вертикали, на оси физического пикселя. При наведении вытягивается и
/// переходит от цвета подписей к акценту.
pub(super) fn paint_grip(ui: &Ui, theme: &Theme, center: Pos2, hot: f32) {
    let p = &theme.palette;
    let color = with_alpha(p.on_surface_variant.lerp_to_gamma(p.primary, hot), (110.0 + 110.0 * hot) as u8);
    let ppp = ui.ctx().pixels_per_point();
    let axis = pixel_center(center.x, ppp);
    let grip = Rect::from_center_size(pos2(axis, center.y), vec2(GRIP_WIDTH_PX / ppp, GRIP_HEIGHT + GRIP_STRETCH * hot));
    ui.painter().rect_filled(grip, GRIP_WIDTH_PX / ppp / 2.0, color);
}

/// Ключ в памяти egui: тянут ли сейчас какую-нибудь из боковых колонок.
fn dragging_key() -> Id {
    Id::unique("side_columns_dragging")
}

/// Ширина колонки в этом кадре: плавно едет к `target`, а пока колонку тянут мышью (или `instant`: «уменьшить анимацию»),
/// встаёт на место сразу, иначе она отставала бы от курсора. Нулевое время анимации egui понимает как «сразу» и при этом
/// обновляет своё состояние, поэтому по отпускании ручки колонка не прыгает к старому значению.
pub(crate) fn follow(ctx: &Context, name: &'static str, target: f32, instant: bool) -> f32 {
    let dragging = ctx.data(|d| d.get_temp::<bool>(dragging_key())).unwrap_or(false);
    let secs = if instant || dragging { 0.0 } else { FOLLOW_SECS };
    ctx.animate_value_with_time(Id::unique(name), target, secs)
}

impl McrateApp {
    /// Ручки обеих колонок: только область, за которую тянут (курсор «двусторонняя стрелка»), без видимой «таблетки».
    /// Звать в конце раскладки, после рейки, содержимого и правой панели: ручка регистрируется
    /// последней и поэтому получает мышь раньше всего, что лежит под ней. Выбранную ширину запоминаем в настройках.
    /// Правая ручка есть, только пока панель видна (пока она выезжает, тянуть её рано).
    pub(crate) fn column_handles(&mut self, ui: &mut Ui, theme: &Theme, full: Rect, (rail_width, side_width): (f32, f32)) {
        let strip = rail_handle_rect(full, rail_width);
        let rail = handle(ui, theme, Id::unique("rail_resize_handle"), strip);
        if let Some(x) = rail.edge_x {
            self.prefs.rail_width = Some(clamp_rail_wish(rail_width_at(full, x)));
        }
        if rail.reset {
            self.prefs.rail_width = None;
        }

        let mut dragging = rail.dragging;
        if side_panel_rect(full, side_width).width() >= MIN_DRAW_WIDTH {
            let strip = side_handle_rect(full, side_width);
            let side = handle(ui, theme, Id::unique("side_panel_resize_handle"), strip);
            if let Some(x) = side.edge_x {
                self.prefs.side_panel_width = Some(clamp_side_panel_wish(side_panel_width_at(full, x)));
            }
            if side.reset {
                self.prefs.side_panel_width = None;
            }
            dragging |= side.dragging;
        }
        ui.ctx().data_mut(|d| d.insert_temp(dragging_key(), dragging));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grip_and_seam_share_one_pixel_axis() {
        // Ось лежит на середине пикселя, а «таблетка» в нечётное число пикселей шириной: её края ложатся ровно на границы пикселей.
        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            for x in [700.0_f32, 700.3, 700.5, 700.9] {
                let axis = pixel_center(x, ppp);
                assert!((axis - x).abs() <= 0.5 / ppp + 1e-4, "ось уехала от разделителя");
                let left_px = (axis - GRIP_WIDTH_PX / ppp / 2.0) * ppp;
                assert!((left_px - left_px.round()).abs() < 1e-3, "край «таблетки» не на границе пикселя: ppp {ppp}, x {x}");
            }
        }
    }

    #[test]
    fn dragging_flag_makes_columns_follow_instantly_and_then_settle() {
        let ctx = Context::default();
        let run = |target: f32, dragging: bool| {
            ctx.data_mut(|d| d.insert_temp(dragging_key(), dragging));
            let mut shown = 0.0;
            let mut output = ctx.run_ui(egui::RawInput::default(), |_| shown = follow(&ctx, "test_column", target, false));
            output.textures_delta.clear(); // egui требует явно «погасить» результат прогона
            shown
        };
        assert_eq!(run(100.0, false), 100.0, "первое значение берётся как есть");
        assert_eq!(run(300.0, true), 300.0, "пока тянут, колонка не отстаёт от курсора");
        assert_eq!(run(250.0, true), 250.0);
        // После отпускания анимация стартует с места, где колонка стоит, а не с давно забытого значения.
        let after = run(250.0, false);
        assert_eq!(after, 250.0);
    }
}
