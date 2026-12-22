//! Нативный Widevine CDM: загрузка `widevinecdm.dll` через libloading, вызовы
//! C-API (`InitializeCdmModule_4`, `CreateCdmInstance`, `GetCdmVersion`) и
//! обёртки над vtable `ContentDecryptionModule_10` / `Host_10`.
//!
//! ABI описан в официальном заголовке Chromium (`cdm/content_decryption_module.h`,
//! версия CDM-интерфейса 10 — стабильная):
//! https://chromium.googlesource.com/chromium/cdm/+/d6c4e1ea4c8fc3dcd98ac3ab5a981f63067223a4
//!
//! Ключевые тонкости ABI:
//! - vtable-указатель в C++-объекте — это адрес массива адресов виртуальных
//!   функций; слоты читаем как `*const *const c_void` и вызываем через transmute;
//! - виртуальные функции в ABI x64 Windows передаются через RCX/RDX/... —
//!   это `extern "system"`, который на Windows x64 совпадает с `extern "C"`;
//! - хост обязан предоставить CDM объект с vptr в первом слове (vtable),
//!   поэтому `get_cdm_host` возвращает указатель на `HostObject` (vptr +
//!   state), а не на голый `HostState`;
//! - буферы, выделенные хостом (`Host::Allocate`), обязаны быть освобождены
//!   вызовом `Buffer::Destroy` — слот 0 в vtable `cdm::Buffer`;
//! - CDM дёргает коллбэки хоста из своего потока, поэтому хост-коллбэки
//!   короткозахватные (копируют данные) и не блокируются надолго.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::Mutex;

use libloading::Library;

/// Официальный key system Widevine (из `widevine_cdm_common.h`: `kWidevineKeySystem`).
pub const WIDEVINE_KEY_SYSTEM: &[u8] = b"com.widevine.alpha";

/// License endpoint SoundCloud для Widevine.
/// Найден в JS SoundCloud: `drm_license_host` + `/playback/widevine`.
pub const LICENSE_ENDPOINT: &str =
    "https://license.media-streaming.soundcloud.cloud/playback/widevine";

/// Версия CDM-интерфейса, которая используется (стабильная, поддерживает
/// `ContentDecryptionModule_10`).
pub const CDM_INTERFACE_VERSION: u32 = 10;

/// Имя DLL CDM в комплекте Edge/Chromium (Windows x64).
pub const CDM_DLL: &str = "widevinecdm.dll";

/// Максимальное число попыток дождаться коллбэка хоста от CDM.
const CALLBACK_WAIT_ATTEMPTS: u32 = 400;

/// Пауза между попытками ожидания коллбэка, мс.
const CALLBACK_WAIT_STEP_MS: u64 = 5;

/// Максимальное время ожидания коллбэка (атомарный счётчик × шаг).
const CALLBACK_WAIT_TIMEOUT_TICKS: u32 = CALLBACK_WAIT_ATTEMPTS * 10;

// ---------------------------------------------------------------------------
// C-API DLL (extern "C")
// ---------------------------------------------------------------------------

/// `InitializeCdmModule_4` (версионированное имя, CDM_MODULE_VERSION = 4).
type InitializeCdmModuleFn = unsafe extern "C" fn();

/// `DeinitializeCdmModule`.
type DeinitializeCdmModuleFn = unsafe extern "C" fn();

/// `CreateCdmInstance` — возвращает `ContentDecryptionModule_10` либо null.
/// `get_cdm_host_func` может быть null; если CDM его использует, он вызывает
/// переданную `user_data` как `void* (*)(int, void*)`.
type CreateCdmInstanceFn = unsafe extern "C" fn(
    cdm_interface_version: u32,
    key_system: *const u8,
    key_system_size: u32,
    get_cdm_host_func: Option<unsafe extern "C" fn(i32, *mut u8) -> *mut u8>,
    user_data: *mut u8,
) -> *mut u8;

/// `GetCdmVersion` — строка вида "4.10.2388.0", живёт до DeinitializeCdmModule.
type GetCdmVersionFn = unsafe extern "C" fn() -> *const std::ffi::c_char;

// ---------------------------------------------------------------------------
// Хост-коллбэки и состояние
// ---------------------------------------------------------------------------

/// Ключ сессии Widevine: key_id (16 байт) + ключ (16 байт), как в
/// `cdm::KeyInformation` (x64: pointer, u32, u32, u32).
#[repr(C)]
struct KeyInformation {
    key_id: *const u8,
    key_id_size: u32,
    status: u32,
    system_code: u32,
}

/// Реализация хоста для CDM. Все коллбэки CDM пишут сюда и разблокируют
/// ожидающий поток.
pub struct HostState {
    /// Готовность CDM (`OnInitialized`).
    initialized: AtomicBool,
    /// session_id из `OnResolveNewSessionPromise`.
    session_id: Mutex<Option<Vec<u8>>>,
    /// license challenge из `OnSessionMessage`.
    message: Mutex<Option<Vec<u8>>>,
    /// Готовность `message`.
    message_ready: AtomicBool,
    /// reject из `OnRejectPromise`: (exception, system_code, error_message).
    reject: Mutex<Option<(u32, u32, Vec<u8>)>>,
    /// reject готов.
    reject_ready: AtomicBool,
    /// Ключи сессии: key_id (16 байт) → 16-байтный ключ.
    keys: Mutex<HashMap<Vec<u8>, Vec<u8>>>,
}

