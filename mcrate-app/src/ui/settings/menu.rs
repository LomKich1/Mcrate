//! Окно меню настроек: шапка с названием и кнопкой закрытия, слева список разделов, справа содержимое выбранного.
//!
//! Это не экран (`View`), а окно поверх приложения: оно не попадает в историю переходов, закрывается крестиком,
//! Esc или щелчком по затемнению. Вид зависит от темы:
//! - Material 3: плотная поверхность с контуром, выбранный раздел подсвечен тональной плашкой, вверху раздела
//!   карточка с названием;
//! - Liquid Glass: обычное «яблочное» окно без стекла: цветные плитки у разделов, выбранный раздел залит акцентом,
//!   крупный заголовок вместо карточки.
//!
//! Содержимое разделов общее (`screens.rs`, `profile.rs`, `more.rs`), здесь только каркас.

use egui::{
    Align, Align2, Color32, Context, CornerRadius, CursorIcon, Direction, FontId, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Stroke, Ui, UiBuilder, Vec2, pos2, scroll_area::ScrollBarVisibility, vec2,
};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons as mi;

use super::apple::{paint_tile, tile_color};
use super::controls::paint_symbol;
use crate::app::McrateApp;
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};
use crate::ui::components::fading_modal_frame;
use crate::ui::layout::{Bleed, pane_scroll, scroll_end_padding, wheel_scroll_area};
use crate::ui::ripple::{LayerArea, press_sparkles};
use crate::ui::side_panel::dialog_fade;
use crate::ui::widgets::{glide_begin, press_content, press_layout, press_rect};

/// Наибольшая ширина и высота окна, px. Как на макете: окно не растягивается на весь большой монитор.
const MENU_MAX_SIZE: (f32, f32) = (1020.0, 860.0);
/// Наименьшая ширина и высота окна, px: меньше раздел уже нечитаем.
const MENU_MIN_SIZE: (f32, f32) = (320.0, 360.0);
/// Сколько места оставляем между окном и краем приложения, px.
const MENU_SCREEN_MARGIN: f32 = 48.0;
/// Ширина списка разделов, px.
const SIDEBAR_WIDTH: f32 = 272.0;
/// Ширина списка разделов в узком окне: остаются только значки, px.
const SIDEBAR_COMPACT_WIDTH: f32 = 72.0;
/// Окно уже этой ширины показывает список разделов только значками, px.
const COMPACT_BELOW: f32 = 800.0;
/// Отступ списка разделов от краёв его области, px.
const SIDEBAR_PAD: f32 = 12.0;
/// Зазор между пунктами списка разделов, px.
const NAV_GAP: f32 = 4.0;
/// Поля содержимого раздела слева и справа, px.
const CONTENT_PAD: i8 = 24;
/// Сторона цветной плитки раздела в «яблочном» списке, px.
const NAV_TILE: f32 = 28.0;

/// Раздел меню настроек. Порядок в `ALL` это порядок в списке слева.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SettingsSection {
    General,
    Profile,
    Personalization,
    Playback,
    Privacy,
    Performance,
    Integrations,
    Storage,
    /// Скрыт из меню, пока в нём только «скоро» (нужен сервер). Вернуть: добавить в `ALL`.
    #[allow(dead_code)]
    Account,
    About,
}

impl SettingsSection {
    pub(crate) const ALL: [SettingsSection; 9] = [
        Self::General,
        Self::Profile,
        Self::Personalization,
        Self::Playback,
        Self::Privacy,
        Self::Performance,
        Self::Integrations,
        Self::Storage,
        Self::About,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => "Общее",
            Self::Profile => "Профиль",
            Self::Personalization => "Персонализация",
            Self::Playback => "Воспроизведение",
            Self::Privacy => "Приватность",
            Self::Performance => "Производительность",
            Self::Integrations => "Интеграции",
            Self::Storage => "Хранилище и кеш",
            Self::Account => "Аккаунт",
            Self::About => "О приложении",
        }
    }

    fn icon(self) -> MaterialIcon {
        match self {
            Self::General => mi::ICON_SETTINGS,
            Self::Profile => mi::ICON_PERSON,
            Self::Personalization => mi::ICON_PALETTE,
            Self::Playback => mi::ICON_MUSIC_NOTE,
            Self::Privacy => mi::ICON_LOCK_PERSON,
            Self::Performance => mi::ICON_SPEED,
            Self::Integrations => mi::ICON_SETTINGS_INPUT_COMPONENT,
            Self::Storage => mi::ICON_STORAGE,
            Self::Account => mi::ICON_WORKSPACE_PREMIUM,
            Self::About => mi::ICON_INFO,
        }
    }

    /// Номер раздела в списке: от него зависит цвет плитки в «яблочном» виде и ключ прокрутки.
    fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// Цвета и размеры окна в текущей теме.
