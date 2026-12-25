//! Лайки и плейлисты аккаунтов (SoundCloud, YouTube Music): отправка одного лайка и повторяющаяся сверка с аккаунтом.
//!
//! Источник правды остаётся `mcrate_core::Likes` (файл `likes.txt`): лайк ставится здесь сразу, а на сервис уходит в фоне.
//! Не ушёл (нет сети, отказ) — лайк здесь остаётся, и очередная сверка отправит его снова. Сверка идёт после входа, затем
//! по расписанию (`SyncSchedule`) и по кнопке; сервисы сверяются по одному: сначала лайки, потом плейлисты (только
//! чтение с сервиса). В фоне только сеть, сами списки меняет лишь этот поток (`poll_likes`), чтобы клики во время сверки
//! не потерялись.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mcrate_core::likes_sync::{LikesPushOutcome, LikesSyncPlan, apply_toggles, push_plan};
use mcrate_core::playlists_sync::fetch_remote;
use mcrate_core::sync_schedule::SyncSchedule;
use mcrate_core::{MusicProvider, ProviderError, ProviderKind, RemotePlaylist, Track};

use super::{AccountState, Controller, liked_keys, provider_label};

/// Сервисы с аккаунтом, лайки и плейлисты которых сверяются.
const SYNCED: [ProviderKind; 2] = [ProviderKind::SoundCloud, ProviderKind::YoutubeMusic];

/// Этап сверки одного сервиса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SyncStage {
    Likes,
    Playlists,
}

/// Что сверяется сейчас, что ждёт очереди и когда сверять снова.
#[derive(Default)]
pub(super) struct SyncState {
    /// Сервис и этап, которые идут сейчас.
    active: Option<(ProviderKind, SyncStage)>,
    /// Сервисы, ждущие своей очереди.
    queue: VecDeque<ProviderKind>,
    /// Сервисы, поставленные в очередь с последнего входа (при входе первая сверка идёт сразу).
    started: HashSet<ProviderKind>,
    schedule: SyncSchedule,
    /// Идёт ли круг сверки (от первого сервиса до последнего): по его концу назначается следующий.
    cycle_open: bool,
    /// В этом круге что-то не удалось: следующая попытка будет раньше обычного.
    cycle_failed: bool,
    /// Ручная сверка: у плейлистов запрашиваются все треки, а не только у изменившихся.
    full: bool,
    /// Последнее показанное предупреждение: повтор того же текста при очередной сверке не мигает заново.
    last_notice: Option<String>,
}

/// Ответ фоновых задач лайков и плейлистов.
pub(super) enum LikesEvent {
    /// Первая часть сверки: лайки аккаунта (или почему их не получить).
    Fetched(ProviderKind, Result<Vec<Track>, String>),
    /// Своё отправлено в аккаунт: `remote` это список до отправки, `outcome` её итог.
    Pushed { provider: ProviderKind, remote: Vec<Track>, outcome: LikesPushOutcome },
    /// Одиночная отправка не удалась. Локально лайк не откатываем: сверка отправит его позже.
    SendFailed { track: Track, liked: bool, error: ProviderError },
    /// Повторная отправка после ручной авторизации завершилась успешно.
    SendRetried(ProviderKind),
    /// Плейлисты аккаунта получены (или причина, почему нет).
    PlaylistsFetched(ProviderKind, Result<Vec<RemotePlaylist>, ProviderError>),
}

impl Controller {
    /// Идёт ли сверка лайков (нужно для подписи на экране «Понравившиеся»).
    pub fn likes_syncing(&self) -> bool {
        matches!(self.sync.active, Some((_, SyncStage::Likes)))
    }

    /// Идёт ли любая сверка с аккаунтами или ждёт очереди (для перерисовки и кнопки «Синхронизировать»).
    pub fn account_syncing(&self) -> bool {
        self.sync.active.is_some() || !self.sync.queue.is_empty()
    }

    /// Есть ли вход хотя бы в один сервис, который можно сверять (иначе кнопка «Синхронизировать» не нужна).
    pub fn can_sync_accounts(&self) -> bool {
        SYNCED.iter().any(|k| self.is_signed_in(*k))
    }

