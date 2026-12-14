//! Автоматическая установка yt-dlp в `%APPDATA%\Mcrate\tools`.
//!
//! Пользователю не нужно ничего скачивать руками: при первом треке YouTube Music берём последний релиз
//! с официальной страницы yt-dlp на GitHub и сверяем его SHA-256 с файлом `SHA2-256SUMS` того же релиза.
//! Сверка защищает от битой или оборванной загрузки, но не от взлома самого GitHub: оба файла приходят оттуда.
//!
//! YouTube регулярно меняет защиту, и старый yt-dlp перестаёт работать. Поэтому копия старше `UPDATE_AFTER`
//! обновляется в фоне, а текущий трек тем временем играет со старой копией.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use mcrate_core::{ProviderError, ProviderResult};
use mcrate_net::http::net_err;
use sha2::{Digest, Sha256};

/// Ссылки «последний релиз»: GitHub сам перенаправляет на файлы самой свежей версии.
const RELEASE_BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
/// Файл контрольных сумм релиза: строки вида `<sha256>  <имя файла>`.
const CHECKSUMS_NAME: &str = "SHA2-256SUMS";
/// Имя готовой сборки yt-dlp для этой системы (одиночный исполняемый файл, Python не нужен).
#[cfg(windows)]
pub(crate) const ASSET_NAME: &str = "yt-dlp.exe";
#[cfg(target_os = "macos")]
pub(crate) const ASSET_NAME: &str = "yt-dlp_macos";
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) const ASSET_NAME: &str = "yt-dlp_linux";
/// Через сколько копия считается устаревшей и обновляется в фоне.
const UPDATE_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Защита от неожиданно огромного ответа: сейчас сборка весит около 25 МБ.
const MAX_BINARY_BYTES: usize = 200 * 1024 * 1024;

/// Установщик. Дёшево клонируется: фоновое обновление держит свою копию.
#[derive(Clone)]
pub(crate) struct YtdlpInstaller {
    inner: Arc<Inner>,
}

struct Inner {
    client: reqwest::Client,
    /// Папка `tools`; `None`, если `APPDATA` нет: тогда установка невозможна.
    dir: Option<PathBuf>,
    /// Одна загрузка за раз: несколько треков подряд не должны качать yt-dlp параллельно.
    busy: tokio::sync::Mutex<()>,
    /// Фоновое обновление пробуем один раз за запуск, чтобы без сети не стучаться на GitHub перед каждым треком.
    update_tried: AtomicBool,
}

impl YtdlpInstaller {
    pub(crate) fn new(client: reqwest::Client, dir: Option<PathBuf>) -> Self {
        let inner = Inner { client, dir, busy: tokio::sync::Mutex::new(()), update_tried: AtomicBool::new(false) };
        Self { inner: Arc::new(inner) }
    }

    /// Путь к готовому yt-dlp. Нет копии: скачиваем сейчас (первый трек подождёт). Копия устарела:
    /// отдаём её и обновляем в фоне.
    pub(crate) async fn ensure(&self) -> ProviderResult<PathBuf> {
        let dir = self.inner.dir.clone().ok_or_else(|| ProviderError::LocalFile("не найдена папка данных приложения (APPDATA)".to_string()))?;
        let path = dir.join(ASSET_NAME);
        if path.is_file() {
            if is_stale(&path) && !self.inner.update_tried.swap(true, Ordering::Relaxed) {
                let installer = self.clone();
                // Ошибку фонового обновления не показываем: старая копия продолжает работать.
                tokio::spawn(async move { installer.install(&path).await });
            }
            return Ok(dir.join(ASSET_NAME));
        }
        self.install(&path).await?;
        Ok(path)
    }

    /// Скачивает, сверяет и кладёт файл на место. Под замком: второй вызов дождётся первого и увидит свежий файл.
    async fn install(&self, path: &Path) -> ProviderResult<()> {
        let _guard = self.inner.busy.lock().await;
        if path.is_file() && !is_stale(path) {
            return Ok(()); // пока ждали замка, файл уже скачал кто-то другой
        }
        let sums = self.get_text(&format!("{RELEASE_BASE}/{CHECKSUMS_NAME}")).await?;
        let expected = expected_checksum(&sums, ASSET_NAME)?;
        let bytes = self.get_binary(&format!("{RELEASE_BASE}/{ASSET_NAME}")).await?;
        verify_checksum(&bytes, &expected)?;
        let target = path.to_path_buf();
        tokio::task::spawn_blocking(move || write_executable(&target, &bytes))
            .await
            .map_err(|_| ProviderError::LocalFile("запись yt-dlp прервана".to_string()))?
    }