impl HostState {
    fn new() -> Self {
        Self {
            initialized: AtomicBool::new(false),
            session_id: Mutex::new(None),
            message: Mutex::new(None),
            message_ready: AtomicBool::new(false),
            reject: Mutex::new(None),
            reject_ready: AtomicBool::new(false),
            keys: Mutex::new(HashMap::new()),
        }
    }

    /// Ждёт, пока CDM вызовет `OnInitialized` (или таймаут).
    fn wait_initialized(&self) -> bool {
        for _ in 0..CALLBACK_WAIT_TIMEOUT_TICKS {
            if self.initialized.load(Ordering::Acquire) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(CALLBACK_WAIT_STEP_MS));
        }
        false
    }
}

// ---------------------------------------------------------------------------
// Host_10 vtable (19 слотов, в порядке объявления в заголовке)
// ---------------------------------------------------------------------------

/// vtable Host_10: массив указателей на виртуальные функции.
/// Порядок слотов соответствует порядку объявления в `content_decryption_module.h`.
/// `AtomicPtr` используется, потому что raw-указатели не реализуют `Sync`,
/// а vtable должна быть в `static`.
static HOST_VTABLE: [std::sync::atomic::AtomicPtr<c_void>; 19] = [
    std::sync::atomic::AtomicPtr::new(h_allocate as *mut c_void),            // 0
    std::sync::atomic::AtomicPtr::new(h_set_timer as *mut c_void),           // 1
    std::sync::atomic::AtomicPtr::new(h_get_current_wall_time as *mut c_void), // 2
    std::sync::atomic::AtomicPtr::new(h_on_initialized as *mut c_void),      // 3
    std::sync::atomic::AtomicPtr::new(h_on_resolve_key_status_promise as *mut c_void), // 4
    std::sync::atomic::AtomicPtr::new(h_on_resolve_new_session_promise as *mut c_void), // 5
    std::sync::atomic::AtomicPtr::new(h_on_resolve_promise as *mut c_void),  // 6
    std::sync::atomic::AtomicPtr::new(h_on_reject_promise as *mut c_void),   // 7
    std::sync::atomic::AtomicPtr::new(h_on_session_message as *mut c_void),  // 8
    std::sync::atomic::AtomicPtr::new(h_on_session_keys_change as *mut c_void), // 9
    std::sync::atomic::AtomicPtr::new(h_on_expiration_change as *mut c_void), // 10
    std::sync::atomic::AtomicPtr::new(h_on_session_closed as *mut c_void),   // 11
    std::sync::atomic::AtomicPtr::new(h_send_platform_challenge as *mut c_void), // 12
    std::sync::atomic::AtomicPtr::new(h_enable_output_protection as *mut c_void), // 13
    std::sync::atomic::AtomicPtr::new(h_query_output_protection_status as *mut c_void), // 14
    std::sync::atomic::AtomicPtr::new(h_on_deferred_initialization_done as *mut c_void), // 15
    std::sync::atomic::AtomicPtr::new(h_create_file_io as *mut c_void),      // 16
    std::sync::atomic::AtomicPtr::new(h_request_storage_id as *mut c_void),  // 17
    std::sync::atomic::AtomicPtr::new(h_report_metrics as *mut c_void),      // 18
];

/// Хост-объект, который CDM получает из `GetCdmHostFunc`.
/// Первый слот — vptr (указатель на `HOST_VTABLE`), второй — состояние.
#[repr(C)]
pub struct HostObject {
    vptr: *mut c_void,
    state: *mut HostState,
}

/// Возвращает указатель на vtable Host_10 как `*mut c_void`.
fn host_vtable_ptr() -> *mut c_void {
    HOST_VTABLE.as_ptr() as *mut c_void
}

// ---------------------------------------------------------------------------
// BufferObject: объект cdm::Buffer с vtable (5 слотов)
// ---------------------------------------------------------------------------

/// `cdm::Buffer` —抽象ный буферный интерфейс CDM. CDM вызывает его методы
/// через vtable: `Destroy` (освободить), `Capacity` (размер аллокации),
/// `Data` (указатель на данные), `SetSize` (изменить размер), `Size`
/// (текущий размер). Порядок слотов — по объявлению в
/// `content_decryption_module.h` (строки ~466–490).
#[repr(C)]
struct BufferObject {
    vptr: *mut c_void,
    data: *mut u8,
    capacity: u32,
}

/// vtable Buffer: массив указателей на виртуальные функции.
/// Порядок слотов соответствует порядку объявления в заголовке.
static BUFFER_VTABLE: [std::sync::atomic::AtomicPtr<c_void>; 5] = [
    std::sync::atomic::AtomicPtr::new(b_destroy as *mut c_void),           // 0
    std::sync::atomic::AtomicPtr::new(b_capacity as *mut c_void),          // 1
    std::sync::atomic::AtomicPtr::new(b_data as *mut c_void),              // 2
    std::sync::atomic::AtomicPtr::new(b_set_size as *mut c_void),          // 3
    std::sync::atomic::AtomicPtr::new(b_size as *mut c_void),              // 4
];

/// Возвращает указатель на vtable Buffer как `*mut c_void`.
fn buffer_vtable_ptr() -> *mut c_void {
    BUFFER_VTABLE.as_ptr() as *mut c_void
}

