//! Данные страницы трека или плейлиста на сервисе (ссылка, картинка, описание): по запросу, в фоне, с кэшем.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use mcrate_core::{MusicProvider, PageInfo};
use tokio::runtime::Handle;

/// Сколько помним ошибку, прежде чем спросить снова.
const RETRY_AFTER: Duration = Duration::from_secs(30);

#[derive(Clone)]
enum Entry {
    Waiting,
    Ready(PageInfo),
    Failed(Instant, String),
}

/// Что известно о странице.
pub enum Page {
    Loading,
    Ready(PageInfo),
    Failed(String),
}

pub struct PageLookup {
    runtime: Handle,
    provider: Arc<dyn MusicProvider>,
    entries: Arc<Mutex<HashMap<(bool, String), Entry>>>,
}

impl PageLookup {
    pub fn new(runtime: Handle, provider: Arc<dyn MusicProvider>) -> Self {
        Self { runtime, provider, entries: Default::default() }
    }

    /// Страница плейлиста (`playlist`) или трека с номером `id`. Первый вызов запускает запрос; звать можно каждый кадр.
    pub fn get(&self, playlist: bool, id: &str) -> Page {
        let key = (playlist, id.to_owned());
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        match entries.get(&key) {
            Some(Entry::Ready(info)) => return Page::Ready(info.clone()),
            Some(Entry::Waiting) => return Page::Loading,
            Some(Entry::Failed(at, why)) if at.elapsed() < RETRY_AFTER => return Page::Failed(why.clone()),
            _ => {}
        }
        entries.insert(key.clone(), Entry::Waiting);
        let (provider, shared) = (Arc::clone(&self.provider), Arc::clone(&self.entries));
        self.runtime.spawn(async move {
            let entry = match provider.page_info(key.0, &key.1).await {
                Ok(info) => Entry::Ready(info),
                Err(error) => Entry::Failed(Instant::now(), error.to_string()),
            };
            shared.lock().unwrap_or_else(PoisonError::into_inner).insert(key, entry);
        });
        Page::Loading
    }

    /// Идёт ли запрос (пока да, интерфейсу нужно перерисовываться).
    pub fn is_busy(&self) -> bool {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).values().any(|e| matches!(e, Entry::Waiting))
    }
}
