//! Подвижная линза: в покое тональная подложка, при захвате и переходе — оптика ручки громкости.
use super::anim::{DEFAULT_SPATIAL, spring_to};
use crate::theme::{Theme, with_alpha};
use egui::{Color32, CursorIcon, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

fn closest(rects: &[Rect], x: f32) -> usize {
    rects.iter().position(|r| r.contains(pos2(x, r.center().y))).unwrap_or_else(|| {
        rects
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (a.center().x - x).abs().total_cmp(&(b.center().x - x).abs()))
            .map_or(0, |(i, _)| i)
    })
}

/// Указатель двигает только линзу. Действие выполняется один раз при отпускании.
/// Координаты локальные: прокрутка и движение окна не запускают пружину заново.
pub(super) fn selector<'a>(
    ui: &Ui,
    theme: &Theme,
    id: Id,
    rects: &[Rect],
    selected: usize,
    label: impl Fn(usize) -> Option<&'a str>,
) -> Option<usize> {
    let first = *rects.first()?;
    let area = first.union(*rects.last()?);
    let vertical = rects.len() > 1 && (rects[1].center().y - first.center().y).abs() > first.height() * 0.5;
    let mut clicked = None;
    let mut drag = None;
    let mut held = false;
    for (i, &rect) in rects.iter().enumerate() {
        let Some(name) = label(i) else { continue };
        let resp = ui.interact(rect, id.with(i), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), i == selected, name));
        held |= resp.is_pointer_button_down_on();
        if resp.hovered() && !resp.is_pointer_button_down_on() {
            ui.painter().add(super::ripple::hover_light(ui.ctx(), theme, rect, rect.height() * 0.5, 0.68));
        }
        if resp.clicked() {
            clicked = Some(i);
        }
        if (resp.dragged() || resp.drag_stopped())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let hit = if vertical {
                rects
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| (a.center().y - pos.y).abs().total_cmp(&(b.center().y - pos.y).abs()))
                    .map_or(0, |(i, _)| i)
            } else {
                closest(rects, pos.x)
            };
            if label(hit).is_some() {
                if resp.drag_stopped() {
                    if area.expand(12.0).contains(pos) {
                        clicked = Some(hit);
                    }
                } else {
                    drag = Some((hit, if vertical { pos.y } else { pos.x }));
                }
            }
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(rect.shrink(1.0), rect.height() * 0.5, Stroke::new(1.5, theme.palette.primary), StrokeKind::Inside);
        }
    }
    let target = rects[drag.map(|(i, _)| i).or(clicked).unwrap_or(selected).min(rects.len() - 1)];
    let still = theme.settings.reduce_motion;
    let motion = (DEFAULT_SPATIAL, 0.05, still || drag.is_some());
    let goal = drag.map_or(if vertical { target.center().y } else { target.center().x }, |(_, x)| x)
        - if vertical { area.top() } else { area.left() };
    let x = spring_to(ui.ctx(), id.with("position"), goal, motion);
    let w = spring_to(ui.ctx(), id.with("width"), target.width(), (DEFAULT_SPATIAL, 0.05, still));
    let touch = ui.ctx().animate_bool_with_time(id.with("lift"), held, if still { 0.0 } else { 0.13 });
    let stretch = if still { 0.0 } else { ((goal - x).abs() * 0.22).min(w * 0.24) };
    let lift = touch.max(((goal - x).abs() / 12.0).min(1.0));
    let width = (w - 6.0 + if vertical { 0.0 } else { stretch } + 8.0 * lift).clamp(1.0, area.width().max(1.0));
    let height = (target.height() - 6.0 + 10.0 * lift + if vertical { stretch.min(12.0) } else { -stretch * 0.10 }).max(1.0);
    let center = if vertical {
        pos2(area.center().x, area.top() + x.clamp(height * 0.5, (area.height() - height * 0.5).max(height * 0.5)))
    } else {
        pos2(area.left() + x.clamp(width * 0.5, (area.width() - width * 0.5).max(width * 0.5)), area.center().y)
    };
    let lens = Rect::from_center_size(center, vec2(width, height));
    let p = &theme.palette;
    let fill = if p.dark { with_alpha(p.on_surface, 42) } else { Color32::from_white_alpha(196) };
    ui.painter().rect_filled(lens.translate(vec2(0.0, 1.0)), height * 0.5, Color32::from_black_alpha(if p.dark { 18 } else { 12 }));
    ui.painter().rect_filled(lens, height * 0.5, fill);
    let track = if vertical { target } else { area };
    let color = with_alpha(p.surface_container_high, 180);
    crate::theme::glass::track_lens(ui, theme, lens, track, (color, color), lift);
    clicked.filter(|i| *i != selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    #[test]
    fn dragging_commits_only_on_release_and_cancel_keeps_selection() {
        let theme = Theme::new(&Default::default());
        for (end_y, expected) in [(30.0, Some(2)), (120.0, None)] {
            let ctx = egui::Context::default();
            let rects = [10.0, 100.0, 190.0].map(|x| Rect::from_min_size(pos2(x, 10.0), vec2(84.0, 40.0)));
            let mut result = None;
            for frame in 0..6 {
                let pos = if frame < 3 { pos2(40.0, 30.0) } else { pos2(216.0, end_y) };
                let mut input = RawInput::default();
                input.events.push(Event::PointerMoved(pos));
                if matches!(frame, 2 | 5) {
                    input.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut output = ctx.run_ui(input, |ui| {
                    result = selector(ui, &theme, Id::unique("test_lens"), &rects, 0, |i| Some(["a", "b", "c"][i]));
                });
                output.textures_delta.clear();
                if frame < 5 {
                    assert!(result.is_none());
                }
            }
            assert_eq!(result, expected);
        }
    }
}