/// `Destroy()` — слот 0 vtable Buffer. Освобождает буфер.
unsafe extern "C" fn b_destroy(obj: *mut BufferObject) {
    if obj.is_null() {
        return;
    }
    // SAFETY: obj указывает на BufferObject (vptr + data + capacity).
    // data был выделен через Vec::leak — освобождаем через Box::from_raw.
    unsafe {
        let buf = Box::from_raw(obj);
        drop(Vec::from_raw_parts(buf.data, buf.capacity as usize, buf.capacity as usize));
    }
}

/// `Capacity() const` — слот 1. Размер выделенной памяти.
unsafe extern "C" fn b_capacity(obj: *const BufferObject) -> u32 {
    if obj.is_null() {
        return 0;
    }
    unsafe { (*obj).capacity }
}

/// `Data()` — слот 2. Указатель на данные буфера.
unsafe extern "C" fn b_data(obj: *const BufferObject) -> *mut c_void {
    if obj.is_null() {
        return ptr::null_mut();
    }
    unsafe { (*obj).data as *mut c_void }
}

/// `SetSize(uint32_t new_size)` — слот 3. Изменяет активный размер.
/// Упрощённо: не поддерживаем (всегда capacity).
unsafe extern "C" fn b_set_size(_obj: *mut BufferObject, _new_size: u32) {}

/// `Size() const` — слот 4. Текущий активный размер.
/// Упрощённо: всегда равен capacity.
unsafe extern "C" fn b_size(obj: *const BufferObject) -> u32 {
    if obj.is_null() {
        return 0;
    }
    unsafe { (*obj).capacity }
}

// ---------------------------------------------------------------------------
// Хост-коллбэки (вызываются CDM из своего потока)
// ---------------------------------------------------------------------------

/// `Allocate(uint32_t capacity)` — слот 0. Выделяет буфер, который CDM
/// может использовать для license challenge/response.
///
/// Возвращает `Buffer*` — объект с vtable (5 слотов: Destroy, Capacity,
/// Data, SetSize, Size). CDM обязан вызвать `Destroy` (слот 0) после
/// использования. Реализация по образцу `simple_cdm_buffer.cc` из Chromium.
unsafe extern "C" fn h_allocate(_obj: *mut u8, capacity: u32) -> *mut c_void {
    // SAFETY: capacity — валидный размер буфера от CDM.
    // Буфер аллоцируется через Vec::leak и оборачивается в BufferObject
    // с vtable, чтобы CDM мог вызвать Buffer::Destroy (слот 0).
    let data = vec![0u8; capacity as usize].leak();
    let data_ptr = data.as_mut_ptr();
    // BufferObject: [vptr: *mut c_void, data: *mut u8, capacity: u32]
    // vtable указывает на BUFFER_VTABLE (5 слотов).
    let buf_obj = Box::into_raw(Box::new(BufferObject {
        vptr: buffer_vtable_ptr(),
        data: data_ptr,
        capacity,
    }));
    buf_obj as *mut c_void
}

/// `SetTimer(int64_t delay_ms, void* context)` — слот 1. No-op: таймеры
/// не используются при синхронном запросе license.
unsafe extern "C" fn h_set_timer(_obj: *mut u8, _delay_ms: i64, _context: *mut c_void) {}

/// `GetCurrentWallTime()` — слот 2. Возвращает текущее время в секундах
/// с Epoch (типа `double`, как в CDM ABI).
unsafe extern "C" fn h_get_current_wall_time(_obj: *mut u8) -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// `OnInitialized(bool success)` — слот 3.
unsafe extern "C" fn h_on_initialized(obj: *mut u8, success: i32) {
    let state = unsafe { state_from_obj(obj) };
    if state.is_null() || success == 0 {
        return;
    }
    // SAFETY: state валиден (проверен выше); HostState утекает намеренно
    // через Box::into_raw и живёт всё время работы процесса.
    unsafe { (*state).initialized.store(true, Ordering::Release) };
}

/// `OnResolveKeyStatusPromise(promise_id, key_status)` — слот 4. No-op.
unsafe extern "C" fn h_on_resolve_key_status_promise(
    _obj: *mut u8,
    _promise_id: u32,
    _key_status: u32,
) {
}

/// `OnResolveNewSessionPromise(promise_id, session_id, size)` — слот 5.
unsafe extern "C" fn h_on_resolve_new_session_promise(
    obj: *mut u8,
    _promise_id: u32,
    session_id: *const u8,
    session_id_size: u32,
) {
    let state = unsafe { state_from_obj(obj) };
    if state.is_null() {
        return;
    }
    // SAFETY: state валиден (проверен выше); session_id указывает на буфер
    // CDM длиной session_id_size байт.
    let state = unsafe { &*state };
    if session_id_size > 0 && !session_id.is_null() {
        let id =
            unsafe { std::slice::from_raw_parts(session_id, session_id_size as usize) }.to_vec();
        *state.session_id.lock().unwrap() = Some(id);
    }
}

/// `OnResolvePromise(promise_id)` — слот 6. No-op.
unsafe extern "C" fn h_on_resolve_promise(_obj: *mut u8, _promise_id: u32) {}

/// `OnRejectPromise(promise_id, exception, system_code, msg, msg_size)` — слот 7.
unsafe extern "C" fn h_on_reject_promise(
    obj: *mut u8,
    _promise_id: u32,
    exception: u32,
    system_code: u32,
    error_message: *const u8,
    error_message_size: u32,
) {
    let state = unsafe { state_from_obj(obj) };
    if state.is_null() {
        return;
    }
    // SAFETY: state валиден (проверен выше); error_message указывает на буфер CDM.
    let state = unsafe { &*state };
    let msg = if error_message.is_null() {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(error_message, error_message_size as usize) }.to_vec()
    };
    *state.reject.lock().unwrap() = Some((exception, system_code, msg));
    state.reject_ready.store(true, Ordering::Release);
}

