//! Разделы меню настроек: «Персонализация», «Воспроизведение», «Приватность».
//!
//! Все значения хранятся в `Preferences` / `GraphicsSettings`. Настройки воспроизведения и приватности
//! пока только сохраняются: движок и сервер их не читают (см. подсказки внизу экранов).

use egui::Ui;
use egui_material_icons::icons as mi;

use super::controls::{Chip, Choice, Row, Trailing, group_label, settings_group};
use super::glass::{custom_theme_row, design_cards, glass_options, palette_preview, theme_menu};
use crate::app::McrateApp;
use crate::settings::{CROSSFADE_OPTIONS, Design, HomeVisual, StreamQuality, TextSize, ThemePreset, WaveQuality};
use crate::theme::Theme;

/// Исходный цвет темы «Эмбермайр» (красный). Нужен, чтобы тема «Свой цвет» с этим акцентом
/// при переключении светлая/тёмная возвращалась в «Эмбермайр», а не оставалась самодельной.
const EMBERMIRE_SEED: [u8; 3] = [0xE9, 0x31, 0x2F];

impl McrateApp {
    /// «Персонализация»: цветовая тема, светлая или тёмная схема, размер текста, эффекты и дизайн.
    pub(super) fn settings_personalization_content(&mut self, ui: &mut Ui, theme: &Theme) {
        self.personalization_theme_menu(ui, theme);
        self.personalization_dark_light(ui, theme);
        self.personalization_text_size(ui, theme);
        self.personalization_background(ui, theme);
        self.personalization_home_visual(ui, theme);
        self.personalization_effects(ui, theme);
        self.personalization_design(ui, theme);
    }

    /// Блок «Цветовая тема»: список готовых тем и свой цвет (раньше был только на экране «Оформление» Liquid Glass).
    fn personalization_theme_menu(&mut self, ui: &mut Ui, theme: &Theme) {
        group_label(ui, theme, "Цветовая тема");
        theme_menu(ui, theme, &mut self.settings);
        if self.settings.theme == ThemePreset::Custom {
            ui.add_space(10.0);
            custom_theme_row(ui, theme, &mut self.settings);
        }
        if theme.glass_active() {
            group_label(ui, theme, "Предпросмотр палитры");
            // Палитра текущей темы уже собрана (`theme.palette`): строить её заново каждый кадр дорого.
            palette_preview(ui, theme, &theme.palette);
        }
    }

    /// Блок «Тема»: переключатель тёмной и светлой схемы.
    fn personalization_dark_light(&mut self, ui: &mut Ui, theme: &Theme) {
        // ---------- тёмная / светлая ----------
        group_label(ui, theme, "Тема");
        let mut dark_idx = if self.settings.is_dark() { 0 } else { 1 };
        let was = dark_idx;
        let chips = vec![Chip::new("Тёмная"), Chip::new("Светлая")];
        settings_group(
            ui,
            theme,
            "dark_light",
            vec![Row::plain("", Trailing::Choice(Choice { chips, selected: &mut dark_idx, stretch: true }))],
        );
        if dark_idx != was {
            let dark = dark_idx == 0;
            match self.settings.theme {
                ThemePreset::Amoled | ThemePreset::Light => {
                    self.settings.theme = if dark { ThemePreset::Amoled } else { ThemePreset::Light }
                }
                // «Эмбермайр» тёмная: для светлой схемы остаётся тот же красный как «Свой цвет», обратно в тёмную возвращается сама тема.
                ThemePreset::Embermire => {
                    self.settings.theme = ThemePreset::Custom;
                    self.settings.accent = EMBERMIRE_SEED;
                    self.settings.dark = dark;
                }
                ThemePreset::Custom if dark && self.settings.accent == EMBERMIRE_SEED => {
                    self.settings.theme = ThemePreset::Embermire;
                }
                _ => {
                    self.settings.theme = ThemePreset::Custom;
                    self.settings.dark = dark;
                }
            }
        }
    }

