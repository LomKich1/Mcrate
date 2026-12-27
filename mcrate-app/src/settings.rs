//! Настройки оформления. Не секретные, поэтому можно хранить в обычном файле
//! (eframe сам кладёт их в папку данных приложения). Токены сюда НЕ попадают.

use serde::{Deserialize, Serialize}; // макросы: превращают структуру в текст и обратно

/// Какой из двух дизайнов включён.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Design {
    Material3,
    LiquidGlass,
}

/// Готовые цветовые темы. Список и цвета перенесены из проекта LomKich1/sheduleappreload
/// (ui/theme/AppTheme.kt), чтобы у двух приложений был единый вид.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemePreset {
    Dark,
    Light,
    Amoled, // «Монохром»: чисто чёрный фон, серые тона
    Embermire,
    VelvetRose,
    MistyWave,
    Glacier,
    GreenDusk,
    UrbanGray,
    SilentDawn,
    Sky,
    /// Свой цвет: палитра строится из `GraphicsSettings::accent`.
    Custom,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 12] = [
        Self::Dark,
        Self::Light,
        Self::Amoled,
        Self::Embermire,
        Self::VelvetRose,
        Self::MistyWave,
        Self::Glacier,
        Self::GreenDusk,
        Self::UrbanGray,
        Self::SilentDawn,
        Self::Sky,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Тёмная",
            Self::Light => "Светлая",
            Self::Amoled => "Монохром",
            Self::Embermire => "Эмбермайр",
            Self::VelvetRose => "Бархатная роза",
            Self::MistyWave => "Туманная волна",
            Self::Glacier => "Ледник",
            Self::GreenDusk => "Зелёные сумерки",
            Self::UrbanGray => "Городской серый",
            Self::SilentDawn => "Безмолвный рассвет",
            Self::Sky => "Голубая",
            Self::Custom => "Свой цвет",
        }
    }
}

/// Системный материал под окном (только Windows 11, сборка 22621+).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindowBackdrop {
    Off,
    Mica,    // спокойный материал, подтягивает цвет обоев рабочего стола
    Acrylic, // полупрозрачный блюр того, что находится за окном
}

/// Фон центральной панели: насколько сквозь неё виден фон окна.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PaneFill {
    /// Обычный фон темы.
    #[default]
    Solid,
    /// Фон темы с непрозрачностью 50 %.
    Half,
    /// Без фона: виден только фон окна.
    Clear,
}

impl PaneFill {
    pub const ALL: [PaneFill; 3] = [Self::Solid, Self::Half, Self::Clear];

    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "Обычный",
            Self::Half => "50 %",
            Self::Clear => "Убрать",
        }
    }
}

/// Качество «живого» фона стекла: во сколько раз уменьшается закадровая картинка, которую
/// преломляет стекло. Меньше = быстрее на слабых видеокартах, но стекло чуть «мылит».
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum GlassQuality {
    Full,        // родное разрешение
    Balanced,    // 0.75 по ширине и высоте
    Performance, // 0.5 по ширине и высоте
}

impl GlassQuality {
    pub const ALL: [GlassQuality; 3] = [Self::Full, Self::Balanced, Self::Performance];

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Полное",
            Self::Balanced => "Баланс",
            Self::Performance => "Быстро",
        }
    }
}

/// Визуализация на главном экране. Не влияет на выбранную фотографию фона.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HomeVisual {
    /// Блок «Моя волна» из точек над полками (как было раньше).
    #[default]
    Wave,
    /// Линии высот («как на карте рельефа»), которые двигает спектр. Волны на главной нет:
    /// линии занимают всю область главного экрана и лежат под содержимым.
    Topography,
    /// Только содержимое страницы, без волны и линий рельефа.
    Off,
}

impl HomeVisual {
    pub const ALL: [HomeVisual; 3] = [Self::Wave, Self::Topography, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::Wave => "Волна",
            Self::Topography => "Звуковая топография",
            Self::Off => "Без эффектов",
        }
    }
}