    /// Через сколько проснуться для назначенной сверки: в простое окно не перерисовывается, а `tick` без кадров не зовут.
    pub fn sync_wake_in(&self) -> Option<Duration> {
        self.sync.schedule.wake_in(Instant::now())
    }

    pub(super) fn is_signed_in(&self, kind: ProviderKind) -> bool {
        let state = match kind {
            ProviderKind::SoundCloud => self.soundcloud_state(),
            ProviderKind::YoutubeMusic => self.youtube_state(),
            _ => return false,
        };
        matches!(state, AccountState::SignedIn { .. })
    }

    /// Провайдер сервиса с аккаунтом.
    fn account_provider(&self, kind: ProviderKind) -> Option<Arc<dyn MusicProvider>> {
        match kind {
            ProviderKind::SoundCloud => self.soundcloud.clone().map(|p| p as Arc<dyn MusicProvider>),
            ProviderKind::YoutubeMusic => self.youtube.clone().map(|p| p as Arc<dyn MusicProvider>),
            _ => None,
        }
    }

    /// Отправляет в аккаунт поставленный или снятый здесь лайк (в фоне). Лайки сервисов без входа ничего не делают.
    pub(super) fn send_like(&mut self, track: &Track, liked: bool) {
        self.send_like_request(track, liked, false);
    }

    /// Повторяет только последний лайк, остановленный антибот-проверкой.
    pub(super) fn retry_robot_like(&mut self, track: &Track, liked: bool) {
        self.send_like_request(track, liked, true);
    }

    /// Отправляет лайк в фоне; `retry` нужен, чтобы показать результат восстановления, не засоряя обычные клики.
    fn send_like_request(&mut self, track: &Track, liked: bool, retry: bool) {
        let kind = track.provider;
        if !self.is_signed_in(kind) {
            return;
        }
        let Some(provider) = self.account_provider(kind) else { return };
        // Новое действие становится актуальным вместо предыдущего запроса, который мог ждать ручной авторизации.
        self.pending_robot_retry = None;
        self.robot_check_status = None;
        if retry {
            self.status = Some(format!("Повторяем отправку лайка на {}…", provider_label(kind)));
            eprintln!("{}: повторная отправка лайка запущена", provider_label(kind));
        }
        if self.sync.active == Some((kind, SyncStage::Likes)) {
            // Список аккаунта мог быть получен до этого клика: сверка поправит его (`apply_toggles`).
            self.likes_toggled.push((track.clone(), liked));
        }
        let (tx, track) = (self.likes_tx.clone(), track.clone());
        self.rt().spawn(async move {
            match provider.set_like(&track, liked).await {
                Ok(()) if retry => {
                    let _ = tx.send(LikesEvent::SendRetried(track.provider));
                }
                Err(error) => {
                    let _ = tx.send(LikesEvent::SendFailed { track, liked, error });
                }
                Ok(()) => {}
            }
        });
    }

    /// Раз в кадр (`tick`): ставит сервисы в очередь (после входа, по расписанию) и запускает следующий.
    pub(super) fn drive_sync(&mut self) {
        let now = Instant::now();
        for kind in SYNCED {
            if self.is_signed_in(kind) && self.sync.started.insert(kind) {
                self.queue_sync(kind); // вход только что появился: сверяем сразу
            }
        }
        if !self.can_sync_accounts() {
            self.sync.schedule.reset();
            return;
        }
        if self.sync.active.is_none() && self.sync.queue.is_empty() && self.sync.schedule.take_due(now) {
            for kind in SYNCED {
                if self.is_signed_in(kind) {
                    self.queue_sync(kind);
                }
            }
        }
        if self.sync.active.is_none() {
            while let Some(kind) = self.sync.queue.pop_front() {
                if self.is_signed_in(kind) {
                    self.start_sync(kind);
                    return;
                }
            }
            if self.sync.cycle_open {
                // Очередь кончилась: круг завершён, назначаем следующий.
                self.sync.cycle_open = false;
                self.sync.full = false;
                self.sync.schedule.finished(now, !std::mem::take(&mut self.sync.cycle_failed));
            }
        }
    }

