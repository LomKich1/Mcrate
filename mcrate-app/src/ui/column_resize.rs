//! Ручки ширины боковых колонок: левой рейки и правой панели «Сейчас играет».
//!
//! Ширину считаем по положению курсора, а не накоплением сдвигов. Двойной щелчок возвращает ширину
//! по умолчанию. Геометрия полос и пределы ширины лежат в `window_layout`.

use egui::{Context, CursorIcon, Id, Rect, Sense, Ui};

use super::window_layout::{
    clamp_rail_wish, clamp_side_panel_wish, rail_handle_rect, rail_width_at, side_handle_rect, side_panel_width_at,
};
use crate::app::McrateApp;

/// За сколько секунд колонка доезжает до новой ширины при смене размера окна.
const FOLLOW_SECS: f32 = 0.18;

/// Что узнали о ручке за кадр.
struct HandleOutcome {
    /// Где сейчас стоит линия границы (по курсору с поправкой на захват), пока ручку тянут.
    edge_x: Option<f32>,
    /// Ручку дважды щёлкнули: вернуть ширину по умолчанию.
    reset: bool,
    /// Ручку сейчас тянут.
    dragging: bool,
}

/// Ручка в полосе `strip`. Смещение точки захвата относительно линии запоминаем при нажатии, чтобы граница не прыгала
/// под курсор, а у предела ширины область не «уплывала» от курсора. `id` у каждой ручки свой (`Id::unique`).
fn handle(ui: &mut Ui, id: Id, strip: Rect) -> HandleOutcome {
    let resp = ui.interact(strip, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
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
    HandleOutcome { edge_x, reset: resp.double_clicked(), dragging: resp.dragged() }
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
    /// Невидимые ручки обеих колонок (курсор «двусторонняя стрелка»).
    /// Звать в конце раскладки, после рейки, содержимого и правой панели: ручка регистрируется
    /// последней и поэтому получает мышь раньше всего, что лежит под ней. Выбранную ширину запоминаем в настройках.
    pub(crate) fn column_handles(&mut self, ui: &mut Ui, full: Rect, (rail_width, side_width): (f32, f32)) {
        let strip = rail_handle_rect(full, rail_width);
        let rail = handle(ui, Id::unique("rail_resize_handle"), strip);
        if let Some(x) = rail.edge_x {
            self.prefs.rail_width = Some(clamp_rail_wish(rail_width_at(full, x)));
        }
        if rail.reset {
            self.prefs.rail_width = None;
        }

        let strip = side_handle_rect(full, side_width);
        let side = handle(ui, Id::unique("side_panel_resize_handle"), strip);
        if let Some(x) = side.edge_x {
            self.prefs.side_panel_width = Some(clamp_side_panel_wish(side_panel_width_at(full, x)));
        }
        if side.reset {
            self.prefs.side_panel_width = None;
        }
        ui.ctx().data_mut(|d| d.insert_temp(dragging_key(), rail.dragging || side.dragging));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
