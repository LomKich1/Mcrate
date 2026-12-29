//! YouTube Music: поиск песен и ссылка на звук.
//!
//! НЕОФИЦИАЛЬНО. У YouTube Music нет открытого API для плееров: мы говорим с InnerTube (внутренний
//! API самого сайта и приложений YouTube) так, как это делают клиенты сайта. Ничего здесь не гарантировано:
//! формат ответов, версии клиентов и требования к запросам Google меняет без предупреждения.
//!
//! Для воспроизведения нужна прямая HTTPS-ссылка на AAC от самого сайта. Потоки, требующие
//! дополнительной подписи или защиты DRM, не поддерживаются. Cookie аккаунта (`account`)
//! используются для лайков и плейлистов, но не для поиска и воспроизведения.

use std::sync::Mutex;

use async_trait::async_trait;
use mcrate_core::{MusicProvider, ProviderError, ProviderKind, ProviderResult, StreamSource, Track};
use mcrate_net::http::{build_client, net_err};
use serde_json::{Value, json};

mod account; // вход по cookie, лайки и плейлисты аккаунта

/// Поиск и воспроизведение используют тот же API сайта, что и запросы аккаунта.
const MUSIC_API: &str = "https://music.youtube.com/youtubei/v1";
/// Версия веб-клиента YouTube Music, которую мы называем в запросе. Сервер принимает не любую выдуманную:
/// слишком старая версия может перестать работать. Обновлять при сбоях поиска.
const WEB_REMIX_VERSION: &str = "1.20250115.01.00";
/// Готовый фильтр поиска «только песни» (закодированный параметр сайта; так его шлёт и сам сайт).
const SONGS_FILTER: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";
/// Размер обложки, который просим у сервера (квадрат, пикселей). В списке приходит миниатюра 60 на 60: для сетки мало.
const COVER_PX: u32 = 544;

