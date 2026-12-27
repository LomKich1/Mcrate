//! Тема = выбранный дизайн + палитра + параметры блюра.
//! Остальной UI не знает, какой дизайн включён: он просит у темы «поверхность»
//! (`theme.surface(...)`) и цвета, а тема сама решает, нарисовать это
//! как Material 3 или как Liquid Glass.

pub mod glass;
pub mod material3;
pub mod palette;

use egui::{Color32, Context, CornerRadius, Ui};

use crate::settings::{Design, GraphicsSettings, PaneFill, WindowBackdrop};
pub use palette::{Palette, with_alpha, with_alpha_over};

/// Семантические роли формы. Значения задаются в логических пикселях egui.
/// Матрица используется только Material 3; Liquid Glass сохраняет исходную геометрию.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShapeRole {
    None,
    ExtraSmall,
    Small,
    Medium,
    Large,
    ExtraLarge,
    Full,
}

/// Основные уровни типографической шкалы Material 3.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextRole {
    DisplayLarge,
    DisplayMedium,
    DisplaySmall,
    HeadlineLarge,
    HeadlineMedium,
    HeadlineSmall,
    TitleLarge,
    TitleMedium,
    TitleSmall,
    BodyLarge,
    BodyMedium,
    BodySmall,
    LabelLarge,
    LabelMedium,
    LabelSmall,
}

// Полные таблицы токенов. Помимо единого источника значений они позволяют
// проверить/перебрать всю шкалу, даже если конкретный экран пока не использует роль.
/// Непрозрачность панели в режиме «50 %» (половина от 255).
const HALF_PANE_ALPHA: u8 = 128;

/// Общая шкала скруглений (M3 Expressive). Радиусы в интерфейсе берутся только отсюда или из `shape_radius`.
pub(crate) mod radius {
    pub(crate) const EXTRA_SMALL: u8 = 4;
    pub(crate) const SMALL: u8 = 8;
    pub(crate) const MEDIUM: u8 = 12;
    pub(crate) const LARGE: u8 = 16;
    pub(crate) const LARGE_INCREASED: u8 = 20;
    pub(crate) const EXTRA_LARGE: u8 = 28;
    /// «Капсула»: egui сам ограничивает радиус половиной меньшей стороны.
    pub(crate) const FULL: u8 = 255;
}

const SHAPE_TOKENS: [(ShapeRole, u8, u8); 7] = [
    (ShapeRole::None, 0, 0),
    (ShapeRole::ExtraSmall, radius::EXTRA_SMALL, 8),
    (ShapeRole::Small, radius::SMALL, 12),
    (ShapeRole::Medium, radius::MEDIUM, 16),
    (ShapeRole::Large, radius::LARGE, 20),
    (ShapeRole::ExtraLarge, radius::EXTRA_LARGE, 28),
    (ShapeRole::Full, radius::FULL, 28),
];

const TEXT_TOKENS: [(TextRole, f32, f32); 15] = [
    (TextRole::DisplayLarge, 57.0, 34.0),
    (TextRole::DisplayMedium, 45.0, 32.0),
    (TextRole::DisplaySmall, 36.0, 34.0),
    (TextRole::HeadlineLarge, 32.0, 26.0),
    (TextRole::HeadlineMedium, 28.0, 24.0),
    (TextRole::HeadlineSmall, 24.0, 26.0),
    (TextRole::TitleLarge, 22.0, 22.0),
    (TextRole::TitleMedium, 16.0, 15.0),
    (TextRole::TitleSmall, 14.0, 14.0),
    (TextRole::BodyLarge, 16.0, 16.0),
    (TextRole::BodyMedium, 14.0, 15.0),
    (TextRole::BodySmall, 13.0, 12.5),
    (TextRole::LabelLarge, 14.0, 14.0),
    (TextRole::LabelMedium, 12.0, 12.5),
    (TextRole::LabelSmall, 12.0, 12.0),
];

