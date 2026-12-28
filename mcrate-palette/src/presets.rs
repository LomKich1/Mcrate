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
