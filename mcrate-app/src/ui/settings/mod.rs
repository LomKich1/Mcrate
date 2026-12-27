//! Меню настроек: окно поверх приложения с боковым списком разделов (не отдельный экран, в историю переходов не попадает).
//!
//! У каждой темы свой вид, а содержимое разделов общее: оно описывается строками `Row` и рисуется по теме.
//! - Material 3: сгруппированные строки навигации и карточки настроек (`controls.rs`);
//! - Liquid Glass: обычное «яблочное» меню без стекла, сгруппированные списки и переключатели iOS (`apple.rs`).
//!
//! Файлы:
//! - `menu.rs`: окно, шапка, боковой список, прокрутка и выбор раздела;
//! - `screens.rs`: разделы оформления и воспроизведение;
//! - `profile.rs`: «Профиль» (никнейм, аватарка, шапка, сведения);
//! - `more.rs`: «Общее», «Окно и панели», «Интеграции», «Хранилище и кеш», «О приложении»;
//! - `reset.rs`: кнопка «Сбросить все настройки и данные», окно подтверждения и сам полный сброс;
//! - `glass.rs`: блоки выбора оформления, общие для обеих тем (карточки дизайна, параметры стекла, меню тем);
//! - `apple.rs`: вид строк и подписей в Liquid Glass;
//! - `controls.rs`: общие виджеты (строки, чипы, переключатель Material 3, ряд акцентов, аватар).

mod apple;
mod glass;
pub(super) use glass::menu_button;
mod menu;
mod more;
mod profile;
pub(in crate::ui) use profile::PICTURE_EXT;
mod reset;
mod screens;

pub(crate) mod controls;

pub(crate) use menu::SettingsSection;

use std::sync::OnceLock;

/// Имя профиля по умолчанию: имя пользователя операционной системы. Показывается только на экране,
/// никуда не сохраняется и не отправляется (учётных записей в приложении нет). Без имени: «Гость».
/// Пока владелец не задал свой никнейм (`mcrate_core::Profile`), показывается это имя.
pub(in crate::ui) fn local_user_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        std::env::var("USERNAME") // Windows
            .or_else(|_| std::env::var("USER")) // Linux и macOS
            .ok()
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Гость".to_string())
    })
}
