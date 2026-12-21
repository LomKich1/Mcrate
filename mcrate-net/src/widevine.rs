//! Поиск и загрузка Widevine CDM (`widevinecdm.dll`).
//! Прототип: системная копия из Edge WebView2/EdgeCore или своя в `%APPDATA%\Mcrate\widevine\`.
//! Для релиза нужна своя копия CDM: системная может отсутствовать или быть несовместимой.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use libloading::Library;
use crate::drm::DrmError;

/// License endpoint SoundCloud для Widevine.
/// Найден в JS SoundCloud: `drm_license_host` + `/playback/widevine`.
pub const LICENSE_ENDPOINT: &str = "https://license.media-streaming.soundcloud.cloud/playback/widevine";

/// Версия интерфейса CDM, которую поддерживает этот код (Chromium ContentDecryptionModule_10).
pub const CDM_INTERFACE_VERSION: u32 = 10;

/// Имя библиотеки.
const CDM_DLL: &str = "widevinecdm.dll";

/// Указатель на функцию `CreateCdmInstance`.
/// Сигнатура: `(interface_version, key_system, key_system_len, host_function, host_user_data) -> *mut c_void`.
type CreateCdmInstanceFn = unsafe extern "C" fn(
    u32,
    *const u8,
    u32,
    Option<unsafe extern "C" fn(*const u8, u32, *mut u8, *mut c_void) -> *mut c_void>,
    *mut c_void,
) -> *mut c_void;

/// Указатель на `InitializeCdmModule_4`.
type InitializeCdmModuleFn = unsafe extern "C" fn();

/// Указатель на `DeinitializeCdmModule`.
type DeinitializeCdmModuleFn = unsafe extern "C" fn();

/// Указатель на `GetCdmVersion`.
type GetCdmVersionFn = unsafe extern "C" fn() -> *const std::ffi::c_char;

/// Загруженный CDM: библиотека и таблица нужных функций.
pub struct WidevineCdm {
    /// Держим библиотеку живой, пока жив CDM.
    _lib: Library,
    pub create_instance: CreateCdmInstanceFn,
    pub initialize_module: InitializeCdmModuleFn,
    pub deinitialize_module: DeinitializeCdmModuleFn,
    pub get_version: GetCdmVersionFn,
}

impl WidevineCdm {
    /// Найти и загрузить CDM.
    /// Приоритет: своя копия в `%APPDATA%\Mcrate\widevine\`, затем системная из Edge.
    pub fn load() -> Result<Arc<Self>, DrmError> {
        let path = find_cdm_path().ok_or(DrmError::InvalidDeviceFile)?;
        Self::load_from(&path)
    }

    /// Загрузить CDM из конкретного файла.
    pub fn load_from(path: &Path) -> Result<Arc<Self>, DrmError> {
        // SAFETY: загрузка DLL — операция ОС; библиотека должна существовать и быть валидной.
        // Ошибки загрузки превращаем в DrmError, не паникуем.
        let lib = unsafe { Library::new(path) }.map_err(|_| DrmError::InvalidDeviceFile)?;

        // SAFETY: имена символов соответствуют экспортам Widevine CDM.
        // Достаём каждый символ и сразу превращаем в обычный fn-указатель (он Copy),
        // чтобы заимствование `lib` закончилось до перемещения в структуру.
        let create_instance: CreateCdmInstanceFn = unsafe {
            *lib.get(b"CreateCdmInstance\0").map_err(|_| DrmError::InvalidDeviceFile)?
        };
        let initialize_module: InitializeCdmModuleFn = unsafe {
            *lib.get(b"InitializeCdmModule_4\0").map_err(|_| DrmError::InvalidDeviceFile)?
        };
        let deinitialize_module: DeinitializeCdmModuleFn = unsafe {
            *lib.get(b"DeinitializeCdmModule\0").map_err(|_| DrmError::InvalidDeviceFile)?
        };
        let get_version: GetCdmVersionFn = unsafe {
            *lib.get(b"GetCdmVersion\0").map_err(|_| DrmError::InvalidDeviceFile)?
        };

        Ok(Arc::new(Self {
            _lib: lib,
            create_instance,
            initialize_module,
            deinitialize_module,
            get_version,
        }))
    }

    /// Инициализировать модуль CDM. Вызывать один раз перед созданием экземпляров.
    pub fn initialize(&self) {
        // SAFETY: вызов экспорта CDM; модуль ещё не инициализирован.
        unsafe { (self.initialize_module)() };
    }

