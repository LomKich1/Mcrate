//! Полный сброс: стирание всех локальных данных приложения.
//!
//! Удаляются только файлы самого Mcrate: списки (лайки, история, плейлисты, подписки, очередь, жанры, профиль,
//! список своей коллекции), аватарка, баннер профиля, фон, сохранённый `client_id` SoundCloud, кэш обложек и постоянные загрузки.
//! Музыкальные файлы пользователя не трогаются: в `library.txt` лежат только пути к ним. Аккаунты на сервисах
//! остаются как были: сюда не попадает ни один сетевой вызов. Токен лежит в хранилище паролей системы и стирается
//! отдельно (`TokenStore::delete`), потому что файлом он не является.

use std::path::{Path, PathBuf};

use crate::paths;

/// Файлы приложения, которые стираются целиком. Пусто, если папку приложения определить не удалось.
fn state_files() -> Vec<PathBuf> {
    [
        paths::library_file(),
        paths::history_file(),
        paths::queue_file(),
        paths::likes_file(),
        paths::genres_file(),
        paths::tags_file(),
        paths::subscriptions_file(),
        paths::playlists_file(),
        paths::profile_file(),
        paths::avatar_file(),
        paths::profile_banner_file(),
        paths::background_file(),
        paths::soundcloud_client_id_file(),
        paths::downloads_index_file(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Папки, из которых стирается всё содержимое, а сама папка остаётся: движок и загрузчик обложек держат её путь.
fn state_dirs() -> Vec<PathBuf> {
    [paths::covers_dir(), paths::downloads_dir()].into_iter().flatten().collect()
}

/// Стирает все локальные данные приложения. Возвращает описания ошибок (пусто: всё удалено).
/// Чего уже нет на диске, того не считаем ошибкой.
pub fn wipe_local_data() -> Vec<String> {
    wipe(&state_files(), &state_dirs())
}

/// Удаляет `files` и содержимое `dirs`; продолжает после сбоя, чтобы один занятый файл не оставил всё остальное.
fn wipe(files: &[PathBuf], dirs: &[PathBuf]) -> Vec<String> {
    let mut errors = Vec::new();
    for file in files {
        remove_file(file, &mut errors);
        // Временный файл атомарной записи мог остаться после сбоя прошлого запуска.
        remove_file(&file.with_extension("tmp"), &mut errors);
    }
    for dir in dirs {
        clear_dir(dir, &mut errors);
    }
    errors
}

fn remove_file(path: &Path, errors: &mut Vec<String>) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => errors.push(format!("{}: {error}", path.display())),
    }
}

fn clear_dir(dir: &Path, errors: &mut Vec<String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            errors.push(format!("{}: {error}", dir.display()));
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let result = if entry.file_type().is_ok_and(|kind| kind.is_dir()) { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        match result {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => errors.push(format!("{}: {error}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Свежая пустая папка под тест.
    fn fresh_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mcrate-reset-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn wipe_removes_files_and_dir_contents_but_keeps_the_dirs() {
        let root = fresh_dir("contents");
        let file = root.join("likes.txt");
        let leftover = root.join("likes.tmp");
        let covers = root.join("covers");
        std::fs::write(&file, "x").unwrap();
        std::fs::write(&leftover, "x").unwrap();
        std::fs::create_dir_all(covers.join("nested")).unwrap();
        std::fs::write(covers.join("a.png"), "x").unwrap();
        std::fs::write(covers.join("nested").join("b.png"), "x").unwrap();

        let errors = wipe(std::slice::from_ref(&file), std::slice::from_ref(&covers));

        assert!(errors.is_empty(), "{errors:?}");
        assert!(!file.exists() && !leftover.exists());
        assert!(covers.is_dir(), "папку оставляем: её путь держат загрузчики");
        assert_eq!(std::fs::read_dir(&covers).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_files_and_dirs_are_not_errors() {
        let root = fresh_dir("missing");
        let errors = wipe(&[root.join("no.txt")], &[root.join("no-dir")]);
        assert!(errors.is_empty(), "{errors:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn wipe_leaves_unrelated_files_alone() {
        let root = fresh_dir("unrelated");
        let mine = root.join("history.txt");
        let other = root.join("music.mp3");
        std::fs::write(&mine, "x").unwrap();
        std::fs::write(&other, "x").unwrap();

        wipe(std::slice::from_ref(&mine), &[]);

        assert!(!mine.exists());
        assert!(other.exists(), "чужие файлы не входят в список и не удаляются");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn state_lists_cover_every_stored_file() {
        // Если AppData недоступен, списки пусты и сброс ничего не делает; иначе в них все файлы приложения.
        if paths::app_dir().is_some() {
            let files = state_files();
            assert_eq!(files.len(), 14);
            assert!(files.contains(&paths::profile_banner_file().unwrap()));
            assert_eq!(state_dirs().len(), 2);
        }
    }
}
