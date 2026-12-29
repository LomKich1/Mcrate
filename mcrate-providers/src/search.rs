//! Объединённый поиск: один запрос сразу по всем источникам музыки.
//!
//! Источники бывают двух видов. Мгновенный (свои файлы) отвечает прямо внутри вызова. Сетевой ищет
//! в фоне: запрос уходит после паузы в наборе (`REMOTE_DELAY`) или по Enter, а ответы дописываются
//! в конец общего списка по мере прихода, чтобы строки не прыгали под курсором.
//! Ошибка или паника (аварийное падение) сетевого источника остаётся в его состоянии и не трогает остальных.
//!
//! Новый сервис = реализация `MusicProvider` и одна регистрация (`with_remote`).
//!
//! Задачи прошлого запроса не отменяются, их ответы просто выбрасываются: отмена могла бы оборвать
//! долгую добычу `client_id` SoundCloud, и при быстром наборе она не закончилась бы никогда.

use std::collections::HashSet;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use mcrate_core::{MusicProvider, ProviderError, ProviderKind, ProviderResult, Track, track_query::TrackQuery};
use tokio::runtime::Handle; // Handle = «ручка» среды tokio: через неё запускают задачи

/// Сколько ждать после последнего изменения запроса, прежде чем идти в сеть
/// (debounce, «пауза в наборе»: иначе запрос уходил бы на каждую букву).
pub const REMOTE_DELAY: Duration = Duration::from_millis(600);

/// Что сейчас происходит с одним источником.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceStatus {
    /// Запроса нет.
    Idle,
    /// Запрос есть, сетевой источник ждёт паузы в наборе.
    Waiting,
    /// Запрос отправлен, ответа ещё нет.
    Searching,
    /// Ответил; внутри число треков, добавленных им в общий список.
    Done(usize),
    /// Поиск не удался (текст ошибки).
    Failed(String),
    /// Источник не запустился и искать не может (причина).
    Unavailable(String),
}

impl SourceStatus {
    /// Ждём ли ещё результатов от этого источника.
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Waiting | Self::Searching)
    }
}

/// Где искать: во всех источниках сразу или только в одном сервисе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchScope {
    #[default]
    All,
    Only(ProviderKind),
}

impl SearchScope {
    /// Входит ли источник `kind` в область поиска.
    pub fn includes(self, kind: ProviderKind) -> bool {
        match self {
            Self::All => true,
            Self::Only(only) => only == kind,
        }
    }
}

/// Как спрашивать источник.
enum Backend {
    Instant(Arc<dyn MusicProvider>),
    Remote(Arc<dyn MusicProvider>),
    Unavailable(String),
}

struct Source {
    kind: ProviderKind,
    backend: Backend,
    status: SourceStatus,
    cancel: Option<tokio::task::AbortHandle>,
}

/// Ответ фоновой задачи: к какому запросу и от какого источника.
struct Reply {
    request: u64,
    source: usize, // номер в списке `sources`
    result: Result<Vec<Track>, String>,
}

/// Состояние поиска по всем источникам. Меняется только вызовами методов; ответы из сети забирает `poll`.
pub struct UnifiedSearch {
    runtime: Handle,
    sources: Vec<Source>,
    query: String,
    scope: SearchScope,
    results: Vec<Track>, // сначала мгновенные источники, дальше сетевые в порядке ответа
    remote_due: Option<Instant>,
    request: u64, // номер текущего запроса, чтобы узнавать устаревшие ответы
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
}