struct Style {
    /// «Яблочный» вид (Liquid Glass), иначе Material 3.
    apple: bool,
    window: Color32,
    sidebar: Color32,
    /// Тонкие линии: под шапкой и между списком и содержимым.
    line: Color32,
    /// Заливка и цвет текста выбранного раздела.
    selected: Color32,
    selected_text: Color32,
    /// Скругление окна, px.
    radius: u8,
    header_h: f32,
    /// Прозрачность затемнения за окном (0..255).
    scrim: u8,
}

fn style(theme: &Theme) -> Style {
    let p = &theme.palette;
    if theme.glass_active() {
        // Окно темнее плашек групп, а боковая колонка чуть отличается от окна, как в «Системных настройках» macOS.
        let (window, sidebar) =
            if p.dark { (p.surface_container_low, p.surface_container) } else { (p.surface_container, p.surface_container_high) };
        Style {
            apple: true,
            window,
            sidebar,
            line: with_alpha(p.outline_variant, 140),
            selected: p.primary,
            selected_text: p.on_primary,
            radius: 14,
            header_h: 56.0,
            scrim: 80,
        }
    } else {
        Style {
            apple: false,
            window: p.surface_container,
            sidebar: p.surface_container,
            line: with_alpha(p.outline_variant, 120),
            selected: p.surface_container_highest,
            selected_text: p.on_surface,
            radius: theme.shape_radius(ShapeRole::ExtraLarge),
            header_h: 76.0,
            scrim: 82,
        }
    }
}

/// Размер окна при размере приложения `screen`.
fn menu_size(screen: Rect) -> Vec2 {
    let w = (screen.width() - 2.0 * MENU_SCREEN_MARGIN).clamp(MENU_MIN_SIZE.0, MENU_MAX_SIZE.0);
    let h = (screen.height() - 2.0 * MENU_SCREEN_MARGIN).clamp(MENU_MIN_SIZE.1, MENU_MAX_SIZE.1);
    vec2(w, h)
}

impl McrateApp {
    /// Открывает меню настроек на разделе `section`.
    pub(crate) fn open_settings(&mut self, section: SettingsSection) {
        self.settings_menu = Some(section);
    }

    /// Рисует меню, пока оно открыто или гаснет после закрытия. Зовётся раз за кадр поверх приложения, рядом с остальными окнами.
    pub(crate) fn show_settings_menu(&mut self, ctx: &Context, theme: &Theme) {
        let open = self.settings_menu.is_some();
        let fade = dialog_fade(ctx, theme, "settings_menu", open);
        if fade <= 0.0 {
            return; // закрыто и уже погасло
        }
        // Пока меню гаснет, раздел уже не хранится в `settings_menu`: берём последний показанный.
        let section_id = Id::unique("settings_menu_last_section");
        let mut section =
            self.settings_menu.or_else(|| ctx.data(|d| d.get_temp::<SettingsSection>(section_id))).unwrap_or(SettingsSection::General);
        let st = style(theme);
        let size = menu_size(ctx.content_rect());
        // Обводка только у «яблочного» окна; в Material 3 окно отделяет от приложения затемнение.
        let outline = if st.apple { Stroke::new(1.0, st.line) } else { Stroke::NONE };
        let frame = Frame::new().fill(st.window).corner_radius(st.radius).stroke(outline);
        // Размытие только в Material 3 с непрозрачным окном; фигуру под затемнение кладёт `fading_modal_frame`.
        let underlay =
            if st.apple || theme.window_backdrop_active() { egui::Shape::Noop } else { self.blur.shape(ctx.content_rect(), fade) };
        ctx.data_mut(|d| d.insert_temp(Id::unique(("modal_underlay", "settings_menu")), underlay));
        let out = fading_modal_frame(ctx, ("settings_menu", fade), (frame, st.scrim), |ui| {
            self.settings_menu_body(ui, theme, &st, size, &mut section).then_some(())
        });
        if !open {
            return; // меню гаснет: щелчки и Esc ему уже не нужны
        }
        // Esc и щелчок по затемнению закрывают меню; пока поверх него открыто другое окно, Esc достаётся ему.
        // Alt+Tab и возврат в окно закрывать меню не должны (см. `input_settled`).
        let dismissed = out.dismissed && input_settled(ctx);
        if out.inner.is_some() || dismissed {
            self.settings_menu = None;
        } else {
            self.settings_menu = Some(section);
        }
        ctx.data_mut(|d| d.insert_temp(section_id, section));
    }

