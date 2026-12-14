//! YouTube Music: поиск песен и ссылка на звук.
//!
//! НЕОФИЦИАЛЬНО. У YouTube Music нет открытого API для плееров: мы говорим с InnerTube (внутренний
//! API самого сайта и приложений YouTube) так, как это делают клиенты сайта. Ничего здесь не гарантировано:
//! формат ответов, версии клиентов и требования к запросам Google меняет без предупреждения.
//! Если поиск или звук вдруг перестали работать, первым делом смотрим `WEB_REMIX_VERSION` и `PlayerClient`.
//!
//! Если встроенный клиент отклонён, используем yt-dlp. Его приложение скачивает само в `%APPDATA%\Mcrate\tools`
//! (см. `ytdlp_install`) и пробует клиентов YouTube по очереди, начиная с сработавшего в прошлый раз
//! (см. `ytdlp_clients`). Конфигурацию yt-dlp можно явно указать через MCRATE_YTDLP_CONFIG;
//! браузерные cookies автоматически не читаем.
//!
//! Что умеем: поиск песен и воспроизведение (AAC из `audio/mp4`). Со входом по cookie браузера (`account`) ещё лайки
//! и плейлисты аккаунта; без входа они отвечают `NotAuthorized`. Подписки не поддерживаются (`Unsupported`).

use std::{
    future::Future,
    path::PathBuf,
    process::Stdio,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use mcrate_core::{MusicProvider, ProviderError, ProviderKind, ProviderResult, StreamSource, Track};
use mcrate_net::http::{build_client, net_err};
use serde_json::{Value, json};

use crate::{ytdlp_clients::ClientOrder, ytdlp_install::YtdlpInstaller};

mod account; // вход по cookie, лайки и плейлисты аккаунта

/// Адрес InnerTube для поиска (сайт music.youtube.com).
const MUSIC_API: &str = "https://music.youtube.com/youtubei/v1";
/// Адрес InnerTube для ссылки на звук: клиенты приложений ходят на основной домен YouTube.
const PLAYER_API: &str = "https://www.youtube.com/youtubei/v1";
/// Версия веб-клиента YouTube Music, которую мы называем в запросе. Сервер принимает не любую выдуманную:
/// слишком старая версия может перестать работать. Обновлять при сбоях поиска.
const WEB_REMIX_VERSION: &str = "1.20250115.01.00";
/// Готовый фильтр поиска «только песни» (закодированный параметр сайта; так его шлёт и сам сайт).
const SONGS_FILTER: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";
/// Сколько символов брать из текста причины отказа в сообщении об ошибке (текст короткий, но чужой).
const REASON_MAX_CHARS: usize = 120;
/// Ограничиваем получение метаданных player API, а не скачивание аудио.
const PLAYER_TIMEOUT: Duration = Duration::from_secs(6);
/// Лимит ОДНОЙ попытки yt-dlp, включая несколько его запросов к YouTube. Раньше было 25 секунд, и на
/// медленной сети (таймаут чтения m3u8 у manifest.googlevideo.com) трек сразу считался неудачным.
const YTDLP_TIMEOUT: Duration = Duration::from_secs(60);
/// Таймаут сокета внутри yt-dlp (`--socket-timeout`): отдельный запрос к YouTube может быть медленным.
const YTDLP_SOCKET_TIMEOUT_SECS: &str = "20";
/// Сколько раз всего пробуем получить ссылку через yt-dlp с пользовательской конфигурацией (первая попытка + повторы).
/// Без конфигурации повторы заменяет перебор клиентов (`first_working_client`).
const YTDLP_ATTEMPTS: u32 = 4;
/// Пауза перед повтором растёт линейно: 1.5 с, 3 с, 4.5 с. Даёт сети и YouTube прийти в себя.
const YTDLP_RETRY_STEP: Duration = Duration::from_millis(1500);
/// Размер обложки, который просим у сервера (квадрат, пикселей). В списке приходит миниатюра 60 на 60: для сетки мало.
const COVER_PX: u32 = 544;

/// Клиент InnerTube, от имени которого просим ссылку на звук. Приложения YouTube отдают прямые ссылки
/// без подписи, а сайт шифрует их (нужен разбор скриптов плеера). НЕ проверено на живом сервисе: выбор клиента
/// взят из того, как работают открытые загрузчики; Google может потребовать «PO-токен» и для него.
struct PlayerClient {
    name: &'static str,
    version: &'static str,
    user_agent: &'static str,
    /// Дополнительные поля `context.client` (устройство и версия Android).
    extra: fn() -> Value,
}

/// Клиент VR-гарнитуры: на сегодня один из немногих, кто получает прямые ссылки без PO-токена.
const ANDROID_VR: PlayerClient = PlayerClient {
    name: "ANDROID_VR",
    version: "1.60.19",
    user_agent: "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
    extra: android_vr_extra,
};

fn android_vr_extra() -> Value {
    json!({
        "deviceMake": "Oculus",
        "deviceModel": "Quest 3",
        "osName": "Android",
        "osVersion": "12L",
        "androidSdkVersion": 32,
    })
}

/// Провайдер YouTube Music; вход в аккаунт необязателен (см. `account`).
pub struct YoutubeMusicProvider {
    client: reqwest::Client,
    /// Адрес InnerTube сайта. Меняется только в тестах (сервер на своём компьютере).
    music_api: String,
    /// Вход в аккаунт: cookie и `SAPISID` из него. Обычный замок: держим на миг, без `.await` внутри.
    auth: Mutex<Option<account::Auth>>,
    /// После отказа не тратим время на тот же недоступный API у каждого следующего трека.
    skip_player: AtomicBool,
    /// Скачивает и обновляет yt-dlp в папке приложения.
    installer: YtdlpInstaller,
    /// Порядок клиентов yt-dlp, сработавший на этом компьютере. Обычный (не tokio) замок: держим его
    /// только на время перестановки и записи маленького файла, без `.await` внутри.
    clients: Mutex<ClientOrder>,
}

impl YoutubeMusicProvider {
    pub fn new() -> ProviderResult<Self> {
        let client = build_client()?;
        Ok(Self {
            installer: YtdlpInstaller::new(client.clone(), mcrate_core::paths::tools_dir()),
            clients: Mutex::new(ClientOrder::load(mcrate_core::paths::ytdlp_clients_file())),
            music_api: MUSIC_API.to_string(),
            auth: Mutex::new(None),
            client,
            skip_player: AtomicBool::new(false),
        })
    }

    /// POST с JSON-телом; ответ разбираем в `Value`. Тело ответа в сообщения об ошибках не кладём:
    /// в нём бывают ссылки с подписями.
    async fn post_json(&self, url: &str, body: &Value, user_agent: Option<&str>) -> ProviderResult<Value> {
        let mut request = self
            .client
            .post(url)
            .header("Content-Type", "application/json")
            .header("Origin", "https://music.youtube.com")
            .body(body.to_string());
        if let Some(agent) = user_agent {
            request = request.header("User-Agent", agent); // перекрывает «браузерный» из общего клиента
        }
        let resp = request.send().await.map_err(net_err)?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::Network(format!("код {status} от YouTube")));
        }
        let text = resp.text().await.map_err(net_err)?;
        serde_json::from_str(&text).map_err(|_| ProviderError::UnexpectedResponse("ответ YouTube не похож на JSON".to_string()))
    }
}

