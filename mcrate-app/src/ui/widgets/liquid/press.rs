//! Liquid Glass: нажатие приподнимает поверхность, область попадания остаётся на месте.
use crate::ui::anim::{SpringToken, spring_to};
use egui::{Id, Rect, Response, Ui, vec2};

const LIFT: SpringToken = SpringToken { stiffness: 880.0, ratio: 0.72 };
const SETTLE: SpringToken = SpringToken { stiffness: 520.0, ratio: 0.78 };

pub(super) fn amount(ui: &Ui, id: Id, resp: &Response, reduced: bool) -> f32 {
    let now = ui.input(|i| i.time);
    let key = id.with("liquid_press_until");
    let down = resp.is_pointer_button_down_on();
    let until = ui.ctx().data(|d| d.get_temp::<f64>(key));
    if !down && !resp.clicked() && until.is_none() {
        return 0.0;
    }
    let until = if down || resp.clicked() {
        let end = now + if down { 0.035 } else { 0.078 };
        ui.ctx().data_mut(|d| d.insert_temp(key, end));
        end
    } else {
        until.unwrap_or(now)
    };
    let active = down || now < until;
    if !down && active {
        ui.request_repaint();
    }
    let motion = id.with("liquid_lift");
    if !reduced && ui.ctx().data(|d| d.get_temp::<(f32, f32)>(motion)).is_none() {
        ui.ctx().data_mut(|d| d.insert_temp(motion, (0.0_f32, 0.0_f32)));
    }
    let t = spring_to(ui.ctx(), motion, f32::from(active), (if active { LIFT } else { SETTLE }, 0.002, reduced));
    if t == 0.0 && !active {
        ui.ctx().data_mut(|d| {
            d.remove::<f64>(key);
            d.remove::<(f32, f32)>(motion);
        });
    }
    t.clamp(0.0, 1.08)
}

pub(super) fn raised(rect: Rect, t: f32) -> Rect {
    let side = rect.size().max_elem();
    let gain = if side <= 64.0 {
        0.065
    } else if side <= 230.0 {
        0.034
    } else {
        0.018
    };
    let pad = |d: f32| (d * gain).min(4.0) * t;
    rect.expand2(vec2(pad(rect.width()), pad(rect.height())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lift_keeps_the_center_and_limits_wide_buttons() {
        for w in [36.0, 150.0, 1100.0] {
            let rest = Rect::from_min_size(egui::pos2(30.0, 50.0), vec2(w, 40.0));
            let shown = raised(rest, 1.0);
            assert_eq!(raised(rest, 0.0), rest);
            assert!(shown.contains_rect(rest) && shown.width() > rest.width());
            assert!(shown.center().distance(rest.center()) < 0.001 && shown.width() <= w + 8.0);
        }
    }
}
