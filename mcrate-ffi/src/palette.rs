//! Цветовые роли для Compose без зависимости от формата хранения Color32.
use mcrate_palette::{Design, Palette, ThemePreset};

macro_rules! roles {
    ($($role:ident),+ $(,)?) => {
        #[derive(uniffi::Record)]
        pub struct ThemeColors {
            pub dark: bool,
            $(pub $role: u32,)+
        }

        impl From<Palette> for ThemeColors {
            fn from(p: Palette) -> Self {
                Self {
                    dark: p.dark,
                    $($role: u32::from_be_bytes([255, p.$role.r(), p.$role.g(), p.$role.b()]),)+
                }
            }
        }
    };
}

roles!(
    primary, on_primary, primary_container, on_primary_container, inverse_primary,
    secondary, on_secondary, secondary_container, on_secondary_container,
    tertiary, on_tertiary, tertiary_container, on_tertiary_container,
    error, on_error, error_container, on_error_container, surface_dim, surface, surface_tint, surface_bright,
    surface_container_lowest, surface_container_low, surface_container, surface_container_high, surface_container_highest,
    on_surface, on_surface_variant, outline, outline_variant, inverse_surface, inverse_on_surface,
    surface_variant, background, on_background, scrim,
    primary_fixed, primary_fixed_dim, on_primary_fixed, on_primary_fixed_variant,
    secondary_fixed, secondary_fixed_dim, on_secondary_fixed, on_secondary_fixed_variant,
    tertiary_fixed, tertiary_fixed_dim, on_tertiary_fixed, on_tertiary_fixed_variant,
);

#[uniffi::export]
pub fn theme_colors(name: String, accent: u32, dark: bool, glass: bool) -> ThemeColors {
    let preset = ThemePreset::ALL.into_iter().find(|p| format!("{p:?}") == name).unwrap_or(ThemePreset::Dark);
    let [_, r, g, b] = accent.to_be_bytes();
    let design = if glass { Design::LiquidGlass } else { Design::Material3 };
    Palette::for_design(preset, [r, g, b], dark, design).into()
}

#[test]
fn android_colors_preserve_channels_and_custom_mode() {
    let red = theme_colors("Embermire".into(), 0, false, false);
    assert_eq!(red.primary, 0xffe9312f);
    assert_eq!(red.surface, 0xff160f10);
    for glass in [true, false] {
        for dark in [true, false] {
            assert_eq!(theme_colors("Custom".into(), 0x4f7cff, dark, glass).dark, dark);
        }
    }
}