impl UnifiedSearch {
    /// Пустой поиск без источников. `runtime` должна быть многопоточной средой, живущей дольше поиска.
    ///
    /// Методы поиска нельзя вызывать из async-кода: мгновенные источники ждут ответа через `block_on`.
    pub fn new(runtime: Handle) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            runtime,
            sources: Vec::new(),
            query: String::new(),
            scope: SearchScope::All,
            results: Vec::new(),
            remote_due: None,
            request: 0,
            tx,
            rx,
        }
    }

    /// Добавить источник, который отвечает сразу и без сети (свои файлы).
    pub fn with_instant(self, provider: Arc<dyn MusicProvider>) -> Self {
        self.with_source(provider.kind(), Backend::Instant(provider), SourceStatus::Idle)
    }

    /// Добавить сетевой сервис: он ищет в фоне.
    pub fn with_remote(self, provider: Arc<dyn MusicProvider>) -> Self {
        self.with_source(provider.kind(), Backend::Remote(provider), SourceStatus::Idle)
    }

    /// Добавить сервис, который не удалось запустить: поиск покажет причину.
    pub fn with_unavailable(self, kind: ProviderKind, reason: String) -> Self {
        let status = SourceStatus::Unavailable(reason.clone());
        self.with_source(kind, Backend::Unavailable(reason), status)
    }

    fn with_source(mut self, kind: ProviderKind, backend: Backend, status: SourceStatus) -> Self {
        self.sources.push(Source { kind, backend, status, cancel: None });
        self
    }

    /// Замена сессии без перезапуска. Ответы старого запроса после смены аккаунта игнорируются.
    pub fn set_remote(&mut self, kind: ProviderKind, provider: Option<Arc<dyn MusicProvider>>) {
        let Some(source) = self.sources.iter_mut().find(|s| s.kind == kind) else { return };
        source.backend = provider.map_or_else(
            || Backend::Unavailable("Подключите сервис в разделе «Настройки → Интеграции → Доступ по OAuth».".into()),
            Backend::Remote,
        );
        self.restart();
        if !self.query.is_empty() {
            self.start_remote();
        }
    }

    pub fn remote_enabled(&self, kind: ProviderKind) -> bool {
        self.sources.iter().any(|s| s.kind == kind && matches!(s.backend, Backend::Remote(_)))
    }

    /// Сообщить текст поля поиска. Можно звать каждый кадр: тот же запрос ничего не меняет.
    /// Мгновенные источники отвечают сразу, сетевые начнут через `REMOTE_DELAY` (см. `poll`).
    pub fn set_query(&mut self, text: &str, now: Instant) {
        if self.change_query(text) && !self.query.is_empty() {
            self.remote_due = Some(now + REMOTE_DELAY);
        }
    }

    /// Enter: искать в сети сейчас же. Источники с ошибкой спрашиваются заново.
    /// Повторный вызов с тем же текстом лишних запросов не делает.
    pub fn submit(&mut self, text: &str) {
        self.change_query(text);
        self.remote_due = None;
        if !self.query.is_empty() {
            self.start_remote();
        }
    }

    /// Вызывать каждый кадр: запускает отложенный сетевой поиск и забирает пришедшие ответы.
    pub fn poll(&mut self, now: Instant) {
        if self.remote_due.is_some_and(|due| now >= due) {
            self.remote_due = None;
            self.start_remote();
        }
        while let Ok(reply) = self.rx.try_recv() {
            if reply.request != self.request {
                continue; // устаревший ответ: запрос уже другой
            }
            let status = match reply.result {
                Ok(tracks) => SourceStatus::Done(append_unique(&mut self.results, tracks)),
                Err(e) => SourceStatus::Failed(e),
            };
            self.sources[reply.source].status = status;
        }
    }

    /// Заново спросить мгновенные источники (например, в библиотеку добавили файлы).
    pub fn refresh_instant(&mut self) {
        if !self.query.is_empty() {
            self.run_instant();
        }
    }

    /// Текущий запрос без пробелов по краям; пустая строка = поиска нет.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Где сейчас ищем.
    pub fn scope(&self) -> SearchScope {
        self.scope
    }

    /// Есть ли у поиска источник этого сервиса (подключён или хотя бы зарегистрирован как недоступный).
    /// У сервиса без источника искать нечем: интерфейс говорит «не подключён», а не «ничего не найдено».
    pub fn has_source(&self, kind: ProviderKind) -> bool {
        self.sources.iter().any(|s| s.kind == kind)
    }

    /// Меняет область поиска. Результаты прежней области выбрасываются, а запрос начинается заново сразу,
    /// без паузы на набор: выбор вкладки это явное действие, а не печать. Та же область ничего не меняет.
    pub fn set_scope(&mut self, scope: SearchScope) {
        if scope == self.scope {
            return;
        }
        self.scope = scope;
        self.restart();
        if !self.query.is_empty() {
            self.start_remote();
        }
    }

    /// Общий список найденного.
    pub fn results(&self) -> &[Track] {
        &self.results
    }

    /// Состояния источников в порядке регистрации.
    pub fn statuses(&self) -> impl Iterator<Item = (ProviderKind, &SourceStatus)> {
        self.sources.iter().map(|s| (s.kind, &s.status))
    }

    /// Ждём ли ещё хоть один источник (пока да, интерфейсу нужно перерисовываться и звать `poll`).
    pub fn is_busy(&self) -> bool {
        self.sources.iter().any(|s| s.status.is_busy())
    }

    /// Принимает новый текст. `false`, если запрос не изменился. Прошлые результаты убираются сразу.
    fn change_query(&mut self, text: &str) -> bool {
        let text = text.trim();
        if text == self.query {
            return false;
        }
        self.query = text.to_string();
        self.restart();
        true
    }

    /// Начинает поиск с нуля по текущим запросу и области: новый номер запроса (старые ответы станут устаревшими),
    /// пустой список, статусы по виду источника. Источник вне области остаётся в покое (`Idle`), и о нём ничего не пишем.
    fn restart(&mut self) {
        self.request += 1;
        self.results.clear();
        self.remote_due = None;
        let empty = self.query.is_empty();
        let scope = self.scope;
        for source in &mut self.sources {
            if let Some(previous) = source.cancel.take() { previous.abort(); }
            source.status = match &source.backend {
                _ if !scope.includes(source.kind) => SourceStatus::Idle,
                Backend::Unavailable(reason) => SourceStatus::Unavailable(reason.clone()),
                Backend::Remote(_) if !empty => SourceStatus::Waiting,
                _ => SourceStatus::Idle,
            };
        }
        if !empty {
            self.run_instant();
        }
    }

    fn run_instant(&mut self) {
        let instant: HashSet<ProviderKind> = self
            .sources
            .iter()
            .filter(|s| matches!(s.backend, Backend::Instant(_)) && self.scope.includes(s.kind))
            .map(|s| s.kind)
            .collect();
        self.results.retain(|t| !instant.contains(&t.provider));
        let mut front = Vec::new();
        for source in &mut self.sources {
            let Backend::Instant(provider) = &source.backend else { continue };
            if !self.scope.includes(source.kind) {
                continue;
            }
            source.status = match self.runtime.block_on(provider.search(&self.query)) {
                Ok(tracks) => SourceStatus::Done(append_unique(&mut front, tracks)),
                Err(e) => SourceStatus::Failed(e.to_string()),
            };
        }
        front.append(&mut self.results);
        self.results = front;
    }

    /// Отправляет запрос всем сетевым источникам, которые ещё ждут или ответили ошибкой.
    fn start_remote(&mut self) {
        for (index, source) in self.sources.iter_mut().enumerate() {
            let Backend::Remote(provider) = &source.backend else { continue };
            if !self.scope.includes(source.kind) || !matches!(source.status, SourceStatus::Waiting | SourceStatus::Failed(_)) {
                continue;
            }
            source.status = SourceStatus::Searching;
            let (provider, query) = (Arc::clone(provider), self.query.clone());
            let (tx, request) = (self.tx.clone(), self.request);
            // Две задачи: паника во внутренней приходит во внешнюю как ошибка, и источник не «ищет вечно».
            let job = self.runtime.spawn(async move { interactive(provider.as_ref(), &query).await });
            source.cancel = Some(job.abort_handle());
            self.runtime.spawn(async move {
                let result = match job.await {
                    Ok(answer) => answer.map_err(|e| e.to_string()),
                    Err(_) => Err("поиск аварийно прервался".to_string()),
                };
                let _ = tx.send(Reply { request, source: index, result }); // поиск уже закрыт: отправлять некому
            });
        }
    }
}

