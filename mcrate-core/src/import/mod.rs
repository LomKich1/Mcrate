//! Импорт списка треков в коллекции (T-32, движок). Сам запрос по сети делает провайдер, здесь только логика.
//!
//! Путь импорта:
//! 1. файл `.m3u`/`.m3u8`/`.csv` разбирается в список «что искать» (`parse_list`, `ImportEntry`);
//! 2. `run_import` ищет каждую запись в выбранном сервисе (`ImportService`) и собирает отчёт (`ImportReport`):
//!    что найдено, что нет, что не удалось. Ничего не добавляя: отчёт можно показать, дать снять лишнее и отменить;
//! 3. `apply_matches` добавляет выбранные найденные треки в «Понравившиеся» или в плейлист (`ImportSink`).
//!
//! Сервисы без реализации (Яндекс, VK, Spotify) закрывает заглушка `UnavailableImport`: поиск по ней сразу отвечает
//! «сервис недоступен» (`ImportStop::Unavailable`). Поиск через `ProviderImport` работает с любым `MusicProvider`
//! (сейчас SoundCloud и свои файлы). Паузы между запросами, чтобы сервис не отказал, ставит вызывающий: ядро не
//! знает про среду выполнения.

mod matching;
mod parse;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;

pub use matching::{CONFIDENT_SCORE, MATCH_MIN_SCORE, artist_names, best_match, score, search_queries, title_core};
pub use parse::{IMPORT_MAX_ENTRIES, ImportEntry, ListFormat, ParsedList, decode_text, parse_list};

use crate::{Likes, MusicProvider, Playlists, ProviderError, ProviderKind, ProviderResult, Track};

/// Сколько записей подряд могут не получиться (сеть, ответ сервиса), прежде чем импорт остановится: дальше, скорее всего, то же.
pub const MAX_CONSECUTIVE_FAILURES: usize = 5;

/// Сервис, в котором ищут треки для импорта.
#[async_trait]
pub trait ImportService: Send + Sync {
    /// Какой это сервис.
    fn kind(&self) -> ProviderKind;

    /// Находит трек под запись: сам трек и оценка соответствия (`score`). `Ok(None)` = в сервисе такого нет.
    /// `NotAuthorized` и `Unsupported` значат, что сервис недоступен целиком: импорт на этом останавливается.
    async fn find_track(&self, entry: &ImportEntry) -> ProviderResult<Option<(Track, f32)>>;
}

/// Поиск через любой `MusicProvider`: запросы `search_queries`, выбор `best_match`.
pub struct ProviderImport<'a>(pub &'a dyn MusicProvider);

#[async_trait]
impl ImportService for ProviderImport<'_> {
    fn kind(&self) -> ProviderKind {
        self.0.kind()
    }

    async fn find_track(&self, entry: &ImportEntry) -> ProviderResult<Option<(Track, f32)>> {
        let mut candidates: Vec<Track> = Vec::new();
        let mut last_error = None;
        for query in search_queries(entry) {
            match self.0.search(&query).await {
                Ok(found) => candidates.extend(found),
                Err(e @ (ProviderError::NotAuthorized | ProviderError::Unsupported)) => return Err(e),
                Err(e) => last_error = Some(e), // один запрос не удался: пробуем следующий
            }
            if best_match(entry, &candidates).is_some_and(|(_, s)| s >= CONFIDENT_SCORE) {
                break; // точное совпадение: общий запрос уже не нужен
            }
        }
        match best_match(entry, &candidates) {
            Some((i, s)) => Ok(Some((candidates.swap_remove(i), s))),
            None => last_error.map_or(Ok(None), Err),
        }
    }
}

/// Заглушка для сервиса, который импорт пока не умеет: всегда «недоступен».
pub struct UnavailableImport(pub ProviderKind);

#[async_trait]
impl ImportService for UnavailableImport {
    fn kind(&self) -> ProviderKind {
        self.0
    }

    async fn find_track(&self, _entry: &ImportEntry) -> ProviderResult<Option<(Track, f32)>> {
        Err(ProviderError::Unsupported)
    }
}

/// Найденный трек для записи файла.
#[derive(Debug, Clone)]
pub struct ImportMatch {
    pub entry: ImportEntry,
    pub track: Track,
    /// Насколько уверено совпадение, от `MATCH_MIN_SCORE` до 1 (по нему интерфейс может пометить сомнительные).
    pub score: f32,
}

/// Запись, которую не удалось обработать, и почему.
#[derive(Debug, Clone)]
pub struct ImportFailure {
    pub entry: ImportEntry,
    pub message: String,
}

/// Почему поиск остановился раньше конца списка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportStop {
    /// Для сервиса нужен вход.
    NotAuthorized,
    /// Сервис импорт не умеет (заглушка).
    Unavailable,
    /// Слишком много неудач подряд (`MAX_CONSECUTIVE_FAILURES`).
    TooManyFailures,
    /// Остановил пользователь.
    Cancelled,
}

