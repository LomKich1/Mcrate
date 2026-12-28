//! Задание импорта живёт только до закрытия окна. Поиск не меняет выдачу главной,
//! очередь и коллекции; плейлист записывается отдельно, только по подтверждению.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};

use mcrate_core::import::{ImportEntry, ImportProgress, ImportReport, ParsedList, run_import};
use mcrate_core::secrets::TokenStore;
use mcrate_core::{MusicProvider, ProviderError, ProviderKind};
use mcrate_providers::import::{CatalogLink, CatalogSearch, read_list};

use super::Controller;

/// Ссылка уже разобрана: строка с параметрами не уходит в задачу.
#[derive(Clone)]
pub(crate) enum Source {
    File(PathBuf),
    Link(CatalogLink),
    Entry(ImportEntry),
}

impl Source {
    async fn read(self) -> Result<ParsedList, &'static str> {
        match self {
            Self::File(path) => tokio::task::spawn_blocking(move || read_list(&path)).await.map_err(|_| "Ошибка чтения списка")?,
            Self::Entry(entry) => Ok(ParsedList { entries: vec![entry], ..Default::default() }),
            Self::Link(link) => {
                let kind = link.kind();
                let token = match kind {
                    ProviderKind::Deezer => None,
                    _ => tokio::task::spawn_blocking(move || TokenStore::new().load(kind))
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .ok_or("Не удалось прочитать токен из системного хранилища")?,
                };
                link.load(token.as_deref()).await.map_err(|err| match err {
                    ProviderError::NotAuthorized => "Проверьте токен и права доступа в разделе «Интеграции» или выберите файл",
                    ProviderError::Network(_) => "Не удалось связаться с исходным сервисом",
                    _ => "Сервис не вернул данные. Проверьте ссылку и доступ или выберите файл",
                })
            }
        }
    }
}

/// Отчёт о поиске вместе с потерями при чтении файла.
pub(crate) struct Summary {
    pub report: ImportReport,
    pub skipped: usize,
    pub truncated: bool,
}

type Outcome = Result<Summary, &'static str>;

enum Event {
    Progress(ImportProgress),
    Done(Outcome),
}

/// У каждого запуска собственный канал: старый результат не попадёт в новое окно.
pub(crate) struct Job {
    task: tokio::task::JoinHandle<()>,
    events: mpsc::Receiver<Event>,
    pub progress: Option<ImportProgress>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Controller {
    /// Используем уже подключённые клиенты, включая текущие сессии и библиотеку.
    pub(crate) fn start_import(&self, source: Source, target: ProviderKind) -> Result<Job, &'static str> {
        let provider: Arc<dyn MusicProvider> = match target {
            ProviderKind::YoutubeMusic => self.youtube.clone().ok_or("YouTube Music недоступен")?,
            ProviderKind::SoundCloud => self.soundcloud.clone().ok_or("SoundCloud недоступен")?,
            ProviderKind::Local => self.local.clone(),
            _ => return Err("Выберите другой источник поиска"),
        };
        let (tx, events) = mpsc::channel();
        let task = self.rt().spawn(async move {
            let outcome = search(source, provider.as_ref(), &tx).await;
            let _ = tx.send(Event::Done(outcome));
        });
        Ok(Job { task, events, progress: None })
    }
}

impl Job {
    /// Читаем всё, что пришло к этому кадру, не блокируя интерфейс.
    pub(crate) fn poll(&mut self) -> Option<Outcome> {
        loop {
            match self.events.try_recv() {
                Ok(Event::Progress(p)) => self.progress = Some(p),
                Ok(Event::Done(outcome)) => return Some(outcome),
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => return Some(Err("Задача импорта прервана")),
            }
        }
    }
}

async fn search(source: Source, provider: &dyn MusicProvider, tx: &mpsc::Sender<Event>) -> Outcome {
    let list = source.read().await?;
    if list.entries.is_empty() {
        return Err("В списке нет названий треков");
    }
    let mut progress = |p| {
        let _ = tx.send(Event::Progress(p));
    };
    progress(ImportProgress { done: 0, found: 0, total: list.entries.len() });
    let report = run_import(&CatalogSearch(provider), &list.entries, &AtomicBool::new(false), &mut progress).await;
    Ok(Summary { report, skipped: list.skipped, truncated: list.truncated })
}
