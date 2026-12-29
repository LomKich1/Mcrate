//! Распознавание в отдельном процессе: закрытие панели освобождает память модели.
use std::cell::Cell;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use mcrate_core::{ProviderKind, Track};
use mcrate_lyrics::TimedLyricLine;

#[derive(Default)]
pub(crate) struct Recognition {
    key: Option<(ProviderKind, String)>,
    method: &'static str,
    reference: Vec<(i64, String)>,
    task: Option<Child>,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    started: Option<Instant>,
    progress: Arc<Mutex<Option<(String, f32)>>>,
    pub(crate) lines: Vec<TimedLyricLine>,
    words: Vec<(u64, u64, String)>,
    pub(crate) message: Option<&'static str>,
    pub(crate) manual: Cell<bool>,
    checked: bool,
    retry_cache: Option<Instant>,
    queued: bool,
}

/// При закрытии панели завершаем и дочерние процессы venv, ffmpeg и whisper-cli.
#[cfg(windows)]
fn bind_job(child: &Child) -> Option<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // Дескриптор задания передаём OwnedHandle единожды, дескриптор процесса только заимствуем.
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let owner = OwnedHandle::from_raw_handle(job.0);
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
        .ok()?;
        AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).ok()?;
        Some(owner)
    }
}

fn root() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Mcrate/LyricsLab"))
}

fn parse_progress(line: &str) -> Option<(String, f32)> {
    let mut fields = line.strip_prefix("MCRATE ")?.split_whitespace();
    let stage = fields.next()?;
    let count = fields.next()?.parse::<u64>().ok()?;
    let done = fields.next()?.parse::<u64>().ok()?;
    let total = fields.next()?.parse::<u64>().ok()?;
    let fraction = if total > 0 { done.min(total) as f32 / total as f32 } else { 0.0 };
    let label = match stage {
        "words" | "ctc" => format!("Распознано слов: {count}"),
        "audio" => format!("Анализ вокала · слов в тексте: {count}"),
        "align" => format!("Синхронизация · слов в тексте: {count}"),
        "done" => format!("Обработано слов: {count}"),
        _ => return None,
    };
    Some((label, fraction))
}