    /// Каркас окна. Возвращает `true`, если нажали на крестик.
    fn settings_menu_body(&mut self, ui: &mut Ui, theme: &Theme, st: &Style, size: Vec2, section: &mut SettingsSection) -> bool {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        // Пустое место окна само нажатия не ловит: без этой области щелчок по нему уходил бы в затемнение и закрывал меню.
        ui.interact(rect, ui.make_persistent_id("settings_card"), Sense::click_and_drag());

        let compact = size.x < COMPACT_BELOW;
        let side_w = if compact { SIDEBAR_COMPACT_WIDTH } else { SIDEBAR_WIDTH };
        let header = Rect::from_min_size(rect.min, vec2(size.x, st.header_h));
        let sidebar = Rect::from_min_max(pos2(rect.left(), header.bottom()), pos2(rect.left() + side_w, rect.bottom()));
        let content = Rect::from_min_max(pos2(sidebar.right(), header.bottom()), rect.max);

        let painter = ui.painter().clone();
        let corner = CornerRadius { nw: 0, ne: 0, sw: st.radius, se: 0 };
        painter.rect_filled(sidebar, corner, st.sidebar);
        // Разделительные линии только у «яблочного» вида; у Material 3 области разделены отступами и тоном без линий.
        if st.apple {
            let line = Stroke::new(1.0, st.line);
            painter.line_segment([pos2(rect.left(), header.bottom()), pos2(rect.right(), header.bottom())], line);
            painter.line_segment([pos2(sidebar.right(), sidebar.top()), pos2(sidebar.right(), sidebar.bottom())], line);
        }

        let closed = menu_header(ui, theme, st, header);

        ui.scope_builder(UiBuilder::new().max_rect(sidebar.shrink(SIDEBAR_PAD)), |ui| {
            // Та же прокрутка колесом, что у списков левой и правой панелей; полосы нет, список короткий.
            let area = ScrollArea::vertical().auto_shrink([false, false]).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            wheel_scroll_area(ui, "settings_sidebar", area, |area, ui| {
                area.show(ui, |ui| {
                    crate::ui::autoscroll::apply_to_area(ui);
                    ui.spacing_mut().item_spacing.y = NAV_GAP;
                    for item in SettingsSection::ALL {
                        if nav_item(ui, theme, st, (item, item == *section, compact)) {
                            *section = item;
                        }
                    }
                })
            });
        });

        ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
            // Прокрутка как на экранах «Понравившиеся» и «Библиотека»: `pane_scroll` (колесо со сглаживанием, полоса
            // с отступами от скруглённых углов). Свой id у каждого раздела, чтобы смещения не переезжали между ними.
            let key = ("settings_content", section.index());
            ui.push_id(key, |ui| {
                let area = ScrollArea::vertical().id_salt(key).auto_shrink([false, false]);
                pane_scroll(ui, Bleed::default(), area, |area, ui| {
                    area.show(ui, |ui| {
                        crate::ui::autoscroll::apply_to_area(ui);
                        Frame::new().inner_margin(Margin::symmetric(CONTENT_PAD, 0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add_space(20.0);
                            section_header(ui, theme, st, *section);
                            self.settings_section_content(ui, theme, *section);
                        });
                        scroll_end_padding(ui, 12.0);
                    })
                });
            });
        });
        closed
    }

    /// Содержимое раздела.
    fn settings_section_content(&mut self, ui: &mut Ui, theme: &Theme, section: SettingsSection) {
        match section {
            SettingsSection::General => self.settings_general_content(ui, theme),
            SettingsSection::Profile => self.settings_profile_content(ui, theme),
            SettingsSection::Personalization => self.settings_personalization_content(ui, theme),
            SettingsSection::Playback => self.settings_playback_content(ui, theme),
            SettingsSection::Privacy => self.settings_privacy_content(ui, theme),
            SettingsSection::Performance => self.settings_performance_content(ui, theme),
            SettingsSection::Integrations => self.settings_integrations_content(ui, theme),
            SettingsSection::Storage => self.settings_storage_content(ui, theme),
            SettingsSection::Account => self.settings_account_content(ui, theme),
            SettingsSection::About => self.settings_about_content(ui, theme),
        }
    }
}

