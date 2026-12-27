//! Полный сброс приложения: всё локальное стирается, из сервисов приложение выходит.
//!
//! Сервисам при этом ничего не отправляется: лайки, подписки и плейлисты на самом SoundCloud остаются как были.
//! Сброс убирает только то, что лежит на этом компьютере: токен входа, списки, историю, очередь, скачанные
//! треки, кэш потока и обложек, профиль и список своей коллекции. Музыкальные файлы пользователя не удаляются.
//! Сам порядок действий важен: сначала выход (он записывает файл лайков), потом стирание файлов, и только потом
//! списки открываются заново с диска уже пустыми.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use mcrate_audio::RepeatMode;
use mcrate_core::{GenreCache, History, Likes, Playlists, Profile, Subscriptions, paths};

use super::{AccountState, Controller, QueueView, liked_keys};

impl Controller {
    /// Стирает все локальные данные и выходит из SoundCloud (только на этом компьютере).
    /// Возвращает описания файлов, которые удалить не вышло (пусто: всё стёрто).
    pub fn reset_local_data(&mut self) -> Vec<String> {
        // Выход забывает токен в приложении и в хранилище паролей; запроса к сервису он не делает.
        self.soundcloud_sign_out();
        self.youtube_sign_out();
        if let Some(engine) = &self.engine {
            engine.reset_local_data(); // звук, очередь, кэш потока, загрузки: в потоке движка
        }
        let mut errors = mcrate_core::reset::wipe_local_data();
        for kind in [mcrate_core::ProviderKind::Yandex, mcrate_core::ProviderKind::Vk] {
            if let Err(message) = self.set_catalog_token(kind, None) {
                errors.push(format!("{}: {message}", super::provider_label(kind)));
            }
        }
        self.local.clear();
        if let Some(covers) = &self.covers {
            covers.clear();
        }
        self.reopen_stores();
        self.forget_session_state();
        errors
    }

    /// Открывает хранилища заново: файлов уже нет, поэтому списки пусты, а профиль получает новую дату создания.
    fn reopen_stores(&mut self) {
        self.history = History::open(paths::history_file());
        self.likes = Likes::open(paths::likes_file());
        self.liked = Arc::new(liked_keys(self.likes.items()));
        self.playlists = Playlists::open(paths::playlists_file());
        self.profile = Profile::open(paths::profile_file());
        self.genres = GenreCache::open(paths::genres_file());
        let discovery = self.rt.as_ref().and_then(|rt| super::new_discovery(rt, self.soundcloud.as_ref()));
        let avatars = self.rt.as_ref().and_then(|rt| super::new_avatars(rt, self.soundcloud.as_ref()));
        let pages = self.rt.as_ref().and_then(|rt| super::new_pages(rt, self.soundcloud.as_ref()));
        self.home.reset(discovery, avatars, pages);
        self.subscriptions = Subscriptions::open(paths::subscriptions_file());
    }

    /// Обнуляет всё, что приложение держит только в памяти: показанные списки, ошибки, флаги фоновых сверок.
    fn forget_session_state(&mut self) {
        self.avatar = None;
        self.avatar_busy = false;
        self.avatar_error = None;
        self.library.clear();
        self.downloaded.clear();
        self.downloaded_times.clear();
        self.now = None;
        self.queue = QueueView { shuffle: false, repeat: RepeatMode::Off };
        self.next_track = None;
        self.upcoming = Default::default();
        self.status = None;
        self.download_status = None;
        self.play_error = None;
        self.download_visuals = Arc::new(HashMap::new());
        self.playing = false;
        self.loading = false;
        self.position = Duration::ZERO;
        self.download_progress = None;
        self.pause_intent = false;
        self.seek_hold = None;
        self.subscription_profiles.clear();
        self.subscriptions_syncing = false;
        self.subscriptions_toggled.clear();
        self.subscriptions_synced_since_sign_in = false;
        self.reset_sync_state();
    }

    /// Выброшены ли ответы фоновых сверок: после выхода из аккаунта они уже ничьи и не должны менять списки.
    /// Без этого сверка, начатая до сброса, вернула бы в пустые лайки и подписки то, что пришло с сервиса.
    pub(super) fn drop_stale_sync_events(&mut self) -> bool {
        if matches!(self.soundcloud_state(), AccountState::SignedIn { .. }) {
            return false;
        }
        // Лайки здесь не трогаем: у них своя проверка входа по сервису (`poll_likes`), а YouTube Music мог остаться в аккаунте.
        while self.subscriptions_rx.try_recv().is_ok() {}
        true
    }
}