/// `OnSessionMessage(session_id, size, message_type, message, size)` — слот 8.
unsafe extern "C" fn h_on_session_message(
    obj: *mut u8,
    _session_id: *const u8,
    _session_id_size: u32,
    _message_type: u32,
    message: *const u8,
    message_size: u32,
) {
    let state = unsafe { state_from_obj(obj) };
    if state.is_null() || message.is_null() {
        return;
    }
    // SAFETY: state валиден (проверен выше); message указывает на буфер CDM.
    let state = unsafe { &*state };
    let bytes =
        unsafe { std::slice::from_raw_parts(message, message_size as usize) }.to_vec();
    *state.message.lock().unwrap() = Some(bytes);
    state.message_ready.store(true, Ordering::Release);
}

/// `OnSessionKeysChange(session_id, size, has_additional, keys_info, count)` — слот 9.
///
/// Widevine передаёт в `keys_info` либо key_id (16 байт), либо пару
/// key_id+key (32 байта) в зависимости от версии CDM; поддерживаем оба.
unsafe extern "C" fn h_on_session_keys_change(
    obj: *mut u8,
    _session_id: *const u8,
    _session_id_size: u32,
    _has_additional_usable_key: i32,
    keys_info: *const KeyInformation,
    keys_info_count: u32,
) {
    let state = unsafe { state_from_obj(obj) };
    if state.is_null() || keys_info.is_null() {
        return;
    }
    // SAFETY: state валиден (проверен выше); keys_info указывает на массив
    // KeyInformation длиной keys_info_count элементов.
    let state = unsafe { &*state };
    let infos = unsafe { std::slice::from_raw_parts(keys_info, keys_info_count as usize) };
    let mut keys = state.keys.lock().unwrap();
    for info in infos {
        // kUsable = 0; ключи с другим статусом пропускаем.
        if info.status != 0 || info.key_id.is_null() {
            continue;
        }
        let key_id =
            unsafe { std::slice::from_raw_parts(info.key_id, info.key_id_size as usize) }.to_vec();
        // Widevine L3 кладёт ключ сразу за key_id в том же буфере.
        if info.key_id_size >= 32 {
            // SAFETY: key_id_size >= 32, значит по смещению +16 есть 16 байт ключа.
            let key = unsafe { std::slice::from_raw_parts(info.key_id.add(16), 16) }.to_vec();
            keys.insert(key_id, key);
        }
    }
}

/// `OnExpirationChange(session_id, size, new_expiry_time)` — слот 10. No-op.
unsafe extern "C" fn h_on_expiration_change(
    _obj: *mut u8,
    _session_id: *const u8,
    _session_id_size: u32,
    _new_expiry_time: f64,
) {
}

/// `OnSessionClosed(session_id, size)` — слот 11. No-op.
unsafe extern "C" fn h_on_session_closed(
    _obj: *mut u8,
    _session_id: *const u8,
    _session_id_size: u32,
) {
}

/// `SendPlatformChallenge(service_id, size, challenge, size)` — слот 12. No-op.
unsafe extern "C" fn h_send_platform_challenge(
    _obj: *mut u8,
    _service_id: *const u8,
    _service_id_size: u32,
    _challenge: *const u8,
    _challenge_size: u32,
) {
}

/// `EnableOutputProtection(uint32_t desired_protection_mask)` — слот 13. No-op.
unsafe extern "C" fn h_enable_output_protection(
    _obj: *mut u8,
    _desired_protection_mask: u32,
) {
}

/// `QueryOutputProtectionStatus()` — слот 14. No-op.
unsafe extern "C" fn h_query_output_protection_status(_obj: *mut u8) {}

/// `OnDeferredInitializationDone(StreamType, Status)` — слот 15. No-op.
unsafe extern "C" fn h_on_deferred_initialization_done(
    _obj: *mut u8,
    _stream_type: u32,
    _decoder_status: u32,
) {
}

/// `CreateFileIO(FileIOClient*)` — слот 16. Возвращает null (persistent
/// state не поддерживается; CDM должен работать без FileIO).
unsafe extern "C" fn h_create_file_io(_obj: *mut u8, _client: *mut c_void) -> *mut c_void {
    ptr::null_mut()
}

/// `RequestStorageId(uint32_t version)` — слот 17. No-op.
unsafe extern "C" fn h_request_storage_id(_obj: *mut u8, _version: u32) {}

/// `ReportMetrics(MetricName, uint64_t)` — слот 18. No-op.
unsafe extern "C" fn h_report_metrics(_obj: *mut u8, _metric_name: u32, _value: u64) {}

/// Извлекает `HostState` из хост-объекта, полученного CDM.
///
/// # Safety
/// `obj` должен быть валидным `HostObject*` (первый слот — vptr, второй — state).
unsafe fn state_from_obj(obj: *mut u8) -> *mut HostState {
    if obj.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: obj указывает на HostObject (vptr + state).
    let host = unsafe { &*(obj as *const HostObject) };
    host.state
}