    async fn get_text(&self, url: &str) -> ProviderResult<String> {
        let resp = self.inner.client.get(url).send().await.map_err(net_err)?;
        check_status(resp.status())?;
        resp.text().await.map_err(net_err)
    }

    async fn get_binary(&self, url: &str) -> ProviderResult<Vec<u8>> {
        let resp = self.inner.client.get(url).send().await.map_err(net_err)?;
        check_status(resp.status())?;
        let bytes = resp.bytes().await.map_err(net_err)?;
        if bytes.len() > MAX_BINARY_BYTES {
            return Err(ProviderError::UnexpectedResponse("файл yt-dlp неожиданно большой".to_string()));
        }
        Ok(bytes.to_vec())
    }
}

/// Адрес в сообщение не кладём: после перенаправления GitHub в нём временная подпись.
fn check_status(status: reqwest::StatusCode) -> ProviderResult<()> {
    if status.is_success() {
        Ok(())
    } else {
        Err(ProviderError::Network(format!("не удалось скачать yt-dlp с GitHub (код {status})")))
    }
}

/// Копия старше `UPDATE_AFTER`. Если время изменения прочитать нельзя, считаем свежей: лишний раз не качаем.
fn is_stale(path: &Path) -> bool {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > UPDATE_AFTER)
}

/// Ищет в `SHA2-256SUMS` строку нашего файла. Имя сравниваем целиком: `yt-dlp.exe` не должен совпасть с `yt-dlp_x86.exe`.
fn expected_checksum(sums: &str, asset: &str) -> ProviderResult<String> {
    sums.lines()
        .filter_map(|line| line.split_once(char::is_whitespace))
        .find(|(_, name)| name.trim().trim_start_matches('*') == asset)
        .map(|(hash, _)| hash.trim().to_ascii_lowercase())
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| ProviderError::UnexpectedResponse("в релизе yt-dlp нет контрольной суммы для этой системы".to_string()))
}

fn verify_checksum(bytes: &[u8], expected: &str) -> ProviderResult<()> {
    let actual = hex::encode(Sha256::digest(bytes));
    if actual == expected {
        Ok(())
    } else {
        Err(ProviderError::UnexpectedResponse("скачанный yt-dlp не совпал с контрольной суммой; файл не установлен".to_string()))
    }
}

/// Пишет во временный файл и переименовывает поверх старого. Если старый сейчас запущен (Windows не даёт
/// заменить работающий exe), переименование не удастся: старая копия останется, обновимся при следующем запуске.
fn write_executable(path: &Path, bytes: &[u8]) -> ProviderResult<()> {
    let local = |_| ProviderError::LocalFile("не удалось сохранить yt-dlp в папку tools".to_string());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(local)?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, bytes).map_err(local)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt; // права «можно запускать» (на Windows не нужны)
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).map_err(local)?;
    }
    std::fs::rename(&part, path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        local(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMS: &str = "\
ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5  yt-dlp.exe
1111111111111111111111111111111111111111111111111111111111111111  yt-dlp_x86.exe
BABEAAD74DE6D6457EA026B3934FFF8DE57E0D65A353D93895957AF07C427046  yt-dlp_linux
";

    #[test]
    fn checksum_is_found_by_exact_name() {
        assert_eq!(expected_checksum(SUMS, "yt-dlp.exe").unwrap(), "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5");
        // Верхний регистр приводим к нижнему, как выдаёт hex::encode.
        assert!(expected_checksum(SUMS, "yt-dlp_linux").unwrap().starts_with("babeaad7"));
        assert!(expected_checksum(SUMS, "yt-dlp").is_err());
        assert!(expected_checksum("zzz  yt-dlp.exe", "yt-dlp.exe").is_err());
    }

    #[test]
    fn checksum_mismatch_is_rejected() {
        // SHA-256 пустой строки известен заранее.
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(verify_checksum(b"", empty).is_ok());
        assert!(verify_checksum(b"x", empty).is_err());
    }

    #[test]
    fn written_file_replaces_old_one() {
        let dir = std::env::temp_dir().join(format!("mcrate-ytdlp-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(ASSET_NAME);
        write_executable(&path, b"old").unwrap();
        write_executable(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert!(!path.with_extension("part").exists());
        assert!(!is_stale(&path));
    }

    #[test]
    fn without_app_dir_install_reports_local_error() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let installer = YtdlpInstaller::new(reqwest::Client::new(), None);
        assert!(matches!(rt.block_on(installer.ensure()), Err(ProviderError::LocalFile(_))));
    }
}
