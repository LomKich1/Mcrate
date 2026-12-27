//! Запуск локальной библиотеки из «Быстрого выбора» на главной Liquid Glass.

use crate::app::McrateApp;

impl McrateApp {
    /// Включает всю библиотеку по порядку, начиная с трека `index`. Копия очереди делается только по клику.
    pub(super) fn play_library_from(&mut self, index: usize) {
        let items = self.ctl.library.clone();
        self.ctl.play_list(items, index);
    }
}