/// Какие бывают поверхности (контейнеры) в интерфейсе.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Surface {
    /// Левая навигация.
    Rail,
    /// Правая панель «Сейчас играет». Стоит напротив рейки, поэтому материал и отступы у неё те же.
    SidePanel,
    /// Основная область (список, настройки).
    Content,
    /// Плавающая панель плеера внизу.
    PlayerBar,
}

/// Сколько курсор должен постоять на значке, прежде чем покажется подсказка, с (оба дизайна).
pub(crate) const TOOLTIP_DELAY: f32 = 1.0;

/// Ключ признака «прежний вид нажатия» в памяти egui (`Theme::classic_press`).
pub(crate) fn classic_press_id() -> egui::Id {
    egui::Id::unique("classic_press")
}

#[derive(Clone)]
pub struct Theme {
    pub settings: GraphicsSettings,
    pub palette: Palette,
}

impl Theme {
    pub fn new(settings: &GraphicsSettings) -> Self {
        Self { settings: settings.clone(), palette: Palette::from_settings(settings, settings.design) }
    }

    /// Белая плёнка наведения в Liquid Glass; `t` от 0 (нет наведения) до 1.
    pub(crate) fn hover_lift(&self, t: f32) -> Color32 {
        let max_alpha = if self.palette.dark { 30.0 } else { 120.0 };
        Color32::from_white_alpha((max_alpha * t.clamp(0.0, 1.0)) as u8)
    }

    pub fn design(&self) -> Design {
        self.settings.design
    }

    /// Рисуем ли настоящее стекло. Блюр и стекло включаются вместе с дизайном Liquid Glass
    /// (отдельного выключателя больше нет).
    pub fn glass_active(&self) -> bool {
        self.settings.design == Design::LiquidGlass
    }

    /// Края страницы размываются по живому снимку вместо заливки цветом панели.
    pub fn page_blur_active(&self) -> bool {
        self.glass_active() || (self.settings.background.is_some() && self.settings.photo_edge_blur)
    }

    /// Есть ли что-то за панелями: системный материал (Mica/Acrylic) или своя картинка фона.
    pub fn window_backdrop_active(&self) -> bool {
        self.settings.window_backdrop != WindowBackdrop::Off || self.settings.background.is_some()
    }

    /// Сплошной цвет фона окна, если за панелями нет ни стекла, ни Mica/Acrylic. Только тогда углы скруглённого среза
    /// (`ui::rounded_clip`) можно закрыть заглушками этого цвета: сквозь прозрачный фон они были бы видны тёмными квадратами.
    pub fn flat_backdrop(&self) -> Option<Color32> {
        (!self.glass_active() && !self.window_backdrop_active()).then_some(self.palette.surface)
    }

    /// Какой фон у центральной панели на самом деле. В Material 3 это всегда выбор пользователя. В Liquid Glass
    /// без Mica/Acrylic фон обычный: вместе с ним пропали бы обои, которые преломляет стекло.
    pub fn pane_fill(&self) -> PaneFill {
        if self.glass_active() {
            let material = self.settings.background.is_none() && self.window_backdrop_active();
            return if material { self.settings.pane_fill } else { PaneFill::Solid };
        }
        // Над своей картинкой «обычный» фон тоже просвечивает.
        match self.settings.pane_fill {
            PaneFill::Solid if self.settings.background.is_some() => PaneFill::Half,
            fill => fill,
        }
    }

    /// Цвет центральной панели с учётом `pane_fill`. `solid`: цвет обычного фона, `base`: тот же цвет без прозрачности.
    pub fn pane_color(&self, solid: Color32, base: Color32) -> Color32 {
        // Над своей картинкой плотность «обычной» панели выбирает пользователь.
        if let Some(style) = self.settings.background.filter(|_| !self.glass_active() && self.settings.pane_fill == PaneFill::Solid) {
            return with_alpha(base, (255.0 * style.panel.clamp(0.0, 1.0)) as u8);
        }
        match self.pane_fill() {
            PaneFill::Solid => solid,
            PaneFill::Half => with_alpha(base, HALF_PANE_ALPHA),
            PaneFill::Clear => Color32::TRANSPARENT,
        }
    }

