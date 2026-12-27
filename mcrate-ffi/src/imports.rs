//! Импорт меняет только локальный плейлист и только после проверки совпадений пользователем.
//! Задание принадлежит экрану, а не общей выдаче поиска. Сеть никогда не удерживает замок медиатеки.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mcrate_core::import::{
    CONFIDENT_SCORE, ImportEntry, ImportReport, ImportService, ImportStop, ParsedList, best_match, run_import, title_core,
};
use mcrate_core::{ProviderError, ProviderKind, ProviderResult, Track};
use mcrate_providers::import::{CatalogLink, CatalogSearch, parse_list_bytes};
use tokio::sync::Notify;

use crate::{MusicLibrary, OnlineCatalog, SongInfo, account::token_value};

#[derive(uniffi::Record)]
pub struct TransferMatch {
    pub original: String,
    pub song: SongInfo,
    pub confident: bool,
}

#[derive(uniffi::Record)]
pub struct TransferReport {
    pub matches: Vec<TransferMatch>,
    pub missing: Vec<String>,
    pub failed: u32,
    pub remaining: u32,
    pub duplicates: u32,
    pub skipped: u32,
    pub truncated: bool,
    pub message: Option<String>,
}

impl TransferReport {
    fn error(message: &str) -> Self {
        let mut result = Self::from_report(ImportReport::default(), &ParsedList::default());
        result.message = Some(message.into());
        result
    }

    fn from_report(report: ImportReport, list: &ParsedList) -> Self {
        fn label(entry: &ImportEntry) -> String {
            entry.artist.as_ref().map(|a| format!("{a} — {}", entry.title)).unwrap_or_else(|| entry.title.clone())
        }
        let message = report.stopped.map(|reason| match reason {
            ImportStop::Cancelled => "Поиск отменён",
            ImportStop::NotAuthorized => "Для поиска нужен вход в сервис",
            ImportStop::Unavailable => "Каталог поиска недоступен",
            ImportStop::TooManyFailures => "Слишком много ошибок подряд. Повторите поиск позже",
        });
        let matches = report
            .matches
            .iter()
            .map(|m| TransferMatch { original: label(&m.entry), song: SongInfo::from(&m.track), confident: m.score >= CONFIDENT_SCORE })
            .collect();
        Self {
            matches,
            missing: report.not_found.iter().map(label).collect(),
            failed: report.failed.len() as u32,
            remaining: report.remaining.len() as u32,
            duplicates: report.duplicates as u32,
            skipped: list.skipped as u32,
            truncated: list.truncated,
            message: message.map(String::from),
        }
    }
}

#[derive(Clone, Copy, Default, uniffi::Record)]
pub struct TransferProgress {
    pub done: u32,
    pub total: u32,
    pub found: u32,
}

#[derive(Default, uniffi::Object)]
pub struct TransferJob {
    progress: Mutex<TransferProgress>,
    cancelled: AtomicBool,
    wake: Notify,
}

/// Значение определяет сервис в диалоге подтверждения. Разбор ссылки тот же, что при запуске.
#[uniffi::export]
pub fn import_source(link: String) -> Option<String> {
    CatalogLink::parse(&link).map(|link| link.kind().key().into())
}

#[uniffi::export]
impl TransferJob {
    #[uniffi::constructor]
    pub fn create() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn progress(&self) -> TransferProgress {
        *self.progress.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.wake.notify_one();
    }
}

/// Системные документы Android не имеют файловых путей. Индексируем только их названия;
/// для выбора версии и проверки исполнителя используем тот же алгоритм, что на ПК.
struct Documents(Vec<(String, Track)>);

#[async_trait::async_trait]
impl ImportService for Documents {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Local
    }

    async fn find_track(&self, entry: &ImportEntry) -> ProviderResult<Option<(Track, f32)>> {
        tokio::task::yield_now().await;
        let title = title_core(&entry.title);
        if title.is_empty() {
            return Ok(None);
        }
        let candidates: Vec<_> = self.0.iter().filter(|(name, _)| name.contains(&title)).map(|(_, t)| t.clone()).collect();
        Ok(best_match(entry, &candidates).map(|(i, score)| (candidates[i].clone(), score)))
    }
}

