//! Списки поиска раскрываются поверх выдачи, не меняя высоту шапки.
use crate::icons::{self, Icon};
use crate::theme::{TextRole, Theme, with_alpha};
use crate::ui::{home::SCOPE_TABS, metrics::MENU_CORNER, ripple, settings, widgets::elided};
use egui::{
    Color32, CornerRadius, CursorIcon, FontId, Frame, Margin, Popup, PopupCloseBehavior, Rect, RectAlign, Role, Sense, Ui, Vec2,
    WidgetInfo, pos2, vec2,
};
use egui_material_icons::icons as mi;
use mcrate_core::ProviderKind;
use mcrate_providers::SearchScope;

/// Та же кривая, что у CollapsingState в настройках. Состояние Popup отвечает за Esc,
/// щелчки снаружи и взаимное исключение списков, а не за размещение содержимого в потоке.
fn dropdown(ui: &mut Ui, theme: &Theme, size: Vec2, label: &str, header: impl FnOnce(&mut Ui, Rect, Color32), body: impl FnOnce(&mut Ui)) {
    let id = ui.next_auto_id().with("search_dropdown");
    let open = ui.is_enabled() && Popup::is_id_open(ui.ctx(), id);
    let t = if theme.settings.reduce_motion { f32::from(open) } else { ui.ctx().animate_bool_responsive(id.with("expand"), open) };
    let button = settings::menu_button(ui, theme, size, t, header);
    button.widget_info(|| WidgetInfo::labeled(Role::Button, button.enabled(), label));
    if button.clicked() {
        Popup::toggle_id(ui.ctx(), id);
        ui.request_repaint();
    }
    let active = ui.is_enabled() && Popup::is_id_open(ui.ctx(), id);
    if !active && t <= 0.0 {
        return;
    }
    let width = size.x;
    let popup = Popup::from_response(&button)
        .id(id)
        .align(RectAlign::BOTTOM_START)
        .align_alternatives(&[])
        .gap(0.0)
        .width(width)
        .frame(Frame::NONE)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let popup = if active { popup.open_memory(None) } else { popup.open(true).interactable(false) };
    popup.show(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        let height_key = id.with("height");
        let height = ui.ctx().data(|d| d.get_temp::<f32>(height_key)).unwrap_or(10.0);
        let top = ui.cursor().top();
        let start = ui.cursor().left();
        let shown = if t >= 1.0 { f32::INFINITY } else { height * t };
        ui.shrink_clip_rect(Rect::from_min_size(pos2(start, top), vec2(width, shown)));
        let slot = ui.painter().add(egui::Shape::Noop);
        let rect = Frame::NONE
            .inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 8 })
            .show(ui, |ui| {
                ui.set_width(width - 16.0);
                if !active {
                    ui.disable();
                }
                body(ui);
            })
            .response
            .rect;
        ui.ctx().data_mut(|d| d.insert_temp(height_key, rect.height()));
        let fill = if theme.glass_active() { theme.palette.surface_container_high } else { theme.tonal_fill() };
        let corners = CornerRadius { nw: 0, ne: 0, sw: MENU_CORNER, se: MENU_CORNER };
        ui.painter().set(slot, egui::Shape::rect_filled(rect.with_max_y(rect.bottom().min(top + shown)), corners, fill));
    });
}

