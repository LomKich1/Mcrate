//! Блоки выбора оформления, общие для обеих тем: карточки дизайна, параметры стекла, меню цветовых тем и
//! предпросмотр палитры. Сами экраны настроек теперь живут в меню (`menu.rs` и `screens.rs`).

use egui::collapsing_header::CollapsingState;
use egui::{Color32, CornerRadius, CursorIcon, FontId, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};

use super::apple::{GROUP_RADIUS, group_fill, group_label};
use super::controls::{Chip, Choice, Row, Trailing, settings_group};
use crate::icons::{self, Icon};
use crate::settings::{Design, GlassQuality, GraphicsSettings, ThemePreset};
use crate::theme::Palette;
use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};
use crate::ui::layout::SETTINGS_CONTENT_MAX_WIDTH;
use crate::ui::metrics::MENU_CORNER;
use crate::ui::ripple::state_layer;
use crate::ui::widgets::{ButtonKind, dialog_button, press_content, press_layout, press_rect};

/// Отступ внутри группы ползунков и по краям заголовка.
const OPTIONS_PAD: i8 = 18;
/// Более свободная высота строк ползунков в раскрытом блоке.
const SLIDER_GAP: f32 = 10.0;
/// Зазор вокруг стрелки, чтобы длинные подписи могли переноситься в узком окне.
const ARROW_SPACE: f32 = 48.0;
/// Ширина, при которой подпись с галочкой ещё помещается под превью.
const DESIGN_MIN_W: f32 = 152.0;
/// Зазор для второй строки в заголовке группы.
const CAPTION_GAP: f32 = 4.0;
/// Проба основных семантических ролей выбранной палитры.
pub(super) fn palette_preview(ui: &mut Ui, theme: &Theme, palette: &Palette) {
    let samples = [
        ("Primary", palette.primary, palette.on_primary),
        ("Secondary", palette.secondary_container, palette.on_secondary_container),
        ("Tertiary", palette.tertiary_container, palette.on_tertiary_container),
        ("Surface", palette.surface_container_high, palette.on_surface),
        ("Error", palette.error_container, palette.on_error_container),
    ];
    ui.horizontal_wrapped(|ui| {
        for (label, fill, foreground) in samples {
            let (rect, _) = ui.allocate_exact_size(vec2(104.0, 48.0), Sense::hover());
            let radius = if theme.glass_active() { rect.height() * 0.5 } else { f32::from(theme.shape_radius(ShapeRole::Medium)) };
            ui.painter().rect_filled(rect, radius, fill);
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, FontId::proportional(12.0), foreground);
        }
    });
}

/// Раскрывающийся блок «Параметры стекла»: строка-заголовок и под ней настройки.
/// Раскрытие двигает нижние элементы (высота блока плавно растёт), а не рисуется поверх них.
pub(super) fn glass_options(ui: &mut Ui, theme: &Theme, s: &mut GraphicsSettings) {
    let p = &theme.palette;
    let id = ui.make_persistent_id("glass_options");
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let openness = state.openness(ui.ctx());
    if expander_header(ui, theme, "Параметры стекла", "Оптика, контраст, прозрачность и качество", openness).clicked()
    {
        state.toggle(ui);
    }
    state.show_body_unindented(ui, |ui| {
        ui.add_space(6.0);
        let options_frame = if theme.glass_active() {
            egui::Frame::NONE
        } else {
            egui::Frame::new().fill(p.surface_container_low).corner_radius(16).inner_margin(Margin::same(14))
        };
        options_frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let quiet = Row::plain("Уменьшить прозрачность", Trailing::Switch(&mut s.glass_reduce_transparency))
                .with_subtitle("Плотный фон без преломления и подвижных бликов. Ваши настройки сохранятся.");
            settings_group(ui, theme, "glass_accessibility", vec![quiet]);
            ui.add_space(10.0);
            let mut sliders = |ui: &mut Ui| {
                ui.add_enabled_ui(!s.glass_reduce_transparency, |ui| glass_material_sliders(ui, theme, s));
            };
            if theme.glass_active() {
                let frame = egui::Frame::new().fill(group_fill(theme)).corner_radius(GROUP_RADIUS).inner_margin(Margin::same(OPTIONS_PAD));
                frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    sliders(ui);
                });
            } else {
                sliders(ui);
            }
            if dialog_button(ui, theme, "Сбросить материал стекла", None, ButtonKind::Tonal).clicked() {
                s.reset_glass_material();
            }
            if theme.glass_active() {
                glass_quality(ui, theme, s);
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Качество живого фона:");
                    for q in GlassQuality::ALL {
                        ui.selectable_value(&mut s.glass_quality, q, q.label());
                    }
                });
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new("Фон отрисовывается дважды за кадр. Если интерфейс тормозит, снизьте качество или выберите Material 3.")
                    .size(12.5)
                    .color(p.on_surface_variant),
            );
        });
    });
}