/// Общий предел для интерактивного поиска, включая сетевые повторы.
pub const SEARCH_WAIT: Duration = Duration::from_secs(60);

pub async fn interactive(provider: &dyn MusicProvider, input: &str) -> ProviderResult<Vec<Track>> {
    let query = TrackQuery::new(input);
    let first = tokio::time::timeout(SEARCH_WAIT, provider.search(&query.primary)).await
        .map_err(|_| ProviderError::Network("Истекло время поиска".into()))??;
    Ok(ranked(provider, &query, first).await)
}

/// Дополнительный поиск только на первой странице и только при отсутствии хорошего совпадения.
/// Оригинальная выдача остаётся доступной даже при отказе альтернативного запроса.
pub async fn ranked(provider: &dyn MusicProvider, query: &TrackQuery, mut tracks: Vec<Track>) -> Vec<Track> {
    let enough = |items: &[Track]| items.iter().any(|t| query.score(t) > 0);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    for variant in query.alternatives() {
        if enough(&tracks) { break; }
        let Ok(Ok(extra)) = tokio::time::timeout_at(deadline, provider.search(&variant)).await else { break };
        let hits = extra.into_iter().filter(|t| query.score(t) > 0).collect();
        append_unique(&mut tracks, hits);
    }
    tracks.sort_by_cached_key(|t| std::cmp::Reverse(query.score(t)));
    tracks
}