#[async_trait]
impl MusicProvider for YoutubeMusicProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::YoutubeMusic
    }

    async fn search(&self, query: &str) -> ProviderResult<Vec<Track>> {
        let body = json!({
            "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VERSION, "hl": "ru" } },
            "query": query,
            "params": SONGS_FILTER,
        });
        let json = self.post_json(&format!("{}/search?prettyPrint=false", self.music_api), &body, None).await?;
        parse_search(&json)
    }

    async fn get_stream(&self, track: &Track) -> ProviderResult<StreamSource> {
        if track.provider != ProviderKind::YoutubeMusic || !is_video_id(&track.id) {
            return Err(ProviderError::Unsupported);
        }
        // Явный путь или конфигурация выбирают yt-dlp сразу. Браузерную сессию
        // автоматически не читаем: её подключает только пользовательская конфигурация.
        if std::env::var_os("MCRATE_YTDLP_CONFIG").is_some() || std::env::var_os("MCRATE_YTDLP_PATH").is_some() {
            return self.resolve_via_ytdlp(&track.id).await;
        }
        stream_with_fallback(&self.skip_player, PLAYER_TIMEOUT, self.innertube_stream(&track.id), || self.resolve_via_ytdlp(&track.id)).await
    }

    async fn set_like(&self, track: &Track, liked: bool) -> ProviderResult<()> {
        self.account_set_like(track, liked).await // без входа `NotAuthorized`
    }

    async fn liked_tracks(&self) -> ProviderResult<Vec<Track>> {
        self.account_liked_tracks().await
    }

    async fn my_playlists(&self) -> ProviderResult<Vec<mcrate_core::PlaylistInfo>> {
        self.account_playlists().await
    }

    async fn playlist_tracks(&self, playlist_id: &str) -> ProviderResult<Vec<Track>> {
        self.account_playlist_tracks(playlist_id).await
    }
}