/// Для качества фона используем ту же линзу выбора, что для языка и темы.
fn glass_quality(ui: &mut Ui, theme: &Theme, s: &mut GraphicsSettings) {
    group_label(ui, theme, "Качество живого фона");
    let mut selected = GlassQuality::ALL.iter().position(|q| *q == s.glass_quality).unwrap_or_default();
    let chips = GlassQuality::ALL.iter().map(|q| Chip::new(q.label())).collect();
    let row = Row::plain("", Trailing::Choice(Choice { chips, selected: &mut selected, stretch: true }));
    settings_group(ui, theme, "glass_quality", vec![row]);
    s.glass_quality = GlassQuality::ALL[selected];
}

/// В процентах удобнее вводить небольшую дисперсию и сравнивать множители с исходными 100 %.
fn percent_slider(ui: &mut Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) {
    /// Единичный множитель соответствует 100 %.
    const PERCENT_SCALE: f32 = 100.0;
    let mut percent = *value * PERCENT_SCALE;
    let slider = egui::Slider::new(&mut percent, range.start() * PERCENT_SCALE..=range.end() * PERCENT_SCALE);
    if ui.add(slider.fixed_decimals(0).suffix(" %").text(label)).changed() {
        *value = percent / PERCENT_SCALE;
    }
}

/// Сохраняем шкалы размытия и преломления из прежних настроек.
fn glass_material_sliders(ui: &mut Ui, theme: &Theme, s: &mut GraphicsSettings) {
    if theme.glass_active() {
        borderless_slider_style(ui, theme);
        ui.spacing_mut().item_spacing.y = SLIDER_GAP;
    }
    ui.add(egui::Slider::new(&mut s.blur_radius, GraphicsSettings::GLASS_BLUR).fixed_decimals(1).text("Размытие"));
    ui.add(egui::Slider::new(&mut s.refraction, GraphicsSettings::GLASS_REFRACTION).fixed_decimals(1).text("Преломление"));
    percent_slider(ui, "Хроматическая аберрация", &mut s.glass_chromatic, GraphicsSettings::GLASS_FRACTION);
    ui.label(
        RichText::new("Цветная кайма заметна только на преломляющих краях. Для нейтрального стекла выставьте 0 %.")
            .small()
            .color(theme.palette.on_surface_variant),
    );
    percent_slider(ui, "Блик на кромке", &mut s.glass_edge_light, GraphicsSettings::GLASS_FACTOR);
    ui.add_enabled_ui(!s.reduce_motion, |ui| {
        percent_slider(ui, "Блик у курсора", &mut s.glass_pointer_light, GraphicsSettings::GLASS_FRACTION);
    });
    percent_slider(ui, "Адаптивный контраст", &mut s.glass_contrast, GraphicsSettings::GLASS_FRACTION);
    ui.label(
        RichText::new("Повышает читаемость текста и значков на контрастных обложках.").small().color(theme.palette.on_surface_variant),
    );
    percent_slider(ui, "Интенсивность тени", &mut s.glass_shadow, GraphicsSettings::GLASS_FACTOR);
    percent_slider(ui, "Насыщенность", &mut s.glass_saturation, GraphicsSettings::GLASS_FACTOR);
    percent_slider(ui, "Плотность стекла", &mut s.glass_opacity, GraphicsSettings::GLASS_FRACTION);
}

/// Ползунки egui без обводки ручки. Дорожка и ручка в покое берут один цвет, поэтому он плотнее обычной
/// плёнки; под курсором ручка белеет. Обводка остаётся только у ручки в фокусе с клавиатуры.
fn borderless_slider_style(ui: &mut Ui, theme: &Theme) {
    let on = theme.palette.on_surface;
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_fill = with_alpha(on, 110);
    widgets.inactive.fg_stroke = Stroke::NONE;
    widgets.hovered.bg_fill = with_alpha(on, 180);
    widgets.hovered.fg_stroke = Stroke::NONE;
    widgets.active.bg_fill = on;
    widgets.active.fg_stroke = Stroke::new(1.5, theme.palette.primary);
}

