//! Окно меню настроек: шапка с названием и кнопкой закрытия, слева список разделов, справа содержимое выбранного.
//!
//! Это не экран (`View`), а окно поверх приложения: оно не попадает в историю переходов, закрывается крестиком,
//! Esc или щелчком по затемнению. Вид зависит от темы:
//! - Material 3: список сегментов, выбранный раздел подсвечен тональной плашкой;
//! - Liquid Glass: обычное «яблочное» окно без стекла: цветные плитки у разделов, выбранный раздел залит акцентом,
//!   в узкой раскладке остаются только значки и заголовок содержимого.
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
use crate::ui::pager::{Pager, Slide};
use crate::ui::ripple::{LayerArea, press_sparkles};
use crate::ui::side_panel::dialog_fade;
use crate::ui::widgets::{
    SegmentPos, glide_begin, plate_shape, press_content, press_layout, press_rect, pressed_radius, segment_gap, segment_radius, snap_plate,
};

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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) enum SettingsSection {
    General,
    Profile,
    Design,
    Colors,
    Background,
    Typography,
    Home,
    Effects,
    Playback,
    Window,
    Integrations,
    Storage,
    About,
}

impl SettingsSection {
    pub(crate) const ALL: [SettingsSection; 13] = [
        Self::General,
        Self::Profile,
        Self::Design,
        Self::Colors,
        Self::Background,
        Self::Typography,
        Self::Home,
        Self::Effects,
        Self::Window,
        Self::Playback,
        Self::Integrations,
        Self::Storage,
        Self::About,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => "Общее",
            Self::Profile => "Профиль",
            Self::Design => "Дизайн",
            Self::Colors => "Цветовая тема",
            Self::Background => "Фон приложения",
            Self::Typography => "Шрифт и размер",
            Self::Home => "Главный экран",
            Self::Effects => "Эффекты",
            Self::Playback => "Воспроизведение",
            Self::Window => "Окно и панели",
            Self::Integrations => "Интеграции",
            Self::Storage => "Хранилище и кеш",
            Self::About => "О приложении",
        }
    }

    fn icon(self) -> MaterialIcon {
        match self {
            Self::General => mi::ICON_SETTINGS,
            Self::Profile => mi::ICON_PERSON,
            Self::Design => mi::ICON_DASHBOARD,
            Self::Colors => mi::ICON_PALETTE,
            Self::Background => mi::ICON_IMAGE,
            Self::Typography => mi::ICON_TEXT_FIELDS,
            Self::Home => mi::ICON_HOME,
            Self::Effects => mi::ICON_AUTO_AWESOME,
            Self::Playback => mi::ICON_MUSIC_NOTE,
            Self::Window => mi::ICON_WINDOW,
            Self::Integrations => mi::ICON_SETTINGS_INPUT_COMPONENT,
            Self::Storage => mi::ICON_STORAGE,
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
            selected: p.secondary_container,
            selected_text: p.on_secondary_container,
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
            ctx.data_mut(|d| d.remove::<Pager<SettingsSection>>(Id::unique("settings_pager")));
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
                    ui.spacing_mut().item_spacing.y = if st.apple { NAV_GAP } else { segment_gap(ui) };
                    for item in SettingsSection::ALL {
                        if nav_item(ui, theme, st, (item, item == *section, compact)) {
                            *section = item;
                        }
                    }
                })
            });
        });

        let pager_id = Id::unique("settings_pager");
        let mut pager = ui.ctx().data(|d| d.get_temp::<Pager<SettingsSection>>(pager_id)).unwrap_or_else(|| Pager::new(*section));
        let slide = if section.index() > pager.shown().index() { Slide::Up } else { Slide::Down };
        pager.go(*section, slide, ui.input(|i| i.time), !theme.settings.reduce_motion);
        pager.show(ui, content, |ui, section| {
            ui.shrink_clip_rect(content);
            let key = ("settings_content", section.index());
            ui.push_id(key, |ui| {
                let area = ScrollArea::vertical().id_salt(key).auto_shrink([false, false]);
                pane_scroll(ui, Bleed::default(), area, |area, ui| {
                    area.show(ui, |ui| {
                        Frame::new().inner_margin(Margin::symmetric(CONTENT_PAD, 0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add_space(20.0);
                            if compact {
                                ui.label(RichText::new(section.title()).size(theme.text_size(TextRole::TitleLarge)).strong());
                            }
                            self.settings_section_content(ui, theme, *section);
                        });
                        scroll_end_padding(ui, 12.0);
                    })
                });
            });
        });
        ui.ctx().data_mut(|d| d.insert_temp(pager_id, pager));
        closed
    }

    /// Содержимое раздела.
    fn settings_section_content(&mut self, ui: &mut Ui, theme: &Theme, section: SettingsSection) {
        match section {
            SettingsSection::General => self.settings_general_content(ui, theme),
            SettingsSection::Profile => self.settings_profile_content(ui, theme),
            SettingsSection::Design => self.personalization_design(ui, theme),
            SettingsSection::Colors => self.settings_colors(ui, theme),
            SettingsSection::Background => self.personalization_background(ui, theme),
            SettingsSection::Typography => self.settings_typography(ui, theme),
            SettingsSection::Home => self.personalization_home_visual(ui, theme),
            SettingsSection::Effects => self.personalization_effects(ui, theme),
            SettingsSection::Playback => self.settings_playback_content(ui, theme),
            SettingsSection::Window => self.settings_performance_content(ui, theme),
            SettingsSection::Integrations => self.settings_integrations_content(ui, theme),
            SettingsSection::Storage => self.settings_storage_content(ui, theme),
            SettingsSection::About => self.settings_about_content(ui, theme),
        }
    }
}

/// Шапка: название окна (Material 3 слева, «яблочное» по центру) и круглая кнопка закрытия справа.
/// Возвращает `true`, если нажали на крестик.
fn menu_header(ui: &mut Ui, theme: &Theme, st: &Style, header: Rect) -> bool {
    let p = &theme.palette;
    let title = RichText::new("Настройки").family(crate::fonts::bold()).size(theme.text_size(TextRole::TitleLarge)).color(p.on_surface);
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
    let radius = if st.apple {
        if selected {
            ui.painter().rect_filled(plate, 10.0, st.selected);
        } else if resp.hovered() {
            ui.painter().rect_filled(plate, 10.0, with_alpha(p.on_surface, 12));
        }
        CornerRadius::same(10)
    } else {
        let corners = segment_radius(theme, SegmentPos { index: section.index(), count: SettingsSection::ALL.len() });
        let fill = if selected {
            st.selected
        } else if resp.hovered() || resp.has_focus() {
            p.surface_container_highest
        } else {
            p.surface_container_high
        };
        ui.painter().add(plate_shape(theme, snap_plate(ui, plate), corners, (base, plate), fill));
        pressed_radius(theme, corners, (base, plate))
    };
    // Крапинки нажатия лежат над плашкой и под значком с текстом, как в строках настроек.
    let wave_slot = glide_begin(ui);
    press_sparkles(ui, theme, wave_slot, &resp, LayerArea { rect: plate, corner: radius });

    let (area, shift) = press_layout(theme, base, plate);
    press_content(ui, shift, |ui| {
        let color = if selected { st.selected_text } else { p.on_surface };
        let painter = ui.painter().with_clip_rect(area);
        let cy = area.center().y;
        let family = if selected { crate::fonts::bold() } else { egui::FontFamily::Proportional };
        let font = FontId::new(theme.text_size(TextRole::BodyLarge), family);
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