impl YoutubeMusicProvider {
    async fn innertube_stream(&self, video_id: &str) -> ProviderResult<StreamSource> {
        let client = &ANDROID_VR;
        let mut info = json!({ "clientName": client.name, "clientVersion": client.version, "hl": "en" });
        if let (Some(base), Value::Object(extra)) = (info.as_object_mut(), (client.extra)()) {
            base.extend(extra);
        }
        let body = json!({
            "context": { "client": info },
            "videoId": video_id,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let json = self.post_json(&format!("{PLAYER_API}/player?prettyPrint=false"), &body, Some(client.user_agent)).await?;
        check_playability(&json)?;
        pick_audio_url(&json).map(StreamSource::DirectUrl)
    }
}

/// Сетевой отказ player API тоже требует резервного пути. timeout отменяет зависший запрос;
/// флаг действует до перезапуска провайдера и не мешает отмене задачи воспроизведения.
async fn stream_with_fallback<P, F, B>(skip_player: &AtomicBool, limit: Duration, primary: P, fallback: F) -> ProviderResult<StreamSource>
where
    P: Future<Output = ProviderResult<StreamSource>>,
    F: FnOnce() -> B,
    B: Future<Output = ProviderResult<StreamSource>>,
{
    if skip_player.load(Ordering::Relaxed) {
        return fallback().await;
    }
    match tokio::time::timeout(limit, primary).await {
        Ok(Ok(source)) => Ok(source),
        Ok(Err(ProviderError::Network(_) | ProviderError::BotCheck | ProviderError::UnexpectedResponse(_))) | Err(_) => {
            skip_player.store(true, Ordering::Relaxed);
            fallback().await
        }
        Ok(Err(error)) => Err(error),
    }
}

impl YoutubeMusicProvider {
    /// Ссылка через yt-dlp. С пользовательской конфигурацией клиентов выбирает она, и мы только повторяем;
    /// без неё перебираем клиентов, начиная с сработавшего в прошлый раз, и запоминаем удачного.
    async fn resolve_via_ytdlp(&self, video_id: &str) -> ProviderResult<StreamSource> {
        let program = self.ytdlp_program().await?;
        if std::env::var_os("MCRATE_YTDLP_CONFIG").is_some() {
            return retry_resolve(YTDLP_ATTEMPTS, YTDLP_RETRY_STEP, || resolve_with_ytdlp(&program, video_id, None)).await;
        }
        let order = self.clients.lock().map(|o| o.clients()).unwrap_or_default();
        let (worked, result) = first_working_client(&order, |client| {
            let program = program.clone();
            async move { resolve_with_ytdlp(&program, video_id, Some(&client)).await }
        }).await;
        if let (Some(client), Ok(mut clients)) = (worked, self.clients.lock()) {
            clients.remember_success(&client);
        }
        result
    }

    /// Какой yt-dlp запускать. Явный MCRATE_YTDLP_PATH главнее всего. Иначе своя копия в `%APPDATA%\Mcrate\tools`
    /// (скачивается и обновляется сама). Если скачать не вышло (нет сети до GitHub), пробуем старые места:
    /// рядом с mcrate-app.exe и PATH, а при неудаче запуска пользователь увидит ошибку установки.
    async fn ytdlp_program(&self) -> ProviderResult<PathBuf> {
        if let Some(path) = std::env::var_os("MCRATE_YTDLP_PATH") {
            return Ok(PathBuf::from(path));
        }
        match self.installer.ensure().await {
            Ok(path) => Ok(path),
            Err(error) => legacy_ytdlp_program().ok_or(error),
        }
    }
}

/// Копия yt-dlp, положенная вручную рядом с приложением (как было раньше), иначе имя для поиска в PATH.
/// `None` только когда ни рядом, ни в PATH ничего нет: тогда честнее показать ошибку скачивания.
fn legacy_ytdlp_program() -> Option<PathBuf> {
    let name = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|dir| dir.join(name)));
    if let Some(path) = beside.filter(|p| p.is_file()) {
        return Some(path);
    }
    let in_path = std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()));
    in_path.then(|| PathBuf::from(name))
}

/// Пробует клиентов по порядку и возвращает первого сработавшего вместе с результатом.
/// `LocalFile` (yt-dlp не запускается) останавливает перебор: другой клиент тут не поможет.
/// Если не сработал никто, отдаём ошибку последней попытки.
async fn first_working_client<F, Fut>(clients: &[String], mut attempt: F) -> (Option<String>, ProviderResult<StreamSource>)
where
    F: FnMut(String) -> Fut, // имя по значению: возвращаемая future не может занимать ссылку из цикла
    Fut: Future<Output = ProviderResult<StreamSource>>,
{
    let mut last = Err(ProviderError::UnexpectedResponse("нет клиентов YouTube для yt-dlp".to_string()));
    for client in clients {
        match attempt(client.clone()).await {
            Ok(source) => return (Some(client.clone()), Ok(source)),
            Err(error @ ProviderError::LocalFile(_)) => return (None, Err(error)),
            Err(error) => last = Err(error),
        }
    }
    (None, last)
}

