//! Кнопка «Сбросить все настройки и данные» (общая для Material 3 и Liquid Glass) и сам полный сброс.
//!
//! Сброс необратим, поэтому до подтверждения ничего не меняется. После подтверждения приложение возвращается
//! в состояние первого запуска: настройки и громкость по умолчанию, выход из SoundCloud, все локальные списки,
//! очередь, скачанные треки и кэши стёрты. Что стирается на диске, решает ядро (`mcrate_core::reset`), а что в
//! движке и контроллере, они сами (`Controller::reset_local_data`). Сервисам ничего не отправляется.

use egui::{Context, Id, Ui};
use mcrate_audio::Volume;

use crate::app::McrateApp;
use crate::settings::{GraphicsSettings, Preferences};
use crate::theme::Theme;
use crate::ui::components::{ConfirmDialog, DialogChoice, confirm_dialog};
use crate::ui::widgets::{ButtonKind, dialog_button};

/// Подпись кнопки сброса.
const RESET_LABEL: &str = "Сбросить все настройки и данные";

/// Что сказать в окне подтверждения: перечень удаляемого и то, что остаётся нетронутым.
const RESET_TEXT: &str = "Будут удалены настройки, понравившиеся треки, плейлисты, история, подписки, очередь, профиль, \
    скачанные треки, кэш и список своей коллекции. Вы выйдете из SoundCloud на этом компьютере. \
    Аккаунты на сервисах и ваши музыкальные файлы не затрагиваются. Это нельзя отменить.";

impl McrateApp {
    /// Кнопка сброса и окно подтверждения под ней. `kind`: вид кнопки в текущей теме.
    pub(super) fn reset_all_row(&mut self, ui: &mut Ui, theme: &Theme, kind: ButtonKind) {
        let pending_id = Id::unique("reset_all_confirm");
        if dialog_button(ui, theme, RESET_LABEL, None, kind).clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(pending_id, true));
        }
        if ui.ctx().data(|d| d.get_temp::<bool>(pending_id)).unwrap_or(false) {
            self.reset_all_dialog(ui.ctx(), theme, pending_id);
        }
    }

    /// Окно «Сбросить приложение?». `pending_id`: флаг «окно открыто» во временной памяти egui, после выбора он снимается.
    fn reset_all_dialog(&mut self, ctx: &Context, theme: &Theme, pending_id: Id) {
        let spec = ConfirmDialog {
            key: "reset_all", title: "Сбросить приложение?", text: RESET_TEXT, confirm_label: "Сбросить"
        };
        let Some(choice) = confirm_dialog(ctx, theme, &spec) else { return };
        ctx.data_mut(|d| d.insert_temp(pending_id, false));
        if choice == DialogChoice::Confirm {
            self.reset_all();
            super::profile::forget_profile_banner(ctx);
            ctx.request_repaint(); // движок исполняет сброс в своём потоке: через кадр покажем итог
        }
    }

    /// Возвращает приложение к состоянию первого запуска. Всё, что относится к сервисам, меняется только локально.
    fn reset_all(&mut self) {
        self.settings = GraphicsSettings::default();
        self.prefs = Preferences::default();
        // Громкость живёт в контроллере и при сохранении перезаписывает `prefs.volume`: без этого сброс бы не удержался.
        self.ctl.restore_volume(Volume::restore(self.prefs.volume, self.prefs.volume_before_mute));
        self.track_menu = None;
        self.playlist_dialog = None;
        self.import_dialog = None;
        self.open_playlist = None;
        self.open_mix = None;
        self.reset_home_search();
        let errors = self.ctl.reset_local_data();
        if !errors.is_empty() {
            self.ctl.status =
                Some(format!("Не всё удалось стереть (файлов: {}). Закройте программы, которые их используют, и повторите.", errors.len()));
        }
    }
}