/// Шапка: название окна (Material 3 слева, «яблочное» по центру) и круглая кнопка закрытия справа.
/// Возвращает `true`, если нажали на крестик.
fn menu_header(ui: &mut Ui, theme: &Theme, st: &Style, header: Rect) -> bool {
    let p = &theme.palette;
    let title = RichText::new("Настройки").size(theme.text_size(TextRole::TitleLarge)).strong().color(p.on_surface);
    let (area, layout) = if st.apple {
        (header, Layout::centered_and_justified(Direction::LeftToRight))
    } else {
        (header.shrink2(vec2(28.0, 0.0)), Layout::left_to_right(Align::Center))
    };
    ui.scope_builder(UiBuilder::new().max_rect(area).layout(layout), |ui| {
        ui.label(title);
    });

    let diameter = if st.apple { 28.0 } else { 40.0 };
    let center = pos2(header.right() - 20.0 - diameter * 0.5, header.center().y);
    let hit = Rect::from_center_size(center, vec2(diameter, diameter));
    let resp = ui.interact(hit, ui.make_persistent_id("settings_close"), Sense::click());
    let fill = if st.apple {
        with_alpha(p.on_surface, if resp.hovered() { 44 } else { 26 })
    } else if resp.hovered() {
        p.surface_container_highest
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().circle_filled(center, diameter * 0.5, fill);
    let glyph = if st.apple { 16.0 } else { 22.0 };
    paint_symbol(ui.painter(), mi::ICON_CLOSE, center, glyph, p.on_surface_variant);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Закрыть"));
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Пункт списка разделов. `(раздел, выбран ли он, узкий ли список)`. Возвращает `true`, если нажали.
fn nav_item(ui: &mut Ui, theme: &Theme, st: &Style, (section, selected, compact): (SettingsSection, bool, bool)) -> bool {
    let p = &theme.palette;
    let height = if st.apple { 40.0 } else { 48.0 };
    let (base, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    // При нажатии плашка вдавливается, как остальные элементы приложения (`widgets/press.rs`).
    let plate = press_rect(ui, resp.id, &resp, base);
    let radius = if st.apple { 10.0 } else { 14.0 };
    if selected {
        ui.painter().rect_filled(plate, radius, st.selected);
    } else if resp.hovered() {
        ui.painter().rect_filled(plate, radius, with_alpha(p.on_surface, 12));
    }
    // Крапинки нажатия лежат над плашкой и под значком с текстом, как в строках настроек.
    let wave_slot = glide_begin(ui);
    press_sparkles(ui, theme, wave_slot, &resp, LayerArea { rect: plate, corner: radius.into() });

    let (area, shift) = press_layout(theme, base, plate);
    press_content(ui, shift, |ui| {
        let color = if selected { st.selected_text } else { p.on_surface };
        let painter = ui.painter().with_clip_rect(area);
        let cy = area.center().y;
        let font = FontId::proportional(theme.text_size(TextRole::BodyLarge));
        if st.apple {
            let tile_x = if compact { area.center().x } else { area.left() + 8.0 + NAV_TILE * 0.5 };
            paint_tile(ui, pos2(tile_x, cy), NAV_TILE, tile_color(section.index()), section.icon());
            if !compact {
                painter.text(pos2(area.left() + 8.0 + NAV_TILE + 10.0, cy), Align2::LEFT_CENTER, section.title(), font, color);
            }
        } else {
            let icon_x = if compact { area.center().x } else { area.left() + 16.0 + 11.0 };
            paint_symbol(&painter, section.icon(), pos2(icon_x, cy), 24.0, color);
            if !compact {
                painter.text(pos2(area.left() + 16.0 + 22.0 + 14.0, cy), Align2::LEFT_CENTER, section.title(), font, color);
            }
        }
    });

    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, section.title()));
    let resp = if compact { crate::ui::tooltip::tip(resp, theme, section.title()) } else { resp };
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Верх раздела. Material 3: карточка с контуром, названием, пояснением и значком справа. Liquid Glass: крупный
/// заголовок и пояснение под ним.
fn section_header(ui: &mut Ui, theme: &Theme, st: &Style, section: SettingsSection) {
    let p = &theme.palette;
    if st.apple {
        ui.label(RichText::new(section.title()).size(theme.text_size(TextRole::HeadlineSmall) + 2.0).strong().color(p.on_surface));
        return;
    }
    let frame =
        Frame::new().fill(p.surface_container_high).corner_radius(theme.shape_radius(ShapeRole::ExtraLarge)).inner_margin(Margin::same(20));
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(section.title()).size(theme.text_size(TextRole::HeadlineSmall)).strong().color(p.on_surface));
    });
    let card = shown.response.rect;
    paint_symbol(ui.painter(), section.icon(), pos2(card.right() - 38.0, card.top() + 38.0), 24.0, p.on_surface_variant);
}

/// Можно ли сейчас принимать закрытие меню. Нельзя, пока окно без фокуса, сразу после возврата фокуса и при зажатом Alt:
/// Alt+Tab и Alt+Esc приводят к лишнему Esc или щелчку по затемнению, и меню пропадало.
fn input_settled(ctx: &Context) -> bool {
    const SETTLE_SECS: f64 = 0.4;
    let id = Id::unique("settings_menu_focus_lost_at");
    let (focused, alt, now) = ctx.input(|i| (i.viewport().focused.unwrap_or(true), i.modifiers.alt, i.time));
    if !focused {
        ctx.data_mut(|d| d.insert_temp(id, now));
        return false;
    }
    let lost_at = ctx.data(|d| d.get_temp::<f64>(id)).unwrap_or(f64::NEG_INFINITY);
    !alt && now - lost_at > SETTLE_SECS
}