    /// Радиус скругления больших панелей (совместимость с существующими вызовами).
    pub fn pane_radius(&self) -> u8 {
        self.shape_radius(ShapeRole::ExtraLarge)
    }

    /// Токен формы. У Liquid Glass намеренно сохранена прежняя шкала радиусов.
    pub fn shape_radius(&self, role: ShapeRole) -> u8 {
        SHAPE_TOKENS
            .iter()
            .find(|(candidate, _, _)| *candidate == role)
            .map(|(_, material3, glass)| if self.design() == Design::Material3 { *material3 } else { *glass })
            .unwrap_or(0)
    }

    /// Размеры текста для компонентов, которые используют общую шкалу.
    /// Значения M3 соответствуют базовым ролям (Display/Headline/Title/Body/Label),
    /// а размеры Liquid Glass оставлены близкими к прежним значениям интерфейса.
    pub fn text_size(&self, role: TextRole) -> f32 {
        TEXT_TOKENS
            .iter()
            .find(|(candidate, _, _)| *candidate == role)
            .map(|(_, material3, glass)| if self.design() == Design::Material3 { *material3 } else { *glass })
            .unwrap_or(14.0)
    }

    /// Высота двухстрочного элемента библиотеки. M3 использует размерный ряд 56/72/88;
    /// Liquid Glass остаётся на прежних 56 px, чтобы не сдвигать его прокрутку и inset.
    pub fn list_item_height(&self, lines: u8) -> f32 {
        if self.design() == Design::LiquidGlass {
            return 56.0;
        }
        match lines {
            0 | 1 => 56.0,
            2 => 72.0,
            _ => 88.0,
        }
    }

    /// Цвет заливки «тональных» элементов (выбранный пункт меню, круглые кнопки).
    pub fn tonal_fill(&self) -> Color32 {
        let p = &self.palette;
        match self.settings.design {
            Design::Material3 => p.secondary_container,
            Design::LiquidGlass => with_alpha(p.on_surface, if p.dark { 28 } else { 22 }),
        }
    }

    /// Заливка карточек внутри правой панели («Текст трека», «Об исполнителе»). В Material 3 панель прозрачна, как рейка,
    /// и лежит прямо на фоне окна, поэтому карточка это тональная поверхность. В Liquid Glass панель уже стеклянная:
    /// карточка остаётся лёгкой светлой плёнкой, а не вторым стеклом поверх первого.
    pub fn side_card_fill(&self) -> Color32 {
        let p = &self.palette;
        match self.settings.design {
            Design::Material3 => p.surface_container,
            Design::LiquidGlass => with_alpha(p.on_surface, if p.dark { 22 } else { 16 }),
        }
    }

    /// Цвет текста/иконки на тональной заливке.
    pub fn on_tonal(&self) -> Color32 {
        match self.settings.design {
            Design::Material3 => self.palette.on_secondary_container,
            Design::LiquidGlass => self.palette.on_surface,
        }
    }

    /// Прежний вид нажатия (масштаб 0,98, крапинки): только у Liquid Glass.
    pub fn classic_press(&self) -> bool {
        self.glass_active()
    }

