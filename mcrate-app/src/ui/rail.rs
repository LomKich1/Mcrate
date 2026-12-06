//! Левая навигация.

use egui::{Align, Layout, Rect, Response, RichText, Sense, Shape, Ui, Vec2, layers::ShapeIdx, pos2, vec2};

use super::anim::spring_step;
use super::widgets::{COMPACT_ITEM_DIAMETER, IconButton, NavItem, cover_tile, icon_button, nav_item, press_rect};
use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::theme::Theme;

impl McrateApp {
    pub(crate) fn rail_view(&mut self, ui: &mut Ui, theme: &Theme, compact: bool) {
        ui.add_space(4.0);
        // «Сейчас играет» не отдельный раздел: пока он открыт, подсвечен пункт, с которого его открыли.
        let nav_view = if self.view == View::NowPlaying { self.view_before_np } else { self.view };
        let settings_active = nav_view.is_settings();
        if rail_header(ui, theme, compact, settings_active) {
            self.view = View::Settings; // из подэкрана вернёт на список разделов
        }
        ui.add_space(14.0);

        // Фон выбранного пункта: одна «пилюля», которая скользит между пунктами (как в демо). Место под
        // неё резервируем сейчас (Noop), чтобы она легла ПОД пункты, а нарисуем после, когда известны их позиции.
        // Подсветки от курсора нет: тёмная заливка появляется только пока кнопка мыши зажата (см. nav_item).
        let pill_slot = ui.painter().add(Shape::Noop);
        // Плейлисты в панели есть только у Liquid Glass (в узкой раскладке это обложки без подписей). Пока открыт
        // один из них, выделен он, а не «Библиотека»: две подсветки сразу читались бы как ошибка.
        let shelf = theme.glass_active();
        let playlist_owns_selection = shelf && self.rail_selected_playlist().is_some();
        let selected = self.rail_main_items(ui, theme, compact, (nav_view, playlist_owns_selection));

        // У Liquid Glass пилюли нет: выбранный пункт выдают цвет и шрифт (см. `widgets/nav.rs`).
        if !theme.glass_active() {
            paint_selection_pill(ui, theme, compact, pill_slot, selected);
        }
        if shelf && compact {
            self.rail_playlists_compact(ui, theme);
        } else if shelf {
            self.rail_playlists(ui, theme);
        }
    }
}

impl McrateApp {
    /// Разделы рейки («Главная», «Библиотека»). Возвращает выбранный пункт с его номером
    /// (храним весь ответ, а не только прямоугольник: пилюле нужны id и нажатие для сжатия).
    /// `(nav_view, playlist_owns_selection)`: раздел, с которого открыт экран, и признак того, что подсвечен плейлист в панели.
    fn rail_main_items(&mut self, ui: &mut Ui, theme: &Theme, compact: bool, (nav_view, playlist_owns_selection): (View, bool)) -> Option<(usize, Response)> {
        let mut selected = None;
        let items = [(View::Home, Icon::Home, "Главная"), (View::Collection, Icon::Library, "Библиотека")];
        for (idx, (view, icon, label)) in items.into_iter().enumerate() {
            // «Библиотека» подсвечена и на её подэкранах (в том числе «Локальная коллекция»).
            let is_sel = if view == View::Collection { nav_view.is_collection() && !playlist_owns_selection } else { nav_view == view };
            let resp = nav_item(ui, theme, &NavItem { icon, label, selected: is_sel, enabled: true, trailing: None }, compact);
            if is_sel {
                selected = Some((idx, resp.clone()));
            }
            if resp.clicked() {
                // Клик по «Главная» на самой главной закрывает открытый поиск (как Esc в поле); с других экранов просто ведёт на главную.
                let closed_search = view == View::Home && self.close_home_search();
                if !closed_search {
                    self.view = view;
                }
            }
        }
        selected
    }
}