/// Строка-заголовок раскрывающегося блока: название, подпись и шеврон, который
/// поворачивается вместе с раскрытием (`openness`: 0 = закрыто, 1 = открыто).
fn expander_header(ui: &mut Ui, theme: &Theme, title: &str, subtitle: &str, openness: f32) -> egui::Response {
    let p = &theme.palette;
    let width = ui.available_width().min(SETTINGS_CONTENT_MAX_WIDTH);
    let pad = f32::from(OPTIONS_PAD);
    let labels = theme.glass_active().then(|| {
        let w = width - pad - ARROW_SPACE;
        let title_font = FontId::new(theme.text_size(TextRole::BodyLarge), crate::fonts::bold());
        let sub_font = FontId::proportional(theme.text_size(TextRole::BodySmall));
        let title = ui.painter().layout(title.to_owned(), title_font, p.on_surface, w);
        let sub = ui.painter().layout(subtitle.to_owned(), sub_font, p.on_surface_variant, w);
        (title, sub)
    });
    let height = labels.as_ref().map_or(60.0, |(t, s)| t.size().y + CAPTION_GAP + s.size().y + pad * 2.0);
    let (base_rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let rect = press_rect(ui, resp.id, &resp, base_rect);
    let painter = ui.painter();
    if theme.glass_active() {
        painter.rect_filled(rect, GROUP_RADIUS, group_fill(theme));
        paint_row_state(painter, theme, rect, GROUP_RADIUS.into(), &resp);
    } else {
        painter.rect_filled(rect, 16.0, p.surface_container_high);
        state_layer(ui, theme, painter, &resp, rect, 16.0);
    }
    let (area, shift) = press_layout(theme, base_rect, rect);
    press_content(ui, shift, |ui| {
        let painter = ui.painter();
        if let Some((title, sub)) = labels {
            let start = area.min + Vec2::splat(pad);
            let next = start + vec2(0.0, title.size().y + CAPTION_GAP);
            painter.galley(start, title, p.on_surface);
            painter.galley(next, sub, p.on_surface_variant);
        } else {
            painter.text(
                pos2(area.left() + 16.0, area.center().y - 9.0),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(15.0),
                p.on_surface,
            );
            painter.text(
                pos2(area.left() + 16.0, area.center().y + 11.0),
                egui::Align2::LEFT_CENTER,
                subtitle,
                FontId::proportional(theme.text_size(TextRole::BodySmall)),
                p.on_surface_variant,
            );
        }
        // Шеврон «>» поворачиваем на 90° по часовой, получается «v».
        let (sin, cos) = (openness * std::f32::consts::FRAC_PI_2).sin_cos();
        let rot = |v: Vec2| vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos);
        let c = pos2(area.right() - 24.0, area.center().y);
        let pts: Vec<egui::Pos2> = [vec2(-3.0, -6.0), vec2(3.0, 0.0), vec2(-3.0, 6.0)].iter().map(|&v| c + rot(v)).collect();
        painter.add(egui::Shape::line(pts, Stroke::new(2.0, p.on_surface_variant)));
    });
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

const MENU_ROW_H: f32 = 48.0;
const MENU_BUTTON_H: f32 = 48.0;
const MENU_MAX_W: f32 = 460.0;
/// Выбор цветовой темы: кнопка на всю ширину блока с названием текущей темы и «приклеенным»
/// к ней списком (по образцу ThemeMenuButton из sheduleappreload/SettingsScreen.kt).
/// Отличие от образца: там список это Popup (новый слой поверх экрана), а здесь он раскрывается
/// прямо в потоке экрана: высота блока плавно растёт, и всё, что ниже, сдвигается вниз.
/// Пока список открыт, нижние углы кнопки плавно становятся прямыми, а стрелка поворачивается.
pub(super) fn theme_menu(ui: &mut Ui, theme: &Theme, s: &mut GraphicsSettings) {
    // Внутри scope убираем вертикальный зазор, чтобы список прилегал к кнопке без щели.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let id = ui.make_persistent_id("theme_menu");
        let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
        let openness = state.openness(ui.ctx());
        let width = if theme.glass_active() { ui.available_width() } else { ui.available_width().min(MENU_MAX_W) };

        if theme_menu_button(ui, theme, s.theme.label(), openness, width).clicked() {
            state.toggle(ui);
        }

        let mut picked = None;
        state.show_body_unindented(ui, |ui| {
            // Прямые верхние углы (стык с кнопкой) и скруглённые нижние: вместе одна форма.
            // Отступ 8 px слева, справа и снизу нужен, чтобы подсветка строки не торчала за скруглением.
            let menu_frame = if theme.glass_active() {
                egui::Frame::new()
                    .fill(with_alpha(theme.palette.surface_container_high, if theme.palette.dark { 104 } else { 122 }))
                    .corner_radius(CornerRadius { nw: 0, ne: 0, sw: MENU_CORNER, se: MENU_CORNER })
                    .inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 8 })
            } else {
                egui::Frame::new()
                    .fill(theme.tonal_fill())
                    .corner_radius(CornerRadius { nw: 0, ne: 0, sw: MENU_CORNER, se: MENU_CORNER })
                    .inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 8 })
            };
            // Цвета точек берём из кэша: собирать палитру каждой темы на каждом кадре раскрытия было причиной лагов.
            let swatches = theme_swatches(ui, theme, s);
            menu_frame.show(ui, |ui| {
                ui.set_width(width - 16.0);
                // Своей прокрутки у списка нет: он раскрывается в потоке страницы, а колесом ведёт страница
                // (две вложенные области прокрутки двигались бы от одного колеса вместе).
                for (&preset, &swatch) in ThemePreset::ALL.iter().zip(&swatches) {
                    if theme_menu_row(ui, theme, swatch, preset, s.theme == preset) {
                        picked = Some(preset);
                    }
                }
            });
        });
        // Выбор применяем после показа списка (внутри замыкания `state` занят) и сворачиваем список.
        if let Some(preset) = picked {
            s.theme = preset;
            state.set_open(false);
            state.store(ui.ctx());
        }
    });
}