/// Итог поиска.
#[derive(Debug, Clone, Default)]
pub struct ImportReport {
    pub matches: Vec<ImportMatch>,
    /// Сервис ответил, что такого трека нет (или он не похож настолько, чтобы принять).
    pub not_found: Vec<ImportEntry>,
    /// Не удалось из-за ошибки (сеть, неожиданный ответ).
    pub failed: Vec<ImportFailure>,
    /// Сколько записей отброшено как повторы (одна запись дважды в файле или два разных названия дали один трек).
    pub duplicates: usize,
    /// Записи, до которых не дошли из-за остановки: их можно повторить позже.
    pub remaining: Vec<ImportEntry>,
    pub stopped: Option<ImportStop>,
}

/// Ход поиска для индикатора.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportProgress {
    /// Сколько записей обработано.
    pub done: usize,
    pub total: usize,
    /// Сколько из них найдено.
    pub found: usize,
}

/// Ключ записи для поиска повторов: название по сути и авторы.
fn entry_key(entry: &ImportEntry) -> (String, Vec<String>) {
    (title_core(&entry.title), entry.artist.as_deref().map(artist_names).unwrap_or_default())
}

/// Ищет записи в сервисе по одной. `cancel` проверяется перед каждой записью; `on_progress` вызывается после каждой.
pub async fn run_import(
    service: &dyn ImportService,
    entries: &[ImportEntry],
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(ImportProgress),
) -> ImportReport {
    let mut report = ImportReport::default();
    let mut seen_entries = HashSet::new();
    let mut seen_tracks: HashSet<(ProviderKind, String)> = HashSet::new();
    let total = entries.len();
    let mut failures_in_row = 0;
    for (index, entry) in entries.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return stopped(report, entries, index, ImportStop::Cancelled);
        }
        if !seen_entries.insert(entry_key(entry)) {
            report.duplicates += 1;
        } else {
            match service.find_track(entry).await {
                Ok(Some((track, score))) => {
                    failures_in_row = 0;
                    if seen_tracks.insert((track.provider, track.id.clone())) {
                        report.matches.push(ImportMatch { entry: entry.clone(), track, score });
                    } else {
                        report.duplicates += 1;
                    }
                }
                Ok(None) => {
                    failures_in_row = 0;
                    report.not_found.push(entry.clone());
                }
                Err(ProviderError::NotAuthorized) => return stopped(report, entries, index, ImportStop::NotAuthorized),
                Err(ProviderError::Unsupported) => return stopped(report, entries, index, ImportStop::Unavailable),
                Err(e) => {
                    failures_in_row += 1;
                    report.failed.push(ImportFailure { entry: entry.clone(), message: e.to_string() });
                    if failures_in_row >= MAX_CONSECUTIVE_FAILURES {
                        return stopped(report, entries, index + 1, ImportStop::TooManyFailures);
                    }
                }
            }
        }
        on_progress(ImportProgress { done: index + 1, total, found: report.matches.len() });
    }
    report
}

/// Отчёт с причиной остановки: записи с номера `from` не обработаны.
fn stopped(mut report: ImportReport, entries: &[ImportEntry], from: usize, why: ImportStop) -> ImportReport {
    report.remaining = entries[from..].to_vec();
    report.stopped = Some(why);
    report
}

/// Куда добавлять найденные треки.
pub trait ImportSink {
    /// Добавляет трек. `false`, если он там уже есть (или добавить некуда).
    fn add(&mut self, track: &Track) -> bool;

    /// Новые треки встают в начало списка (как в «Понравившихся»). Тогда добавлять надо с конца, чтобы порядок файла сохранился.
    fn newest_first(&self) -> bool {
        false
    }
}

impl ImportSink for Likes {
    fn add(&mut self, track: &Track) -> bool {
        Likes::add(self, track)
    }

    fn newest_first(&self) -> bool {
        true
    }
}

/// Добавление в существующий плейлист (в конец, без повторов).
pub struct PlaylistSink<'a> {
    playlists: &'a mut Playlists,
    id: u64,
}

impl<'a> PlaylistSink<'a> {
    /// `None`, если плейлиста с таким номером нет: иначе все треки считались бы «уже есть».
    pub fn new(playlists: &'a mut Playlists, id: u64) -> Option<Self> {
        playlists.get(id).is_some().then_some(Self { playlists, id })
    }
}

impl ImportSink for PlaylistSink<'_> {
    fn add(&mut self, track: &Track) -> bool {
        self.playlists.add_track(self.id, track)
    }
}

/// Что получилось при добавлении.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplyOutcome {
    pub added: usize,
    /// Уже были в коллекции.
    pub already_there: usize,
}

