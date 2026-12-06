//! Стеклянные поля поиска и закреплённые полосы вкладок поверх страницы (только Liquid Glass).
//!
//! Страница не может преломлять саму себя (см. `widgets::search_glass`), поэтому поля поиска и полосы вкладок рисуются здесь:
//! `glass_layout` вызывает `search_glass_overlays` после страницы и до рейки, как `now_playing_glass_cards`.

use egui::Ui;

use crate::app::McrateApp;
use crate::theme::Theme;
use crate::ui::components::{TabsField, clear_tab_slots, paint_glass_tab_strip, take_tab_slots};
use crate::ui::home::{LIKED_SCOPE_TABS, SCOPE_TABS};
use crate::ui::widgets::{SearchField, clear_glass_search_slots, paint_glass_search, take_glass_search_slots};

impl McrateApp {
    /// Забывает поля и полосы прошлого кадра. Вызывать в `glass_layout` ДО страницы, которая заказывает их заново.
    pub(crate) fn clear_search_glass_slots(&self, ui: &Ui) {
        clear_glass_search_slots(ui.ctx());
        clear_tab_slots(ui.ctx());
    }

    /// Рисует поля поиска, заказанные страницей в этом кадре, и применяет их текст и клавиши Enter и Esc.
    pub(crate) fn search_glass_overlays(&mut self, ui: &mut Ui, theme: &Theme) {
        for slot in take_glass_search_slots(ui.ctx()) {
            // Слой страницы, растворившийся при смене экрана: поле под него не рисуем.
            if slot.opacity < 1.0 / 255.0 {
                continue;
            }
            // Правим копию и возвращаем её, только если текст изменился: так `McrateApp` видит правку один раз.
            let mut text = self.search_text(slot.field).clone();
            let response = paint_glass_search(ui, theme, &slot, &mut text);
            if text != *self.search_text(slot.field) {
                *self.search_text_mut(slot.field) = text;
            }
            match slot.field {
                SearchField::Home => self.home_search_keys(ui, &response),
                SearchField::Collection => {}
            }
        }
    }

    /// Рисует закреплённые полосы вкладок, заказанные страницей, и передаёт экрану щелчок по вкладке.
    pub(crate) fn tab_glass_overlays(&mut self, ui: &mut Ui, theme: &Theme) {
        for slot in take_tab_slots(ui.ctx()) {
            if slot.opacity < 1.0 / 255.0 {
                continue;
            }
            let Some(index) = paint_glass_tab_strip(ui, theme, &slot) else { continue };
            match slot.field {
                TabsField::HomeScope => self.pick_home_scope(ui.ctx(), SCOPE_TABS[index].1),
                // Клик не меняет область сразу: её применяет `refresh_filter` в следующем кадре.
                TabsField::LikedScope => {
                    self.liked_scope_pick.set(Some(LIKED_SCOPE_TABS[index].1));
                    ui.ctx().request_repaint(); // без запроса следующий кадр мог бы не прийти, пока мышь не двинется
                }
            }
        }
    }

    fn search_text(&self, field: SearchField) -> &String {
        match field {
            SearchField::Home => &self.home_query,
            SearchField::Collection => &self.search,
        }
    }

    fn search_text_mut(&mut self, field: SearchField) -> &mut String {
        match field {
            SearchField::Home => &mut self.home_query,
            SearchField::Collection => &mut self.search,
        }
    }
}