/// Кнопка меню тем: название слева, стрелка справа (▼ закрыто, ▲ открыто).
fn theme_menu_button(ui: &mut Ui, theme: &Theme, label: &str, openness: f32, width: f32) -> egui::Response {
    menu_button(ui, theme, vec2(width, MENU_BUTTON_H), openness, |ui, area, fg| {
        let font = if theme.glass_active() {
            FontId::new(theme.text_size(TextRole::BodyLarge), crate::fonts::bold())
        } else {
            FontId::proportional(15.0)
        };
        ui.painter().text(pos2(area.left() + 20.0, area.center().y), egui::Align2::LEFT_CENTER, label, font, fg);
    })
}

pub(in crate::ui) fn menu_button(
    ui: &mut Ui,
    theme: &Theme,
    size: Vec2,
    openness: f32,
    content: impl FnOnce(&mut Ui, Rect, Color32),
) -> egui::Response {
    let (base_rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let rect = press_rect(ui, resp.id, &resp, base_rect);
    let painter = ui.painter();
    let corner = if theme.glass_active() { MENU_CORNER } else { crate::theme::radius::EXTRA_LARGE };
    let corner = corner.min((size.y * 0.5) as u8);
    let bottom = (f32::from(corner) * (1.0 - openness)).round() as u8;
    let radius = CornerRadius { nw: corner, ne: corner, sw: bottom, se: bottom };
    let fg = if theme.glass_active() { theme.palette.on_surface } else { theme.on_tonal() };
    if theme.glass_active() {
        painter.rect_filled(rect, radius, with_alpha(theme.palette.surface_container_high, 110));
        paint_row_state(painter, theme, rect, radius, &resp);
    } else {
        painter.rect_filled(rect, radius, theme.tonal_fill());
        state_layer(ui, theme, painter, &resp, rect, radius);
    }
    let (area, shift) = press_layout(theme, base_rect, rect);
    press_content(ui, shift, |ui| {
        content(ui, area, fg);
        let painter = ui.painter();

        // Плавный разворот оставляем геометрическим — иконка остаётся чёткой на каждом кадре.
        let (sin, cos) = (openness * std::f32::consts::PI).sin_cos();
        let rot = |v: Vec2| vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos);
        let c = pos2(area.right() - if size.y < MENU_BUTTON_H { 18.0 } else { 26.0 }, area.center().y);
        let pts: Vec<egui::Pos2> = [vec2(-5.0, -2.5), vec2(5.0, -2.5), vec2(0.0, 3.0)].iter().map(|&v| c + rot(v)).collect();
        painter.add(egui::Shape::convex_polygon(pts, fg, Stroke::NONE));
    });
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Главные цвета всех тем для точек в списке, по порядку `ThemePreset::ALL`. Собрать палитру дорого, а список
/// перерисовывается каждый кадр, поэтому результат лежит в памяти egui и пересчитывается только при смене того, от чего
/// цвета зависят: дизайна, схемы и исходного цвета темы «Свой цвет».
fn theme_swatches(ui: &Ui, theme: &Theme, s: &GraphicsSettings) -> Vec<Color32> {
    #[derive(Clone)]
    struct Cache {
        key: (Design, bool, [u8; 3]),
        colors: Vec<Color32>,
    }
    let key = (theme.design(), s.dark, s.accent);
    let id = ui.make_persistent_id("theme_swatches");
    if let Some(cached) = ui.ctx().data_mut(|d| d.get_temp::<Cache>(id)) {
        if cached.key == key {
            return cached.colors;
        }
    }
    let colors: Vec<Color32> = ThemePreset::ALL
        .iter()
        .map(|&preset| Palette::from_settings(&GraphicsSettings { theme: preset, ..s.clone() }, key.0).primary)
        .collect();
    ui.ctx().data_mut(|d| d.insert_temp(id, Cache { key, colors: colors.clone() }));
    colors
}

/// Строка списка: цветная точка темы, название, галочка у выбранной. Возвращает `true` по клику.
fn theme_menu_row(ui: &mut Ui, theme: &Theme, swatch: Color32, preset: ThemePreset, selected: bool) -> bool {
    let (base_rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), MENU_ROW_H), Sense::click());
    let rect = press_rect(ui, resp.id, &resp, base_rect);
    let painter = ui.painter();
    let row_radius = if theme.glass_active() { MENU_ROW_H * 0.5 } else { theme.shape_radius(ShapeRole::Small) as f32 };
    let fg = if theme.glass_active() { theme.palette.on_surface } else { theme.on_tonal() };
    if theme.glass_active() {
        if selected {
            painter.rect_filled(rect, row_radius, with_alpha(theme.palette.primary, 34));
        }
        paint_row_state(painter, theme, rect, row_radius.into(), &resp);
    } else if selected {
        painter.rect_filled(rect, row_radius, with_alpha(fg, 26));
    }
    if !theme.glass_active() {
        state_layer(ui, theme, painter, &resp, rect, row_radius);
    }
    let (area, shift) = press_layout(theme, base_rect, rect);
    press_content(ui, shift, |ui| {
        let painter = ui.painter();
        // Точка показывает главный цвет самой темы (а не текущей), так темы легко различать.
        let dot = pos2(area.left() + 20.0, area.center().y);
        painter.circle_filled(dot, 8.0, swatch);
        if !theme.glass_active() {
            painter.circle_stroke(dot, 8.0, Stroke::new(1.0, with_alpha(fg, 70)));
        }
        let label_size = if theme.glass_active() { 15.0 } else { theme.text_size(TextRole::LabelLarge) };
        painter.text(
            pos2(area.left() + 40.0, area.center().y),
            egui::Align2::LEFT_CENTER,
            preset.label(),
            if theme.glass_active() && selected { FontId::new(label_size, crate::fonts::bold()) } else { FontId::proportional(label_size) },
            fg,
        );
        if selected {
            icons::paint(theme, painter, Icon::Checkmark, pos2(area.right() - 20.0, area.center().y), 20.0, fg);
        }
    });
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Ряд «Светлая / Тёмная / Цвет» для темы «Свой цвет».
pub(super) fn custom_theme_row(ui: &mut Ui, theme: &Theme, settings: &mut GraphicsSettings) {
    ui.horizontal(|ui| {
        let dark = settings.dark;
        let kind = |on: bool| {
            if on {
                ButtonKind::Filled
            } else if theme.glass_active() {
                ButtonKind::Tonal
            } else {
                ButtonKind::Outlined
            }
        };
        if dialog_button(ui, theme, "Светлая", None, kind(!dark)).clicked() {
            settings.dark = false;
        }
        if dialog_button(ui, theme, "Тёмная", None, kind(dark)).clicked() {
            settings.dark = true;
        }
        ui.label("Цвет:");
        ui.color_edit_button_srgb(&mut settings.accent);
    });
}