    /// Кнопка «Синхронизировать»: сверка сейчас, у плейлистов с полной проверкой треков.
    pub fn sync_now(&mut self) {
        self.sync.full = true;
        for kind in SYNCED {
            if self.is_signed_in(kind) {
                self.queue_sync(kind);
            }
        }
    }

    fn queue_sync(&mut self, kind: ProviderKind) {
        let busy = self.sync.active.is_some_and(|(k, _)| k == kind);
        if !busy && !self.sync.queue.contains(&kind) {
            self.sync.queue.push_back(kind);
            self.sync.cycle_open = true;
        }
    }

    /// Выход из аккаунта: следующая сверка снова первая. Иначе при входе под другим аккаунтом лайки прежнего,
    /// которых нет у нового, сочли бы снятыми на сайте и стёрли.
    pub(super) fn forget_likes_sync(&mut self, kind: ProviderKind) {
        self.sync.started.remove(&kind);
        self.sync.queue.retain(|k| *k != kind);
        if self.sync.active.is_some_and(|(k, _)| k == kind) {
            self.sync.active = None;
        }
        self.likes.forget_sync(kind);
    }

    /// Сбрасывает состояние сверок целиком (полный сброс приложения).
    pub(super) fn reset_sync_state(&mut self) {
        self.sync = SyncState::default();
        self.likes_toggled.clear();
    }

    /// Первый этап сверки: просим у аккаунта все лайки.
    fn start_sync(&mut self, kind: ProviderKind) {
        let Some(provider) = self.account_provider(kind) else { return };
        self.sync.active = Some((kind, SyncStage::Likes));
        self.likes_toggled.clear();
        let tx = self.likes_tx.clone();
        self.rt().spawn(async move {
            let remote = provider.liked_tracks().await.map_err(|e| e.to_string());
            let _ = tx.send(LikesEvent::Fetched(kind, remote));
        });
    }

    /// Вторая часть сверки: лайки аккаунта получены. Применяем пришедшее и отправляем своё в фоне.
    fn push_likes(&mut self, kind: ProviderKind, mut remote: Vec<Track>) {
        let Some(provider) = self.account_provider(kind) else {
            self.sync.active = None;
            return;
        };
        apply_toggles(&mut remote, &self.likes_toggled);
        let plan: LikesSyncPlan = self.likes.sync_plan(kind, &remote);
        self.likes.apply_pulled(kind, &plan);
        self.liked = Arc::new(liked_keys(self.likes.items()));
        let tx = self.likes_tx.clone();
        self.rt().spawn(async move {
            let outcome = push_plan(provider.as_ref(), &plan).await;
            let _ = tx.send(LikesEvent::Pushed { provider: kind, remote, outcome });
        });
    }

    /// Конец лайков: запоминаем, что теперь согласовано с аккаунтом, сообщаем о неудачах (успех не шумит), берёмся за плейлисты.
    fn finish_likes_sync(&mut self, kind: ProviderKind, mut remote: Vec<Track>, outcome: LikesPushOutcome) {
        // Клики во время отправки тоже уже ушли в аккаунт.
        apply_toggles(&mut remote, &self.likes_toggled);
        self.likes.finish_sync(kind, &remote, &outcome);
        let name = provider_label(kind);
        if let Some(why) = &outcome.stopped_by {
            self.sync_problem(format!("Не удалось сверить лайки {name}: {why}"), true);
        } else if outcome.failed() > 0 {
            // Часть лайков не ушла: повторим при следующей сверке в обычный срок, это не повод частить.
            self.sync_problem(
                format!("Не все лайки отправлены на {name} ({} шт.): повторим при следующей сверке", outcome.failed()),
                false,
            );
        }
        self.start_playlists_stage(kind);
    }