/// Повторяет `attempt` до `attempts` раз всего. `LocalFile` (нет yt-dlp или конфигурации) не повторяем:
/// от повтора файл не появится. Остальное, включая «подтвердите сессию», повторяем: на практике то же
/// видео через несколько секунд нередко проходит. Если все попытки неудачны, отдаём ошибку последней.
async fn retry_resolve<F, Fut>(attempts: u32, step: Duration, mut attempt: F) -> ProviderResult<StreamSource>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ProviderResult<StreamSource>>,
{
    let mut tried: u32 = 0;
    loop {
        tried += 1;
        let result = attempt().await;
        let retryable = matches!(&result, Err(e) if !matches!(e, ProviderError::LocalFile(_)));
        if !retryable || tried >= attempts {
            return result;
        }
        tokio::time::sleep(step * tried).await; // пауза растёт с номером попытки
    }
}

/// yt-dlp поддерживает меняющиеся клиенты и подписи YouTube. Возвращаем только один HTTPS AAC-поток:
/// HLS и WebM требуют другого пути загрузки/декодирования. Сам звук здесь не скачиваем.
/// `client` = один клиент YouTube (имя из `ytdlp_clients::KNOWN_CLIENTS`); `None` = как решит конфигурация.
async fn resolve_with_ytdlp(program: &std::path::Path, video_id: &str, client: Option<&str>) -> ProviderResult<StreamSource> {
    let mut command = tokio::process::Command::new(program);
    command.arg("--ignore-config");
    if let Some(config) = std::env::var_os("MCRATE_YTDLP_CONFIG") {
        if !PathBuf::from(&config).is_file() {
            return Err(ProviderError::LocalFile("файл MCRATE_YTDLP_CONFIG не найден".to_string()));
        }
        command.arg("--config-locations").arg(config);
    }
    command.args([
        "--no-playlist", "--no-progress", "--quiet", "--no-warnings", "--skip-download",
        "--socket-timeout", YTDLP_SOCKET_TIMEOUT_SECS, "--retries", "0", "--extractor-retries", "2",
        // Нам нужен обычный HTTPS m4a, а не HLS: без загрузки m3u8 (manifest.googlevideo.com) исчезает
        // главный источник таймаутов из лога.
        "--extractor-args", &extractor_args(client),
        "--format", "bestaudio[ext=m4a][protocol=https][acodec^=mp4a]", "--get-url", "--",
    ]);
    command.arg(format!("https://music.youtube.com/watch?v={video_id}"));
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    // Не открываем консоль при каждом треке в Windows.
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let output = tokio::time::timeout(YTDLP_TIMEOUT, command.output())
        .await
        .map_err(|_| ProviderError::Network("yt-dlp не ответил за 60 секунд; проверьте доступ к YouTube и конфигурацию yt-dlp".to_string()))?
        .map_err(|_| ProviderError::LocalFile(
            "не удалось запустить yt-dlp; приложение скачивает его само в папку tools, проверьте доступ к github.com или задайте MCRATE_YTDLP_PATH".to_string(),
        ))?;
    if !output.status.success() {
        // stderr может содержать подписанные URL, пути и cookies: не передаём его в UI/логи.
        return Err(ytdlp_error(&String::from_utf8_lossy(&output.stderr)));
    }
    parse_ytdlp_url(&output.stdout).map(StreamSource::DirectUrl)
}

/// Аргументы извлечения YouTube: без HLS и, если задан, только один клиент. Несколько настроек одного
/// извлекателя yt-dlp разделяет точкой с запятой.
fn extractor_args(client: Option<&str>) -> String {
    match client {
        Some(name) => format!("youtube:skip=hls;player_client={name}"),
        None => "youtube:skip=hls".to_string(),
    }
}

fn ytdlp_error(stderr: &str) -> ProviderError {
    let text = stderr.to_lowercase();
    let message = if text.contains("not a bot") || text.contains("confirm you") || text.contains("sign in") {
        "YouTube требует подтверждение сессии; одного входа на сайте недостаточно. Настройте сессию для yt-dlp через MCRATE_YTDLP_CONFIG (docs/YOUTUBE_MUSIC.md)"
    } else {
        "yt-dlp не получил AAC-поток; обновите yt-dlp и проверьте его запуск для этого трека отдельно. Возможно, нужны сессия или PO-токен (docs/YOUTUBE_MUSIC.md)"
    };
    ProviderError::Network(message.to_string())
}

/// Не принимаем плейлисты, несколько ссылок и другие протоколы вместо ожидаемого файла.
fn parse_ytdlp_url(stdout: &[u8]) -> ProviderResult<String> {
    let invalid = || ProviderError::UnexpectedResponse("yt-dlp не вернул единственную HTTPS-ссылку на звук".to_string());
    let text = std::str::from_utf8(stdout).map_err(|_| invalid())?;
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let url = lines.next().ok_or_else(invalid)?;
    let parsed = reqwest::Url::parse(url).map_err(|_| invalid())?;
    if lines.next().is_some() || parsed.scheme() != "https" || parsed.host_str().is_none()
        || !parsed.username().is_empty() || parsed.password().is_some()
    {
        return Err(invalid());
    }
    Ok(url.to_string())
}