/// Зазор между карточками выбора дизайна.
const DESIGN_CARD_GAP: f32 = 14.0;
/// Максимальная ширина одной карточки выбора дизайна.
const DESIGN_CARD_MAX_WIDTH: f32 = 340.0;
/// Высота карточки выбора дизайна.
const DESIGN_CARD_HEIGHT: f32 = 150.0;

/// Ряд из двух карточек выбора дизайна (Material 3 и Liquid Glass): нажатие меняет `*current`.
pub(super) fn design_cards(ui: &mut Ui, theme: &Theme, current: &mut Design) {
    let w = ((ui.available_width() - DESIGN_CARD_GAP) / 2.0).min(DESIGN_CARD_MAX_WIDTH);
    let stack = theme.glass_active() && w < DESIGN_MIN_W;
    let w = if stack { ui.available_width() } else { w };
    let cards = |ui: &mut Ui| {
        if theme.glass_active() {
            ui.spacing_mut().item_spacing.x = DESIGN_CARD_GAP;
        }
        for (design, name) in [(Design::Material3, "Material 3"), (Design::LiquidGlass, "Liquid Glass")] {
            if design_card(ui, theme, design, name, *current == design, w).clicked() {
                *current = design;
            }
        }
    };
    if stack {
        ui.vertical(cards);
    } else {
        ui.horizontal(cards);
    }
}

