//! Одна линза на список. В GPU-снимок попадают только видимые строки, без повторной обработки ввода.
use super::*;
use crate::ui::anim::{SpringToken, spring_to};
use egui::{Id, PointerButton};

#[derive(Clone)]
struct Snapshot {
    clip: Rect,
    compact: bool,
    rows: Vec<(Rect, Entry, bool)>,
}
fn snapshot_id() -> Id {
    Id::unique("library_lens_backdrop")
}

impl McrateApp {
    pub(crate) fn rail_backdrop(&self, ui: &mut Ui, theme: &Theme) {
        let Some(s) = ui.ctx().data(|d| d.get_temp::<Snapshot>(snapshot_id())) else { return };
        ui.scope_builder(egui::UiBuilder::new().max_rect(s.clip), |ui| {
            ui.shrink_clip_rect(s.clip);
            ui.painter().rect_filled(
                s.clip,
                0.0,
                theme.pane_color(theme.palette.surface_container_low, theme.palette.surface_container_low),
            );
            for (rect, entry, selected) in s.rows {
                let cover = if s.compact { rect } else { rect.shrink(ROW_INSET).with_max_x(rect.left() + ROW_INSET + COVER_SIZE) };
                self.paint_entry_cover(ui, theme, &entry, cover);
                if !s.compact {
                    paint_row_text(ui, theme, &entry, (rect, cover.right() + TEXT_GAP), selected);
                }
            }
        });
    }
}

pub(super) fn reset(ui: &Ui) {
    ui.ctx().data_mut(|d| d.remove::<Snapshot>(snapshot_id()));
}

pub(super) fn select(ui: &mut Ui, theme: &Theme, compact: bool, rows: &[(&Entry, egui::Response, bool)]) -> Option<Target> {
    let id = Id::unique(("library_lens", compact));
    let (pressed, down, released, pos, cancel) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer.interact_pos(),
            !i.focused || i.key_pressed(egui::Key::Escape),
        )
    });
    let start = pressed && rows.iter().any(|(_, r, _)| r.is_pointer_button_down_on() || r.clicked_by(PointerButton::Primary));
    let captured = !cancel && (start || ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false));
    ui.ctx().data_mut(|d| d.insert_temp(id, captured && down));
    let clip = ui.clip_rect();
    let under = pos
        .filter(|&p| captured && clip.contains(p))
        .and_then(|p| rows.iter().find(|(_, r, _)| r.rect.expand(if compact { 5.0 } else { ROW_GAP * 0.5 }).contains(p)));
    let pick = if released && captured {
        under.map(|(entry, ..)| entry.target)
    } else {
        rows.iter().find(|(_, r, _)| r.clicked() && !r.clicked_by(PointerButton::Primary)).map(|(entry, ..)| entry.target)
    };
    let key = id.with("rect");
    let last = ui.ctx().data(|d| d.get_temp::<Rect>(key));
    let current = rows.iter().find(|(_, _, s)| *s).map(|(_, r, _)| r.rect);
    let destination = pick.and_then(|t| rows.iter().find(|(e, ..)| e.target == t)).map(|(_, r, _)| r.rect);
    let Some(target) = destination.or_else(|| under.map(|(_, r, _)| r.rect)).or(last) else { return pick };
    let reduced = theme.settings.reduce_motion;
    let now = ui.input(|i| i.time);
    let pulse = id.with("click_lift");
    if (start || pick.is_some()) && !reduced {
        ui.ctx().data_mut(|d| {
            if last.is_none() {
                d.insert_temp(id.with("y"), (current.unwrap_or(target).center().y, 0.0_f32));
            }
            d.insert_temp(pulse, now + 0.19);
        });
    }
    let y = spring_to(ui.ctx(), id.with("y"), target.center().y, (SpringToken { stiffness: 580.0, ratio: 0.83 }, 0.05, reduced));
    let pulse_active = !reduced && ui.ctx().data(|d| d.get_temp::<f64>(pulse)).is_some_and(|end| now < end);
    if pulse_active {
        ui.request_repaint();
    }
    let visible = !cancel && (under.is_some() && down || pulse_active || (target.center().y - y).abs() > 1.0);
    let amount = ui.ctx().animate_bool_with_time(id.with("held"), visible, if reduced { 0.0 } else { 0.16 });
    if amount < 0.001 && !visible {
        ui.ctx().data_mut(|d| d.remove::<Rect>(key));
        return pick;
    }
    ui.ctx().data_mut(|d| d.insert_temp(key, target));
    let stretch = if reduced { 0.0 } else { (target.center().y - y).abs().min(72.0) * 0.12 };
    let rect = Rect::from_center_size(pos2(target.center().x, y), target.size())
        .expand2(vec2(if compact { 4.0 } else { -1.0 }, 3.0 + stretch) * amount);
    let radius = if compact { COVER_RADIUS + 5.0 } else { rect.height() * 0.5 };
    let mut overlay = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    overlay.multiply_opacity(amount);
    if theme.settings.glass_reduce_transparency {
        overlay.painter().rect_stroke(rect, radius, egui::Stroke::new(2.5, theme.palette.primary), egui::StrokeKind::Inside);
    } else {
        let snapshot = Snapshot {
            clip,
            compact,
            rows: rows
                .iter()
                .filter(|(_, r, _)| r.rect.intersects(rect.expand(28.0)))
                .map(|(e, r, s)| (r.rect, (*e).clone(), *s))
                .collect(),
        };
        ui.ctx().data_mut(|d| d.insert_temp(snapshot_id(), snapshot));
        let mut style = crate::theme::glass::control_style(theme, false, radius);
        style.blur = style.blur.min(0.55);
        style.tint = crate::theme::with_alpha(theme.palette.surface_container_high, 18);
        style.refraction = style.refraction.min(6.0);
        style.edge_width = 8.0;
        style.adaptive_contrast = 0.0;
        style.shadow_radius = 10.0;
        style.shadow_offset = 3.0;
        egui_glass::paint_glass(&overlay, rect, &style);
    }
    pick
}

