//! Лайки и аккаунт SoundCloud: отправка одного лайка и полная сверка списка с аккаунтом.
//!
//! Источник правды остаётся `mcrate_core::Likes` (файл `likes.txt`): лайк ставится здесь сразу, а на сервис уходит в фоне.
//! Не ушёл (нет сети, отказ) — лайк здесь остаётся, и очередная сверка отправит его снова. Сверка идёт один раз после входа:
//! в фоне только сеть, сами лайки меняет лишь этот поток (`poll_likes`), чтобы клики во время сверки не потерялись.

use std::sync::Arc;

use mcrate_core::likes_sync::{LikesPushOutcome, LikesSyncPlan, apply_toggles, push_plan};
use mcrate_core::{ProviderError, ProviderKind, Track};

use super::{AccountState, Controller, liked_keys};

/// Сервис, с которым сверяем лайки.
const SYNCED: ProviderKind = ProviderKind::SoundCloud;

/// Ответ фоновых задач лайков.
pub(super) enum LikesEvent {
    /// Первая часть сверки: лайки аккаунта (или почему их не получить).
    Fetched(Result<Vec<Track>, String>),
    /// Своё отправлено в аккаунт: `remote` это список до отправки, `outcome` её итог.
    Pushed { remote: Vec<Track>, outcome: LikesPushOutcome },
    /// Одиночная отправка не удалась. Локально лайк не откатываем: сверка отправит его позже.
    SendFailed { track: Track, liked: bool, error: ProviderError },
    /// Повторная отправка после ручной авторизации завершилась успешно.
    SendRetried,
}

impl Controller {
    /// Идёт ли сверка лайков (нужно для перерисовки и подписи на экране).
    pub fn likes_syncing(&self) -> bool {
        self.likes_syncing
    }

    /// Отправляет в аккаунт поставленный или снятый здесь лайк (в фоне). Лайки других сервисов и работа без входа ничего не делают.
    pub(super) fn send_like(&mut self, track: &Track, liked: bool) {
        self.send_like_request(track, liked, false);
    }

    /// Повторяет только последний лайк, остановленный антибот-проверкой.
    pub(super) fn retry_robot_like(&mut self, track: &Track, liked: bool) {
        self.send_like_request(track, liked, true);
    }

    /// Отправляет лайк в фоне; `retry` нужен, чтобы показать результат восстановления, не засоряя обычные клики.
    fn send_like_request(&mut self, track: &Track, liked: bool, retry: bool) {
        if track.provider != SYNCED || !matches!(self.soundcloud_state(), AccountState::SignedIn { .. }) {
            return;
        }
        let Some(sc) = self.soundcloud.clone() else { return };
        // Новое действие становится актуальным вместо предыдущего запроса, который мог ждать ручной авторизации.
        self.pending_robot_retry = None;
        self.robot_check_status = None;
        if retry {
            self.status = Some("Повторяем отправку лайка на SoundCloud…".to_string());
            eprintln!("SoundCloud: повторная отправка лайка запущена");
        }
        if self.likes_syncing {
            // Список аккаунта мог быть получен до этого клика: сверка поправит его (`apply_toggles`).
            self.likes_toggled.push((track.clone(), liked));
        }
        let (tx, track) = (self.likes_tx.clone(), track.clone());
        self.rt().spawn(async move {
            use mcrate_core::MusicProvider; // метод `set_like` принадлежит трейту
            match sc.set_like(&track, liked).await {
                Ok(()) if retry => {
                    let _ = tx.send(LikesEvent::SendRetried);
                }
                Err(error) => {
                    let _ = tx.send(LikesEvent::SendFailed { track, liked, error });
                }
                Ok(()) => {}
            }
        });
    }

    /// Запускает сверку один раз с момента последнего входа (зовёт `tick`).
    pub(super) fn sync_likes_after_sign_in(&mut self) {
        if !self.likes_synced_since_sign_in && matches!(self.soundcloud_state(), AccountState::SignedIn { .. }) {
            self.likes_synced_since_sign_in = true;
            self.sync_likes();
        }
    }

