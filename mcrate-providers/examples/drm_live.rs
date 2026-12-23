//! Живая проверка Widevine-цикла на реальном DRM-треке SoundCloud.
//! Показывает все реальные данные: поля API, PSSH из init-сегмента, challenge,
//! license-ответ и content keys. Нужен, чтобы проверить гипотезы ДО продакшн-кода.
//!
//! Запуск:  cargo run -p mcrate-providers --example drm_live -- 2396124351

use mcrate_net::widevine::{WidevineCdm, LICENSE_ENDPOINT};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("ОШИБКА: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let track_id = std::env::args().nth(1).unwrap_or_else(|| "2396124351".to_string());
    println!("== Живой DRM-цикл для трека {track_id}");

    // 1. client_id с главной страницы (как делает провайдер).
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36")
        .build()?;
    let html = client.get("https://soundcloud.com/").send().await?.text().await?;
    let client_id = extract_client_id(&html).await?;
    println!("client_id: {client_id}");

    // 2. Трек по id: смотрим поля DRM.
    let track_url = format!("https://api.soundcloud.com/tracks/{track_id}?client_id={client_id}");
    let track_text = client.get(&track_url).send().await?.text().await?;
    let track: serde_json::Value = serde_json::from_str(&track_text)?;
    println!("== Поля трека (ключи)");
    if let Some(obj) = track.as_object() {
        let keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
        println!("{keys:?}");
    }
    // Ищем license-подобные поля рекурсивно.
    find_license_fields(&track, "");

    // 3. Транскодинг ctr-encrypted-hls: второй запрос за настоящим URL.
    let transcodings = track["media"]["transcodings"].as_array().cloned().unwrap_or_default();
    println!("== Транскодинги: {}", transcodings.len());
    let ctr = transcodings.iter().find(|t| {
        t["protocol"].as_str() == Some("ctr-encrypted-hls")
    });
    let Some(ctr) = ctr else {
        println!("ctr-encrypted-hls не найден — трек без DRM?");
        return Ok(());
    };
    let transcoding_url = ctr["url"].as_str().unwrap_or("");
    println!("url транскодинга: {transcoding_url}");

    // 4. Второй запрос: получаем настоящий URL + licenseAuthToken.
    let stream_text = client
        .get(transcoding_url)
        .header("track_authorization", "")
        .send()
        .await?
        .text()
        .await?;
    let stream_json: serde_json::Value = serde_json::from_str(&stream_text)?;
    println!("== Поля stream-JSON");
    if let Some(obj) = stream_json.as_object() {
        let keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
        println!("{keys:?}");
    }
    let license_token = stream_json["licenseAuthToken"].as_str();
    println!("licenseAuthToken: {}", license_token.map(|t| format!("{}… ({} симв.)", &t[..t.len().min(40)], t.len())).unwrap_or_else(|| "НЕТ".into()));
    let stream_url = stream_json["url"].as_str().unwrap_or("");
    println!("url потока: {}", &stream_url[..stream_url.len().min(120)]);

    // 5. Скачиваем init-сегмент и извлекаем PSSH.
    // playlist.m3u8 → init.mp4 рядом (по HAR-у: playback.media-streaming.soundcloud.cloud/<token>/<preset>/<uuid>/init.mp4)
    let init_url = stream_url.replace("playlist.m3u8", "init.mp4");
    println!("== Скачиваю init-сегмент: {}", &init_url[..init_url.len().min(100)]);
    let init_bytes = client.get(&init_url).send().await?.bytes().await?.to_vec();
    println!("init-сегмент: {} байт", init_bytes.len());

    match mcrate_net::cenc::parse_schm(&init_bytes) {
        Some(info) => println!("schm: {:?}, version: {:#x}", info.scheme, info.scheme_version),
        None => println!("schm не найден!"),
    }
    match mcrate_net::widevine::extract_pssh(&init_bytes) {
        Some(pssh) => println!("PSSH извлечён: {} байт, начало: {:02x?}", &pssh.len(), &pssh[..pssh.len().min(8)]),
        None => println!("PSSH не найден!"),
    }

    // 6. CDM: создаём сессию, получаем challenge.
    let pssh = mcrate_net::widevine::extract_pssh(&init_bytes)
        .ok_or("PSSH не извлечён — дальше не пойдём")?;
    let cdm = WidevineCdm::load()?;
    println!("== CDM: версия {}", cdm.version());
    let mut session = cdm.create_session(&pssh)?;
    let challenge = session.challenge().to_vec();
    println!("challenge: {} байт", challenge.len());

    // 7. License-запрос: POST с raw-байтами challenge.
    println!("== License-запрос на {LICENSE_ENDPOINT}");
    let license_response = mcrate_net::widevine::request_license(&challenge, license_token)?;
    println!("license-ответ: {} байт", license_response.len());

    // 8. Отдаём ответ в CDM, ждём ключи.
    session.update(&license_response)?;
    let keys = session.content_keys();
    println!("== Ключи: {}", keys.len());
    for (kid, key) in &keys {
        println!("  kid={} key={}", hex_slice(kid), hex_slice(key));
    }

    // 9. Дешифруем первые 64 КБ init-сегмента как демо (не обязательно — init обычно не шифруется).
    println!("\n== Полный цикл пройден: challenge → license → keys");
    session.destroy();
    Ok(())
}

/// Ищет поля с "licen"/"drm"/"token" в имени рекурсивно.
fn find_license_fields(value: &serde_json::Value, path: &str) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let kl = k.to_lowercase();
                if kl.contains("licen") || kl.contains("drm") || kl.contains("token") || kl.contains("pssh") {
                    let preview = match v {
                        serde_json::Value::String(s) => format!("{}…", &s[..s.len().min(50)]),
                        other => format!("{other}"),
                    };
                    println!("  * {path}{k} = {preview}");
                }
                find_license_fields(v, &format!("{path}{k}."));
            }
        }
        serde_json::Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate().take(3) {
                find_license_fields(v, &format!("{path}[{i}]."));
            }
        }
        _ => {}
    }
}

/// Достаёт client_id из HTML главной страницы (скрипты a-v2.sndcdn.com).
async fn extract_client_id(html: &str) -> Result<String, Box<dyn std::error::Error>> {
    let prefix = "https://a-v2.sndcdn.com/assets/";
    let mut urls: Vec<String> = Vec::new();
    for (start, _) in html.match_indices(prefix) {
        let rest = &html[start..];
        let end = rest.find(['"', '\'', ' ', '<', '>']).unwrap_or(rest.len());
        let url = &rest[..end];
        if url.ends_with(".js") && !urls.iter().any(|u| u == url) {
            urls.push(url.to_string());
        }
    }
    // client_id обычно в последних скриптах — проверяем с конца.
    for url in urls.iter().rev() {
        let js = reqwest::get(url).await?.text().await?;
        for needle in ["client_id:\"", "client_id: \"", "client_id="] {
            for (start, _) in js.match_indices(needle) {
                let id: String = js[start + needle.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                if id.len() == 32 {
                    return Ok(id);
                }
            }
        }
    }
    Err("client_id не найден".into())
}

/// Короткая hex-подпись байтов для лога.
fn hex_slice(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
}