    /// Третья часть: плейлисты аккаунта (только чтение). Сервис, который их не умеет, молча пропускается.
    fn start_playlists_stage(&mut self, kind: ProviderKind) {
        let Some(provider) = self.account_provider(kind) else {
            self.sync.active = None;
            return;
        };
        self.sync.active = Some((kind, SyncStage::Playlists));
        let (known, full, tx) = (self.playlists.known_remote(kind), self.sync.full, self.likes_tx.clone());
        self.rt().spawn(async move {
            let result = fetch_remote(provider.as_ref(), &known, full).await;
            let _ = tx.send(LikesEvent::PlaylistsFetched(kind, result));
        });
    }

    /// Плейлисты получены: приносим их сюда.
    fn apply_playlists(&mut self, kind: ProviderKind, result: Result<Vec<RemotePlaylist>, ProviderError>) {
        self.sync.active = None;
        match result {
            Ok(list) => {
                let report = self.playlists.apply_remote(kind, &list);
                eprintln!(
                    "{}: плейлисты сверены (новых {}, обновлено {}, отвязано {})",
                    provider_label(kind),
                    report.created,
                    report.updated,
                    report.detached
                );
                if report.created > 0 {
                    self.status = Some(format!("Из {} добавлено плейлистов: {}", provider_label(kind), report.created));
                }
            }
            Err(ProviderError::Unsupported) => {}
            Err(e) => self.sync_problem(format!("Не удалось сверить плейлисты {}: {e}", provider_label(kind)), true),
        }
    }

    /// Показывает предупреждение сверки (одно и то же подряд не повторяется) и при `failure` ускоряет повтор.
    fn sync_problem(&mut self, text: String, failure: bool) {
        eprintln!("{text}");
        self.sync.cycle_failed |= failure;
        if self.sync.last_notice.as_deref() != Some(text.as_str()) {
            self.status = Some(text.clone());
            self.sync.last_notice = Some(text);
        }
    }

    /// Забирает ответы фоновых задач лайков и плейлистов.
    pub(super) fn poll_likes(&mut self) {
        while let Ok(event) = self.likes_rx.try_recv() {
            match event {
                LikesEvent::Fetched(kind, result) if self.expects(kind, SyncStage::Likes) => match result {
                    Ok(remote) => self.push_likes(kind, remote),
                    Err(e) => {
                        self.sync.active = None;
                        self.sync_problem(format!("Не удалось сверить лайки {}: {e}", provider_label(kind)), true);
                    }
                },
                LikesEvent::Pushed { provider, remote, outcome } if self.expects(provider, SyncStage::Likes) => {
                    self.finish_likes_sync(provider, remote, outcome);
                }
                LikesEvent::PlaylistsFetched(kind, result) if self.expects(kind, SyncStage::Playlists) => {
                    self.apply_playlists(kind, result)
                }
                // Ответы сверки, которая уже не ждётся (вышли из аккаунта, полный сброс): ничего не меняют.
                LikesEvent::Fetched(..) | LikesEvent::Pushed { .. } | LikesEvent::PlaylistsFetched(..) => {}
                LikesEvent::SendRetried(kind) => {
                    self.status = Some(format!("Добавлено в понравившиеся {}", provider_label(kind)));
                }
                LikesEvent::SendFailed { track, liked, error } => self.handle_send_failed(track, liked, error),
            }
        }
    }

    /// Ждём ли ответ этого этапа этого сервиса (и вход ещё действует).
    fn expects(&self, kind: ProviderKind, stage: SyncStage) -> bool {
        self.sync.active == Some((kind, stage)) && self.is_signed_in(kind)
    }

    fn handle_send_failed(&mut self, track: Track, liked: bool, error: ProviderError) {
        // До аккаунта этот клик не дошёл: сверка не должна считать его выполненным.
        if let Some(i) = self.likes_toggled.iter().rposition(|(t, _)| t.provider == track.provider && t.id == track.id) {
            self.likes_toggled.remove(i);
        }
        let status = format!("Не удалось отправить лайк на {}: {error}", provider_label(track.provider));
        // Капча и кнопка восстановления есть только у SoundCloud (там токен вставляют в окне).
        if matches!(&error, ProviderError::BotCheck) && track.provider == ProviderKind::SoundCloud {
            self.robot_check_status = Some(status.clone());
            self.pending_robot_retry = Some((track, liked));
        }
        self.status = Some(status);
    }
}