impl TransferJob {
    async fn search(&self, catalog: &OnlineCatalog, library: &MusicLibrary, target: &str, list: ParsedList) -> TransferReport {
        if list.entries.is_empty() {
            return TransferReport::error("В списке нет названий треков");
        }
        let mut progress = |p: mcrate_core::import::ImportProgress| {
            *self.progress.lock().unwrap_or_else(|e| e.into_inner()) =
                TransferProgress { done: p.done as u32, total: p.total as u32, found: p.found as u32 };
        };
        progress(mcrate_core::import::ImportProgress { done: 0, total: list.entries.len(), found: 0 });
        let report = if target == "local" {
            let items = library.lock().documents.snapshot().items;
            if items.is_empty() {
                return TransferReport::error("Сначала добавьте аудиофайлы в разделе «Локальные»");
            }
            let documents = Documents(items.into_iter().map(|t| (title_core(&t.title), t)).collect());
            run_import(&documents, &list.entries, &self.cancelled, &mut progress).await
        } else {
            let Some(provider) = ProviderKind::from_key(target).and_then(|k| catalog.provider(k).ok()) else {
                return TransferReport::error("Выберите каталог поиска");
            };
            run_import(&CatalogSearch(provider), &list.entries, &self.cancelled, &mut progress).await
        };
        TransferReport::from_report(report, &list)
    }

    fn run(&self, catalog: &OnlineCatalog, task: impl Future<Output = TransferReport>) -> TransferReport {
        catalog.runtime.block_on(async {
            tokio::select! {
                biased;
                _ = self.wake.notified() => TransferReport::error("Поиск отменён"),
                result = task => result,
            }
        })
    }
}

#[uniffi::export]
impl OnlineCatalog {
    pub fn import_file(
        &self,
        library: Arc<MusicLibrary>,
        job: Arc<TransferJob>,
        target: String,
        name: String,
        bytes: Vec<u8>,
    ) -> TransferReport {
        job.run(self, async {
            match parse_list_bytes(&name, &bytes) {
                Ok(list) => job.search(self, &library, &target, list).await,
                Err(message) => TransferReport::error(message),
            }
        })
    }

    pub fn import_link(
        &self,
        library: Arc<MusicLibrary>,
        job: Arc<TransferJob>,
        target: String,
        url: String,
        token: Option<String>,
    ) -> TransferReport {
        let Some(link) = CatalogLink::parse(&url) else {
            return TransferReport::error("Проверьте ссылку на трек или плейлист");
        };
        let token = if link.kind() == ProviderKind::Deezer {
            None
        } else {
            let Ok(value) = token_value(token.as_deref().unwrap_or_default()) else {
                return TransferReport::error("Нужно только значение токена исходного сервиса");
            };
            Some(value)
        };
        job.run(self, async {
            match link.load(token).await {
                Ok(list) => job.search(self, &library, &target, list).await,
                Err(ProviderError::NotAuthorized) => TransferReport::error("Проверьте токен и права доступа или выберите файл"),
                Err(ProviderError::Network(_)) => TransferReport::error("Не удалось связаться с исходным сервисом"),
                Err(_) => TransferReport::error("Сервис не вернул данные. Проверьте ссылку и доступ или выберите файл"),
            }
        })
    }
}

#[uniffi::export]
impl MusicLibrary {
    /// Никакой записи в удалённый сервис. Удалённый во время поиска плейлист не создаём заново.
    pub fn save_import(&self, id: Option<u64>, name: String, songs: Vec<SongInfo>) -> Option<u32> {
        if songs.is_empty() {
            return None;
        }
        let items: Vec<_> = songs.into_iter().map(crate::track).collect::<Option<_>>()?;
        let mut state = self.lock();
        let lists = &mut state.playlists;
        if let Some(id) = id {
            return lists.append_tracks(id, &items).map(|n| n as u32);
        }
        let id = lists.create_with(&name, &items)?;
        Some(lists.get(id)?.tracks.len() as u32)
    }
}