/// Верх рейки: кнопка настроек (шестерёнка) стоит рядом со значком приложения. Возвращает true, если её нажали.
fn rail_header(ui: &mut Ui, theme: &Theme, compact: bool, settings_active: bool) -> bool {
    let mut open_settings = false;
    if compact {
        // Узкая панель: шестерёнка, под ней значок приложения по центру.
        ui.vertical_centered(|ui| {
            open_settings = icon_button(ui, theme, IconButton::new(Icon::Settings, 40.0, "Настройки").active(settings_active)).clicked();
            ui.add_space(4.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            cover_tile(ui, theme, rect, "mcrate", 13.0);
        });
    } else {
        let row_w = ui.available_width();
        ui.allocate_ui_with_layout(vec2(row_w, 44.0), Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(2.0);
            open_settings = icon_button(ui, theme, IconButton::new(Icon::Settings, 40.0, "Настройки").active(settings_active)).clicked();
            ui.add_space(2.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
            cover_tile(ui, theme, rect, "mcrate", 12.0);
            ui.label(RichText::new("Mcrate").size(22.0).strong());
        });
    }
    open_settings
}

/// Рисует пилюлю выбранного пункта в слоте `pill_slot` (он зарезервирован под пунктами) и двигает её пружиной.
/// Пока выбранного пункта нет (открыты настройки), состояние пилюли сбрасывается.
fn paint_selection_pill(ui: &mut Ui, theme: &Theme, compact: bool, pill_slot: ShapeIdx, selected: Option<(usize, Response)>) {
    // Физическая пружина совпадает с демо: stiffness=500, damping=34, mass=1.
    // При быстром переключении переносим скорость, поэтому индикатор продолжает
    // движение из текущего состояния и естественно разворачивается к новой цели.
    let id = ui.scope_id().with("rail_pill");
    if let Some((key, sel)) = selected {
        let target = sel.rect;
        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.064);
        let mut a: PillAnim =
            ui.ctx().data_mut(|d| d.get_temp(id)).unwrap_or(PillAnim { key, y: target.top(), velocity: 0.0, initialized: false });

        if !a.initialized {
            a.key = key;
            a.y = target.top();
            a.velocity = 0.0;
            a.initialized = true;
        } else if a.key != key {
            a.key = key;
        }

        let moving = spring_step(&mut a.y, &mut a.velocity, target.top(), dt);
        if moving {
            ui.ctx().request_repaint();
        } else {
            a.y = target.top();
            a.velocity = 0.0;
        }

        let (rect, indicator_radius) = indicator_shape(target, a.y, compact);
        // Сжатие: при нажатии на выбранный пункт пилюля уменьшается тем же приёмом, что и кнопки.
        // Пока пилюля едет к новому пункту, нажатие не применяем: после щелчка затухающее нажатие нового пункта
        // сжимало бы пилюлю там, где она ещё стоит, то есть на прошлом пункте.
        let shrink = if moving { target } else { press_rect(ui, sel.id, &sel, target) };
        let kx = shrink.width() / target.width();
        let ky = shrink.height() / target.height();
        let pressed_rect = Rect::from_center_size(rect.center(), vec2(rect.width() * kx, rect.height() * ky));

        if compact {
            // Узкая панель: круг вдавливается вместе со значком, как выбранная кнопка настроек.
            ui.painter().set(pill_slot, Shape::rect_filled(pressed_rect, pressed_rect.height() * 0.5, theme.selected_fill()));
        } else {
            ui.painter().set(pill_slot, Shape::rect_filled(rect, indicator_radius, theme.selected_fill()));
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, a));
    } else {
        // Выбранного пункта нет (открыты настройки): забываем положение пилюли. Иначе при возврате
        // на другой раздел она поехала бы от того пункта, что был выбран до настроек.
        ui.ctx().data_mut(|d| d.remove::<PillAnim>(id));
    }
}

/// Диаметр круглой пилюли выбора в узкой рейке: как у кнопки настроек и как круг, который нажимается у пункта.
const COMPACT_INDICATOR_DIAMETER: f32 = COMPACT_ITEM_DIAMETER;
/// Радиус скругления пилюли выбора в обычной рейке (пилюля повторяет форму пункта).
const INDICATOR_RADIUS: f32 = 24.0;

/// Прямоугольник и радиус пилюли выбора для пункта `target`, когда пружина довела её до высоты `y`.
/// В узкой рейке это круг диаметром `COMPACT_INDICATOR_DIAMETER` по центру пункта (иконка остаётся в его центре),
/// в обычной пилюля повторяет пункт целиком.
fn indicator_shape(target: Rect, y: f32, compact: bool) -> (Rect, f32) {
    if compact {
        let size = Vec2::splat(COMPACT_INDICATOR_DIAMETER);
        let top = y + (target.height() - size.y) * 0.5;
        (Rect::from_min_size(pos2(target.center().x - size.x * 0.5, top), size), COMPACT_INDICATOR_DIAMETER * 0.5)
    } else {
        (Rect::from_min_size(pos2(target.left(), y), target.size()), INDICATOR_RADIUS)
    }
}

/// Состояние пружинной анимации пилюли выбора.
#[derive(Clone, Copy)]
struct PillAnim {
    key: usize,
    y: f32,
    velocity: f32,
    initialized: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_indicator_is_a_circle_centered_on_the_item() {
        let target = Rect::from_min_size(pos2(8.0, 100.0), vec2(56.0, 48.0));
        let (rect, radius) = indicator_shape(target, 100.0, true);
        assert_eq!(rect.size(), Vec2::splat(COMPACT_INDICATOR_DIAMETER));
        assert_eq!(radius, COMPACT_INDICATOR_DIAMETER * 0.5, "радиус равен половине стороны, значит это круг");
        assert!((rect.center().x - target.center().x).abs() < 1e-4);
        assert!((rect.center().y - target.center().y).abs() < 1e-4);
    }

    #[test]
    fn compact_indicator_follows_the_spring_position() {
        let target = Rect::from_min_size(pos2(8.0, 100.0), vec2(56.0, 48.0));
        // Пока пружина не дошла до цели (y выше), круг стоит выше на ту же величину.
        let (rect, _) = indicator_shape(target, 70.0, true);
        assert!((rect.center().y - (target.center().y - 30.0)).abs() < 1e-4);
    }

    #[test]
    fn regular_indicator_repeats_the_item() {
        let target = Rect::from_min_size(pos2(16.0, 100.0), vec2(180.0, 48.0));
        let (rect, radius) = indicator_shape(target, 90.0, false);
        assert_eq!(rect.size(), target.size());
        assert_eq!(rect.left(), target.left());
        assert_eq!(rect.top(), 90.0);
        assert_eq!(radius, INDICATOR_RADIUS);
    }
}