/// Добавляет найденные треки в коллекцию в порядке файла. Повторное добавление безопасно: уже имеющиеся пропускаются.
pub fn apply_matches(matches: &[ImportMatch], sink: &mut dyn ImportSink) -> ApplyOutcome {
    let mut outcome = ApplyOutcome { added: 0, already_there: 0 };
    let ordered: Box<dyn Iterator<Item = &ImportMatch>> = if sink.newest_first() { Box::new(matches.iter().rev()) } else { Box::new(matches.iter()) };
    for m in ordered {
        if sink.add(&m.track) {
            outcome.added += 1;
        } else {
            outcome.already_there += 1;
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::testutil::block_on;

    /// Каким будет ответ поиска фиктивного сервиса.
    #[derive(Clone, Copy)]
    enum Mode {
        Works,
        Unauthorized,
        Network,
    }

    /// Фиктивный сервис. `local_style`: ищет только по подстроке названия или автора, как «свои файлы».
    struct Fake {
        tracks: Vec<Track>,
        mode: Mode,
        local_style: bool,
        queries: Mutex<Vec<String>>,
    }

    impl Fake {
        fn new(tracks: Vec<Track>) -> Self {
            Self { tracks, mode: Mode::Works, local_style: false, queries: Mutex::new(Vec::new()) }
        }
    }

    #[async_trait]
    impl MusicProvider for Fake {
        fn kind(&self) -> ProviderKind {
            ProviderKind::SoundCloud
        }
        async fn search(&self, query: &str) -> ProviderResult<Vec<Track>> {
            self.queries.lock().unwrap().push(query.to_owned());
            match self.mode {
                Mode::Unauthorized => return Err(ProviderError::NotAuthorized),
                Mode::Network => return Err(ProviderError::Network("нет сети".into())),
                Mode::Works => {}
            }
            let q = query.to_lowercase();
            Ok(self
                .tracks
                .iter()
                .filter(|t| {
                    let haystack = format!("{} {}", t.artists.join(" "), t.title).to_lowercase();
                    if self.local_style {
                        t.title.to_lowercase().contains(&q) || t.artists.iter().any(|a| a.to_lowercase().contains(&q))
                    } else {
                        q.split_whitespace().all(|w| haystack.contains(w))
                    }
                })
                .cloned()
                .collect())
        }
        async fn get_stream(&self, _: &Track) -> ProviderResult<crate::StreamSource> {
            Err(ProviderError::Unsupported)
        }
        async fn set_like(&self, _: &Track, _: bool) -> ProviderResult<()> {
            Err(ProviderError::Unsupported)
        }
    }

    fn track(id: &str, title: &str, artist: &str) -> Track {
        Track { id: id.into(), provider: ProviderKind::SoundCloud, title: title.into(), artists: vec![artist.into()], ..Track::default() }
    }

    fn entry(title: &str, artist: &str) -> ImportEntry {
        ImportEntry { title: title.into(), artist: Some(artist.into()), duration_secs: None }
    }

    fn run(service: &dyn ImportService, entries: &[ImportEntry]) -> (ImportReport, Vec<ImportProgress>) {
        let mut progress = Vec::new();
        let report = block_on(run_import(service, entries, &AtomicBool::new(false), &mut |p| progress.push(p)));
        (report, progress)
    }

    #[test]
    fn exact_match_is_found_with_one_query() {
        let fake = Fake::new(vec![track("1", "Группа крови", "Кино"), track("2", "Другая песня", "Кино")]);
        let found = block_on(ProviderImport(&fake).find_track(&entry("Группа крови", "Кино"))).unwrap().unwrap();
        assert_eq!(found.0.id, "1");
        assert!(found.1 >= CONFIDENT_SCORE);
        assert_eq!(fake.queries.lock().unwrap().as_slice(), ["Кино Группа крови"]);
    }

    #[test]
    fn title_only_query_is_the_fallback_for_title_only_services() {
        let mut fake = Fake::new(vec![track("1", "Группа крови", "Кино")]);
        fake.local_style = true; // «Кино Группа крови» как подстрока не найдётся нигде
        let found = block_on(ProviderImport(&fake).find_track(&entry("Группа крови", "Кино"))).unwrap();
        assert_eq!(found.unwrap().0.id, "1");
        assert_eq!(fake.queries.lock().unwrap().as_slice(), ["Кино Группа крови", "Группа крови"]);
    }

    #[test]
    fn unrelated_results_mean_not_found() {
        let fake = Fake::new(vec![track("1", "Группа крови", "Кино")]);
        let (report, _) = run(&ProviderImport(&fake), &[entry("Группа крови", "Кино"), entry("Нет такой", "Никто")]);
        assert_eq!(report.matches.len(), 1);
        assert_eq!(report.not_found.len(), 1);
        assert_eq!(report.not_found[0].title, "Нет такой");
        assert!(report.stopped.is_none());
    }

    #[test]
    fn progress_is_reported_after_every_entry() {
        let fake = Fake::new(vec![track("1", "A song", "X")]);
        let (_, progress) = run(&ProviderImport(&fake), &[entry("A song", "X"), entry("Missing", "Y")]);
        assert_eq!(progress, [ImportProgress { done: 1, total: 2, found: 1 }, ImportProgress { done: 2, total: 2, found: 1 }]);
    }

    #[test]
    fn repeated_entries_and_repeated_tracks_are_counted_once() {
        let fake = Fake::new(vec![track("1", "A song", "X")]);
        let entries = [entry("A song", "X"), entry("A SONG (Official Video)", "x"), entry("A song", "X, Z")];
        let (report, _) = run(&ProviderImport(&fake), &entries);
        assert_eq!(report.matches.len(), 1);
        assert_eq!(report.duplicates, 2); // вторая запись повтор первой; третья нашла тот же трек
    }

    #[test]
    fn missing_login_stops_the_import_and_keeps_the_rest() {
        let mut fake = Fake::new(vec![]);
        fake.mode = Mode::Unauthorized;
        let (report, _) = run(&ProviderImport(&fake), &[entry("a", "x"), entry("b", "y")]);
        assert_eq!(report.stopped, Some(ImportStop::NotAuthorized));
        assert_eq!(report.remaining.len(), 2);
    }

    #[test]
    fn unavailable_service_stub_stops_at_once() {
        let (report, progress) = run(&UnavailableImport(ProviderKind::Spotify), &[entry("a", "x")]);
        assert_eq!(report.stopped, Some(ImportStop::Unavailable));
        assert_eq!(report.remaining.len(), 1);
        assert!(progress.is_empty());
        assert_eq!(UnavailableImport(ProviderKind::Spotify).kind(), ProviderKind::Spotify);
    }

    #[test]
    fn network_failures_stop_after_the_limit() {
        let mut fake = Fake::new(vec![]);
        fake.mode = Mode::Network;
        let entries: Vec<_> = (0..MAX_CONSECUTIVE_FAILURES + 3).map(|i| entry(&format!("t{i}"), "x")).collect();
        let (report, _) = run(&ProviderImport(&fake), &entries);
        assert_eq!(report.stopped, Some(ImportStop::TooManyFailures));
        assert_eq!(report.failed.len(), MAX_CONSECUTIVE_FAILURES);
        assert_eq!(report.remaining.len(), 3);
        assert!(report.failed[0].message.contains("нет сети"));
    }

    #[test]
    fn cancel_flag_stops_before_the_next_entry() {
        let fake = Fake::new(vec![track("1", "A song", "X")]);
        let cancel = AtomicBool::new(false);
        let mut done = 0;
        let report = block_on(run_import(&ProviderImport(&fake), &[entry("A song", "X"), entry("b", "y"), entry("c", "z")], &cancel, &mut |p| {
            done = p.done;
            cancel.store(true, Ordering::Relaxed); // «Отмена» нажата после первой записи
        }));
        assert_eq!(done, 1);
        assert_eq!(report.stopped, Some(ImportStop::Cancelled));
        assert_eq!(report.matches.len(), 1);
        assert_eq!(report.remaining.len(), 2);
    }

    fn matches_of(titles: &[&str]) -> Vec<ImportMatch> {
        titles
            .iter()
            .map(|t| ImportMatch { entry: entry(t, "x"), track: track(t, t, "x"), score: 1.0 })
            .collect()
    }

    #[test]
    fn likes_keep_the_file_order_and_skip_existing() {
        let mut likes = Likes::open(None);
        likes.add(&track("b", "b", "x"));
        let outcome = apply_matches(&matches_of(&["a", "b", "c"]), &mut likes);
        assert_eq!(outcome, ApplyOutcome { added: 2, already_there: 1 });
        let ids: Vec<&str> = likes.items().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "c", "b"], "новые встали сверху в порядке файла, прежний лайк остался ниже");
        assert_eq!(apply_matches(&matches_of(&["a", "c"]), &mut likes), ApplyOutcome { added: 0, already_there: 2 });
    }

    #[test]
    fn playlist_gets_tracks_at_the_end_in_file_order() {
        let mut playlists = Playlists::open(None);
        let id = playlists.create("Импорт").unwrap();
        let mut sink = PlaylistSink::new(&mut playlists, id).unwrap();
        assert_eq!(apply_matches(&matches_of(&["a", "b", "a"]), &mut sink), ApplyOutcome { added: 2, already_there: 1 });
        let ids: Vec<&str> = playlists.get(id).unwrap().tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert!(PlaylistSink::new(&mut playlists, 999).is_none());
    }
}
