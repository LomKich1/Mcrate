//! Закреплённые полосы вкладок поверх страницы (только Liquid Glass).
//! Страница не может преломлять саму себя, поэтому `glass_layout` вызывает `tab_glass_overlays` после страницы и до рейки.

use egui::Ui;

use crate::app::McrateApp;
use crate::theme::Theme;
use crate::ui::components::{TabsField, clear_tab_slots, paint_glass_tab_strip, take_tab_slots};
use crate::ui::home::LIKED_SCOPE_TABS;

impl McrateApp {
    /// Забывает полосы прошлого кадра. Вызывать в `glass_layout` до страницы, которая заказывает их заново.
    pub(crate) fn clear_tab_glass_slots(&self, ui: &Ui) {
        clear_tab_slots(ui.ctx());
    }

    /// Рисует закреплённые полосы вкладок, заказанные страницей, и передаёт экрану щелчок по вкладке.
    pub(crate) fn tab_glass_overlays(&mut self, ui: &mut Ui, theme: &Theme) {
        for slot in take_tab_slots(ui.ctx()) {
            if slot.opacity < 1.0 / 255.0 {
                continue;
            }
            let Some(index) = paint_glass_tab_strip(ui, theme, &slot) else { continue };
            match slot.field {
                // Клик не меняет область сразу: её применяет `refresh_filter` в следующем кадре.
                TabsField::LikedScope => {
                    self.liked_scope_pick.set(Some(LIKED_SCOPE_TABS[index].1));
                    ui.ctx().request_repaint(); // без запроса следующий кадр мог бы не прийти, пока мышь не двинется
                }
            }
        }
    }
}
