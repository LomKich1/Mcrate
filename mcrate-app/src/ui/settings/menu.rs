//! Окно меню настроек: шапка с названием и кнопкой закрытия, слева список разделов, справа содержимое выбранного.
//!
//! Это не экран (`View`), а окно поверх приложения: оно не попадает в историю переходов, закрывается крестиком,
//! Esc или щелчком по затемнению. Вид зависит от темы:
//! - Material 3: список сегментов, выбранный раздел подсвечен тональной плашкой;
//! - Liquid Glass: плавающие группы навигации и подвижная капсула выбора. В узком окне остаются
//!   только значки и заголовок текущего раздела.
//!
//! Содержимое разделов общее (`screens.rs`, `profile.rs`, `more.rs`), здесь только каркас.

use egui::{
    Align, Align2, Color32, Context, CornerRadius, CursorIcon, FontId, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Shadow, Ui, UiBuilder, Vec2, pos2, scroll_area::ScrollBarVisibility, vec2,
};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons as mi;

use super::apple::{GROUP_RADIUS, group_fill};
use super::controls::paint_symbol;
use crate::app::McrateApp;
use crate::theme::{ShapeRole, TextRole, Theme, glass, with_alpha_over};
use crate::ui::anim::{DEFAULT_SPATIAL, spring_to};
use crate::ui::components::fading_modal_frame;
use crate::ui::layout::{Bleed, pane_scroll, scroll_end_padding, wheel_scroll_area};
use crate::ui::pager::{Pager, Slide};
use crate::ui::ripple::{LayerArea, press_sparkles};
use crate::ui::side_panel::dialog_fade;
use crate::ui::widgets::{
    SegmentPos, glide_begin, plate_shape, press_content, press_layout, press_rect, pressed_radius, segment_gap, segment_radius,
    smooth_rect, snap_plate,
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
/// Внутреннее поле группы вокруг капсулы выбора.
const NAV_INSET: f32 = 5.0;
/// Высота пункта Liquid Glass. В узкой колонке капсула становится кругом.
const NAV_HEIGHT: f32 = 44.0;
/// Зазор между смысловыми группами навигации.
const NAV_GROUP_GAP: f32 = 12.0;
/// Точность пружины выделения в логических пикселях.
const NAV_REST: f32 = 0.05;
/// Доля акцента в заливке приподнятого пункта.
const NAV_TINT: f32 = 0.17;
/// Мягкая тень под выделением и круглой кнопкой закрытия.
const FLOAT_SHADOW: Shadow = Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(24) };
/// Высота шапки с двумя заголовками.
const HEADER_HEIGHT: f32 = 80.0;
/// Диаметр кнопки закрытия.
const CLOSE_SIZE: f32 = 40.0;
/// Поле между кнопкой закрытия и текстом длинного заголовка.
const CLOSE_GAP: f32 = 12.0;
/// Дополнительное поле прокрутки не даёт содержимому выходить за нижние скругления.
const GLASS_BOTTOM_PAD: f32 = 16.0;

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

    /// Номер раздела определяет направление перехода и ключ прокрутки.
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
        let window = if p.dark { p.surface_container_low } else { p.surface_container };
        Style {
            apple: true,
            window,
            sidebar: group_fill(theme),
            selected: with_alpha_over(group_fill(theme), p.primary, NAV_TINT),
            selected_text: p.on_surface,
            radius: glass::DIALOG_RADIUS as u8,
            header_h: HEADER_HEIGHT,
            scrim: 80,
        }
    } else {
        Style {
            apple: false,
            window: p.surface_container,
            sidebar: p.surface_container,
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
        let frame = Frame::new().fill(st.window).corner_radius(st.radius);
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

    /// Две независимые области прокрутки делят одну геометрию окна и шапки,
    /// поэтому вычисляем их вместе. Возвращает `true`, если нажали на крестик.
    fn settings_menu_body(&mut self, ui: &mut Ui, theme: &Theme, st: &Style, size: Vec2, section: &mut SettingsSection) -> bool {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        // Пустое место окна само нажатия не ловит: без этой области щелчок по нему уходил бы в затемнение и закрывал меню.
        ui.interact(rect, ui.make_persistent_id("settings_card"), Sense::click_and_drag());

        let compact = size.x < COMPACT_BELOW;
        let side_w = if compact { SIDEBAR_COMPACT_WIDTH } else { SIDEBAR_WIDTH };
        let header = Rect::from_min_size(rect.min, vec2(size.x, st.header_h));
        let sidebar = Rect::from_min_max(pos2(rect.left(), header.bottom()), pos2(rect.left() + side_w, rect.bottom()));
        let bottom = if st.apple { rect.bottom() - GLASS_BOTTOM_PAD } else { rect.bottom() };
        let content = Rect::from_min_max(pos2(sidebar.right(), header.bottom()), pos2(rect.right(), bottom));
        let nav = if st.apple {
            let x = if compact { (side_w - NAV_HEIGHT) * 0.5 - NAV_INSET } else { SIDEBAR_PAD };
            Rect::from_min_max(sidebar.min + vec2(x, 0.0), pos2(sidebar.right() - x, bottom))
        } else {
            let corner = CornerRadius { nw: 0, ne: 0, sw: st.radius, se: 0 };
            ui.painter().rect_filled(sidebar, corner, st.sidebar);
            sidebar.shrink(SIDEBAR_PAD)
        };
        let closed = menu_header(ui, theme, st, header, *section, compact);
        ui.scope_builder(UiBuilder::new().max_rect(nav), |ui| {
            // Та же прокрутка колесом, что у списков левой и правой панелей; полосы нет, список короткий.
            let area = ScrollArea::vertical().auto_shrink([false, false]).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
            wheel_scroll_area(ui, "settings_sidebar", area, |area, ui| {
                area.show(ui, |ui| {
                    if st.apple {
                        return glass_navigation(ui, theme, st, section, compact);
                    }
                    ui.spacing_mut().item_spacing.y = segment_gap(ui);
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
                            if !st.apple {
                                ui.add_space(20.0);
                            }
                            if compact && !st.apple {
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

/// Крупный заголовок над содержимым оставляем видимым и при прокрутке страницы.
fn glass_titles(ui: &Ui, theme: &Theme, header: Rect, section: SettingsSection, compact: bool) {
    let p = &theme.palette;
    let inset = f32::from(CONTENT_PAD);
    let left = header.left() + inset;
    let y = header.center().y;
    if !compact {
        let font = FontId::new(theme.text_size(TextRole::TitleLarge), crate::fonts::bold());
        ui.painter().text(pos2(left, y), Align2::LEFT_CENTER, "Настройки", font, p.on_surface);
    }
    let x = if compact { left } else { left + SIDEBAR_WIDTH };
    let width = header.right() - inset - CLOSE_SIZE - CLOSE_GAP - x;
    let mut font = FontId::new(theme.text_size(TextRole::HeadlineLarge), crate::fonts::bold());
    let title = section.title();
    let natural = ui.painter().layout_no_wrap(title.to_owned(), font.clone(), p.on_surface).size().x;
    font.size *= (width / natural).min(1.0);
    ui.painter().text(pos2(x, y), Align2::LEFT_CENTER, title, font, p.on_surface);
}

/// Шапка окна. Кнопка закрытия не меняет область нажатия при анимации.
fn menu_header(ui: &mut Ui, theme: &Theme, st: &Style, header: Rect, section: SettingsSection, compact: bool) -> bool {
    let p = &theme.palette;
    if st.apple {
        glass_titles(ui, theme, header, section, compact);
    } else {
        let title = RichText::new("Настройки").family(crate::fonts::bold()).size(theme.text_size(TextRole::TitleLarge)).color(p.on_surface);
        let area = header.shrink2(vec2(28.0, 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.label(title);
        });
    }
    let inset = if st.apple { f32::from(CONTENT_PAD) } else { 20.0 };
    let center = pos2(header.right() - inset - CLOSE_SIZE * 0.5, header.center().y);
    let hit = Rect::from_center_size(center, Vec2::splat(CLOSE_SIZE));
    let resp = ui.interact(hit, ui.make_persistent_id("settings_close"), Sense::click());
    let shown = if st.apple { press_rect(ui, resp.id, &resp, hit) } else { hit };
    let fill = if st.apple {
        ui.painter().add(FLOAT_SHADOW.as_shape(shown, CLOSE_SIZE * 0.5));
        if resp.hovered() || resp.has_focus() { st.selected } else { st.sidebar }
    } else if resp.hovered() {
        p.surface_container_highest
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().circle_filled(center, shown.width() * 0.5, fill);
    paint_symbol(ui.painter(), mi::ICON_CLOSE, center, 22.0, p.on_surface_variant);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Закрыть"));
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Группы: профиль и общие настройки, оформление, воспроизведение и сервисы.
/// Координата выбора локальна для списка, поэтому прокрутка не раскачивает линзу.
fn glass_navigation(ui: &mut Ui, theme: &Theme, st: &Style, section: &mut SettingsSection, compact: bool) {
    let origin = ui.cursor().min;
    let width = ui.available_width();
    let mut selected_rect = Rect::NOTHING;
    ui.spacing_mut().item_spacing.y = NAV_GAP;
    let mut groups = Vec::new();
    let selection = ui.painter().add(egui::Shape::Noop);
    let mut items = Vec::with_capacity(SettingsSection::ALL.len());
    for item in SettingsSection::ALL {
        if matches!(item, SettingsSection::General | SettingsSection::Design | SettingsSection::Playback) {
            if !groups.is_empty() {
                ui.add_space(NAV_GROUP_GAP + NAV_INSET * 2.0 - NAV_GAP);
            } else {
                ui.add_space(NAV_INSET);
            }
            groups.push(Rect::NOTHING);
        }
        let (rect, resp) = ui.allocate_exact_size(vec2(width, NAV_HEIGHT), Sense::click());
        let base = rect.shrink2(vec2(NAV_INSET, 0.0));
        if let Some(group) = groups.last_mut() {
            *group = group.union(base.expand(NAV_INSET));
        }
        if resp.clicked() {
            *section = item;
        }
        items.push((item, base, resp));
    }
    ui.add_space(NAV_INSET);
    let mut surfaces: Vec<_> = groups.into_iter().map(|rect| egui::Shape::rect_filled(rect, GROUP_RADIUS, st.sidebar)).collect();
    for (item, base, resp) in items {
        let plate = press_rect(ui, resp.id, &resp, base);
        let selected = item == *section;
        if selected {
            selected_rect = plate;
        } else if resp.has_focus() && !resp.hovered() {
            surfaces.push(smooth_rect(plate, NAV_HEIGHT * 0.5, theme.tonal_fill()));
        } else if resp.hovered() && !resp.is_pointer_button_down_on() {
            surfaces.push(crate::ui::ripple::hover_light(ui.ctx(), theme, plate, NAV_HEIGHT * 0.5, 1.0));
        }
        nav_content(ui, theme, st, (item, selected, compact), (base, plate), resp);
    }
    let id = ui.make_persistent_id("settings_nav_selection");
    let y = spring_to(ui.ctx(), id, selected_rect.center().y - origin.y, (DEFAULT_SPATIAL, NAV_REST, theme.settings.reduce_motion));
    let lens = selected_rect.translate(vec2(0.0, origin.y + y - selected_rect.center().y));
    surfaces.push(FLOAT_SHADOW.as_shape(lens, NAV_HEIGHT * 0.5).into());
    surfaces.push(smooth_rect(lens, NAV_HEIGHT * 0.5, st.selected));
    ui.painter().set(selection, egui::Shape::Vec(surfaces));
}

/// Пункт списка разделов. `(раздел, выбран ли он, узкий ли список)`. Возвращает `true`, если нажали.
fn nav_item(ui: &mut Ui, theme: &Theme, st: &Style, (section, selected, compact): (SettingsSection, bool, bool)) -> bool {
    let p = &theme.palette;
    let (base, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    // При нажатии плашка вдавливается, как остальные элементы приложения (`widgets/press.rs`).
    let plate = press_rect(ui, resp.id, &resp, base);
    let corners = segment_radius(theme, SegmentPos { index: section.index(), count: SettingsSection::ALL.len() });
    let fill = if selected {
        st.selected
    } else if resp.hovered() || resp.has_focus() {
        p.surface_container_highest
    } else {
        p.surface_container_high
    };
    ui.painter().add(plate_shape(theme, snap_plate(ui, plate), corners, (base, plate), fill));
    let radius = pressed_radius(theme, corners, (base, plate));
    // Крапинки нажатия лежат над плашкой и под значком с текстом, как в строках настроек.
    let wave_slot = glide_begin(ui);
    press_sparkles(ui, theme, wave_slot, &resp, LayerArea { rect: plate, corner: radius });

    nav_content(ui, theme, st, (section, selected, compact), (base, plate), resp)
}

/// Одинаковые области нажатия, подсказки и подписи для обеих тем.
fn nav_content(
    ui: &mut Ui,
    theme: &Theme,
    st: &Style,
    (section, selected, compact): (SettingsSection, bool, bool),
    (base, plate): (Rect, Rect),
    resp: egui::Response,
) -> bool {
    let p = &theme.palette;
    let (area, shift) = press_layout(theme, base, plate);
    press_content(ui, shift, |ui| {
        let color = if selected { st.selected_text } else { p.on_surface };
        let painter = ui.painter().with_clip_rect(area);
        let cy = area.center().y;
        let family = if selected { crate::fonts::bold() } else { egui::FontFamily::Proportional };
        let font = FontId::new(theme.text_size(TextRole::BodyLarge), family);
        let icon_x = if compact { area.center().x } else { area.left() + 16.0 + 11.0 };
        let icon_color = if st.apple && selected {
            p.primary
        } else if st.apple {
            p.on_surface_variant
        } else {
            color
        };
        paint_symbol(&painter, section.icon(), pos2(icon_x, cy), 24.0, icon_color);
        if !compact {
            painter.text(pos2(area.left() + 16.0 + 22.0 + 14.0, cy), Align2::LEFT_CENTER, section.title(), font, color);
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