    /// Выход из аккаунта: следующая сверка снова считается первой. Иначе при входе под другим аккаунтом лайки прежнего,
    /// которых нет у нового, сочли бы снятыми на сайте и стёрли.
    pub(super) fn forget_likes_sync(&mut self) {
        self.likes_synced_since_sign_in = false;
        self.likes.forget_sync(SYNCED);
    }

    /// Полная сверка: `sync_plan` → `apply_pulled` → `push_plan` → `finish_sync`. Можно звать повторно.
    pub fn sync_likes(&mut self) {
        if self.likes_syncing {
            return;
        }
        let Some(sc) = self.soundcloud.clone() else { return };
        if !matches!(self.soundcloud_state(), AccountState::SignedIn { .. }) {
            return;
        }
        self.likes_syncing = true;
        self.likes_toggled.clear();
        let tx = self.likes_tx.clone();
        self.rt().spawn(async move {
            use mcrate_core::MusicProvider;
            let remote = sc.liked_tracks().await.map_err(|e| e.to_string());
            let _ = tx.send(LikesEvent::Fetched(remote));
        });
    }

    /// Вторая часть сверки: лайки аккаунта получены. Применяем пришедшее и отправляем своё в фоне.
    fn push_likes(&mut self, mut remote: Vec<Track>) {
        let Some(sc) = self.soundcloud.clone() else {
            self.likes_syncing = false;
            return;
        };
        apply_toggles(&mut remote, &self.likes_toggled);
        let plan: LikesSyncPlan = self.likes.sync_plan(SYNCED, &remote);
        self.likes.apply_pulled(SYNCED, &plan);
        self.liked = Arc::new(liked_keys(self.likes.items()));
        let tx = self.likes_tx.clone();
        self.rt().spawn(async move {
            let outcome = push_plan(sc.as_ref(), &plan).await;
            let _ = tx.send(LikesEvent::Pushed { remote, outcome });
        });
    }

    /// Конец сверки: запоминаем, что теперь согласовано с аккаунтом, и сообщаем о неудачах (успех не шумит).
    fn finish_likes_sync(&mut self, mut remote: Vec<Track>, outcome: LikesPushOutcome) {
        self.likes_syncing = false;
        // Клики во время отправки тоже уже ушли в аккаунт.
        apply_toggles(&mut remote, &self.likes_toggled);
        self.likes.finish_sync(SYNCED, &remote, &outcome);
        if let Some(why) = &outcome.stopped_by {
            self.status = Some(format!("Не удалось сверить лайки: {why}"));
        } else if outcome.failed() > 0 {
            self.status = Some(format!("Не все лайки отправлены на SoundCloud ({} шт.): повторим при следующей сверке", outcome.failed()));
        }
    }

    /// Забирает ответы фоновых задач лайков. Флаг сверки гасят только события самой сверки.
    pub(super) fn poll_likes(&mut self) {
        if self.drop_stale_sync_events() {
            return;
        }
        while let Ok(event) = self.likes_rx.try_recv() {
            match event {
                LikesEvent::Fetched(Ok(remote)) => self.push_likes(remote),
                LikesEvent::Fetched(Err(e)) => {
                    self.likes_syncing = false;
                    self.status = Some(format!("Не удалось сверить лайки: {e}"));
                }
                LikesEvent::Pushed { remote, outcome } => self.finish_likes_sync(remote, outcome),
                LikesEvent::SendRetried => {
                    self.status = Some("Добавлено в понравившиеся SoundCloud".to_string());
                }
                LikesEvent::SendFailed { track, liked, error } => {
                    // До аккаунта этот клик не дошёл: сверка не должна считать его выполненным.
                    if let Some(i) = self.likes_toggled.iter().rposition(|(t, _)| t.provider == track.provider && t.id == track.id) {
                        self.likes_toggled.remove(i);
                    }
                    let status = format!("Не удалось отправить лайк на SoundCloud: {error}");
                    if matches!(&error, ProviderError::BotCheck) {
                        self.robot_check_status = Some(status.clone());
                        self.pending_robot_retry = Some((track, liked));
                    }
                    self.status = Some(status);
                }
            }
        }
    }
}