pub(super) fn source_picker(ui: &mut Ui, theme: &Theme, scope: SearchScope) -> Option<SearchScope> {
    let current = SCOPE_TABS.into_iter().find(|&(_, source)| source == scope).unwrap_or(SCOPE_TABS[0]);
    let mut picked = None;
    dropdown(
        ui,
        theme,
        vec2(196.0, 38.0),
        label(current),
        |ui, rect, fg| {
            paint_source(ui, theme, rect.shrink2(vec2(14.0, 0.0)).with_max_x(rect.right() - 30.0), current, fg);
        },
        |ui| {
            let fg = if theme.glass_active() { theme.palette.on_surface } else { theme.on_tonal() };
            let glass = theme.glass_active();
            if glass {
                let rows = SCOPE_TABS.map(|_| ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover()).0);
                let selected = SCOPE_TABS.iter().position(|e| e.1 == scope).unwrap_or(0);
                let chosen = super::liquid_selector::selector(ui, theme, ui.scope_id().with("source_lens"), &rows, selected, |i| {
                    Some(label(SCOPE_TABS[i]))
                });
                for (i, row) in rows.into_iter().enumerate() {
                    paint_source(ui, theme, row.shrink2(vec2(8.0, 0.0)).with_max_x(row.right() - 28.0), SCOPE_TABS[i], fg);
                    if i == chosen.unwrap_or(selected) {
                        icons::paint_centered(theme, ui.painter(), Icon::Checkmark, row.right_center() - vec2(15.0, 0.0), 18.0, fg);
                    }
                }
                if let Some(i) = chosen {
                    picked = Some(SCOPE_TABS[i].1);
                    ui.close();
                } else if ui.input(|i| i.pointer.primary_clicked() && i.pointer.interact_pos().is_some_and(|p| rows[selected].contains(p)))
                {
                    ui.close();
                }
                return;
            }
            for entry in SCOPE_TABS {
                let selected = entry.1 == scope;
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                response.widget_info(|| WidgetInfo::selected(Role::MenuItemRadio, response.enabled(), selected, label(entry)));
                if selected || response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(row, 12.0, with_alpha(fg, if selected { 26 } else { 16 }));
                }
                ripple::state_layer(ui, theme, ui.painter(), &response, row, 12.0);
                paint_source(ui, theme, row.shrink2(vec2(8.0, 0.0)).with_max_x(row.right() - 28.0), entry, fg);
                if selected {
                    icons::paint_centered(theme, ui.painter(), Icon::Checkmark, row.right_center() - vec2(15.0, 0.0), 18.0, fg);
                }
                if response.clicked() {
                    picked = (entry.1 != scope).then_some(entry.1);
                    ui.close();
                }
            }
        },
    );
    picked
}

fn label((name, scope): (&str, SearchScope)) -> &str {
    if scope == SearchScope::All { "Все источники" } else { name }
}

fn paint_source(ui: &Ui, theme: &Theme, rect: Rect, entry: (&str, SearchScope), color: Color32) {
    let icon = match entry.1 {
        SearchScope::All => mi::ICON_LANGUAGE,
        SearchScope::Only(ProviderKind::SoundCloud) => mi::ICON_CLOUD,
        SearchScope::Only(ProviderKind::YoutubeMusic) => mi::ICON_PLAY_CIRCLE,
        SearchScope::Only(ProviderKind::Deezer) => mi::ICON_EQUALIZER,
        SearchScope::Only(ProviderKind::Yandex) => mi::ICON_AUTO_AWESOME,
        SearchScope::Only(ProviderKind::Vk) => mi::ICON_HEADPHONES,
        SearchScope::Only(_) => mi::ICON_MUSIC_NOTE,
    };
    icons::paint_material(ui.painter(), icon, rect.left_center() + vec2(9.0, 0.0), 18.0, color);
    let font = FontId::proportional(theme.text_size(TextRole::LabelLarge));
    let text = elided(ui.painter(), label(entry), font, color, rect.width() - 24.0);
    ui.painter().galley(rect.left_center() + vec2(24.0, -text.size().y / 2.0), text, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    #[test]
    fn source_list_overlays_content_and_closes_on_selection() {
        for design in [crate::settings::Design::Material3, crate::settings::Design::LiquidGlass] {
            let ctx = egui::Context::default();
            let theme = Theme::new(&crate::settings::GraphicsSettings { design, ..Default::default() });
            let mut origin = egui::Pos2::ZERO;
            let mut after = None;
            let mut picked = None;
            for frame in 0..25 {
                let mut input = RawInput { time: Some(frame as f64 / 60.0), ..Default::default() };
                let pos = origin + vec2(60.0, if frame < 20 { 19.0 } else { 38.0 + 72.0 });
                input.events.push(Event::PointerMoved(pos));
                if matches!(frame, 2 | 3 | 21 | 22) {
                    input.events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: matches!(frame, 2 | 21),
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut output = ctx.run_ui(input, |ui| {
                    origin = ui.next_widget_position();
                    picked = source_picker(ui, &theme, SearchScope::All).or(picked);
                    let y = ui.next_widget_position().y;
                    assert_eq!(*after.get_or_insert(y), y);
                });
                output.textures_delta.clear();
                if frame == 18 {
                    assert!(Popup::is_any_open(&ctx));
                }
            }
            assert_eq!(picked, Some(SCOPE_TABS[1].1));
            assert!(!Popup::is_any_open(&ctx));
        }
    }
}