    /// Применить визуальный стиль к egui (цвета виджетов, шрифты, отступы).
    pub fn apply(&self, ctx: &Context) {
        ctx.set_visuals(self.visuals());
        // `press_rect` не получает тему, поэтому вид нажатия лежит в памяти egui.
        ctx.data_mut(|data| data.insert_temp(classic_press_id(), self.classic_press()));

        // Сглаживание шрифтов (antialiasing) для обеих тем: feathering на краях
        // глифов + чуть мягче размер, чтобы Open Sans и Segoe UI не выглядели
        // «пиксельными» на обычных и HiDPI экранах.
        ctx.tessellation_options_mut(|opts| {
            opts.feathering = true;
            opts.feathering_size_in_pixels = 1.0;
        });

        // Типографика по шкале M3 (размеры в пикселях).
        ctx.all_styles_mut(|style| {
            // Подсказки egui (Liquid Glass) ждут столько же, сколько свои (`ui/tooltip.rs`).
            style.interaction.tooltip_delay = TOOLTIP_DELAY;
            use egui::{FontFamily::Proportional, FontId, TextStyle};
            style.text_styles.insert(TextStyle::Heading, FontId::new(self.text_size(TextRole::HeadlineSmall), crate::fonts::bold()));
            style.text_styles.insert(TextStyle::Body, FontId::new(self.text_size(TextRole::BodyMedium), Proportional));
            style.text_styles.insert(TextStyle::Button, FontId::new(self.text_size(TextRole::LabelLarge), Proportional));
            let small_size = if self.glass_active() { 12.0 } else { self.text_size(TextRole::BodySmall) };
            style.text_styles.insert(TextStyle::Small, FontId::new(small_size, Proportional));
            style.spacing.item_spacing = egui::vec2(10.0, 8.0);
            style.spacing.button_padding = if self.glass_active() { egui::vec2(14.0, 10.0) } else { egui::vec2(16.0, 8.0) };
            // Ближе к минимальной 44 pt зоне нажатия iOS, но без изменения геометрии
            // кастомных плеерных контролов и без влияния на Material 3.
            style.spacing.interact_size.y = if self.glass_active() { 44.0 } else { 40.0 };

            style.spacing.scroll = Self::scroll_style();
        });
    }

    /// Цвета и скругления egui-виджетов под текущую палитру и дизайн.
    fn visuals(&self) -> egui::Visuals {
        let p = &self.palette;
        let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };

        v.override_text_color = Some(p.on_surface);
        v.panel_fill = Color32::TRANSPARENT; // фон рисуем сами (см. paint_background)
        v.window_fill = p.surface_container_high;
        v.window_stroke = if self.glass_active() { egui::Stroke::NONE } else { egui::Stroke::new(1.0, p.outline_variant) };
        v.window_corner_radius = CornerRadius::same(self.shape_radius(ShapeRole::ExtraLarge));
        v.menu_corner_radius = CornerRadius::same(self.shape_radius(ShapeRole::Medium));
        // Фон полей ввода. Раньше был почти чёрный (surface_container_lowest), из-за чего поиск
        // выглядел чёрной полосой. В M3 поле заполняется тональным цветом поверхности; в стекле
        // это лёгкая полупрозрачная подсветка, сквозь которую видно фон.
        v.extreme_bg_color = match self.design() {
            Design::Material3 => p.surface_container_high,
            Design::LiquidGlass => with_alpha(p.on_surface, if p.dark { 26 } else { 20 }),
        };
        v.faint_bg_color = with_alpha(p.on_surface, 10);
        v.hyperlink_color = p.primary;
        v.selection.bg_fill = with_alpha(p.primary, 90);
        v.selection.stroke = egui::Stroke::new(1.0, p.primary);