    /// Блок «Размер текста».
    fn personalization_text_size(&mut self, ui: &mut Ui, theme: &Theme) {
        // ---------- размер текста ----------
        group_label(ui, theme, "Размер текста");
        let mut size_idx = TextSize::ALL.iter().position(|s| *s == self.prefs.text_size).unwrap_or(1);
        let chips = TextSize::ALL.iter().map(|s| Chip::new(s.label())).collect();
        settings_group(
            ui,
            theme,
            "text_size",
            vec![Row::plain("", Trailing::Choice(Choice { chips, selected: &mut size_idx, stretch: true }))],
        );
        self.prefs.text_size = TextSize::ALL[size_idx];
    }

    /// Блок «Фон приложения»: своя фотография за всеми экранами.
    fn personalization_background(&mut self, ui: &mut Ui, theme: &Theme) {
        group_label(ui, theme, "Фон приложения");
        let mut rows = vec![Row::new(mi::ICON_IMAGE, "Выбрать фото", Trailing::Action)];
        if self.settings.background.is_some() {
            rows.push(Row::new(mi::ICON_TUNE, "Настроить", Trailing::Action));
            rows.push(Row::new(mi::ICON_DELETE, "Убрать фон", Trailing::Action));
        }
        match settings_group(ui, theme, "app_background", rows) {
            Some(0) => self.pick_background(),
            Some(1) => self.edit_background(),
            Some(2) => self.settings.background = None,
            _ => {}
        }
    }

    /// Блок «Главный экран»: выбор или отключение визуализации.
    fn personalization_home_visual(&mut self, ui: &mut Ui, theme: &Theme) {
        group_label(ui, theme, "Главный экран");
        let mut idx = HomeVisual::ALL.iter().position(|v| *v == self.settings.home_visual).unwrap_or(0);
        let chips = HomeVisual::ALL.iter().map(|v| Chip::new(v.label())).collect();
        settings_group(
            ui,
            theme,
            "home_visual",
            vec![Row::plain("", Trailing::Choice(Choice { chips, selected: &mut idx, stretch: true }))],
        );
        self.settings.home_visual = HomeVisual::ALL[idx];
    }

    /// Блок «Эффекты»: анимации, морфинг обложки, качество волны.
    fn personalization_effects(&mut self, ui: &mut Ui, theme: &Theme) {
        // ---------- эффекты ----------
        group_label(ui, theme, "Эффекты");
        // «Анимации» это инверсия существующей настройки «уменьшить анимацию».
        let mut animations = !self.settings.reduce_motion;
        let mut wave_idx = WaveQuality::ALL.iter().position(|q| *q == self.prefs.wave_quality).unwrap_or(2);
        let wave_chips = WaveQuality::ALL.iter().map(|q| Chip::new(q.label())).collect();
        let rows = vec![
            Row::new(mi::ICON_AUTO_AWESOME, "Анимации", Trailing::Switch(&mut animations)),
            Row::new(mi::ICON_IMAGE, "Морфинг обложки", Trailing::Switch(&mut self.prefs.cover_morph)),
            Row::new(
                mi::ICON_GRAPHIC_EQ,
                "Качество волны",
                Trailing::Choice(Choice { chips: wave_chips, selected: &mut wave_idx, stretch: true }),
            ),
        ];
        settings_group(ui, theme, "effects", rows);
        self.settings.reduce_motion = !animations;
        self.prefs.wave_quality = WaveQuality::ALL[wave_idx];
    }

    /// Блок «Дизайн»: прежний выбор дизайна и параметры стекла (перенесён из экрана «Оформление»).
    fn personalization_design(&mut self, ui: &mut Ui, theme: &Theme) {
        // ---------- дизайн и тема (перенесено из прежнего экрана «Оформление») ----------
        group_label(ui, theme, "Дизайн");
        design_cards(ui, theme, &mut self.settings.design);
        if self.settings.design == Design::LiquidGlass {
            ui.add_space(10.0);
            glass_options(ui, theme, &mut self.settings);
        }
    }