/// Настоящий id видео YouTube: ровно 11 символов из латиницы, цифр, `-` и `_`. Проверка нужна, потому что
/// id приходит из сохранённых файлов (история, лайки) и дальше идёт в запрос и в имя файла кэша.
fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Достаёт список песен из ответа поиска. Пустой список это не ошибка (ничего не нашлось);
/// ошибка только если в ответе нет привычной структуры вкладок: тогда, скорее всего, сайт изменил формат.
fn parse_search(json: &Value) -> ProviderResult<Vec<Track>> {
    let tabs = json["contents"]["tabbedSearchResultsRenderer"]["tabs"].as_array().ok_or_else(|| {
        ProviderError::UnexpectedResponse("в ответе поиска YouTube Music нет вкладок (формат мог измениться)".to_string())
    })?;
    let sections = tabs.iter().filter_map(|tab| tab["tabRenderer"]["content"]["sectionListRenderer"]["contents"].as_array()).flatten();
    let mut tracks: Vec<Track> = Vec::new();
    for shelf in sections.filter_map(|s| s["musicShelfRenderer"]["contents"].as_array()) {
        for item in shelf {
            if let Some(track) = parse_item(&item["musicResponsiveListItemRenderer"])
                && !tracks.iter().any(|t| t.id == track.id)
            {
                tracks.push(track);
            }
        }
    }
    Ok(tracks)
}

/// Одна строка результата -> трек. `None`, если это не песня (нет id видео) или нет названия.
fn parse_item(item: &Value) -> Option<Track> {
    let id = item["playlistItemData"]["videoId"].as_str().filter(|id| is_video_id(id))?;
    let title = column_runs(item, 0).first().and_then(|run| run["text"].as_str())?.trim();
    if title.is_empty() {
        return None;
    }
    let runs = column_runs(item, 1);
    Some(Track {
        id: id.to_string(),
        provider: ProviderKind::YoutubeMusic,
        title: title.to_string(),
        artists: parse_artists(runs),
        // В поиске время лежит в конце второй колонки, в списках (плейлист, лайки) отдельной колонкой справа.
        duration_secs: runs.iter().filter_map(|r| parse_duration(r["text"].as_str()?)).next_back().or_else(|| fixed_column_duration(item)).unwrap_or(0),
        cover_url: parse_cover(item),
        ..Track::default()
    })
}

/// Время из правой колонки строки списка (плейлист, лайки).
fn fixed_column_duration(item: &Value) -> Option<u32> {
    parse_duration(item["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"]["runs"][0]["text"].as_str()?)
}

/// Куски текста колонки строки результата (название, потом «автор • альбом • время»).
fn column_runs(item: &Value, column: usize) -> &[Value] {
    item["flexColumns"][column]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array().map_or(&[], Vec::as_slice)
}

/// Авторы из второй колонки. Берём куски со ссылкой на канал (`browseId` начинается с `UC`); если ссылок нет
/// (у «Various Artists», например), берём простой текст до первого « • ».
fn parse_artists(runs: &[Value]) -> Vec<String> {
    let id_of = |run: &Value| run["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().map(str::to_owned);
    let linked: Vec<String> = runs
        .iter()
        .filter(|run| id_of(run).is_some_and(|id| id.starts_with("UC")))
        .filter_map(|run| run["text"].as_str().map(str::to_owned))
        .collect();
    if !linked.is_empty() {
        return linked;
    }
    runs.iter()
        .map_while(|run| run["text"].as_str().filter(|t| t.trim() != "•"))
        .filter(|t| !matches!(t.trim(), "&" | "," | ""))
        .map(|t| t.trim().to_string())
        .collect()
}

/// «3:45» или «1:02:03» -> секунды. `None`, если это не время (название альбома, «•»).
fn parse_duration(text: &str) -> Option<u32> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    // Время как число в 60-ричной системе: ((часы * 60) + минуты) * 60 + секунды.
    parts.iter().try_fold(0u32, |acc, p| p.parse::<u32>().ok().and_then(|n| acc.checked_mul(60)?.checked_add(n)))
}

