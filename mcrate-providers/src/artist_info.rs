//! Сведения об одном авторе без всей страницы: для правой панели «Сейчас играет».
//!
//! `ArtistPages` держит одну открытую страницу и грузит её целиком (сведения, популярное, все треки, альбомы). Панель
//! же показывает автора играющего трека, пока открыт совсем другой экран, и ей нужны только сведения. Поэтому у неё
//! свой лёгкий загрузчик в один запрос: открытая страница автора не подменяется и не перезагружается.
//! Устаревшие ответы (автор успел смениться) выбрасываются по номеру запроса, как в `ArtistPages`.

use std::collections::HashMap;
use std::sync::{Arc, mpsc};

use mcrate_core::{ArtistInfo, ArtistRef, MusicProvider, ProviderKind};
use tokio::runtime::Handle;

use crate::artist::{Part, Why, find_artist_id};

/// Загрузчик сведений об одном авторе.
pub struct ArtistInfoLoader {
    runtime: Handle,
    providers: HashMap<ProviderKind, Arc<dyn MusicProvider>>,
    current: Option<(ArtistRef, Part<ArtistInfo>)>,
    /// Ответ пришёл, а `take_fresh` его ещё не забрал.
    fresh: bool,
    /// Номер последнего запроса, чтобы узнавать устаревшие ответы.
    request: u64,
    tx: mpsc::Sender<(u64, Part<ArtistInfo>)>,
    rx: mpsc::Receiver<(u64, Part<ArtistInfo>)>,
}

impl ArtistInfoLoader {
    /// Пустой загрузчик без сервисов. `runtime` должна жить дольше загрузчика.
    pub fn new(runtime: Handle) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { runtime, providers: HashMap::new(), current: None, fresh: false, request: 0, tx, rx }
    }

    /// Добавить сервис, у которого есть страницы авторов.
    pub fn with_provider(mut self, provider: Arc<dyn MusicProvider>) -> Self {
        self.providers.insert(provider.kind(), provider);
        self
    }

    /// Начать загрузку сведений об авторе. Тот же автор повторно не грузится (в том числе после ошибки: пока автор
    /// не сменится, ответ остаётся как есть). У своих файлов страницы на сервисе нет, для них сразу `Unsupported`.
    pub fn load(&mut self, artist: &ArtistRef) {
        if self.current.as_ref().is_some_and(|(loaded, _)| loaded == artist) {
            return;
        }
        self.request += 1;
        self.fresh = false;
        let provider = if artist.provider == ProviderKind::Local { None } else { self.providers.get(&artist.provider).cloned() };
        let Some(provider) = provider else {
            self.current = Some((artist.clone(), Part::Unsupported));
            return;
        };
        self.current = Some((artist.clone(), Part::Loading));
        let (tx, request, handle, artist) = (self.tx.clone(), self.request, self.runtime.clone(), artist.clone());
        self.runtime.spawn(async move {
            // Две задачи: паника во внутренней приходит во внешнюю как ошибка, и панель не «грузится вечно».
            let inner = handle.spawn({
                let (handle, provider) = (handle.clone(), Arc::clone(&provider));
                async move {
                    let id = match artist.id {
                        Some(id) => id,
                        None => find_artist_id(&handle, &provider, &artist.name).await?,
                    };
                    provider.artist(&id).await.map_err(|error| Why::from_error(&error))
                }
            });
            let part = match inner.await {
                Ok(Ok(info)) => Part::Ready(info),
                Ok(Err(why)) => why.part(),
                Err(_) => Part::Failed("загрузка аварийно прервалась".to_string()),
            };
            let _ = tx.send((request, part)); // загрузчик уже закрыт: отправлять некому
        });
    }

    /// Вызывать каждый кадр: забирает пришедший ответ.
    pub fn poll(&mut self) {
        while let Ok((request, part)) = self.rx.try_recv() {
            if request != self.request {
                continue;
            }
            if let Some((_, slot)) = self.current.as_mut() {
                self.fresh = matches!(part, Part::Ready(_));
                *slot = part;
            }
        }
    }

    /// Сведения, которые только что пришли: отдаются один раз (чтобы запоминать их, а не копировать каждый кадр).
    pub fn take_fresh(&mut self) -> Option<ArtistInfo> {
        if !std::mem::take(&mut self.fresh) {
            return None;
        }
        self.current.as_ref().and_then(|(_, part)| part.ready()).cloned()
    }

    /// Ответ для этого автора; `None`, если загружался другой или ничего не просили.
    pub fn get(&self, artist: &ArtistRef) -> Option<&Part<ArtistInfo>> {
        self.current.as_ref().filter(|(loaded, _)| loaded == artist).map(|(_, part)| part)
    }

    /// Идёт ли запрос (пока да, интерфейсу нужно перерисовываться и звать `poll`).
    pub fn is_busy(&self) -> bool {
        self.current.as_ref().is_some_and(|(_, part)| part.is_loading())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use async_trait::async_trait;
    use mcrate_core::{ProviderResult, StreamSource, Track};
    use tokio::runtime::Runtime;

    use super::*;

    /// Сервис, у которого только `artist`: считает обращения.
    struct Fake {
        calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl MusicProvider for Fake {
        fn kind(&self) -> ProviderKind {
            ProviderKind::SoundCloud
        }
        async fn search(&self, _q: &str) -> ProviderResult<Vec<Track>> {
            Ok(Vec::new())
        }
        async fn get_stream(&self, _t: &Track) -> ProviderResult<StreamSource> {
            Err(mcrate_core::ProviderError::Unsupported)
        }
        async fn set_like(&self, _t: &Track, _liked: bool) -> ProviderResult<()> {
            Err(mcrate_core::ProviderError::Unsupported)
        }
        async fn artist(&self, artist_id: &str) -> ProviderResult<ArtistInfo> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(ArtistInfo {
                provider: ProviderKind::SoundCloud,
                id: artist_id.to_string(),
                name: "А".to_string(),
                avatar_url: None,
                followers: Some(5),
                track_count: None,
                details: Default::default(),
            })
        }
    }

    fn wait(loader: &mut ArtistInfoLoader) {
        let end = Instant::now() + Duration::from_secs(5);
        while loader.is_busy() && Instant::now() < end {
            loader.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        loader.poll();
    }

    /// Загружает сведения один раз на автора; у своих файлов сервиса нет, и это не «загрузка».
    #[test]
    fn loads_once_per_artist_and_local_files_are_unsupported() {
        let rt = Runtime::new().unwrap();
        let fake = Arc::new(Fake { calls: Default::default() });
        let mut loader = ArtistInfoLoader::new(rt.handle().clone()).with_provider(fake.clone());

        let author = ArtistRef::new("А".to_string(), ProviderKind::SoundCloud, Some("7".to_string()));
        loader.load(&author);
        assert!(loader.is_busy());
        wait(&mut loader);
        loader.load(&author); // повторный вызов в каждом кадре ничего не стоит
        assert_eq!(fake.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(loader.get(&author).and_then(Part::ready).map(|i| i.followers), Some(Some(5)));

        let local = ArtistRef::new("Файл".to_string(), ProviderKind::Local, None);
        loader.load(&local);
        assert!(matches!(loader.get(&local), Some(Part::Unsupported)));
        assert!(loader.get(&author).is_none(), "ответ прежнего автора не должен показываться новому");
    }
}