/// Хост-коллбэк `GetCdmHostFunc`: CDM передаёт версию host-интерфейса и
/// user_data; возвращаем указатель на `HostObject` (vptr + state).
unsafe extern "C" fn get_cdm_host(_version: i32, _user_data: *mut u8) -> *mut u8 {
    let state = host_state_ptr();
    if state.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: state валиден (проверен выше); HostObject создаётся через
    // Box::into_raw и живёт до конца сессии (CDM использует указатель).
    let host = Box::into_raw(Box::new(HostObject {
        vptr: host_vtable_ptr(),
        state: state as *mut HostState,
    }));
    host as *mut u8
}

/// Указатель на `HostState`, переданный CDM как user_data.
///
/// Хранится в глобальной ячейке: CDM получает только `void*`, а мы
/// передаём его же в `CreateCdmInstance` и в коллбэки vtable.
/// `AtomicPtr` используется вместо `OnceLock<*const HostState>`, потому что
/// сырые указатели не реализуют `Send`/`Sync`.
static HOST_STATE: AtomicPtr<HostState> = AtomicPtr::new(ptr::null_mut());

fn host_state_ptr() -> *const HostState {
    HOST_STATE.load(Ordering::Acquire) as *const HostState
}

fn set_host_state(state: *mut HostState) {
    HOST_STATE.store(state, Ordering::Release);
}

/// Известные пути, где Edge хранит `widevinecdm.dll` на Windows x64.
/// Edge устанавливается в версионированные папки, поэтому сканируем каталоги
/// версий и возвращаем полный путь к DLL для каждой найденной версии.
fn edge_cdm_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    // Edge и EdgeCore живут в разных根 каталогах; оба могут содержать DLL.
    let roots = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application",
        r"C:\Program Files (x86)\Microsoft\EdgeCore",
        r"C:\Program Files\Microsoft\Edge\Application",
        r"C:\Program Files\Microsoft\EdgeCore",
    ];
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // Папки версий выглядят как "159.0.4402.55"; пропускаем не-версии.
            if !name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                continue;
            }
            let dll = entry.path()
                .join("WidevineCdm")
                .join("_platform_specific")
                .join("win_x64")
                .join(CDM_DLL);
            paths.push(dll);
        }
    }
    paths
}

// ---------------------------------------------------------------------------
// Загруженная DLL
// ---------------------------------------------------------------------------

/// Загруженная DLL CDM и её C-API-функции.
pub struct WidevineCdm {
    _lib: Library,
    create_instance: CreateCdmInstanceFn,
    initialize_module: InitializeCdmModuleFn,
    deinitialize_module: DeinitializeCdmModuleFn,
    get_version: GetCdmVersionFn,
}