/// Всё, что настраивается на экране «Графика».
/// `#[serde(default)]`: если в старом файле настроек нет нового поля, берём значение по умолчанию.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct GraphicsSettings {
    pub design: Design,
    /// Пользовательский шрифт для обоих дизайнов; при общем сбросе возвращается шрифт темы.
    pub(crate) custom_font: Option<crate::fonts::CustomFont>,
    /// Выбранная цветовая тема.
    pub theme: ThemePreset,
    /// Только для темы «Свой цвет»: тёмная (true) или светлая (false) схема.
    pub dark: bool,
    /// Только для темы «Свой цвет»: исходный цвет, из него строится палитра.
    pub accent: [u8; 3],
    /// Радиус блюра стекла, в логических пикселях.
    pub blur_radius: f32,
    /// Сила преломления на краях стекла.
    pub refraction: f32,
    /// Непрозрачность «плёнки» стекла: 0 = чистый блюр, 1 = плотная заливка.
    pub glass_opacity: f32,
    /// Дисперсия: насколько расходятся цветовые каналы при преломлении.
    pub(crate) glass_chromatic: f32,
    /// Множитель блика на кромке относительно выбранной темы.
    pub(crate) glass_edge_light: f32,
    /// Множитель интенсивности тени относительно выбранной темы.
    pub(crate) glass_shadow: f32,
    /// Насыщенность фона под стеклом: единица сохраняет цвета, ноль убирает их.
    pub(crate) glass_saturation: f32,
    /// Насколько стекло компенсирует слишком яркие или тёмные участки за текстом.
    pub(crate) glass_contrast: f32,
    /// Подсветка кромки при приближении указателя.
    pub(crate) glass_pointer_light: f32,
    /// Повышает непрозрачность, не сбрасывая индивидуальные настройки оптики.
    pub(crate) glass_reduce_transparency: bool,
    /// Качество живого фона стекла (см. `GlassQuality`).
    pub glass_quality: GlassQuality,
    /// Отключает непрерывное движение декоративной волны и визуализатора.
    pub reduce_motion: bool,
    /// Визуализация главного экрана.
    pub home_visual: HomeVisual,
    pub window_backdrop: WindowBackdrop,
    /// Своя картинка фона; `None`: обычный фон темы.
    pub background: Option<crate::app_background::BackgroundStyle>,
    /// Размывать края контента поверх фотографии в Material 3. Не меняет саму фотографию.
    pub photo_edge_blur: bool,
    /// Фон центральной панели (см. `PaneFill`).
    pub pane_fill: PaneFill,
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            design: Design::LiquidGlass,
            custom_font: None,
            theme: ThemePreset::Dark,
            dark: true,
            accent: [0x4F, 0x7C, 0xFF],
            blur_radius: 22.0,
            refraction: 5.0,
            glass_opacity: 0.28,
            glass_chromatic: 0.04,
            glass_edge_light: 1.0,
            glass_shadow: 1.0,
            glass_saturation: 1.35,
            glass_contrast: 0.88,
            glass_pointer_light: 0.55,
            glass_reduce_transparency: false,
            glass_quality: GlassQuality::Balanced,
            reduce_motion: false,
            home_visual: HomeVisual::Wave,
            window_backdrop: WindowBackdrop::Off,
            background: None,
            photo_edge_blur: true,
            pane_fill: PaneFill::Solid,
        }
    }
}

impl GraphicsSettings {
    /// Пределы размытия в настройках и при чтении значения из старого файла.
    pub(crate) const GLASS_BLUR: std::ops::RangeInclusive<f32> = 2.0..=48.0;
    /// Сила преломления до пересчёта в смещение фона.
    pub(crate) const GLASS_REFRACTION: std::ops::RangeInclusive<f32> = 0.0..=14.0;
    /// Доли от нуля до единицы: плотность и дисперсия.
    pub(crate) const GLASS_FRACTION: std::ops::RangeInclusive<f32> = 0.0..=1.0;
    /// Множители блика, тени и насыщенности. Даже удвоенная тень слабее непрозрачной.
    pub(crate) const GLASS_FACTOR: std::ops::RangeInclusive<f32> = 0.0..=2.0;

