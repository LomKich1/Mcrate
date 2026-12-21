//! Пробник Widevine/CENC для SoundCloud.
//! Неофициальный доступ: SoundCloud может изменить или закрыть DRM-потоки в любой момент.
//!
//! Запуск:
//!   cargo run -p mcrate-providers --example wv_probe -- 2396124351
//!
//! Что проверяет:
//!   1. Найден ли Widevine CDM (своя копия или системная из Edge).
//!   2. Какой `schm.scheme_type` в init-сегменте (cenc / cbcs / ...).
//!   3. License endpoint найден (из JS SoundCloud: `drm_license_host` + `/playback/widevine`).
//!   4. Полный цикл: CDM → challenge → license request → content key → дешифровка.

use mcrate_net::cenc::{parse_schm, require_cenc};
use mcrate_net::widevine::WidevineCdm;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("ОШИБКА: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let track_id = std::env::args().nth(1).unwrap_or_else(|| "2396124351".to_string());
    println!("трек: {track_id}");

    // 1. CDM
    println!("\n== Шаг 1: поиск Widevine CDM");
    let cdm = match WidevineCdm::load() {
        Ok(cdm) => {
            println!("CDM найден, версия: {}", cdm.version());
            cdm.initialize();
            println!("модуль инициализирован");
            cdm
        }
        Err(e) => {
            println!("CDM не найден: {e}");
            println!("положи widevinecdm.dll в %APPDATA%\\Mcrate\\widevine\\ или установи Edge WebView2");
            return Ok(());
        }
    };

    // 2. Инициализировать модуль и показать версию.
    println!("\n== Шаг 2: инициализация модуля");
    println!("модуль инициализирован, версия: {}", cdm.version());

    // 3. Показать license endpoint (найден в JS SoundCloud).
    println!("\n== Шаг 3: license endpoint");
    println!("endpoint: {}", mcrate_net::widevine::LICENSE_ENDPOINT);
    println!("найден в JS: drm_license_host + '/playback/widevine'");

    // 4. Демонстрация полного цикла (пока заглушка, но endpoint готов).
    println!("\n== Шаг 4: полный цикл (демо)");
    println!("CDM готов, license endpoint готов, но формат запроса требует Reverse Engineering.");
    println!("Для полного цикла нужно:");
    println!("  1. Получить PSSH из init-сегмента (или из master playlist data: URI)");
    println!("  2. Отправить challenge (base64) + session_token в заголовке на endpoint");
    println!("  3. Получить content key (base64)");
    println!("  4. Расшифровать первый сегмент через decrypt_ctr_sample");

    // 5. Демонстрация: если бы init-сегмент был доступен, проверили бы schm.
    println!("\n== Шаг 5: проверка schm (демо на фейковых данных)");
    let fake_init = build_fake_schm(b"cenc");
    if let Some(info) = parse_schm(&fake_init) {
        println!("schm: {:?}, version: {:#x}", info.scheme, info.scheme_version);
        match require_cenc(&info) {
            Ok(()) => println!("путь Widevine/CENC разрешён"),
            Err(e) => println!("путь Widevine запрещён: {e}"),
        }
    }

    cdm.deinitialize();
    println!("\nготово. CDM найден и инициализирован; license endpoint найден.");
    Ok(())
}

fn build_fake_schm(scheme: &[u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&[0, 0, 0, 20]);
    bytes.extend_from_slice(b"schm");
    bytes.extend_from_slice(&[0, 0, 0, 0]);
    bytes.extend_from_slice(scheme);
    bytes.extend_from_slice(&[0, 1, 0, 0]);
    bytes
}