//! Распознавание в отдельном процессе: закрытие панели освобождает память модели.
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use mcrate_core::{ProviderKind, Track};
use mcrate_lyrics::TimedLyricLine;

#[derive(Default)]
pub(crate) struct Recognition {
    key: Option<(ProviderKind, String)>,
    task: Option<Child>,
    started: Option<Instant>,
    pub(crate) lines: Vec<TimedLyricLine>,
    words: Vec<(u64, u64, String)>,
    pub(crate) message: Option<&'static str>,
    pub(crate) manual: Cell<bool>,
    checked: bool,
    retry_cache: Option<Instant>,
    queued: bool,
}

fn root() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Mcrate/LyricsLab"))
}

fn start(path: &Path, recognize: bool, gpu: bool) -> Option<Child> {
    let root = root()?;
    let mut cmd = Command::new(root.join("runtime/Scripts/python.exe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Без консоли, с приоритетом ниже обычного.
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    cmd.current_dir(root)
        .args(["-E", "-P", "-c", include_str!("recognize.py")])
        .arg(path)
        .arg(if recognize { "run" } else { "cached" })
        .arg(if gpu { "cuda" } else { "cpu" })
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

impl Recognition {
    pub(crate) fn words(&self) -> &[(u64, u64, String)] { &self.words }

    #[cfg(test)]
    fn word_at(&self, ms: u64) -> Option<&str> {
        let i = self.words.partition_point(|w| w.0 <= ms).checked_sub(1)?;
        let (_, end, word) = &self.words[i];
        (ms < end.saturating_add(350)).then_some(word)
    }

    pub(crate) fn running(&self) -> bool {
        self.task.is_some()
    }

    pub(crate) fn suspend(&mut self) {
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

    pub(super) fn update(&mut self, track: Option<&Track>, visible: bool, automatic: bool, gpu: bool, path: impl FnOnce() -> Option<PathBuf>) {
        let Some(track) = track else {
            *self = Self::default();
            return;
        };
        if !self.key.as_ref().is_some_and(|(p, id)| *p == track.provider && *id == track.id) {
            *self = Self::default();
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
        self.task = start(&path, recognize, gpu);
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
            self.lines = group_lines(&words);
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
fn words_follow_seeks_and_gaps() {
    let mut state = Recognition::default();
    state.words = vec![(100, 200, "один".into()), (250, 500, "два".into()), (2000, 2200, "три".into())];
    assert_eq!(state.word_at(99), None);
    assert_eq!(state.word_at(2000), Some("три"));
    assert_eq!(state.word_at(250), Some("два"));
    assert_eq!(state.word_at(900), None);
    assert_eq!(group_lines(&state.words)[0].text, "один два");
}