    /// «Воспроизведение»: качество стриминга, переходы между треками, прочее.
    pub(super) fn settings_playback_content(&mut self, ui: &mut Ui, theme: &Theme) {
        // ---------- качество звука ----------
        group_label(ui, theme, "Качество звука");
        // Lossless пока недоступен (замок): выбрать его нельзя.
        let mut quality_idx = match self.prefs.stream_quality {
            StreamQuality::Low => 0,
            StreamQuality::Medium => 1,
            StreamQuality::High | StreamQuality::Lossless => 2,
        };
        let chips = vec![Chip::new("Низкое"), Chip::new("Среднее"), Chip::new("Высокое"), Chip::locked("Lossless")];
        settings_group(
            ui,
            theme,
            "stream_quality",
            vec![Row::plain("Качество стриминга", Trailing::Choice(Choice { chips, selected: &mut quality_idx, stretch: false }))],
        );
        self.prefs.stream_quality = [StreamQuality::Low, StreamQuality::Medium, StreamQuality::High][quality_idx.min(2)];

        // ---------- переходы ----------
        group_label(ui, theme, "Переходы");
        let mut fade_idx = CROSSFADE_OPTIONS.iter().position(|s| *s == self.prefs.crossfade_secs).unwrap_or(2);
        let fade_labels: Vec<String> =
            CROSSFADE_OPTIONS.iter().map(|s| if *s == 0 { "Выкл".to_string() } else { format!("{s}s") }).collect();
        let chips = fade_labels.iter().map(|l| Chip::new(l)).collect();
        let rows = vec![
            Row::plain("Кроссфейд", Trailing::Choice(Choice { chips, selected: &mut fade_idx, stretch: false })),
            Row::plain("Бесшовное воспроизведение", Trailing::Switch(&mut self.prefs.gapless)),
        ];
        settings_group(ui, theme, "transitions", rows);
        self.prefs.crossfade_secs = CROSSFADE_OPTIONS[fade_idx];

        // ---------- прочее ----------
        group_label(ui, theme, "Прочее");
        let mut rows = vec![
            Row::plain("Нормализация громкости", Trailing::Switch(&mut self.prefs.normalize_volume)),
            Row::plain("Автовоспроизведение", Trailing::Switch(&mut self.prefs.autoplay)),
        ];
        // Трей есть только в Windows; без него переключателю нечего делать (см. `background.rs`).
        if crate::tray::SUPPORTED {
            rows.push(Row::plain("Сворачивать в трей при закрытии", Trailing::Switch(&mut self.prefs.background_play)));
        }
        settings_group(ui, theme, "playback_other", rows);
    }

    /// «Приватность»: профиль и данные. Сервера и аккаунтов нет, поэтому это только сохраняемые переключатели.
    pub(super) fn settings_privacy_content(&mut self, ui: &mut Ui, theme: &Theme) {
        group_label(ui, theme, "Профиль");
        let rows = vec![
            Row::plain("Публичный профиль", Trailing::Switch(&mut self.prefs.public_profile)),
            Row::plain("Показывать, что я слушаю", Trailing::Switch(&mut self.prefs.show_listening)),
        ];
        settings_group(ui, theme, "privacy_profile", rows);

        group_label(ui, theme, "Данные");
        let rows = vec![
            Row::plain("Делиться статистикой", Trailing::Switch(&mut self.prefs.share_stats)),
            Row::plain("Персональные рекомендации", Trailing::Switch(&mut self.prefs.personal_recs)),
            Row::plain("Отключить аналитику", Trailing::Switch(&mut self.prefs.disable_analytics)),
        ];
        settings_group(ui, theme, "privacy_data", rows);
    }
}