fn start(path: &Path, recognize: bool, gpu: bool, method: &str, reference: &[(i64, String)]) -> Option<Child> {
    let root = root()?;
    let runtime = if method == "qwen" { "qwen-runtime" } else { "runtime" };
    let mut cmd = Command::new(root.join(runtime).join("Scripts/python.exe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Без консоли, с приоритетом ниже обычного.
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    let mut child = cmd
        .current_dir(root)
        .args(["-E", "-P", "-c", concat!(include_str!("align.py"), "\n", include_str!("recognize.py"))])
        .arg(path)
        .arg(if recognize { "run" } else { "cached" })
        .arg(if gpu { "cuda" } else { "cpu" })
        .arg(if method.is_empty() { "ctc" } else { method })
        .stdin(if reference.is_empty() { Stdio::null() } else { Stdio::piped() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    if let Some(pipe) = child.stdin.take() {
        let lines = reference.to_vec();
        std::thread::spawn(move || {
            let _ = serde_json::to_writer(pipe, &lines);
        });
    }
    Some(child)
}

impl Recognition {
    pub(super) fn configure(&mut self, model: usize, reference: &[(i64, String)]) {
        let method = if !reference.is_empty() {
            "align"
        } else {
            match model {
                1 => "whisper",
                2 => "qwen",
                _ => "ctc",
            }
        };
        if self.method != method || self.reference != reference {
            *self = Self::default();
            self.method = method;
            self.reference = reference.to_vec();
        }
    }

    pub(crate) fn aligning(&self) -> bool {
        !self.reference.is_empty()
    }

    pub(crate) fn words(&self) -> &[(u64, u64, String)] {
        &self.words
    }

    #[cfg(test)]
    fn word_at(&self, ms: u64) -> Option<&str> {
        let i = self.words.partition_point(|w| w.0 <= ms).checked_sub(1)?;
        let (_, end, word) = &self.words[i];
        (ms < end.saturating_add(350)).then_some(word)
    }

    pub(crate) fn progress(&self) -> Option<(String, f32)> {
        self.progress.lock().ok()?.clone()
    }

    fn observe_progress(&mut self) {
        self.progress = Arc::default();
        let Some(pipe) = self.task.as_mut().and_then(|task| task.stderr.take()) else { return };
        let progress = Arc::clone(&self.progress);
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Some(update) = parse_progress(&line)
                    && let Ok(mut slot) = progress.lock()
                {
                    *slot = Some(update);
                }
            }
        });
    }

    pub(crate) fn running(&self) -> bool {
        self.task.is_some()
    }

    pub(crate) fn suspend(&mut self) {
        #[cfg(windows)]
        drop(self.job.take());
        if let Some(mut child) = self.task.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.started = None;
        self.checked = false;
        self.retry_cache = None;
        self.queued = false;
        self.manual.set(false);
    }

    pub(super) fn update(
        &mut self,
        track: Option<&Track>,
        visible: bool,
        automatic: bool,
        gpu: bool,
        path: impl FnOnce() -> Option<PathBuf>,
    ) {
        let Some(track) = track else {
            *self = Self::default();
            return;
        };
        if !self.key.as_ref().is_some_and(|(p, id)| *p == track.provider && *id == track.id) {
            self.suspend();
            self.words.clear();
            self.lines.clear();
            self.message = None;
            self.key = Some((track.provider, track.id.clone()));
        }
        if !visible {
            self.suspend();
            return;
        }
        if self.running() {
            self.poll();
            return;
        }
        let manual = self.manual.replace(false);
        let retry = self.retry_cache.is_some_and(|time| time.elapsed().as_secs() >= 3);
        if !self.words.is_empty() || (self.checked && !manual && !retry) {
            return;
        }
        self.checked = true;
        let Some(path) = path().filter(|p| p.is_file()) else {
            self.retry_cache = Some(Instant::now());
            self.queued |= manual;
            self.message = Some("В кеше пока нет полного трека. Ожидаем завершения загрузки…");
            return;
        };
        self.retry_cache = None;
        let recognize = manual || automatic || self.queued;
        self.queued = false;
        self.task = start(&path, recognize, gpu, self.method, &self.reference);
        self.observe_progress();
        #[cfg(windows)]
        {
            self.job = self.task.as_ref().and_then(bind_job);
        }
        self.started = self.task.as_ref().map(|_| Instant::now());
        self.message = if !self.running() {
            Some("Не установлен локальный модуль LyricsLab")
        } else if recognize {
            Some("Распознавание на ПК…")
        } else {
            Some("Проверка сохранённого текста…")
        };
    }

    fn poll(&mut self) {
        let Some(task) = self.task.as_mut() else { return };
        if self.started.is_some_and(|t| t.elapsed().as_secs() > 1800) {
            self.suspend();
            self.checked = true;
            self.message = Some("Превышено время распознавания");
            return;
        }
        if matches!(task.try_wait(), Ok(None)) {
            return;
        }
        let child = self.task.take().unwrap();
        #[cfg(windows)]
        drop(self.job.take());
        self.message = Some("Не удалось распознать текст. Проверьте модель и аудиофайл.");
        let Ok(out) = child.wait_with_output() else { return };
        if !out.status.success() {
            return;
        }
        let name = String::from_utf8_lossy(&out.stdout);
        if name.trim().is_empty() {
            self.message = None;
            return;
        }
        if let Some(words) = read_words(name.trim()) {
            self.lines = if self.aligning() { restore_lines(&self.reference, &words) } else { group_lines(&words) };
            self.words = words;
            self.message = self.words.is_empty().then_some("Слова не распознаны");
        }
    }
}

impl Drop for Recognition {
    fn drop(&mut self) {
        self.suspend();
    }
}

fn read_words(name: &str) -> Option<Vec<(u64, u64, String)>> {
    let key = name.strip_suffix(".json")?;
    if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path = root()?.join("transcripts/ctc-v1").join(name);
    if path.metadata().ok()?.len() > 4_000_000 {
        return None;
    }
    #[derive(serde::Deserialize)]
    struct Saved {
        complete: bool,
        words: Vec<(u64, u64, String)>,
    }
    let data: Saved = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (data.complete && data.words.windows(2).all(|w| w[0].0 <= w[1].0)).then_some(data.words)
}

fn restore_lines(reference: &[(i64, String)], words: &[(u64, u64, String)]) -> Vec<TimedLyricLine> {
    let mut cursor = 0;
    let mut lines = Vec::new();
    for (stamp, text) in reference {
        let Some(first) = words.get(cursor) else { break };
        let timestamp_ms = if *stamp >= 0 { (*stamp as u64).min(first.0) } else { first.0 };
        lines.push(TimedLyricLine { timestamp_ms, text: text.clone() });
        cursor += text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
    }
    lines
}

fn group_lines(words: &[(u64, u64, String)]) -> Vec<TimedLyricLine> {
    let mut lines = Vec::new();
    let mut end = 0;
    let mut count = 0;
    for (start, finish, text) in words {
        if count == 0 || count >= 7 || start.saturating_sub(end) > 650 {
            lines.push(TimedLyricLine { timestamp_ms: *start, text: text.clone() });
            count = 0;
        } else if let Some(line) = lines.last_mut() {
            line.text.push(' ');
            line.text.push_str(text);
        }
        count += 1;
        end = *finish;
    }
    lines
}

#[test]
#[ignore = "Нужен локальный LyricsLab с готовой расшифровкой MCRATE_LYRICS_FIXTURE"]
fn cached_words_from_worker() {
    let file = PathBuf::from(std::env::var_os("MCRATE_LYRICS_FIXTURE").unwrap());
    let track = Track { id: file.to_string_lossy().into_owned(), provider: ProviderKind::Local, ..Track::default() };
    let mut state = Recognition::default();
    let model = std::env::var("MCRATE_LYRICS_MODEL").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    state.configure(model, &[]);
    state.update(Some(&track), false, true, false, || panic!("скрытое окно"));
    assert!(!state.running());
    state.update(Some(&track), true, false, false, || Some(file));
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while state.running() && Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
        state.poll();
    }
    assert!(!state.lines.is_empty(), "{:?}", state.message);
    assert!(state.word_at(state.lines[0].timestamp_ms).is_some());
    state.suspend();
    state.update(Some(&track), true, true, false, || panic!("повторная загрузка"));
    assert!(!state.running());
}