/// Карточка выбора дизайна с мини-превью.
fn design_card(ui: &mut Ui, theme: &Theme, design: Design, name: &str, selected: bool, width: f32) -> egui::Response {
    let p = &theme.palette;
    let (base_rect, resp) = ui.allocate_exact_size(vec2(width, DESIGN_CARD_HEIGHT), Sense::click());
    let rect = press_rect(ui, resp.id, &resp, base_rect);
    paint_design_card_frame(ui, theme, rect, &resp, selected);

    let (area, shift) = press_layout(theme, base_rect, rect);
    press_content(ui, shift, |ui| {
        let painter = ui.painter();
        let pv = Rect::from_min_max(area.min + vec2(12.0, 12.0), pos2(area.right() - 12.0, area.bottom() - 42.0));
        match design {
            Design::Material3 => paint_preview_m3(painter, theme, pv),
            Design::LiquidGlass => paint_preview_glass(painter, theme, pv),
        }

        painter.text(
            pos2(area.left() + 16.0, area.bottom() - 20.0),
            egui::Align2::LEFT_CENTER,
            name,
            if theme.glass_active() {
                FontId::new(theme.text_size(TextRole::TitleMedium), crate::fonts::bold())
            } else {
                FontId::proportional(15.0)
            },
            p.on_surface,
        );
        if selected {
            let center = pos2(area.right() - 22.0, area.bottom() - 20.0);
            if theme.glass_active() {
                painter.circle_filled(center, 10.0, p.primary);
                icons::paint(theme, painter, Icon::Checkmark, center, 16.0, p.on_primary);
            } else {
                painter.circle_filled(center, 6.0, p.primary);
            }
        }
    });
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Фон карточки выбора дизайна: в Liquid Glass заливка выбранной и посветление наведения, в Material 3 заливка и слой состояния.
fn paint_design_card_frame(ui: &Ui, theme: &Theme, rect: Rect, resp: &egui::Response, selected: bool) {
    let p = &theme.palette;
    let painter = ui.painter();
    // Liquid Glass: радиус концентричен превью (12 + отступ 12).
    let shape = if theme.glass_active() { 24.0 } else { theme.shape_radius(ShapeRole::Large) as f32 };
    if theme.glass_active() {
        painter.rect_filled(rect, shape, group_fill(theme));
        if selected {
            painter.rect_filled(rect, shape, with_alpha(p.primary, 40));
        }
        paint_row_state(painter, theme, rect, shape.into(), resp);
    } else {
        painter.rect_filled(rect, shape, p.surface_container_high);
        if selected {
            painter.rect_stroke(rect, shape, egui::Stroke::new(2.5, p.primary), egui::StrokeKind::Inside);
        }
        state_layer(ui, theme, painter, resp, rect, shape);
    }
}

/// Liquid Glass: посветление строки или карточки под курсором и кольцо фокуса с клавиатуры.
fn paint_row_state(painter: &egui::Painter, theme: &Theme, rect: Rect, radius: CornerRadius, resp: &egui::Response) {
    if resp.hovered() || resp.is_pointer_button_down_on() {
        painter.add(crate::ui::ripple::hover_light(&resp.ctx, theme, rect, radius, 0.7));
    }
    if resp.has_focus() {
        painter.rect_stroke(rect, radius, Stroke::new(1.5, theme.palette.primary), egui::StrokeKind::Inside);
    }
}

/// Мини-превью окна в стиле Material 3: меню, панель и плеер на плотных поверхностях.
fn paint_preview_m3(painter: &egui::Painter, theme: &Theme, pv: Rect) {
    let p = &theme.palette;
    let extra_small = theme.shape_radius(ShapeRole::ExtraSmall) as f32;
    let small = theme.shape_radius(ShapeRole::Small) as f32;
    let medium = theme.shape_radius(ShapeRole::Medium) as f32;
    painter.rect_filled(pv, medium, p.surface);
    painter.rect_filled(Rect::from_min_size(pv.min + vec2(8.0, 10.0), vec2(pv.width() * 0.22, 14.0)), extra_small, p.secondary_container);
    let pane = Rect::from_min_max(pos2(pv.left() + pv.width() * 0.28, pv.top() + 8.0), pos2(pv.right() - 8.0, pv.bottom() - 26.0));
    painter.rect_filled(pane, small, p.surface_container_low);
    let bar = Rect::from_min_max(pos2(pv.left() + 10.0, pv.bottom() - 20.0), pos2(pv.right() - 10.0, pv.bottom() - 6.0));
    painter.rect_filled(bar, extra_small, p.surface_container_highest);
    painter.circle_filled(pos2(bar.center().x, bar.center().y), 5.0, p.primary);
}

/// Мини-превью окна в стиле Liquid Glass: цветные пятна «обоев» и три стеклянные панели с линзой поверх них.
fn paint_preview_glass(painter: &egui::Painter, theme: &Theme, pv: Rect) {
    let p = &theme.palette;
    let r = 12.0;
    // Пятна «обоев»: (положение в долях превью, радиус, цвет).
    let blobs = [
        (pos2(0.10, 0.18), 40.0, p.primary),
        (pos2(0.90, 0.28), 34.0, p.tertiary_container),
        (pos2(0.55, 1.00), 40.0, p.secondary_container),
    ];
    // Рисует пятна; scale > 1 даёт «линзу»: те же пятна, но крупнее и мягче
    // (так выглядит преломление и блюр, когда стекло лежит поверх картинки).
    let draw_blobs = |pt: &egui::Painter, focus: egui::Pos2, scale: f32, soft: bool| {
        for (f, radius, color) in blobs {
            let c = pv.min + vec2(pv.width() * f.x, pv.height() * f.y);
            let c = focus + (c - focus) * scale;
            if soft {
                // несколько слоёв с убывающей прозрачностью = размытый край
                for (k, a) in [(1.35_f32, 40_u8), (1.15, 70), (0.95, 110)] {
                    pt.circle_filled(c, radius * scale * k, with_alpha(color, a));
                }
            } else {
                pt.circle_filled(c, radius, color);
            }
        }
    };
    let clip = painter.with_clip_rect(pv);
    painter.rect_filled(pv, r, p.surface_container_lowest);
    draw_blobs(&clip, pv.center(), 1.0, false);

    let glass = |rr: Rect, rad: f32| {
        // Внутри панели: фон закрашен заново, поверх увеличенные мягкие пятна («линза»).
        let lens = painter.with_clip_rect(rr.intersect(pv));
        painter.rect_filled(rr, rad, p.surface_container_lowest);
        draw_blobs(&lens, rr.center(), 1.3, true);
        // Плёнка стекла.
        painter.rect_filled(rr, rad, Color32::from_white_alpha(if p.dark { 26 } else { 90 }));
    };
    glass(Rect::from_min_size(pv.min + vec2(8.0, 8.0), vec2(pv.width() * 0.24, pv.height() - 38.0)), 9.0);
    glass(Rect::from_min_max(pos2(pv.left() + pv.width() * 0.32, pv.top() + 8.0), pos2(pv.right() - 8.0, pv.bottom() - 32.0)), 9.0);
    glass(Rect::from_min_max(pos2(pv.left() + 10.0, pv.bottom() - 24.0), pos2(pv.right() - 10.0, pv.bottom() - 8.0)), 8.0);
}