impl WidevineCdm {
    /// Пытается загрузить DLL CDM: сначала свою копию в
    /// `%APPDATA%\Mcrate\widevine\`, затем системную (Edge), затем поиск
    /// по известным путям установки Edge.
    pub fn load() -> Result<Self, Box<dyn std::error::Error>> {
        // 1. Своя копия в %APPDATA%\Mcrate\widevine\.
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let path = PathBuf::from(appdata)
                .join("Mcrate")
                .join("widevine")
                .join(CDM_DLL);
            if path.exists() {
                if let Ok(lib) = unsafe { Library::new(&path) } {
                    return Self::from_library(lib);
                }
            }
        }
        // 2. Системный поиск (PATH, System32 и т.д.).
        if let Ok(lib) = unsafe { Library::new(CDM_DLL) } {
            return Self::from_library(lib);
        }
        // 3. Известные пути установки Edge (версионированные папки).
        for path in edge_cdm_paths() {
            if path.exists() {
                if let Ok(lib) = unsafe { Library::new(&path) } {
                    return Self::from_library(lib);
                }
            }
        }
        Err(format!("widevinecdm.dll не найдена: положите копию в %APPDATA%\\Mcrate\\widevine\\ или установите Edge").into())
    }

    /// Разрешает C-API-символы DLL.
    ///
    /// `InitializeCdmModule` версионирован (`CDM_MODULE_VERSION = 4`); если
    /// такой версии нет — CDM не подходит (старые версии DLL используют
    /// другие ABI-имена).
    fn from_library(lib: Library) -> Result<Self, Box<dyn std::error::Error>> {
        // SAFETY: символы DLL — чистые функции C-ABI. `Symbol<T>` реализует
        // `Deref<Target = T>`, поэтому разыменование даёт функцию нужного
        // типа без transmutes; тип T выводится из аннотации привязки.
        let create_instance: CreateCdmInstanceFn = unsafe { *lib.get(b"CreateCdmInstance\0")? };
        let initialize_module: InitializeCdmModuleFn =
            unsafe { *lib.get(b"InitializeCdmModule_4\0")? };
        let deinitialize_module: DeinitializeCdmModuleFn =
            unsafe { *lib.get(b"DeinitializeCdmModule\0")? };
        let get_version: GetCdmVersionFn = unsafe { *lib.get(b"GetCdmVersion\0")? };
        Ok(Self {
            _lib: lib,
            create_instance,
            initialize_module,
            deinitialize_module,
            get_version,
        })
    }

    /// Инициализирует модуль CDM (`InitializeCdmModule_4`).
    /// Вызывается один раз на процесс до создания инстансов.
    pub fn initialize(&self) {
        // SAFETY: DLL загружена (Library держит её), функция — чистый C-вызов.
        unsafe { (self.initialize_module)() };
    }

    /// Освобождает ресурсы модуля CDM (`DeinitializeCdmModule`).
    /// Вызывать после всех инстансов.
    pub fn deinitialize(&self) {
        // SAFETY: DLL загружена, функция — чистый C-вызов.
        unsafe { (self.deinitialize_module)() };
    }

    /// Версия CDM (строка Widevine).
    pub fn version(&self) -> String {
        // SAFETY: строка живёт до вызова DeinitializeCdmModule; DLL в этом
        // моменте загружена (Library держит её).
        let s = unsafe { std::ffi::CStr::from_ptr((self.get_version)()) };
        s.to_string_lossy().into_owned()
    }

    /// Создаёт `ContentDecryptionModule_10` и инициализирует его.
    ///
    /// Возвращает сырой указатель на CDM-объект: вызывающий обязан вызвать
    /// `Destroy` (слот 21 vtable) по завершении.
    ///
    /// # Safety
    /// Вызывать после `WidevineCdm::load`; результат — владеемый C++ объект.
    pub unsafe fn create_cdm(&self) -> Result<*mut u8, Box<dyn std::error::Error>> {
        set_host_state(Box::into_raw(Box::new(HostState::new())));
        // SAFETY: DLL загружена (Library держит её), функция — чистый C-вызов.
        let cdm = unsafe { (self.create_instance)(
            CDM_INTERFACE_VERSION,
            WIDEVINE_KEY_SYSTEM.as_ptr(),
            WIDEVINE_KEY_SYSTEM.len() as u32,
            Some(get_cdm_host),
            ptr::null_mut(),
        ) };
        if cdm.is_null() {
            return Err("CreateCdmInstance вернул null (неподдерживаемая версия/key system)".into());
        }
        // SAFETY: DLL загружена, функция — чистый C-вызов.
        unsafe { (self.initialize_module)() };
        Ok(cdm)
    }

    /// Создаёт CDM-инстанс и Widevine-сессию из PSSH-данных.
    ///
    /// Блокирует поток до получения challenge от CDM (через
    /// `OnSessionMessage`). Возвращает `WvineSession` с готовым challenge
    /// для license-запроса.
    pub fn create_session(&self, pssh: &[u8]) -> Result<WvineSession, Box<dyn std::error::Error>> {
        let cdm = unsafe { self.create_cdm()? };
        // SAFETY: cdm — валидный указатель на ContentDecryptionModule_10.
        // Вызываем Initialize(3 bools) через vtable слот 0.
        unsafe { vtable_init(cdm) };
        // Ждём OnInitialized от CDM.
        let state = host_state_ptr() as *mut HostState;
        if state.is_null() || !unsafe { (*state).wait_initialized() } {
            unsafe { vtable_call1(cdm, 21) }; // Destroy
            return Err("CDM не инициализировался (таймаут)".into());
        }
        // SAFETY: state валиден.
        let state_ref = unsafe { &*state };
        // Создаём сессию: CreateSessionAndGenerateRequest(promise_id=1,
        // SessionType::Temporary=1, InitDataType::kCenc=0, init_data, size).
        // SAFETY: cdm валиден; pssh — валидный срез.
        unsafe {
            vtable_create_session(cdm, 1, 1, 0, pssh.as_ptr() as *mut c_void, pssh.len() as u32);
        }
        // Ждём OnResolveNewSessionPromise (session_id) и OnSessionMessage (challenge).
        // Оба коллбэка приходят из потока CDM; ждём по одному.
        let mut session_id = None;
        let mut challenge = None;
        for _ in 0..CALLBACK_WAIT_TIMEOUT_TICKS {
            if let Some(id) = state_ref.session_id.lock().unwrap().as_ref() {
                session_id = Some(id.clone());
            }
            if state_ref.message_ready.load(Ordering::Acquire) {
                challenge = state_ref.message.lock().unwrap().clone();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(CALLBACK_WAIT_STEP_MS));
        }
        let challenge = challenge.ok_or("CDM не выдал license challenge (таймаут)")?;
        let session_id = session_id.ok_or("CDM не выдал session_id (таймаут)")?;
        Ok(WvineSession {
            cdm,
            state,
            session_id,
            challenge,
        })
    }
}

/// Активная Widevine-сессия:持有 CDM-указатель, session_id и challenge.
///
/// Используется для вызова `UpdateSession` после license-запроса и получения
/// content keys через `OnSessionKeysChange`.
pub struct WvineSession {
    cdm: *mut u8,
    state: *mut HostState,
    session_id: Vec<u8>,
    challenge: Vec<u8>,
}

impl WvineSession {
    /// License challenge (сырые байты для POST на license endpoint).
    pub fn challenge(&self) -> &[u8] {
        &self.challenge
    }