    /// Качество фона зависит от видеокарты, а не от материала, поэтому его не сбрасываем.
    pub(crate) fn reset_glass_material(&mut self) {
        let defaults = Self::default();
        self.blur_radius = defaults.blur_radius;
        self.refraction = defaults.refraction;
        self.glass_opacity = defaults.glass_opacity;
        self.glass_chromatic = defaults.glass_chromatic;
        self.glass_edge_light = defaults.glass_edge_light;
        self.glass_shadow = defaults.glass_shadow;
        self.glass_saturation = defaults.glass_saturation;
        self.glass_contrast = defaults.glass_contrast;
        self.glass_pointer_light = defaults.glass_pointer_light;
    }

    /// Тёмная ли итоговая схема: у готовых тем это зашито в тему, у «Свой цвет» решает `dark`.
    pub fn is_dark(&self) -> bool {
        match self.theme {
            ThemePreset::Light => false,
            ThemePreset::Custom => self.dark,
            _ => true,
        }
    }

    /// Всё, от чего зависит палитра. Если ключ не изменился, палитру и обои пересчитывать не надо.
    pub fn palette_key(&self) -> (ThemePreset, [u8; 3], bool) {
        (self.theme, self.accent, self.dark)
    }
}

/// Ключ, под которым настройки лежат в хранилище eframe.
pub const STORAGE_KEY: &str = "mcrate.graphics.v1";

/// Язык интерфейса. Пока это только настройка: переводов строк в приложении нет,
/// поэтому выбор влияет на подпись в настройках, а не на тексты экранов.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Russian,
    English,
}

impl Language {
    /// Полное название (для строки настроек).
    pub fn label(self) -> &'static str {
        match self {
            Self::Russian => "Русский",
            Self::English => "English",
        }
    }
}

/// Размер текста: на самом деле масштаб всего интерфейса (размеры шрифтов зашиты в десятках
/// мест, поэтому меняем `zoom_factor` окна, а не шрифты по отдельности).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextSize {
    Small,
    Medium,
    Large,
}

impl TextSize {
    pub const ALL: [TextSize; 3] = [Self::Small, Self::Medium, Self::Large];

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "Маленький",
            Self::Medium => "Средний",
            Self::Large => "Крупный",
        }
    }

    /// Множитель масштаба интерфейса.
    pub fn zoom(self) -> f32 {
        match self {
            Self::Small => 0.9,
            Self::Medium => 1.0,
            Self::Large => 1.1,
        }
    }
}

/// Варианты кроссфейда в секундах (0 = выключен). Порядок совпадает с чипами на экране.
pub const CROSSFADE_OPTIONS: [u8; 5] = [0, 1, 3, 5, 10];

/// Общие пользовательские настройки (не оформление). Хранятся отдельно от `GraphicsSettings`:
/// их изменение не должно пересобирать тему и палитру каждый раз.
/// `#[serde(default)]`: поле, которого нет в старом файле, получает значение по умолчанию.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Preferences {
    pub language: Language,
    /// Показывать всплывающие сообщения (toast) внутри приложения.
    pub notifications: bool,
    // ---- воспроизведение ----
    /// Длина кроссфейда в секундах (одно из `CROSSFADE_OPTIONS`).
    pub crossfade_secs: u8,
    pub gapless: bool,
    pub normalize_volume: bool,
    pub autoplay: bool,
    pub background_play: bool,
    // ---- персонализация ----
    pub text_size: TextSize,
    pub cover_morph: bool,
    // ---- раскладка окна ----
    /// Ширина левой рейки вместе с отступами, выбранная перетаскиванием; `None`: по размеру окна (`window_layout::rail_target`).
    pub rail_width: Option<f32>,
    /// Ширина правой панели «Сейчас играет» без отступов, выбранная перетаскиванием; `None`: по размеру окна.
    pub side_panel_width: Option<f32>,
    // ---- громкость (записывается при сохранении, см. `McrateApp::save`) ----
    pub volume: f32,
    /// Что вернёт кнопка динамика, если приложение закрыли с выключенным звуком.
    pub volume_before_mute: f32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Language::Russian,
            notifications: true,
            crossfade_secs: 3,
            gapless: true,
            normalize_volume: true,
            autoplay: false,
            background_play: true,
            text_size: TextSize::Medium,
            cover_morph: true,
            rail_width: None,
            side_panel_width: None,
            volume: mcrate_audio::DEFAULT_VOLUME,
            volume_before_mute: mcrate_audio::DEFAULT_VOLUME,
        }
    }
}