/// Обложка строки результата. Миниатюра приходит маленькой (в адресе `=w60-h60`), поэтому размер из адреса заменяем.
fn parse_cover(item: &Value) -> Option<String> {
    let thumbs = item["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].as_array()?;
    let url = thumbs.last()?["url"].as_str().filter(|u| u.starts_with("https://"))?;
    Some(match url.rfind("=w") {
        // У картинок googleusercontent размер задаётся хвостом после `=`; у i.ytimg.com хвоста нет, оставляем как есть.
        Some(at) if url.contains("googleusercontent.com") => format!("{}=w{COVER_PX}-h{COVER_PX}-l90-rj", &url[..at]),
        _ => url.to_string(),
    })
}

/// Можно ли играть видео. Сообщения для людей коротки и не содержат ссылок.
fn check_playability(json: &Value) -> ProviderResult<()> {
    let status = json["playabilityStatus"]["status"].as_str().unwrap_or("");
    let reason = json["playabilityStatus"]["reason"].as_str().unwrap_or("");
    match status {
        "OK" => Ok(()),
        // «Подтвердите, что вы не робот»: повторять запрос бесполезно (см. `ProviderError::BotCheck`).
        "LOGIN_REQUIRED" if reason.to_lowercase().contains("bot") => Err(ProviderError::BotCheck),
        "" => Err(ProviderError::UnexpectedResponse("в ответе YouTube нет playabilityStatus (формат мог измениться)".to_string())),
        other => Err(ProviderError::UnexpectedResponse(format!("YouTube не отдаёт трек ({other}): {}", short_reason(reason)))),
    }
}

fn short_reason(reason: &str) -> String {
    mcrate_net::http::short(reason, REASON_MAX_CHARS)
}

/// Выбирает аудиопоток: только `audio/mp4` (AAC, его декодер плеера знает; WebM/Opus нет) с прямой ссылкой,
/// из них самый «тяжёлый» по битрейту. Потоки только с `signatureCipher` пропускаем: ссылку из них без разбора
/// скриптов плеера не получить.
fn pick_audio_url(json: &Value) -> ProviderResult<String> {
    let formats = json["streamingData"]["adaptiveFormats"]
        .as_array()
        .ok_or_else(|| ProviderError::UnexpectedResponse("в ответе YouTube нет списка потоков".to_string()))?;
    formats
        .iter()
        .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/mp4")))
        .filter_map(|f| Some((f["bitrate"].as_u64().unwrap_or(0), f["url"].as_str().filter(|u| u.starts_with("https://"))?)))
        .max_by_key(|(bitrate, _)| *bitrate)
        .map(|(_, url)| url.to_string())
        .ok_or_else(|| ProviderError::UnexpectedResponse("у трека нет аудиопотока audio/mp4 с прямой ссылкой".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn network_failure_uses_fallback_and_skips_player_for_next_track() {
        let skip = AtomicBool::new(false);
        let source = stream_with_fallback(&skip, PLAYER_TIMEOUT,
            async { Err(ProviderError::Network("connection failed".to_string())) },
            || async { Ok(StreamSource::DirectUrl("https://example.test/first".to_string())) },
        ).await.unwrap();
        assert!(matches!(source, StreamSource::DirectUrl(url) if url.ends_with("/first")));
        assert!(skip.load(Ordering::Relaxed));
        let next = stream_with_fallback(&skip, PLAYER_TIMEOUT,
            async { panic!("недоступный player не должен запрашиваться повторно") },
            || async { Ok(StreamSource::DirectUrl("https://example.test/next".to_string())) },
        ).await.unwrap();
        assert!(matches!(next, StreamSource::DirectUrl(url) if url.ends_with("/next")));
    }

    #[tokio::test]
    async fn hanging_player_is_cancelled_and_fallback_error_is_returned() {
        let skip = AtomicBool::new(false);
        let result = stream_with_fallback(&skip, Duration::from_millis(1),
            std::future::pending::<ProviderResult<StreamSource>>(),
            || async { Err(ProviderError::LocalFile("yt-dlp missing".to_string())) },
        ).await;
        assert!(skip.load(Ordering::Relaxed));
        assert!(matches!(result, Err(ProviderError::LocalFile(message)) if message == "yt-dlp missing"));
    }

    #[tokio::test]
    async fn successful_player_does_not_run_fallback_or_disable_player() {
        let skip = AtomicBool::new(false);
        let result = stream_with_fallback(&skip, PLAYER_TIMEOUT,
            async { Ok(StreamSource::DirectUrl("https://example.test/audio".to_string())) },
            || async { panic!("резервный путь не нужен при успешном ответе") },
        ).await;
        assert!(result.is_ok());
        assert!(!skip.load(Ordering::Relaxed));
    }

    #[tokio::test]
    async fn ytdlp_resolve_is_retried_until_success() {
        let calls = std::sync::atomic::AtomicU32::new(0);
        let result = retry_resolve(4, Duration::from_millis(1), || async {
            if calls.fetch_add(1, Ordering::Relaxed) < 2 {
                Err(ProviderError::Network("timeout".to_string()))
            } else {
                Ok(StreamSource::DirectUrl("https://example.test/ok".to_string()))
            }
        })
        .await;
        assert!(matches!(result, Ok(StreamSource::DirectUrl(url)) if url.ends_with("/ok")));
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }

    #[tokio::test]
    async fn ytdlp_resolve_gives_up_after_all_attempts_with_last_error() {
        let calls = std::sync::atomic::AtomicU32::new(0);
        let result = retry_resolve(4, Duration::from_millis(1), || async {
            let n = calls.fetch_add(1, Ordering::Relaxed) + 1;
            Err(ProviderError::Network(format!("попытка {n}")))
        })
        .await;
        assert_eq!(calls.load(Ordering::Relaxed), 4);
        assert!(matches!(result, Err(ProviderError::Network(m)) if m == "попытка 4"));
    }

    #[tokio::test]
    async fn missing_ytdlp_is_not_retried() {
        let calls = std::sync::atomic::AtomicU32::new(0);
        let result = retry_resolve(4, Duration::from_millis(1), || async {
            calls.fetch_add(1, Ordering::Relaxed);
            Err(ProviderError::LocalFile("нет yt-dlp".to_string()))
        })
        .await;
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(matches!(result, Err(ProviderError::LocalFile(_))));
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[tokio::test]
    async fn first_working_client_is_reported_and_later_ones_are_skipped() {
        let tried = std::sync::Mutex::new(Vec::new());
        let (worked, result) = first_working_client(&names(&["android_vr", "tv", "mweb"]), |client| {
            tried.lock().unwrap().push(client.clone());
            let ok = client == "tv";
            async move { if ok { Ok(StreamSource::DirectUrl("https://example.test/a".into())) } else { Err(ProviderError::BotCheck) } }
        })
        .await;
        assert_eq!(worked.as_deref(), Some("tv"));
        assert!(result.is_ok());
        assert_eq!(*tried.lock().unwrap(), ["android_vr", "tv"]);
    }

    #[tokio::test]
    async fn missing_ytdlp_stops_client_search() {
        let calls = std::sync::atomic::AtomicU32::new(0);
        let (worked, result) = first_working_client(&names(&["android_vr", "tv"]), |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            async { Err(ProviderError::LocalFile("нет yt-dlp".into())) }
        })
        .await;
        assert!(worked.is_none());
        assert!(matches!(result, Err(ProviderError::LocalFile(_))));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn all_clients_failing_returns_last_error() {
        let (worked, result) = first_working_client(&names(&["android_vr", "tv"]), |client| {
            let last = client == "tv";
            async move { Err(if last { ProviderError::BotCheck } else { ProviderError::Network("сеть".into()) }) }
        })
        .await;
        assert!(worked.is_none());
        assert!(matches!(result, Err(ProviderError::BotCheck)));
    }

    #[test]
    fn extractor_args_pin_single_client() {
        assert_eq!(extractor_args(None), "youtube:skip=hls");
        assert_eq!(extractor_args(Some("tv")), "youtube:skip=hls;player_client=tv");
    }

    #[test]
    fn ytdlp_accepts_one_https_url() {
        assert_eq!(parse_ytdlp_url(b"https://example.test/audio?signature=fake\n").unwrap(),
            "https://example.test/audio?signature=fake");
    }

    #[test]
    fn ytdlp_rejects_multiple_urls_and_non_https_output() {
        for output in ["", "http://example.test/audio", "file:///tmp/audio", "https://a.test/\nhttps://b.test/",
            "https://user:password@example.test/audio", "WARNING: text\nhttps://a.test/"]
        {
            assert!(parse_ytdlp_url(output.as_bytes()).is_err(), "{output}");
        }
        assert!(parse_ytdlp_url(&[0xff]).is_err());
    }

    #[test]
    fn ytdlp_errors_explain_session_without_leaking_diagnostics() {
        let error = ytdlp_error("Sign in to confirm you're not a bot: https://example.test/?secret=fake").to_string();
        assert!(error.contains("MCRATE_YTDLP_CONFIG"));
        assert!(!error.contains("secret"));
        assert!(!error.contains("example.test"));
        assert!(!ytdlp_error("failed: token=fake").to_string().contains("token=fake"));
    }

    /// Строка результата в том виде, как её отдаёт сайт (данные выдуманные, структура настоящая по описанию открытых библиотек).
    fn item(video_id: &str, title: &str, second_column: Value) -> Value {
        json!({ "musicResponsiveListItemRenderer": {
            "playlistItemData": { "videoId": video_id },
            "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                { "url": "https://lh3.googleusercontent.com/abc=w60-h60-l90-rj", "width": 60, "height": 60 }
            ] } } },
            "flexColumns": [
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [ { "text": title } ] } } },
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": second_column } } },
            ],
        } })
    }

    fn linked(text: &str, browse_id: &str) -> Value {
        json!({ "text": text, "navigationEndpoint": { "browseEndpoint": { "browseId": browse_id } } })
    }

    fn response(items: Vec<Value>) -> Value {
        json!({ "contents": { "tabbedSearchResultsRenderer": { "tabs": [ { "tabRenderer": { "content": {
            "sectionListRenderer": { "contents": [ { "musicShelfRenderer": { "contents": items } } ] }
        } } } ] } } })
    }

    #[test]
    fn parses_song_with_artists_album_and_duration() {
        let runs = json!([linked("Артист А", "UCaaa"), { "text": " & " }, linked("Артист Б", "UCbbb"), { "text": " • " },
            linked("Альбом", "MPREc123"), { "text": " • " }, { "text": "3:45" }]);
        let tracks = parse_search(&response(vec![item("dQw4w9WgXcQ", "Песня", runs)])).unwrap();
        assert_eq!(tracks.len(), 1);
        let t = &tracks[0];
        assert_eq!((t.id.as_str(), t.title.as_str(), t.provider), ("dQw4w9WgXcQ", "Песня", ProviderKind::YoutubeMusic));
        assert_eq!(t.artists, ["Артист А", "Артист Б"], "название альбома не должно попасть в авторов");
        assert_eq!(t.duration_secs, 225);
        assert_eq!(t.cover_url.as_deref(), Some("https://lh3.googleusercontent.com/abc=w544-h544-l90-rj"));
    }

    #[test]
    fn artist_without_link_comes_from_plain_text() {
        let runs = json!([{ "text": "Various Artists" }, { "text": " • " }, { "text": "1:02:03" }]);
        let t = &parse_search(&response(vec![item("aaaaaaaaaaa", "X", runs)])).unwrap()[0];
        assert_eq!(t.artists, ["Various Artists"]);
        assert_eq!(t.duration_secs, 3723);
    }

    #[test]
    fn skips_rows_without_valid_video_id_and_duplicates() {
        let runs = json!([linked("A", "UCaaa")]);
        let rows =
            vec![item("short", "Плохой id", runs.clone()), item("aaaaaaaaaaa", "Раз", runs.clone()), item("aaaaaaaaaaa", "Повтор", runs)];
        let tracks = parse_search(&response(rows)).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "Раз");
    }

    #[test]
    fn unknown_layout_is_an_error_but_empty_result_is_not() {
        assert!(matches!(parse_search(&json!({})), Err(ProviderError::UnexpectedResponse(_))));
        assert!(parse_search(&response(vec![])).unwrap().is_empty());
    }

    #[test]
    fn duration_parsing_rejects_non_time() {
        assert_eq!(parse_duration("3:45"), Some(225));
        assert_eq!(parse_duration("Альбом"), None);
        assert_eq!(parse_duration("•"), None);
        assert_eq!(parse_duration("3:"), None);
        assert_eq!(parse_duration("1:2:3:4"), None);
    }

    #[test]
    fn video_id_validation() {
        assert!(is_video_id("dQw4w9WgXcQ"));
        assert!(!is_video_id("dQw4w9WgXc")); // 10 символов
        assert!(!is_video_id("dQw4w9WgXc/")); // слеш в имени файла кэша недопустим
    }

    #[test]
    fn picks_best_mp4_audio_with_direct_url() {
        let json = json!({ "streamingData": { "adaptiveFormats": [
            { "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000, "url": "https://x/webm" },
            { "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 130000, "url": "https://x/low" },
            { "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 256000, "signatureCipher": "s=..." },
            { "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 129000, "url": "https://x/mid" },
            { "mimeType": "video/mp4; codecs=\"avc1\"", "bitrate": 900000, "url": "https://x/video" },
        ] } });
        assert_eq!(pick_audio_url(&json).unwrap(), "https://x/low");
    }

    #[test]
    fn no_playable_format_is_reported() {
        let json = json!({ "streamingData": { "adaptiveFormats": [ { "mimeType": "audio/mp4", "signatureCipher": "s=..." } ] } });
        assert!(matches!(pick_audio_url(&json), Err(ProviderError::UnexpectedResponse(_))));
    }

    #[test]
    fn playability_statuses_map_to_errors() {
        assert!(check_playability(&json!({ "playabilityStatus": { "status": "OK" } })).is_ok());
        let bot = json!({ "playabilityStatus": { "status": "LOGIN_REQUIRED", "reason": "Sign in to confirm you're not a bot" } });
        assert!(matches!(check_playability(&bot), Err(ProviderError::BotCheck)));
        let gone = json!({ "playabilityStatus": { "status": "UNPLAYABLE", "reason": "Видео недоступно" } });
        assert!(matches!(check_playability(&gone), Err(ProviderError::UnexpectedResponse(m)) if m.contains("UNPLAYABLE")));
        assert!(check_playability(&json!({})).is_err());
    }
}