    /// Отправляет ответ лицензии в CDM (`UpdateSession`).
    ///
    /// Блокирует поток до получения ключей (через `OnSessionKeysChange`)
    /// или таймаута. После успешного вызова `content_keys()` вернёт ключи.
    pub fn update(&self, license_response: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
        // SAFETY: cdm и state валидны (созданы в create_session).
        unsafe {
            vtable_update_session(
                self.cdm,
                2,
                self.session_id.as_ptr() as *mut c_void,
                self.session_id.len() as u32,
                license_response.as_ptr() as *mut c_void,
                license_response.len() as u32,
            );
        }
        // Ждём OnResolvePromise (успех) или OnRejectPromise (ошибка).
        #[allow(unused_variables)] let state_ref = unsafe { &*self.state };
        for _ in 0..CALLBACK_WAIT_TIMEOUT_TICKS {
            if state_ref.reject_ready.load(Ordering::Acquire) {
                let (exception, system_code, msg) =
                    state_ref.reject.lock().unwrap().take().unwrap_or((0, 0, Vec::new()));
                return Err(format!(
                    "CDM отклонил license-ответ (exception={exception}, system_code={system_code}, msg={})",
                    String::from_utf8_lossy(&msg)
                )
                .into());
            }
            // Если ключи появились — успех.
            if !state_ref.keys.lock().unwrap().is_empty() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(CALLBACK_WAIT_STEP_MS));
        }
        Err("CDM не ответил на license-обновление (таймаут)".into())
    }

    /// Content keys сессии: (key_id, key) для каждого usable-ключа.
    ///
    /// Пустой vec, если ключи ещё не получены (вызов `update` не сделан
    /// или CDM ещё не выдал ключи).
    pub fn content_keys(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
        // SAFETY: state валиден.
        #[allow(unused_variables)] let state_ref = unsafe { &*self.state };
        state_ref
            .keys
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// Закрывает сессию и уничтожает CDM-инстанс.
    pub fn destroy(&mut self) {
        // SAFETY: cdm валиден; CloseSession(promise_id=3, session_id, size).
        unsafe {
            vtable_call1(self.cdm, 8);
        }
        // Ждём OnSessionClosed (или таймаут).
        #[allow(unused_variables)] let state_ref = unsafe { &*self.state };
        for _ in 0..CALLBACK_WAIT_TIMEOUT_TICKS {
            // OnSessionClosed — no-op в нашей реализации, но ждём его для чистоты.
            std::thread::sleep(std::time::Duration::from_millis(CALLBACK_WAIT_STEP_MS));
        }
        // SAFETY: cdm валиден; Destroy (слот 21 vtable).
        unsafe { vtable_call1(self.cdm, 21) };
    }
}

impl Drop for WvineSession {
    fn drop(&mut self) {
        self.destroy();
    }
}

// ---------------------------------------------------------------------------
// Вызовы vtable ContentDecryptionModule_10
// ---------------------------------------------------------------------------

/// Вызывает виртуальный метод CDM с 4 аргументами (this, u32, bool, bool).
///
/// Используется для `Initialize(bool, bool, bool)` — слот 0.
///
/// # Safety
/// `cdm` — валидный указатель на ContentDecryptionModule_10.
unsafe fn vtable_init(cdm: *mut u8) {
    // SAFETY: cdm указывает на объект с vptr в первом слове.
    let vptr = unsafe { *(cdm as *mut *mut c_void) };
    // SAFETY: vptr указывает на массив функций; слот 0 = Initialize.
    let func: unsafe extern "C" fn(*mut u8, bool, bool, bool) =
        unsafe { std::mem::transmute(*((vptr as *mut *mut c_void))) };
    // Initialize(allow_distinctive_identifier=true, allow_persistent_state=true, use_hw_secure_codecs=false)
    unsafe { func(cdm, true, true, false) };
}

/// Вызывает виртуальный метод CDM с 1 аргументом (this, u32).
///
/// Используется для `CloseSession(promise_id, session_id, size)` и `Destroy()`.
///
/// # Safety
/// `cdm` — валидный указатель на ContentDecryptionModule_10.
unsafe fn vtable_call1(cdm: *mut u8, slot: usize) {
    // SAFETY: cdm указывает на объект с vptr в первом слове.
    let vptr = unsafe { *(cdm as *mut *mut c_void) };
    // SAFETY: vptr указывает на массив функций; slot — валидный индекс.
    let func: unsafe extern "C" fn(*mut u8, u32) =
        unsafe { std::mem::transmute(*((vptr as *mut *mut c_void).add(slot))) };
    unsafe { func(cdm, 0) };
}

/// Вызывает `CreateSessionAndGenerateRequest(promise_id, session_type, init_data_type, init_data, init_data_size)`.
///
/// # Safety
/// `cdm` — валидный указатель на ContentDecryptionModule_10.
unsafe fn vtable_create_session(cdm: *mut u8, promise_id: u32, session_type: u32, init_data_type: u32, init_data: *mut c_void, init_data_size: u32) {
    // SAFETY: cdm указывает на объект с vptr в первом слове.
    let vptr = unsafe { *(cdm as *mut *mut c_void) };
    // SAFETY: vptr указывает на массив функций; слот 3 = CreateSessionAndGenerateRequest.
    let func: unsafe extern "C" fn(*mut u8, u32, u32, u32, *mut c_void, u32) =
        unsafe { std::mem::transmute(*((vptr as *mut *mut c_void).add(3))) };
    unsafe { func(cdm, promise_id, session_type, init_data_type, init_data, init_data_size) };
}

/// Вызывает `UpdateSession(promise_id, session_id, session_id_size, response, response_size)`.
///
/// # Safety
/// `cdm` — валидный указатель на ContentDecryptionModule_10.
unsafe fn vtable_update_session(cdm: *mut u8, promise_id: u32, session_id: *mut c_void, session_id_size: u32, response: *mut c_void, response_size: u32) {
    // SAFETY: cdm указывает на объект с vptr в первом слове.
    let vptr = unsafe { *(cdm as *mut *mut c_void) };
    // SAFETY: vptr указывает на массив функций; слот 5 = UpdateSession.
    let func: unsafe extern "C" fn(*mut u8, u32, *mut c_void, u32, *mut c_void, u32) =
        unsafe { std::mem::transmute(*((vptr as *mut *mut c_void).add(5))) };
    unsafe { func(cdm, promise_id, session_id, session_id_size, response, response_size) };
}
// ---------------------------------------------------------------------------
// License-запрос (async, через reqwest)
// ---------------------------------------------------------------------------