impl Preferences {
    /// Что из настроек знает движок воспроизведения: нормализация громкости, длина кроссфейда и
    /// бесшовность. Целевые LUFS в интерфейсе не настраиваются и остаются по умолчанию.
    pub fn playback_settings(&self) -> mcrate_audio::PlaybackSettings {
        mcrate_audio::PlaybackSettings {
            normalize_volume: self.normalize_volume,
            crossfade_secs: self.crossfade_secs,
            gapless: self.gapless,
            ..Default::default()
        }
    }
}

/// Ключ, под которым `Preferences` лежат в хранилище eframe.
pub const PREFS_KEY: &str = "mcrate.prefs.v1";

#[cfg(test)]
mod tests {
    use super::*;

    struct GraphicsStorage(Option<String>);

    impl eframe::Storage for GraphicsStorage {
        fn get_string(&self, _: &str) -> Option<String> {
            self.0.clone()
        }
        fn set_string(&mut self, _: &str, value: String) {
            self.0 = Some(value);
        }
        fn remove_string(&mut self, _: &str) {
            self.0 = None;
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn glass_material_defaults_preserve_legacy_settings() {
        let store = GraphicsStorage(Some("(blur_radius:9.0,refraction:2.0,glass_opacity:0.5,glass_quality:Full)".into()));
        let restored: GraphicsSettings = eframe::get_value(&store, STORAGE_KEY).unwrap();
        assert_eq!(
            restored,
            GraphicsSettings {
                blur_radius: 9.0,
                refraction: 2.0,
                glass_opacity: 0.5,
                glass_quality: GlassQuality::Full,
                ..Default::default()
            }
        );
    }

    #[test]
    fn glass_material_round_trips_and_resets_without_changing_quality_or_theme() {
        let mut store = GraphicsStorage(None);
        let original = GraphicsSettings { theme: ThemePreset::Light, glass_quality: GlassQuality::Performance, ..Default::default() };
        let custom = GraphicsSettings {
            blur_radius: 14.5,
            refraction: 3.5,
            glass_opacity: 0.6,
            glass_chromatic: 0.17,
            glass_edge_light: 0.65,
            glass_shadow: 1.5,
            glass_saturation: 0.9,
            glass_contrast: 0.3,
            glass_pointer_light: 0.8,
            ..original.clone()
        };
        eframe::set_value(&mut store, STORAGE_KEY, &custom);
        let mut restored: GraphicsSettings = eframe::get_value(&store, STORAGE_KEY).unwrap();
        assert_eq!(restored, custom);
        restored.reset_glass_material();
        assert_eq!(restored, original);
    }

    #[test]
    fn playback_settings_follow_normalize_switch() {
        let mut prefs = Preferences::default();
        assert!(prefs.normalize_volume, "по умолчанию нормализация включена");
        assert!(prefs.playback_settings().normalize_volume);

        prefs.normalize_volume = false;
        assert!(!prefs.playback_settings().normalize_volume);
    }

    #[test]
    fn playback_settings_follow_crossfade_and_gapless() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.playback_settings().crossfade_secs, prefs.crossfade_secs);
        assert!(prefs.playback_settings().gapless, "по умолчанию бесшовность включена");

        for secs in CROSSFADE_OPTIONS {
            prefs.crossfade_secs = secs;
            assert_eq!(prefs.playback_settings().crossfade_secs, secs);
        }
        prefs.gapless = false;
        assert!(!prefs.playback_settings().gapless);
    }

    #[test]
    fn unrelated_prefs_do_not_change_playback_settings() {
        // Иначе приложение слало бы движку настройки при каждом клике по несвязанным переключателям
        let mut prefs = Preferences::default();
        let before = prefs.playback_settings();
        prefs.notifications = !prefs.notifications;
        prefs.autoplay = !prefs.autoplay;
        prefs.background_play = !prefs.background_play;
        prefs.cover_morph = !prefs.cover_morph;
        assert_eq!(prefs.playback_settings(), before);
    }
}
