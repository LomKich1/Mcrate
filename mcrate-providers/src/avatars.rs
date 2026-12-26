//! Фото авторов для списков (главная, левая панель): грузятся сами, в фоне и по одному разу.
//!
//! Если у автора есть id на сервисе, это один запрос профиля. Иначе (свои файлы, другой сервис, трек без id) ищем по
//! имени и берём точное совпадение с наибольшим числом подписчиков.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mcrate_core::{ArtistInfo, ArtistRef, MusicProvider, ProviderResult, same_artist_name};
use tokio::runtime::Handle;

/// Сколько запросов идёт одновременно: сервис неофициальный, заваливать его нельзя.
const PARALLEL: usize = 3;
/// Через сколько повторить после ошибки сети.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

enum Entry {
    Waiting,
    /// Ответ получен; `None`: фото у автора нет.
    Done(Option<String>),
    Failed(Instant),
}

#[derive(Default)]
struct State {
    entries: HashMap<String, Entry>,
    queue: VecDeque<ArtistRef>,
    running: usize,
}

pub struct AvatarLoader {
    runtime: Handle,
    provider: Arc<dyn MusicProvider>,
    state: Arc<Mutex<State>>,
}

impl AvatarLoader {
    pub fn new(runtime: Handle, provider: Arc<dyn MusicProvider>) -> Self {
        Self { runtime, provider, state: Default::default() }
    }

    /// Адрес фото, если уже известен. Иначе ставит автора в очередь; звать можно каждый кадр.
    pub fn url(&self, artist: &ArtistRef) -> Option<String> {
        let mut state = lock(&self.state);
        match state.entries.get(&key(artist)) {
            Some(Entry::Done(url)) => return url.clone(),
            Some(Entry::Waiting) => return None,
            Some(Entry::Failed(at)) if at.elapsed() < RETRY_AFTER => return None,
            _ => {}
        }
        state.entries.insert(key(artist), Entry::Waiting);
        state.queue.push_back(artist.clone());
        drop(state);
        self.pump();
        None
    }

    /// Есть ли незаконченные запросы (пока да, интерфейсу нужно перерисовываться).
    pub fn is_busy(&self) -> bool {
        let state = lock(&self.state);
        state.running > 0 || !state.queue.is_empty()
    }

    /// Запускает запросы из очереди, пока есть свободные места. Вызывать каждый кадр.
    pub fn pump(&self) {
        let mut state = lock(&self.state);
        while state.running < PARALLEL {
            let Some(artist) = state.queue.pop_front() else { break };
            state.running += 1;
            let (provider, shared) = (Arc::clone(&self.provider), Arc::clone(&self.state));
            self.runtime.spawn(async move {
                let found = find(provider.as_ref(), &artist).await;
                let mut state = lock(&shared);
                state.running -= 1;
                let entry = found.map_or_else(|_| Entry::Failed(Instant::now()), Entry::Done);
                state.entries.insert(key(&artist), entry);
            });
        }
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn key(artist: &ArtistRef) -> String {
    format!("{:?}:{}", artist.provider, artist.name.trim().to_lowercase())
}

async fn find(provider: &dyn MusicProvider, artist: &ArtistRef) -> ProviderResult<Option<String>> {
    if let Some(id) = artist.id.as_deref().filter(|_| artist.provider == provider.kind()) {
        return Ok(provider.artist(id).await?.avatar_url);
    }
    let found = provider.search_artists(&artist.name).await?;
    Ok(best(found, &artist.name).and_then(|info| info.avatar_url))
}

/// Самый популярный из тёзок: перезаливы и фанатские страницы обычно меньше настоящей.
fn best(found: Vec<ArtistInfo>, name: &str) -> Option<ArtistInfo> {
    found.into_iter().filter(|info| same_artist_name(&info.name, name)).max_by_key(|info| info.followers.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcrate_core::ProviderKind;

    #[test]
    fn takes_the_most_followed_namesake() {
        let info = |id: &str, name: &str, followers| ArtistInfo {
            provider: ProviderKind::SoundCloud,
            id: id.into(),
            name: name.into(),
            avatar_url: None,
            followers: Some(followers),
            track_count: None,
            details: Default::default(),
        };
        let found = vec![info("1", "Кино", 5), info("2", "кино", 900), info("3", "Кино fan", 10_000)];
        assert_eq!(best(found, "Кино").map(|i| i.id), Some("2".to_owned()));
    }
}