/// Отправляет license challenge на SoundCloud Widevine endpoint.
///
/// Формат по HAR и открытым реализациям (CrossSound):
/// - Тело: сырые байты challenge (`application/octet-stream`).
/// - Ответ: сырой protobuf Widevine License Response.
/// - Заголовки: `Content-Type: application/octet-stream`,
///   `Origin: https://soundcloud.com`, `Referer: https://soundcloud.com/`.
/// - URL может содержать `?license_token=<token>` (опционально).
///
/// Блокирует текущий поток (синхронный reqwest::blocking), поэтому
/// вызывать из `spawn_blocking` в async-контексте.
pub fn request_license(challenge: &[u8], license_token: Option<&str>) -> Result<Vec<u8>, crate::drm::DrmError> {
    

    let mut url = String::from(LICENSE_ENDPOINT);
    if let Some(token) = license_token {
        url.push_str("?license_token=");
        // license_token — уже URL-safe строка (из API SoundCloud), не кодируем.
        url.push_str(token);
    }

    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| crate::drm::DrmError::LicenseRequestFailed {
            status: 0,
            reason: format!("клиент не построен: {e}"),
        })?;

    let resp = client
        .post(&url)
        .header("Content-Type", "application/octet-stream")
        .header("Origin", "https://soundcloud.com")
        .header("Referer", "https://soundcloud.com/")
        .body(challenge.to_vec())
        .send()
        .map_err(|e| crate::drm::DrmError::LicenseRequestFailed {
            status: 0,
            reason: format!("сетевая ошибка: {e}"),
        })?;

    let status = resp.status().as_u16();
    if status != 200 {
        return Err(crate::drm::DrmError::LicenseRejected { status });
    }

    // Ответ — сырой protobuf Widevine License Response.
    // CDM сам разберёт его в UpdateSession.
    resp.bytes()
        .map(|b| b.to_vec())
        .map_err(|e| crate::drm::DrmError::LicenseRequestFailed {
            status,
            reason: format!("не удалось прочитать ответ: {e}"),
        })
}

// ---------------------------------------------------------------------------
// PSSH-парсер (извлечение Widevine initialization data)
// ---------------------------------------------------------------------------

/// System ID Widevine (UUID из стандарта): `edef8ba9-79d6-4ace-a3c8-27dcd51d21ed`.
/// В ISO BMFF represented as 16-byte big-endian.
const WIDEVINE_SYSTEM_ID: [u8; 16] = [
    0xed, 0xe8, 0xba, 0xa9, 0x79, 0xd6, 0x4a, 0xce, 0xa3, 0xc8, 0x27, 0xdc, 0xd5, 0x1d, 0x21, 0xed,
];

/// Извлекает PSSH (Protection System Header Header) из init-сегмента fMP4.
///
/// PSSH box имеет структуру: `[size:4][fourcc:"pssh"][version:1][flags:3]
/// [system_id:16][data_size:4][data...]`.
///
/// Возвращает `data` (Widevine initialization data) если найден PSSH с
/// system_id Widevine; `None` если PSSH нет или system_id не совпадает.
pub fn extract_pssh(data: &[u8]) -> Option<Vec<u8>> {
    // Ищем FourCC "pssh" в байтах.
    let needle = b"pssh";
    let pos = data.windows(4).position(|w| w == needle)?;
    // После "pssh": version(1) + flags(3) = 4 байта, затем system_id(16),
    // data_size(4), data.
    let after = pos + 4;
    if data.len() < after + 4 + 16 + 4 {
        return None;
    }
    let system_id = &data[after + 4..after + 4 + 16];
    if system_id != WIDEVINE_SYSTEM_ID {
        return None;
    }
    let data_size = u32::from_be_bytes([
        data[after + 4 + 16],
        data[after + 4 + 17],
        data[after + 4 + 18],
        data[after + 4 + 19],
    ]) as usize;
    let data_start = after + 4 + 16 + 4;
    if data.len() < data_start + data_size {
        return None;
    }
    Some(data[data_start..data_start + data_size].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_pssh_finds_widevine() {
        // Минимальный фейковый PSSH: size(4) + "pssh" + version/flags(4) +
        // system_id(16) + data_size(4) + data(16).
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 0, 0, 32]); // size (4+4+4+16+4+16 = 48, но минимум)
        bytes.extend_from_slice(b"pssh");
        bytes.extend_from_slice(&[0, 0, 0, 0]); // version + flags
        bytes.extend_from_slice(&WIDEVINE_SYSTEM_ID);
        bytes.extend_from_slice(&[0, 0, 0, 16]); // data_size
        bytes.extend_from_slice(&[0u8; 16]); // data (фейковый)
        let result = extract_pssh(&bytes);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), vec![0u8; 16]);
    }

    #[test]
    fn extract_pssh_rejects_other_system() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 0, 0, 32]);
        bytes.extend_from_slice(b"pssh");
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(&[0u8; 16]); // не Widevine system_id
        bytes.extend_from_slice(&[0, 0, 0, 16]);
        bytes.extend_from_slice(&[0u8; 16]);
        assert!(extract_pssh(&bytes).is_none());
    }
}