#[test]
fn moving_between_rows_selects_only_on_release_in_both_widths() {
    use egui::{Event, Modifiers, RawInput};
    let entries = [Target::Liked, Target::Local].map(|target| Entry {
        target,
        kind: EntryKind::Collection,
        title: String::new(),
        subtitle: String::new(),
        pinned: false,
    });
    let theme = Theme::new(&Default::default());
    for compact in [false, true] {
        for (end, expected, click) in [(92.0, Some(Target::Local), false), (190.0, None, false), (92.0, Some(Target::Local), true)] {
            let ctx = egui::Context::default();
            for frame in 0..6 {
                let pos = pos2(30.0, if frame < 3 && !click { 30.0 } else { end });
                let mut raw = RawInput::default();
                raw.events.push(Event::PointerMoved(pos));
                if matches!(frame, 2 | 5) {
                    raw.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut picked = None;
                let mut output = ctx.run_ui(raw, |ui| {
                    let rows = entries
                        .iter()
                        .enumerate()
                        .map(|(i, e)| {
                            let rect =
                                Rect::from_min_size(pos2(10.0, 10.0 + i as f32 * 62.0), vec2(if compact { 40.0 } else { 200.0 }, 40.0));
                            (e, ui.interact(rect, Id::unique(i), Sense::click_and_drag()), i == 0)
                        })
                        .collect::<Vec<_>>();
                    picked = select(ui, &theme, compact, &rows);
                });
                output.textures_delta.clear();
                if click && frame == 2 {
                    let id = Id::unique(("library_lens", compact)).with("y");
                    let (y, _) = ctx.data(|d| d.get_temp::<(f32, f32)>(id)).unwrap();
                    assert!((30.0..92.0).contains(&y), "линза должна стартовать от текущего пункта: {y}");
                }
                assert_eq!(picked, if frame == 5 { expected } else { None });
            }
        }
    }
}
