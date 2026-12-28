//! Разделы оформления и воспроизведения.

use egui::Ui;
use egui_material_icons::icons as mi;

use super::controls::{Chip, Choice, Row, Trailing, group_label, settings_group};
use super::glass::{custom_theme_row, design_cards, glass_options, palette_preview, theme_menu};
use crate::app::McrateApp;
use crate::settings::{CROSSFADE_OPTIONS, Design, HomeVisual, TextSize, ThemePreset};
use crate::theme::Theme;

/// Исходный цвет темы «Эмбермайр» (красный). Нужен, чтобы тема «Свой цвет» с этим акцентом
/// при переключении светлая/тёмная возвращалась в «Эмбермайр», а не оставалась самодельной.
const EMBERMIRE_SEED: [u8; 3] = [0xE9, 0x31, 0x2F];

impl McrateApp {
    pub(super) fn settings_colors(&mut self, ui: &mut Ui, theme: &Theme) {
        self.personalization_theme_menu(ui, theme);
        self.personalization_dark_light(ui, theme);
    }

    pub(super) fn settings_typography(&mut self, ui: &mut Ui, theme: &Theme) {
        crate::fonts::font_settings(ui, theme);
        self.personalization_text_size(ui, theme);
    }

    /// Блок «Цветовая тема»: список готовых тем и свой цвет (раньше был только на экране «Оформление» Liquid Glass).
    fn personalization_theme_menu(&mut self, ui: &mut Ui, theme: &Theme) {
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
    pub(super) fn personalization_background(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut rows = vec![Row::new(mi::ICON_IMAGE, "Выбрать фото", Trailing::Action)];
        if self.settings.background.is_some() {
            rows.push(Row::new(mi::ICON_TUNE, "Настроить", Trailing::Action));
            rows.push(Row::new(mi::ICON_DELETE, "Убрать фон", Trailing::Action));
            if !theme.glass_active() {
                rows.push(Row::new(mi::ICON_BLUR_ON, "Размытие краёв контента", Trailing::Switch(&mut self.settings.photo_edge_blur)));
            }
        }
        match settings_group(ui, theme, "app_background", rows) {
            Some(0) => self.pick_background(),
            Some(1) => self.edit_background(),
            Some(2) => self.settings.background = None,
            _ => {}
        }
    }

    /// Блок «Главный экран»: выбор или отключение визуализации.
    pub(super) fn personalization_home_visual(&mut self, ui: &mut Ui, theme: &Theme) {
        group_label(ui, theme, "Визуализация");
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

    pub(super) fn personalization_effects(&mut self, ui: &mut Ui, theme: &Theme) {
        // «Анимации» это инверсия существующей настройки «уменьшить анимацию».
        let mut animations = !self.settings.reduce_motion;
        let rows = vec![
            Row::new(mi::ICON_AUTO_AWESOME, "Анимации", Trailing::Switch(&mut animations)),
            Row::new(mi::ICON_IMAGE, "Морфинг обложки", Trailing::Switch(&mut self.prefs.cover_morph)),
        ];
        settings_group(ui, theme, "effects", rows);
        self.settings.reduce_motion = !animations;
    }

    /// Блок «Дизайн»: прежний выбор дизайна и параметры стекла (перенесён из экрана «Оформление»).
    pub(super) fn personalization_design(&mut self, ui: &mut Ui, theme: &Theme) {
        design_cards(ui, theme, &mut self.settings.design);
        if self.settings.design == Design::LiquidGlass {
            ui.add_space(10.0);
            glass_options(ui, theme, &mut self.settings);
        }
    }

    pub(super) fn settings_playback_content(&mut self, ui: &mut Ui, theme: &Theme) {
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
        let rows = vec![
            Row::plain("Нормализация громкости", Trailing::Switch(&mut self.prefs.normalize_volume)),
            Row::plain("Автовоспроизведение", Trailing::Switch(&mut self.prefs.autoplay)),
        ];
        settings_group(ui, theme, "playback_other", rows);
        group_label(ui, theme, "Текст трека · экспериментально");
        let mut mode = if self.prefs.local_lyrics { 2 } else { usize::from(self.prefs.lyrics_fallback) };
        let chips = ["Сервисы", "Сервисы + ИИ", "Только ИИ"].into_iter().map(Chip::new).collect();
        let choice = Choice { chips, selected: &mut mode, stretch: false };
        let mut rows = vec![Row::plain("Источник", Trailing::Choice(choice))];
        rows.push(Row::plain("Выделять слова в строках", Trailing::Switch(&mut self.prefs.word_lyrics)));
        if self.prefs.local_lyrics || self.prefs.lyrics_fallback {
            let chips = ["W2V-BERT", "Whisper Turbo", "Qwen3 1.7B"].into_iter().map(Chip::new).collect();
            self.prefs.lyrics_model = self.prefs.lyrics_model.min(2);
            let choice = Choice { chips, selected: &mut self.prefs.lyrics_model, stretch: false };
            rows.push(Row::plain("Модель", Trailing::Choice(choice)));
            rows.push(Row::plain("Распознавать при открытии текста", Trailing::Switch(&mut self.prefs.auto_recognize)));
            rows.push(Row::plain("Использовать видеокарту NVIDIA (CUDA)", Trailing::Switch(&mut self.prefs.lyrics_gpu)));
        }
        settings_group(ui, theme, "local_lyrics", rows);
        self.prefs.local_lyrics = mode == 2;
        self.prefs.lyrics_fallback = mode == 1;
    }
}