#[test]
fn reference_retains_line_breaks_and_model_switch_resets_state() {
    let rows = vec![(-1, "Раз, два".to_owned()), (-1, "Три".to_owned())];
    let words = vec![(300, 600, "Раз,".into()), (620, 900, "два".into()), (1800, 2100, "Три".into())];
    let mut state = Recognition::default();
    state.configure(1, &rows);
    assert!(state.aligning());
    state.lines = restore_lines(&rows, &words);
    assert_eq!(state.lines[0].text, "Раз, два");
    assert_eq!(state.lines[1].timestamp_ms, 1800);
    state.configure(2, &[]);
    assert!(state.lines.is_empty());
    assert_eq!(state.method, "qwen");
}

#[test]
fn waiting_for_cache_does_not_poll_every_frame_or_survive_close() {
    let track = Track::default();
    let mut state = Recognition::default();
    state.update(Some(&track), true, false, false, || None);
    state.manual.set(true);
    state.update(Some(&track), true, false, false, || None);
    assert!(state.queued);
    state.update(Some(&track), true, false, false, || panic!("слишком частая проверка"));
    state.update(Some(&track), false, false, false, || panic!("скрытая панель"));
    assert!(!state.queued && !state.running());
}

#[test]
fn worker_progress_filters_noise_and_reports_measured_counts() {
    assert_eq!(parse_progress("MCRATE ctc 38 20 80"), Some(("Распознано слов: 38".into(), 0.25)));
    assert_eq!(parse_progress("MCRATE words 7 0 0").unwrap().1, 0.0);
    assert!(parse_progress("MCRATE align 150 100 200").unwrap().0.contains("150"));
    assert_eq!(parse_progress("MCRATE audio 17 130 100").unwrap().1, 1.0);
    assert_eq!(parse_progress("MCRATE unknown 1 1 1"), None);
    assert_eq!(parse_progress("warning"), None);
}

#[test]
fn words_follow_seeks_and_gaps() {
    let mut state = Recognition::default();
    state.words = vec![(100, 200, "один".into()), (250, 500, "два".into()), (2000, 2200, "три".into())];
    assert_eq!(state.word_at(99), None);
    assert_eq!(state.word_at(2000), Some("три"));
    assert_eq!(state.word_at(250), Some("два"));
    assert_eq!(state.word_at(900), None);
    assert_eq!(group_lines(&state.words)[0].text, "один два");
}