    /// Деинициализировать модуль CDM при выгрузке.
    pub fn deinitialize(&self) {
        // SAFETY: вызов экспорта CDM; модуль инициализирован.
        unsafe { (self.deinitialize_module)() };
    }

    /// Версия CDM строкой (для лога).
    pub fn version(&self) -> String {
        // SAFETY: экспорт возвращает указатель на статическую строку версии.
        let ptr = unsafe { (self.get_version)() };
        if ptr.is_null() {
            return "unknown".to_string();
        }
        // SAFETY: указатель валиден, строка нуль-терминирована.
        unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }

    /// Создать экземпляр CDM и сессию.
    /// Возвращает указатель на сессию (для последующих вызовов CreateSession/Open/Provide/Close/Destroy).
    ///
    /// # Safety
    ///
    /// Вызывается из FFI-кода, который управляет временем жизни CDM.
    pub unsafe fn create_session(&self) -> Result<*mut c_void, DrmError> {
        // SAFETY: create_instance — валидный fn-указатель из DLL.
        // Параметры: interface_version, key_system ("WIDEVINE"), key_system_len, host_function (null), host_user_data (null).
        let key_system = b"WIDEVINE";
        
        let result = unsafe { (self.create_instance)(
            CDM_INTERFACE_VERSION,
            key_system.as_ptr(),
            key_system.len() as u32,
            None, // host_function (null для simplicity)
            std::ptr::null_mut(), // host_user_data (null)
        )};
        
        // CreateCdmInstance возвращает указатель на сессию или null при ошибке.
        if result.is_null() {
            return Err(DrmError::InvalidDeviceFile);
        }
        
        Ok(result)
    }

    /// Отправить license request в SoundCloud и получить content key.
    ///
    /// # Аргументы
    /// - `challenge` — license request от CDM (base64 или raw bytes)
    /// - `session_token` — licenseAuthToken из stream response
    ///
    /// # Возвращает
    /// Content key (16 байт) или ошибку.
    pub async fn request_license(&self, challenge: &[u8], session_token: &str) -> Result<Vec<u8>, DrmError> {
        // TODO: Реальный запрос к license endpoint.
        // Пока возвращаем ошибку — endpoint найден, но формат запроса/ответа требует Reverse Engineering.
        // Для полного цикла нужно:
        // 1. Отправить challenge (base64) с session_token в заголовке
        // 2. Получить content key (base64)
        // 3. Расшифровать первый сегмент
        
        eprintln!("license request: endpoint найден, но формат запроса требует RE");
        eprintln!("challenge size: {} bytes", challenge.len());
        eprintln!("session_token: {}...", &session_token.chars().take(50).collect::<String>());
        
        Err(DrmError::InvalidDeviceFile)
    }
}

/// Найти путь к `widevinecdm.dll`.
/// Сначала своя копия в AppData, затем системная из Edge.
fn find_cdm_path() -> Option<PathBuf> {
    // 1. Своя копия: %APPDATA%\Mcrate\widevine\widevinecdm.dll
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let own = PathBuf::from(appdata)
            .join("Mcrate")
            .join("widevine")
            .join(CDM_DLL);
        if own.is_file() {
            return Some(own);
        }
    }

    // 2. Системная из Edge WebView2 / EdgeCore.
    // Типичный путь: C:\Program Files (x86)\Microsoft\EdgeCore\<версия>\WidevineCdm\_platform_specific\win_x64\widevinecdm.dll
    // Версия меняется, поэтому ищем по маске.
    let roots = [
        r"C:\Program Files (x86)\Microsoft\EdgeCore",
        r"C:\Program Files\Microsoft\EdgeCore",
        r"C:\Program Files (x86)\Microsoft\Edge",
        r"C:\Program Files\Microsoft\Edge",
    ];
    for root in roots {
        if let Some(found) = find_in_edge_root(Path::new(root)) {
            return Some(found);
        }
    }

    None
}

/// Обход `<EdgeRoot>\<версия>\WidevineCdm\_platform_specific\win_x64\widevinecdm.dll`.
fn find_in_edge_root(root: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    // Сортируем по имени (версии) в обратном порядке: свежая первой.
    versions.sort();
    versions.reverse();

    for version_dir in versions {
        let candidate = version_dir
            .join("WidevineCdm")
            .join("_platform_specific")
            .join("win_x64")
            .join(CDM_DLL);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_cdm_path_does_not_panic() {
        // На машине без CDM вернёт None; на машине с CDM — путь.
        // Тест проверяет только отсутствие паники.
        let _ = find_cdm_path();
    }
}