        // Универсальные egui-контролы тоже получают тему. В Liquid Glass фон тише,
        // скругление мягче, а наведение/нажатие читаются как внутренний блик, а не как
        // плотная карточка. Ветка Material 3 сохраняет прежние токены без изменений
        // (полный M3-пилюльный радиус рассчитывают компоненты с учётом собственной высоты).
        let glass = self.glass_active();
        let pill = CornerRadius::same(if glass { 18 } else { 20 });
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = if glass { Color32::TRANSPARENT } else { p.surface_container };
        w.noninteractive.fg_stroke = egui::Stroke::new(1.0, p.on_surface_variant);
        w.noninteractive.bg_stroke = if glass { egui::Stroke::NONE } else { egui::Stroke::new(1.0, p.outline_variant) };
        if glass {
            // Без обводок. Наведение светлее покоя: на тёмной теме плёнка светлеет, на светлой тает.
            let alphas = if p.dark { [26, 48, 62] } else { [24, 12, 34] };
            for (state, alpha) in [&mut w.inactive, &mut w.hovered, &mut w.active].into_iter().zip(alphas) {
                state.bg_fill = with_alpha(p.on_surface, alpha);
                state.weak_bg_fill = state.bg_fill;
                state.bg_stroke = egui::Stroke::NONE;
                state.fg_stroke = egui::Stroke::new(1.0, p.on_surface);
                state.corner_radius = pill;
            }
            // Этим стилем egui рисует виджет в фокусе с клавиатуры (и под нажатой кнопкой мыши): кольцо.
            w.active.bg_stroke = egui::Stroke::new(1.5, p.primary);
        } else {
            for (state, fill) in [
                (&mut w.inactive, p.surface_container_highest),
                (&mut w.hovered, with_alpha_over(p.surface_container_highest, p.on_surface, 0.08)),
                (&mut w.active, with_alpha_over(p.surface_container_highest, p.on_surface, 0.12)),
            ] {
                state.bg_fill = fill;
                state.weak_bg_fill = fill;
                state.bg_stroke = egui::Stroke::NONE;
                state.fg_stroke = egui::Stroke::new(1.0, p.on_surface);
                state.corner_radius = pill;
            }
        }
        w.open.corner_radius = pill;
        v
    }

    /// Тонкий бегунок лежит в свободном правом поле и не перекрывает строки/карточки.
    fn scroll_style() -> egui::style::ScrollStyle {
        // Геометрия ScrollArea дополнительно отступает от верхнего и нижнего скруглений;
        // отдельную тень для бегунка не рисуем, чтобы он оставался частью основной поверхности.
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.bar_width = 8.0;
        scroll.floating_width = 3.0;
        scroll.floating_allocated_width = 0.0;
        scroll.handle_min_length = 30.0;
        scroll.bar_inner_margin = 3.0;
        scroll.bar_outer_margin = 0.0;
        scroll.dormant_handle_opacity = 0.38;
        scroll.active_handle_opacity = 0.72;
        scroll.interact_handle_opacity = 1.0;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.12;
        scroll.interact_background_opacity = 0.22;
        // Встроенное «затухание» краёв ScrollArea (egui 0.37, по умолчанию 50% на 20 px) выключено:
        // у горизонтальной полки оно затемняло правый край карточки до границы страницы, и дальше
        // карточка выглядела светлее, как полоса-тень у края панели.
        scroll.fade = egui::style::ScrollFadeStyle { strength: 0.0, size: 0.0 };
        scroll
    }

    /// Фон окна: в M3 это цвет surface, в Liquid Glass это обои, сквозь которые видно стекло.
    pub fn paint_background(&self, ui: &mut Ui, rect: egui::Rect) {
        match self.settings.design {
            Design::Material3 => material3::paint_background(self, ui, rect),
            Design::LiquidGlass => glass::paint_background(self, ui, rect),
        }
    }

    /// Нарисовать контейнер нужного вида и положить в него содержимое.
    pub fn surface<R>(&self, ui: &mut Ui, role: Surface, add: impl FnOnce(&mut Ui) -> R) -> R {
        match self.settings.design {
            Design::Material3 => material3::surface(self, ui, role, add),
            Design::LiquidGlass => glass::surface(self, ui, role, add),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ShapeRole, TextRole, Theme};
    use crate::settings::{Design, GraphicsSettings};

    #[test]
    fn material3_exposes_standard_shape_scale_and_list_heights() {
        let settings = GraphicsSettings { design: Design::Material3, ..GraphicsSettings::default() };
        let theme = Theme::new(&settings);

        assert_eq!(theme.shape_radius(ShapeRole::None), 0);
        assert_eq!(theme.shape_radius(ShapeRole::ExtraSmall), 4);
        assert_eq!(theme.shape_radius(ShapeRole::Small), 8);
        assert_eq!(theme.shape_radius(ShapeRole::Medium), 12);
        assert_eq!(theme.shape_radius(ShapeRole::Large), 16);
        assert_eq!(theme.shape_radius(ShapeRole::ExtraLarge), 28);
        assert_eq!(theme.list_item_height(1), 56.0);
        assert_eq!(theme.list_item_height(2), 72.0);
        assert_eq!(theme.list_item_height(3), 88.0);
    }

    #[test]
    fn liquid_glass_keeps_legacy_list_geometry_and_core_text_sizes() {
        let settings = GraphicsSettings { design: Design::LiquidGlass, ..GraphicsSettings::default() };
        let theme = Theme::new(&settings);

        assert_eq!(theme.list_item_height(1), 56.0);
        assert_eq!(theme.list_item_height(2), 56.0);
        assert_eq!(theme.text_size(TextRole::DisplaySmall), 34.0);
        assert_eq!(theme.text_size(TextRole::BodyMedium), 15.0);
        assert_eq!(theme.text_size(TextRole::LabelSmall), 12.0);
    }
}

