//! Живая проверка Widevine-цикла на реальном DRM-треке SoundCloud.
//! Показывает все реальные данные: поля API, PSSH из init-сегмента, challenge,
//! license-ответ и content keys. Нужен, чтобы проверить гипотезы ДО продакшн-кода.
//!
//! Запуск:  cargo run -p mcrate-providers --example drm_live -- 2396124351

use mcrate_net::widevine::{WidevineCdm, LICENSE_ENDPOINT};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // Диагностика: ловим AV, чтобы локализовать падение (CDM или наш код).
    mcrate_net::widevine::install_av_handler();
    if let Err(e) = run().await {
        eprintln!("ОШИБКА: {e}");
        std::process::exit(1);
    }
}

/// Строит HTTP-клиент, опционально с прокси из env HTTP_PROXY/HTTPS_PROXY или аргумента.
fn build_http_client(proxy: Option<&str>) -> Result<reqwest::Client, Box<dyn std::error::Error>> {
    let mut builder = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36");
    
    if let Some(proxy_url) = proxy {
        let proxy = reqwest::Proxy::all(proxy_url)?;
        builder = builder.proxy(proxy);
    }
    
    Ok(builder.build()?)
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let track_id = std::env::args().nth(1).unwrap_or_else(|| "2396124351".to_string());
    println!("== Живой DRM-цикл для трека {track_id}");

    // Прокси из аргумента (3-й) или env HTTP_PROXY/HTTPS_PROXY, или из Meta (198.18.0.1:7897)
    let proxy = std::env::args().nth(3)
        .or_else(|| std::env::var("HTTP_PROXY").ok())
        .or_else(|| std::env::var("HTTPS_PROXY").ok())
        .or_else(|| Some("http://198.18.0.1:7897".to_string()));
    if let Some(ref p) = proxy {
        println!("прокси: {p}");
    }
    let proxy_arg = proxy.clone();

    // 1. client_id с главной страницы (как делает провайдер).
    let client = build_http_client(proxy.as_deref())?;
    let html = client.get("https://soundcloud.com/").send().await?.text().await?;
    let client_id = extract_client_id(&html).await?;
    println!("client_id: {client_id}");

    // 2. Трек по id: смотрим поля DRM. Хост и способ запроса — как у провайдера (api-v2 + client_id).
    let track_url = format!("https://api-v2.soundcloud.com/tracks/{track_id}?client_id={client_id}");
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
    for t in &transcodings {
        println!("  * preset={:?} protocol={:?} duration={:?} url={}",
            t["preset"].as_str(), t["format"]["protocol"].as_str(), t["duration"],
            t["url"].as_str().unwrap_or("").chars().take(80).collect::<String>());
    }
    let ctr = transcodings.iter().find(|t| {
        t["format"]["protocol"].as_str() == Some("ctr-encrypted-hls")
    });
    let Some(ctr) = ctr else {
        println!("ctr-encrypted-hls не найден — трек без DRM?");
        return Ok(());
    };
    let transcoding_url = ctr["url"].as_str().unwrap_or("");
    println!("url транскодинга: {transcoding_url}");

    // 4. Второй запрос: получаем настоящий URL + licenseAuthToken.
    // track_authorization — «пропуск» на трек из JSON трека (как делает провайдер),
    // передаётся query-параметром; User-Agent — имя приложения.
    // 4. Второй запрос: получаем настоящий URL + licenseAuthToken.
    // track_authorization — «пропуск» на трек из JSON трека;
    // User-Agent — имя приложения; Authorization — OAuth токен (если есть).
    let auth = track["track_authorization"].as_str().unwrap_or("");
    let sep = if transcoding_url.contains('?') { '&' } else { '?' };
    let stream_url_req = format!("{transcoding_url}{sep}track_authorization={auth}");
    let mut req = client.get(&stream_url_req);
    // OAuth токен из аргумента командной строки (если передан)
    if let Some(token) = std::env::args().nth(2) {
        req = req.header("Authorization", format!("OAuth {token}"));
        println!("OAuth токен установлен ({} симв.)", token.len());
    }
    let resp = req.send().await?;
    println!("status stream-запроса: {}", resp.status());
    let stream_text = resp.text().await?;
    println!("тело stream-запроса: {} байт, начало: {}", stream_text.len(), &stream_text[..stream_text.len().min(200)]);
    let stream_json: serde_json::Value = serde_json::from_str(&stream_text)?;
    println!("== Поля stream-JSON");
    if let Some(obj) = stream_json.as_object() {
        let keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
        println!("{keys:?}");
    }
    let license_token = stream_json["licenseAuthToken"].as_str().map(|t| t.to_string());
    // Диагностика: сохраняем licenseAuthToken на диск для проверки через curl.
    if let Some(ref t) = license_token {
        std::fs::create_dir_all("tests").ok();
        std::fs::write("tests/sc_license_token.txt", t).ok();
    }
    println!("licenseAuthToken: {}", license_token.as_ref().map(|t| format!("{}… ({} симв.)", &t[..t.len().min(40)], t.len())).unwrap_or_else(|| "НЕТ".into()));
    let stream_url = stream_json["url"].as_str().unwrap_or("");
    println!("url потока: {}", &stream_url[..stream_url.len().min(120)]);

    // 5. Скачиваем HLS-плейлист: в нём есть #EXT-X-MAP с адресом init-сегмента.
    println!("== Скачиваю плейлист: {}", &stream_url[..stream_url.len().min(100)]);
    let playlist_resp = client.get(stream_url).send().await?;
    println!("playlist status: {}", playlist_resp.status());
    let playlist_text = playlist_resp.text().await?;
    println!("плейлист: {} байт", playlist_text.len());
    // Ищем #EXT-X-MAP с URI init-сегмента
    let init_url = playlist_text
        .lines()
        .find_map(|line| {
            line.strip_prefix("#EXT-X-MAP:").and_then(|attrs| {
                attrs.split(',').find_map(|attr| {
                    attr.strip_prefix("URI=\"").and_then(|s| s.split('"').next())
                        .map(|s| s.to_string())
                })
            })
        });
    // Сохраняем плейлист для анализа (data: URI с PSSH, SESSION-DATA и т.п.)
    std::fs::create_dir_all("tests").ok();
    std::fs::write("tests/drm_playlist.m3u8", &playlist_text).ok();
    println!("плейлист сохранён в tests/drm_playlist.m3u8");
    
    let Some(init_url) = init_url else {
        println!("#EXT-X-MAP не найден в плейлисте — трек без init-сегмента?");
        return Ok(());
    };
    println!("init URL из плейлиста: {}", &init_url[..init_url.len().min(120)]);
    let init_resp = client.get(&init_url).send().await?;
    println!("init status: {}", init_resp.status());
    let init_bytes = init_resp.bytes().await?.to_vec();
    println!("init-сегмент: {} байт, начало: {:02x?}", init_bytes.len(), &init_bytes[..init_bytes.len().min(32)]);
    // Сохраняем init-сегмент для анализа структуры (tenc/senc/pssh/sinf)
    std::fs::create_dir_all("tests").ok();
    std::fs::write("tests/drm_init.mp4", &init_bytes).ok();
    println!("init сохранён в tests/drm_init.mp4");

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
    // Privacy mode: забираем service-сертификат (POST 08 04) со свежим JWE.
    // SoundCloud отбивает challenge с сырым client_id (403) — нужен
    // encrypted_client_id, зашифрованный публичным ключом этого сертификата.
    let svc_cert = {
        let tok = license_token.clone();
        let px = proxy_arg.clone();
        let from_net = std::thread::spawn(move || {
            tok.as_deref()
                .and_then(|t| mcrate_net::widevine::fetch_service_certificate(t, px.as_deref()).ok())
        })
        .join()
        .ok()
        .flatten();
        match from_net {
            Some(c) => {
                println!("service-сертификат (сеть): {} байт", c.len());
                Some(c)
            }
            None => {
                println!("[warn] fetch_service_certificate не сработал — пробую tests/browser_svc_resp.bin");
                std::fs::read("tests/browser_svc_resp.bin").ok()
            }
        }
    };
    let mut session = cdm.create_session(&pssh, svc_cert.as_deref())?;
    let challenge = session.challenge().to_vec();
    println!("challenge: {} байт", challenge.len());

    // 7. License-запрос: POST с raw-байтами challenge.
    // reqwest::blocking нельзя вызывать из async-контекста (tokio паникует
    // при drop рантайма) — выносим в отдельный поток.
    println!("== License-запрос на {LICENSE_ENDPOINT}");
    let challenge_for_thread = challenge.clone();
    let token_for_thread = license_token.clone();
    let proxy_for_thread = proxy_arg.clone();
    let license_handle = std::thread::spawn(move || {
        mcrate_net::widevine::request_license(
            &challenge_for_thread,
            token_for_thread.as_deref(),
            proxy_for_thread.as_deref(),
        )
    });
    let license_response = license_handle
        .join()
        .map_err(|_| "поток license-запроса упал")?
        ?;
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