/// Тело запроса к InnerTube с контекстом клиента сайта (дальше в него добавляют свои поля).
fn context_body() -> Value {
    json!({ "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VERSION, "hl": "ru" }, "user": {} } })
}

/// Провайдер YouTube Music; вход в аккаунт необязателен (см. `account`).
pub struct YoutubeMusicProvider {
    client: reqwest::Client,
    /// Адрес InnerTube сайта. Меняется только в тестах (сервер на своём компьютере).
    music_api: String,
    /// Вход в аккаунт: cookie и `SAPISID` из него. Обычный замок: держим на миг, без `.await` внутри.
    auth: Mutex<Option<account::Auth>>,
}

impl YoutubeMusicProvider {
    pub fn new() -> ProviderResult<Self> {
        Ok(Self {
            client: build_client()?,
            music_api: MUSIC_API.to_string(),
            auth: Mutex::new(None),
        })
    }

    pub fn with_http_client(mut self, client: reqwest::Client) -> Self {
        self.client = client;
        self
    }

    /// Токен продолжения остаётся в памяти конкретного запроса и не попадает в журнал.
    pub async fn search_page(&self, query: &str, cursor: Option<&str>) -> ProviderResult<(Vec<Track>, Option<String>)> {
        let mut body = context_body();
        let mut url = reqwest::Url::parse(&self.music_api).map_err(|_| ProviderError::Unsupported)?;
        url.path_segments_mut().map_err(|_| ProviderError::Unsupported)?.push("search");
        url.query_pairs_mut().append_pair("prettyPrint", "false");
        if let Some(token) = cursor {
            url.query_pairs_mut().append_pair("ctoken", token).append_pair("continuation", token);
        } else {
            body["query"] = json!(query);
            body["params"] = json!(SONGS_FILTER);
        }
        let data = self.post_json(url.as_str(), &body).await?;
        search_batch(&data, cursor.is_none())
    }

    /// POST с JSON-телом; ответ разбираем в `Value`. Тело ответа в сообщения об ошибках не кладём:
    /// в нём бывают ссылки с подписями.
    async fn post_json(&self, url: &str, body: &Value) -> ProviderResult<Value> {
        let request = self
            .client
            .post(url)
            .header("Content-Type", "application/json")
            .header("Origin", "https://music.youtube.com")
            .body(body.to_string());
        // В этом методе InnerTube использует POST для чтения поиска, каталога и данных плеера.
        let (status, text) = mcrate_net::read_retry::read_text(request, true).await.map_err(net_err)?;
        if !status.is_success() {
            return Err(ProviderError::Network(format!("код {status} от YouTube")));
        }
        serde_json::from_str(&text).map_err(|_| ProviderError::UnexpectedResponse("ответ YouTube не похож на JSON".to_string()))
    }
}

#[async_trait]
impl MusicProvider for YoutubeMusicProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::YoutubeMusic
    }

    async fn search(&self, query: &str) -> ProviderResult<Vec<Track>> {
        let mut body = context_body();
        body["query"] = json!(query);
        body["params"] = json!(SONGS_FILTER);
        let json = self.post_json(&format!("{}/search?prettyPrint=false", self.music_api), &body).await?;
        parse_search(&json)
    }

    async fn get_stream(&self, track: &Track) -> ProviderResult<StreamSource> {
        if track.provider != ProviderKind::YoutubeMusic || !is_video_id(&track.id) {
            return Err(ProviderError::Unsupported);
        }
        let mut body = context_body();
        body["videoId"] = json!(track.id);
        let json = self.post_json(&format!("{}/player?prettyPrint=false", self.music_api), &body).await?;
        check_playability(&json)?;
        pick_audio_url(&json).map(StreamSource::DirectUrl)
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

fn search_batch(json: &Value, first: bool) -> ProviderResult<(Vec<Track>, Option<String>)> {
    let shelf = account::find_key(json, if first { "musicShelfRenderer" } else { "musicShelfContinuation" });
    let items = shelf.and_then(|s| s["contents"].as_array()).or_else(|| account::find_key(json, "continuationItems").and_then(Value::as_array));
    let next = shelf.and_then(|s| s["continuations"][0]["nextContinuationData"]["continuation"].as_str()).map(str::to_owned)
        .or_else(|| items.and_then(|v| account::continuation_in(v)));
    let tracks = if first { parse_search(json)? } else {
        items.ok_or(ProviderError::Unsupported)?.iter().filter_map(|row| parse_item(&row["musicResponsiveListItemRenderer"])).collect()
    };
    Ok((tracks, next))
}

#[test]
fn search_token_can_be_returned_inside_a_continuation() {
    let data = json!({"continuationContents":{"musicShelfContinuation":{"contents":[],"continuations":[{"nextContinuationData":{"continuation":"another"}}]}}});
    assert_eq!(search_batch(&data, false).unwrap().1.as_deref(), Some("another"));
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
        album: runs.iter().find_map(|run| {
            let id = run["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
            let title = run["text"].as_str()?;
            id.starts_with("MPRE").then(|| mcrate_core::AlbumRef { id: id.into(), title: title.into(),
                kind: mcrate_core::AlbumKind::Album, provider: ProviderKind::YoutubeMusic })
        }),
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

/// Сервер может вернуть ссылку с параметрами даже в причине отказа. Не копируем её в ошибку.
fn check_playability(json: &Value) -> ProviderResult<()> {
    let status = &json["playabilityStatus"];
    let message = match status["status"].as_str() {
        Some("OK") => return Ok(()),
        Some("LOGIN_REQUIRED") => {
            let reason = status["reason"].as_str().unwrap_or_default().to_lowercase();
            if reason.contains("bot") || reason.contains("робот") {
                return Err(ProviderError::BotCheck);
            }
            "YouTube Music требует входа для воспроизведения, а плеер запрашивает звук без аккаунта"
        }
        Some("UNPLAYABLE") => "трек недоступен для воспроизведения в YouTube Music (UNPLAYABLE)",
        Some(_) => "YouTube Music не разрешил воспроизведение трека",
        None => "в ответе YouTube Music нет статуса воспроизведения",
    };
    Err(ProviderError::UnexpectedResponse(message.to_string()))
}

/// Из прямых аудиопотоков выбираем максимальный битрейт. Манифесты и шифрованные ссылки не разбираем.
fn pick_audio_url(json: &Value) -> ProviderResult<String> {
    json["streamingData"]["adaptiveFormats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|format| Some((format["bitrate"].as_u64().unwrap_or(0), direct_audio_url(format)?)))
        .max_by_key(|(bitrate, _)| *bitrate)
        .map(|(_, url)| url.to_string())
        .ok_or_else(|| ProviderError::UnexpectedResponse(
            "YouTube Music не предоставил прямую HTTPS-ссылку на незащищённый звук AAC (audio/mp4)".to_string(),
        ))
}

/// В контейнере MP4 бывает не только AAC. Явно указанный неподдерживаемый кодек пропускаем.
fn direct_audio_url(format: &Value) -> Option<&str> {
    let mut mime = format["mimeType"].as_str()?.split(';').map(str::trim);
    if mime.next()? != "audio/mp4" || mime.any(|param| {
        param.strip_prefix("codecs=").is_some_and(|codec| !codec.trim_matches('"').starts_with("mp4a.40."))
    }) {
        return None;
    }
    if ["drmFamilies", "drmTrackType", "signatureCipher", "cipher"].iter().any(|key| !format[*key].is_null()) {
        return None;
    }
    let url = format["url"].as_str()?;
    let parsed = reqwest::Url::parse(url).ok()?;
    if !url.starts_with("https://") || url.contains(char::is_whitespace) || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    // Подписанный адрес должен уйти на сервер без изменений.
    Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_audio_url_rejects_unsafe_urls_unsupported_codecs_and_protected_streams() {
        for url in ["http://example.test/audio", "https://", "https://user:pass@example.test/audio", "https://a.test/\nhttps://b.test/"] {
            assert!(direct_audio_url(&json!({ "mimeType": "audio/mp4", "url": url })).is_none());
        }
        for mime in ["audio/mp4x", "audio/mp4; codecs=\"opus\"", "video/mp4"] {
            assert!(direct_audio_url(&json!({ "mimeType": mime, "url": "https://example.test/audio" })).is_none());
        }
        for key in ["drmFamilies", "drmTrackType", "signatureCipher", "cipher"] {
            let format = json!({ "mimeType": "audio/mp4", "url": "https://example.test/audio", (key): "fake" });
            assert!(direct_audio_url(&format).is_none());
        }
    }

    #[test]
    fn player_errors_never_echo_server_text() {
        for status in ["LOGIN_REQUIRED", "UNPLAYABLE", "unknown-fake"] {
            let reply = json!({ "playabilityStatus": { "status": status, "reason": "https://example.test/?secret=fake" } });
            assert!(!check_playability(&reply).unwrap_err().to_string().contains("fake"));
        }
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