#[cfg(test)]
mod pane_fill_tests {
    use super::*;

    fn theme(window_backdrop: WindowBackdrop, pane_fill: PaneFill) -> Theme {
        Theme::new(&GraphicsSettings { window_backdrop, pane_fill, ..GraphicsSettings::default() })
    }

    #[test]
    fn pane_can_be_removed_without_window_material() {
        let settings = GraphicsSettings { design: Design::Material3, pane_fill: PaneFill::Clear, ..GraphicsSettings::default() };
        assert_eq!(Theme::new(&settings).pane_fill(), PaneFill::Clear);
    }

    #[test]
    fn material_page_blur_follows_photo_not_window_material() {
        let mut settings = GraphicsSettings { design: Design::Material3, window_backdrop: WindowBackdrop::Mica, ..Default::default() };
        assert!(!Theme::new(&settings).page_blur_active());
        settings.background = Some(Default::default());
        assert!(Theme::new(&settings).page_blur_active());
        settings.photo_edge_blur = false;
        assert!(!Theme::new(&settings).page_blur_active());
        settings.design = Design::LiquidGlass;
        assert!(Theme::new(&settings).page_blur_active());
        settings.design = Design::Material3;
        settings.photo_edge_blur = true;
        settings.background = None;
        assert!(!Theme::new(&settings).page_blur_active());
    }

    #[test]
    fn pane_can_be_removed_over_own_background() {
        let background = Some(Default::default());
        let settings =
            GraphicsSettings { design: Design::Material3, background, pane_fill: PaneFill::Clear, ..GraphicsSettings::default() };
        let base = Color32::from_rgb(20, 40, 60);
        assert_eq!(Theme::new(&settings).pane_color(base, base), Color32::TRANSPARENT);
    }

    #[test]
    fn glass_keeps_wallpaper_without_window_material() {
        let settings = GraphicsSettings { design: Design::LiquidGlass, pane_fill: PaneFill::Clear, ..GraphicsSettings::default() };
        assert_eq!(Theme::new(&settings).pane_fill(), PaneFill::Solid);
    }

    #[test]
    fn pane_color_follows_setting() {
        let base = Color32::from_rgb(20, 40, 60);
        let color = |fill| theme(WindowBackdrop::Mica, fill).pane_color(base, base);
        assert_eq!(color(PaneFill::Solid), base);
        assert_eq!(color(PaneFill::Half).a(), HALF_PANE_ALPHA);
        assert_eq!(color(PaneFill::Clear), Color32::TRANSPARENT);
    }
}