/// Дописывает в `list` треки, которых там ещё нет (сравниваются сервис и id). Возвращает, сколько добавлено.
fn append_unique(list: &mut Vec<Track>, incoming: Vec<Track>) -> usize {
    let mut seen: HashSet<(ProviderKind, String)> = list.iter().map(|t| (t.provider, t.id.clone())).collect();
    let before = list.len();
    // insert возвращает false, если такой ключ уже был
    list.extend(incoming.into_iter().filter(|t| seen.insert((t.provider, t.id.clone()))));
    list.len() - before
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use mcrate_core::{ProviderError, ProviderResult, StreamSource};
    use tokio::runtime::Runtime;
    use tokio::sync::Semaphore;

    use super::*;

    /// Поддельный сервис: отвечает, когда тест «открыл ворота», и запоминает запросы.
    struct Fake {
        kind: ProviderKind,
        gate: Semaphore,           // каждый поиск забирает одно разрешение
        calls: Mutex<Vec<String>>, // что спрашивали
        fail: Mutex<bool>,         // отвечать ошибкой
        panics: bool,              // паниковать вместо ответа
        ids: Vec<&'static str>,    // id треков в ответе
    }

    impl Fake {
        fn new(kind: ProviderKind, ids: &[&'static str]) -> Self {
            let (gate, calls, fail) = (Semaphore::new(100), Mutex::default(), Mutex::default());
            Self { kind, gate, calls, fail, panics: false, ids: ids.to_vec() }
        }

        /// Сервис, который молчит, пока тест не вызовет `gate.add_permits`.
        fn closed(kind: ProviderKind, ids: &[&'static str]) -> Self {
            Self { gate: Semaphore::new(0), ..Self::new(kind, ids) }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl MusicProvider for Fake {
        fn kind(&self) -> ProviderKind {
            self.kind
        }

        async fn search(&self, query: &str) -> ProviderResult<Vec<Track>> {
            self.calls.lock().unwrap().push(query.to_string());
            self.gate.acquire().await.unwrap().forget();
            assert!(!self.panics, "нарочная паника поддельного сервиса");
            if *self.fail.lock().unwrap() {
                return Err(ProviderError::Network("нет сети".into()));
            }
            let track = |id: &&str| Track {
                id: id.to_string(),
                provider: self.kind,
                title: query.to_string(),
                artists: vec![],
                duration_secs: 1,
                cover_url: None,
                ..Default::default()
            };
            Ok(self.ids.iter().map(track).collect())
        }

        async fn get_stream(&self, _track: &Track) -> ProviderResult<StreamSource> {
            Err(ProviderError::Unsupported)
        }

        async fn set_like(&self, _track: &Track, _liked: bool) -> ProviderResult<()> {
            Err(ProviderError::Unsupported)
        }
    }

    fn runtime() -> Runtime {
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
    }

    fn local() -> Arc<Fake> {
        Arc::new(Fake::new(ProviderKind::Local, &["l1", "l2"]))
    }

    fn ids(search: &UnifiedSearch) -> Vec<&str> {
        search.results().iter().map(|t| t.id.as_str()).collect()
    }

    fn status(search: &UnifiedSearch, kind: ProviderKind) -> SourceStatus {
        search.statuses().find(|(k, _)| *k == kind).unwrap().1.clone()
    }

    /// Те же id, но по алфавиту: для проверок, где порядок ответов параллельных источников не определён.
    fn sorted_ids(search: &UnifiedSearch) -> Vec<&str> {
        let mut ids = ids(search);
        ids.sort_unstable();
        ids
    }

    /// Забирает ответы, пока не выполнится условие; через две секунды тест падает.
    fn wait_until(search: &mut UnifiedSearch, done: impl Fn(&UnifiedSearch) -> bool) {
        let start = Instant::now();
        while !done(search) {
            assert!(start.elapsed() < Duration::from_secs(2), "не дождались ответа");
            std::thread::sleep(Duration::from_millis(2));
            search.poll(Instant::now());
        }
    }

    #[test]
    fn reversed_lookup_promotes_matches_without_losing_original_results() {
        let rt = runtime();
        let source = Fake::new(ProviderKind::SoundCloud, &["hit", "hit"]);
        let query = TrackQuery::new("Into Dust — Mazzy Starr");
        let other = Track { title: "Dust".into(), id: "other".into(), ..Default::default() };
        let rows = rt.block_on(ranked(&source, &query, vec![other]));
        assert_eq!(source.calls(), ["Mazzy Starr Into Dust"]);
        assert_eq!(rows.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["hit", "other"]);
        let _ = rt.block_on(ranked(&source, &query, rows));
        assert_eq!(source.calls().len(), 1);
    }

    #[test]
    fn local_results_appear_before_remote_answers() {
        let rt = runtime();
        let sc = Arc::new(Fake::closed(ProviderKind::SoundCloud, &["s1"]));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_instant(local()).with_remote(sc.clone());
        search.submit("кино");
        assert_eq!(ids(&search), ["l1", "l2"]);
        assert_eq!(status(&search, ProviderKind::SoundCloud), SourceStatus::Searching);
        sc.gate.add_permits(1);
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(ids(&search), ["l1", "l2", "s1"]);
    }

    #[test]
    fn remote_results_are_appended_in_answer_order() {
        let rt = runtime();
        let first = Arc::new(Fake::closed(ProviderKind::Vk, &["v"]));
        let second = Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"]));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_remote(first.clone()).with_instant(local()).with_remote(second);
        search.submit("q");
        wait_until(&mut search, |s| s.results().len() == 3);
        first.gate.add_permits(1);
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(ids(&search), ["l1", "l2", "s", "v"], "уже показанные строки не сдвигаются");
    }

    #[test]
    fn failed_panicked_and_unavailable_sources_do_not_break_search() {
        let rt = runtime();
        let failing = Arc::new(Fake::new(ProviderKind::Vk, &["v"]));
        *failing.fail.lock().unwrap() = true;
        let panicking = Arc::new(Fake { panics: true, ..Fake::new(ProviderKind::Spotify, &["p"]) });
        let working = Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"]));
        let mut search = UnifiedSearch::new(rt.handle().clone())
            .with_instant(local())
            .with_remote(failing)
            .with_remote(panicking)
            .with_remote(working)
            .with_unavailable(ProviderKind::Yandex, "нет клиента".into());
        search.submit("q");
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(ids(&search), ["l1", "l2", "s"]);
        assert!(matches!(status(&search, ProviderKind::Vk), SourceStatus::Failed(e) if e.contains("нет сети")));
        assert!(matches!(status(&search, ProviderKind::Spotify), SourceStatus::Failed(_)));
        assert_eq!(status(&search, ProviderKind::Yandex), SourceStatus::Unavailable("нет клиента".into()));
    }

    #[test]
    fn network_waits_for_a_pause_in_typing() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"]));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_instant(local()).with_remote(sc.clone());
        let start = Instant::now();
        search.set_query("к", start);
        let second = start + REMOTE_DELAY / 2;
        search.set_query("ки", second);
        search.poll(start + REMOTE_DELAY); // пауза после первой буквы не считается
        assert_eq!(status(&search, ProviderKind::SoundCloud), SourceStatus::Waiting);
        search.set_query("ки ", start + REMOTE_DELAY); // пробел по краю не сдвигает срок
        search.poll(second + REMOTE_DELAY);
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(sc.calls(), ["ки"]);
    }

    #[test]
    fn stale_answer_is_ignored() {
        let rt = runtime();
        let sc = Arc::new(Fake::closed(ProviderKind::SoundCloud, &["s"]));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_remote(sc.clone());
        search.submit("старый");
        wait_until(&mut search, |_| sc.calls().len() == 1);
        search.submit("новый");
        wait_until(&mut search, |_| sc.calls().len() == 2);
        sc.gate.add_permits(2);
        wait_until(&mut search, |s| !s.is_busy());
        std::thread::sleep(Duration::from_millis(50)); // даём дойти и устаревшему ответу
        search.poll(Instant::now());
        assert_eq!(search.results().len(), 1);
        assert_eq!(search.results()[0].title, "новый");
    }

    #[test]
    fn enter_retries_only_failed_sources() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"]));
        *sc.fail.lock().unwrap() = true;
        let ok = Arc::new(Fake::new(ProviderKind::Vk, &["v"]));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_remote(sc.clone()).with_remote(ok.clone());
        search.submit("q");
        search.submit("q"); // пока ищем, повтор ничего не делает
        wait_until(&mut search, |s| !s.is_busy());
        *sc.fail.lock().unwrap() = false;
        search.submit("q");
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(sc.calls().len(), 2);
        assert_eq!(ok.calls().len(), 1);
        assert_eq!(ids(&search), ["v", "s"]);
    }

    #[test]
    fn empty_query_clears_everything_without_requests() {
        let rt = runtime();
        let (own, sc) = (local(), Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"])));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_instant(own.clone()).with_remote(sc.clone());
        let start = Instant::now();
        search.set_query("q", start);
        search.set_query("   ", start);
        search.poll(start + REMOTE_DELAY * 2);
        search.submit("");
        assert!(search.results().is_empty() && !search.is_busy());
        assert_eq!(status(&search, ProviderKind::SoundCloud), SourceStatus::Idle);
        assert_eq!(own.calls(), ["q"]);
        assert!(sc.calls().is_empty());
    }

    #[test]
    fn refresh_keeps_remote_results_after_local_ones() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &["s", "s"]));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_instant(local()).with_remote(sc);
        search.submit("q");
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(status(&search, ProviderKind::SoundCloud), SourceStatus::Done(1), "дубль отброшен");
        search.refresh_instant();
        assert_eq!(ids(&search), ["l1", "l2", "s"]);
    }

    #[test]
    fn scope_limits_search_to_one_service() {
        let rt = runtime();
        let (own, sc, vk) = (local(), Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"])), Arc::new(Fake::new(ProviderKind::Vk, &["v"])));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_instant(own.clone()).with_remote(sc.clone()).with_remote(vk.clone());
        search.set_scope(SearchScope::Only(ProviderKind::SoundCloud));
        search.submit("q");
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(ids(&search), ["s"], "свои файлы и VK в область не входят");
        assert!(own.calls().is_empty() && vk.calls().is_empty());
        assert_eq!(status(&search, ProviderKind::Vk), SourceStatus::Idle);
    }

    #[test]
    fn changing_scope_restarts_the_open_query_without_pause() {
        let rt = runtime();
        let (sc, vk) = (Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"])), Arc::new(Fake::new(ProviderKind::Vk, &["v"])));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_instant(local()).with_remote(sc.clone()).with_remote(vk.clone());
        search.submit("q");
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(sorted_ids(&search), ["l1", "l2", "s", "v"], "порядок ответов сетевых источников не задан");

        search.set_scope(SearchScope::Only(ProviderKind::Vk));
        assert!(search.results().is_empty(), "результаты прежней области сброшены");
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(ids(&search), ["v"]);
        assert_eq!(vk.calls().len(), 2);
        assert_eq!(sc.calls().len(), 1, "SoundCloud вне области не спрашивали");

        search.set_scope(SearchScope::All);
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(sorted_ids(&search), ["l1", "l2", "s", "v"], "порядок ответов сетевых источников не задан");
    }

    #[test]
    fn changing_catalog_session_updates_the_open_query_and_clears_old_results() {
        let rt = runtime();
        let kind = ProviderKind::Vk;
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_unavailable(kind, "no token".into());
        search.set_scope(SearchScope::Only(kind));
        search.submit("q");
        assert!(!search.remote_enabled(kind));
        search.set_remote(kind, Some(Arc::new(Fake::new(kind, &["first"]))));
        assert!(search.remote_enabled(kind));
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(ids(&search), ["first"]);
        search.set_remote(kind, None);
        assert!(search.results().is_empty());
        assert!(matches!(status(&search, kind), SourceStatus::Unavailable(_)));
    }

    #[test]
    fn same_scope_does_not_repeat_requests() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"]));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_remote(sc.clone());
        search.submit("q");
        wait_until(&mut search, |s| !s.is_busy());
        search.set_scope(SearchScope::All);
        assert_eq!(sc.calls().len(), 1);
        assert_eq!(ids(&search), ["s"]);
    }

    #[test]
    fn scope_without_query_sends_nothing_and_is_remembered() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"]));
        let mut search = UnifiedSearch::new(rt.handle().clone()).with_remote(sc.clone());
        search.set_scope(SearchScope::Only(ProviderKind::SoundCloud));
        assert!(sc.calls().is_empty() && !search.is_busy());
        assert_eq!(search.scope(), SearchScope::Only(ProviderKind::SoundCloud));
        search.submit("q");
        wait_until(&mut search, |s| !s.is_busy());
        assert_eq!(ids(&search), ["s"]);
    }

    #[test]
    fn unavailable_source_is_silent_outside_its_scope() {
        let rt = runtime();
        let sc = Arc::new(Fake::new(ProviderKind::SoundCloud, &["s"]));
        let mut search =
            UnifiedSearch::new(rt.handle().clone()).with_remote(sc).with_unavailable(ProviderKind::Spotify, "нет клиента".into());
        search.set_scope(SearchScope::Only(ProviderKind::SoundCloud));
        search.submit("q");
        assert_eq!(status(&search, ProviderKind::Spotify), SourceStatus::Idle);
        search.set_scope(SearchScope::Only(ProviderKind::Spotify));
        assert_eq!(status(&search, ProviderKind::Spotify), SourceStatus::Unavailable("нет клиента".into()));
        assert!(search.has_source(ProviderKind::Spotify) && !search.has_source(ProviderKind::Vk));
    }
}
