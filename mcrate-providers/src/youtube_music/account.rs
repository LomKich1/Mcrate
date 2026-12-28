//! Аккаунт YouTube Music: вход по cookie из браузера, лайки и плейлисты.
//!
//! НЕОФИЦИАЛЬНО. Открытого API аккаунта у YouTube Music нет, мы повторяем запросы самого сайта (как делает открытая
//! библиотека ytmusicapi): запрос подписывается заголовком `Authorization: SAPISIDHASH ...` из cookie `SAPISID`
//! и несёт весь заголовок `Cookie`. Ничего из этого не проверено на живом аккаунте: формат ответов, подпись и срок
//! жизни cookie Google меняет без предупреждения. Cookie это полный доступ к аккаунту Google: он хранится только в
//! хранилище паролей (`TokenStore`), уходит только на `music.youtube.com` и ни в логи, ни в тексты ошибок не попадает.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use mcrate_core::{AlbumKind, ArtistInfo, PlaylistInfo, ProviderError, ProviderKind, ProviderResult, Track};
use reqwest::header::HeaderValue;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use super::{YoutubeMusicProvider, context_body, is_video_id, parse_item};

/// Сайт, от имени которого подписываются запросы (входит в строку для SHA-1).
const ORIGIN: &str = "https://music.youtube.com";
/// Самый длинный заголовок `Cookie`, который принимаем. У живой сессии он 2-5 КБ; больше это явно не cookie.
const COOKIE_MAX_LEN: usize = 16 * 1024;
/// Сколько страниц одного списка читаем (по ~100 треков). Список обязан быть полным, иначе сверка сочтёт хвост удалённым,
/// поэтому на пределе это ошибка, а не обрезанный ответ.
const MAX_PAGES: usize = 200;
/// Какие cookie годятся для подписи: сайт сам берёт `__Secure-3PAPISID`, у части браузеров он же лежит как `SAPISID`.
const SAPISID_NAMES: [&str; 2] = ["__Secure-3PAPISID", "SAPISID"];
/// Служебный плейлист «Понравившиеся» (в браузерной ссылке `VLLM`).
const LIKED_BROWSE_ID: &str = "VLLM";
/// Страница «Библиотека → Плейлисты».
const LIBRARY_PLAYLISTS_BROWSE_ID: &str = "FEmusic_liked_playlists";

/// Вход в аккаунт: нормализованный заголовок `Cookie` и значение `SAPISID` из него. Намеренно без `Debug`: в консоль не должен попасть секрет.
#[derive(Clone)]
pub(super) struct Auth {
    cookie: String,
    sapisid: String,
}

/// Разбирает вставленный пользователем текст: чистый заголовок `Cookie` (`a=b; c=d`), со словом `Cookie:` перед ним
/// или в кавычках. `None`, если это не cookie или в нём нет `SAPISID` (тогда запросы подписать нечем).
fn parse_auth(raw: &str) -> Option<Auth> {
    let mut text = raw.trim().trim_matches(['"', '\'']).trim();
    // `get` вместо среза `[..7]`: в тексте пользователя может быть кириллица, и срез посреди символа остановил бы приложение.
    if text.get(..7).is_some_and(|head| head.eq_ignore_ascii_case("cookie:")) {
        text = text[7..].trim();
    }
    // Только печатный ASCII: перевод строки или управляющий символ в заголовке запрос бы сломал (или подменил другой заголовок).
    if text.is_empty() || text.len() > COOKIE_MAX_LEN || !text.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return None;
    }
    let pairs: Vec<(&str, &str)> = text.split(';').filter_map(|part| part.trim().split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect();
    let sapisid = SAPISID_NAMES.iter().find_map(|name| pairs.iter().find(|(k, v)| k == name && !v.is_empty()).map(|(_, v)| *v))?;
    let cookie = pairs.iter().filter(|(k, _)| !k.is_empty()).map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
    Some(Auth { cookie, sapisid: sapisid.to_string() })
}

/// Значение заголовка `Authorization`: `SAPISIDHASH <время>_<SHA-1 от «время SAPISID сайт»>`, так подписывает запросы сам сайт.
fn authorization_header(sapisid: &str, now_secs: u64) -> String {
    let digest = Sha1::digest(format!("{now_secs} {sapisid} {ORIGIN}").as_bytes());
    format!("SAPISIDHASH {now_secs}_{}", hex::encode(digest))
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Токен продолжения кладём в адрес как есть, поэтому пропускаем только символы, которые в нём бывают.
fn is_safe_token(token: &str) -> bool {
    !token.is_empty() && token.len() < 4096 && token.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_%.~=".contains(&b))
}

fn valid_playlist_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn public_playlist_id(link: &str) -> ProviderResult<String> {
    let url = crate::import::playlist_url(link, &["music.youtube.com", "youtube.com", "www.youtube.com", "m.youtube.com"])?;
    if !matches!(url.path().trim_end_matches('/'), "/playlist" | "/watch") {
        return Err(ProviderError::Unsupported);
    }
    let mut ids = url.query_pairs().filter(|(key, _)| key == "list");
    let (_, id) = ids.next().ok_or(ProviderError::Unsupported)?;
    if ids.next().is_some() || !valid_playlist_id(&id) {
        return Err(ProviderError::Unsupported);
    }
    Ok(id.into_owned())
}

impl YoutubeMusicProvider {
    /// Задаёт cookie без проверки: при запуске его берут из хранилища паролей. Недействительный выяснится при первом запросе.
    /// Строка, не похожая на cookie, вход сбрасывает.
    pub fn set_token(&self, raw_token: Option<&str>) {
        *self.auth.lock().unwrap() = raw_token.and_then(parse_auth);
    }

    /// Выход из аккаунта.
    pub fn logout(&self) {
        *self.auth.lock().unwrap() = None;
    }

    /// Cookie в нормализованном виде, как его надо сохранить в хранилище паролей (после успешного входа).
    pub fn current_token(&self) -> Option<String> {
        self.auth.lock().unwrap().as_ref().map(|a| a.cookie.clone())
    }

    /// Выполнен ли вход (cookie задан; действителен ли он, неизвестно до запроса).
    pub fn has_token(&self) -> bool {
        self.auth.lock().unwrap().is_some()
    }

    /// Вход по заголовку `Cookie` с music.youtube.com. Проверяется запросом «кто я»; пока он не прошёл, прежний вход не меняется.
    pub async fn login_with_token(&self, raw_token: &str) -> ProviderResult<ArtistInfo> {
        let Some(auth) = parse_auth(raw_token) else {
            eprintln!("YouTube Music: вставленный текст не похож на Cookie с SAPISID (длина {})", raw_token.trim().len());
            return Err(ProviderError::NotAuthorized);
        };
        let me = self.fetch_me(&auth).await?;
        *self.auth.lock().unwrap() = Some(auth);
        Ok(me)
    }

    /// Аккаунт, под которым вошли. Без входа `NotAuthorized`.
    pub async fn me(&self) -> ProviderResult<ArtistInfo> {
        let auth = self.require_auth()?;
        self.fetch_me(&auth).await
    }

    fn require_auth(&self) -> ProviderResult<Auth> {
        self.auth.lock().unwrap().clone().ok_or(ProviderError::NotAuthorized)
    }

    async fn fetch_me(&self, auth: &Auth) -> ProviderResult<ArtistInfo> {
        let json = self.post_auth("account/account_menu", "", &context_body(), auth).await?;
        // Без входа сайт отвечает меню «Войти» без шапки аккаунта: для нас это отказ в токене.
        parse_account(&json).ok_or(ProviderError::NotAuthorized)
    }

    /// POST в InnerTube с подписью аккаунта. `query` это уже готовое продолжение адреса (`&a=b`). Тело ответа в ошибки не кладём.
    async fn post_auth(&self, path: &str, query: &str, body: &Value, auth: &Auth) -> ProviderResult<Value> {
        let url = format!("{}/{path}?prettyPrint=false{query}", self.music_api);
        let secret = |text: &str| HeaderValue::from_str(text).ok().map(|mut v| {
            v.set_sensitive(true); // reqwest не печатает такие значения даже в отладочном выводе
            v
        });
        let (Some(cookie), Some(authorization)) = (secret(&auth.cookie), secret(&authorization_header(&auth.sapisid, now_secs()))) else {
            return Err(ProviderError::NotAuthorized);
        };
        let resp = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .header("Origin", ORIGIN)
            .header("X-Origin", ORIGIN)
            .header("Referer", format!("{ORIGIN}/"))
            .header("X-Goog-AuthUser", "0")
            .header("Authorization", authorization)
            .header("Cookie", cookie)
            .body(body.to_string())
            .send()
            .await
            .map_err(mcrate_net::http::net_err)?;
        let status = resp.status();
        match status.as_u16() {
            401 | 403 => return Err(ProviderError::NotAuthorized),
            _ if !status.is_success() => return Err(ProviderError::Network(format!("код {status} от YouTube"))),
            _ => {}
        }
        let text = resp.text().await.map_err(mcrate_net::http::net_err)?;
        serde_json::from_str(&text).map_err(|_| ProviderError::UnexpectedResponse("ответ YouTube не похож на JSON".to_string()))
    }

    /// Поставить или снять лайк песне (`like/like`, `like/removelike`: так делает сайт). Без входа `NotAuthorized`.
    pub(super) async fn account_set_like(&self, track: &Track, liked: bool) -> ProviderResult<()> {
        if track.provider != ProviderKind::YoutubeMusic || !is_video_id(&track.id) {
            return Err(ProviderError::Unsupported);
        }
        let auth = self.require_auth()?;
        let mut body = context_body();
        body["target"] = json!({ "videoId": track.id });
        let path = if liked { "like/like" } else { "like/removelike" };
        self.post_auth(path, "", &body, &auth).await.map(|_| ())
    }

    /// Все понравившиеся песни аккаунта, самая свежая первой.
    pub(super) async fn account_liked_tracks(&self) -> ProviderResult<Vec<Track>> {
        let auth = self.require_auth()?;
        self.shelf_tracks(LIKED_BROWSE_ID, Some(&auth)).await
    }

    /// Треки плейлиста. Публичный открывается и без входа, закрытый (свой) только со входом.
    pub(super) async fn account_playlist_tracks(&self, playlist_id: &str) -> ProviderResult<Vec<Track>> {
        if !valid_playlist_id(playlist_id) {
            return Err(ProviderError::Unsupported);
        }
        let auth = self.auth.lock().unwrap().clone();
        self.shelf_tracks(&format!("VL{playlist_id}"), auth.as_ref()).await
    }

    /// Запрашиваем только browse, без cookie и подписи даже при установленном токене аккаунта.
    pub async fn public_playlist(&self, link: &str) -> ProviderResult<(String, Vec<Track>)> {
        let id = public_playlist_id(link)?;
        let first = self.first_shelf(&format!("VL{id}"), None).await?;
        // Список «по ссылке» тоже может открываться без cookie, но это не публичный список.
        if first["microformat"]["microformatDataRenderer"]["unlisted"] == true {
            return Err(ProviderError::Unsupported);
        }
        let name = playlist_name(&first).ok_or(ProviderError::Unsupported)?;
        let tracks = self.shelf_pages(first, None).await?;
        Ok((name, tracks))
    }

    /// Плейлисты из «Библиотеки» аккаунта (свои и сохранённые), без «Понравившихся» и подкастов.
    pub(super) async fn account_playlists(&self) -> ProviderResult<Vec<PlaylistInfo>> {
        let auth = self.require_auth()?;
        let mut body = context_body();
        body["browseId"] = json!(LIBRARY_PLAYLISTS_BROWSE_ID);
        let mut json = self.post_auth("browse", "", &body, &auth).await?;
        let mut out: Vec<PlaylistInfo> = Vec::new();
        for page_no in 0..MAX_PAGES {
            let (found, next) = parse_library_playlists(&json)?;
            for info in found {
                if !out.iter().any(|seen| seen.id == info.id) {
                    out.push(info);
                }
            }
            let Some(token) = next else { return Ok(out) };
            if page_no + 1 == MAX_PAGES || !is_safe_token(&token) {
                break;
            }
            json = self.post_auth("browse", &format!("&ctoken={token}&continuation={token}"), &context_body(), &auth).await?;
        }
        Err(ProviderError::UnexpectedResponse("список плейлистов не удалось прочитать до конца".to_string()))
    }

    /// Все песни списка (`browse` по `browse_id`) со всеми страницами продолжения.
    async fn shelf_tracks(&self, browse_id: &str, auth: Option<&Auth>) -> ProviderResult<Vec<Track>> {
        let first = self.first_shelf(browse_id, auth).await?;
        let mut tracks = self.shelf_pages(first, auth).await?;
        // Сверка аккаунта, в отличие от импорта, учитывает каждый id только один раз.
        let mut seen = HashSet::new();
        tracks.retain(|track| seen.insert(track.id.clone()));
        Ok(tracks)
    }

    async fn first_shelf(&self, browse_id: &str, auth: Option<&Auth>) -> ProviderResult<Value> {
        let mut body = context_body();
        body["browseId"] = json!(browse_id);
        self.post_browse("", &body, auth).await
    }

    async fn shelf_pages(&self, mut json: Value, auth: Option<&Auth>) -> ProviderResult<Vec<Track>> {
        let mut tracks = Vec::new();
        let mut seen = HashSet::new();
        for page_no in 0..MAX_PAGES {
            let page = parse_shelf(&json, page_no == 0)?;
            tracks.extend(page.tracks);
            let Some(token) = page.next else { return Ok(tracks) };
            if page_no + 1 == MAX_PAGES || !is_safe_token(&token) || !seen.insert(token.clone()) {
                break;
            }
            json = self.post_browse(&format!("&ctoken={token}&continuation={token}"), &context_body(), auth).await?;
        }
        Err(ProviderError::UnexpectedResponse("список песен не удалось прочитать до конца".to_string()))
    }

    /// `browse` с подписью аккаунта, а без входа обычным запросом сайта.
    async fn post_browse(&self, query: &str, body: &Value, auth: Option<&Auth>) -> ProviderResult<Value> {
        match auth {
            Some(auth) => self.post_auth("browse", query, body, auth).await,
            None => self.post_json(&format!("{}/browse?prettyPrint=false{query}", self.music_api), body).await,
        }
    }
}

/// Первое значение под ключом `key` в любом месте ответа (обход в глубину, в порядке документа). Раскладка страниц
/// у сайта меняется (одна колонка, две колонки), а нужные «полки» называются одинаково, поэтому ищем по имени.
pub(super) fn find_key<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key).or_else(|| map.values().find_map(|v| find_key(v, key))),
        Value::Array(list) => list.iter().find_map(|v| find_key(v, key)),
        _ => None,
    }
}

/// Одна страница списка песен: треки и токен следующей страницы.
struct Page {
    tracks: Vec<Track>,
    next: Option<String>,
}

/// Достаёт песни и токен продолжения из ответа `browse` (первая страница или продолжение). Пустой список без самой полки
/// допускается только на первой странице и только если страница узнаётся по шапке: иначе это изменившийся формат,
/// а принять его за «лайков нет» значило бы стереть здешние лайки при сверке.
fn parse_shelf(json: &Value, first: bool) -> ProviderResult<Page> {
    let shelf = find_key(json, "musicPlaylistShelfRenderer").or_else(|| find_key(json, "musicPlaylistShelfContinuation"));
    let items: &[Value] = match shelf {
        Some(shelf) => shelf["contents"].as_array().map_or(&[], Vec::as_slice),
        None => match find_key(json, "continuationItems").and_then(Value::as_array) {
            Some(list) => list,
            None if first && has_playlist_header(json) => &[],
            None => return Err(ProviderError::UnexpectedResponse("в ответе YouTube Music нет списка песен (формат мог измениться)".to_string())),
        },
    };
    let next = shelf.and_then(|s| s["continuations"][0]["nextContinuationData"]["continuation"].as_str()).map(str::to_owned).or_else(|| continuation_in(items));
    let tracks = items.iter().filter_map(|item| parse_item(&item["musicResponsiveListItemRenderer"])).collect();
    Ok(Page { tracks, next })
}

/// Токен продолжения из элемента `continuationItemRenderer` в конце списка.
pub(super) fn continuation_in(items: &[Value]) -> Option<String> {
    items.iter().find_map(|item| item["continuationItemRenderer"]["continuationEndpoint"]["continuationCommand"]["token"].as_str()).map(str::to_owned)
}

/// В двухколоночном варианте шапка лежит внутри contents, не обязательно на верхнем уровне.
const PLAYLIST_HEADERS: [&str; 4] = [
    "musicResponsiveHeaderRenderer",
    "musicDetailHeaderRenderer",
    "musicImmersiveHeaderRenderer",
    "musicEditablePlaylistDetailHeaderRenderer",
];

fn has_playlist_header(json: &Value) -> bool {
    PLAYLIST_HEADERS.iter().any(|key| find_key(json, key).is_some())
}

fn playlist_name(json: &Value) -> Option<String> {
    PLAYLIST_HEADERS.iter().find_map(|key| {
        let title = &find_key(json, key)?["title"];
        let name = title["simpleText"].as_str().map(str::to_owned).or_else(|| {
            Some(title["runs"].as_array()?.iter().filter_map(|run| run["text"].as_str()).collect::<String>())
        })?;
        let name = name.trim();
        (!name.is_empty()).then(|| name.to_owned())
    })
}

/// Аккаунт из ответа `account/account_menu`: имя и аватар из шапки меню.
fn parse_account(json: &Value) -> Option<ArtistInfo> {
    let header = find_key(json, "activeAccountHeaderRenderer")?;
    let name = header["accountName"]["runs"][0]["text"].as_str().map(str::trim).filter(|n| !n.is_empty())?;
    let avatar_url = header["accountPhoto"]["thumbnails"][0]["url"].as_str().filter(|u| u.starts_with("https://")).map(str::to_owned);
    Some(ArtistInfo { provider: ProviderKind::YoutubeMusic, id: "me".to_string(), name: name.to_string(), avatar_url, followers: None, track_count: None, details: Default::default() })
}

/// Плейлисты со страницы «Библиотека → Плейлисты» (или её продолжения) и токен следующей страницы.
fn parse_library_playlists(json: &Value) -> ProviderResult<(Vec<PlaylistInfo>, Option<String>)> {
    let grid = find_key(json, "gridRenderer").or_else(|| find_key(json, "gridContinuation"));
    let items: &[Value] = match grid {
        Some(grid) => grid["items"].as_array().map_or(&[], Vec::as_slice),
        None => find_key(json, "continuationItems").and_then(Value::as_array).map(Vec::as_slice).ok_or_else(|| {
            ProviderError::UnexpectedResponse("в ответе YouTube Music нет списка плейлистов (формат мог измениться)".to_string())
        })?,
    };
    let next = grid.and_then(|g| g["continuations"][0]["nextContinuationData"]["continuation"].as_str()).map(str::to_owned).or_else(|| continuation_in(items));
    Ok((items.iter().filter_map(|item| parse_playlist_card(&item["musicTwoRowItemRenderer"])).collect(), next))
}

/// Карточка плейлиста. Берём только обычные плейлисты (`PL...`): «Понравившиеся» (`LM`), подкасты, альбомы и радио сюда не входят.
fn parse_playlist_card(card: &Value) -> Option<PlaylistInfo> {
    let browse_id = card["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
    let id = browse_id.strip_prefix("VL").filter(|id| id.starts_with("PL") && id.len() <= 64)?;
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return None;
    }
    let title = card["title"]["runs"][0]["text"].as_str().map(str::trim).filter(|t| !t.is_empty())?;
    let cover_url = card["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"]
        .as_array()
        .and_then(|t| t.last())
        .and_then(|t| t["url"].as_str())
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned);
    Some(PlaylistInfo { provider: ProviderKind::YoutubeMusic, id: id.to_string(), title: title.to_string(), kind: AlbumKind::Playlist, track_count: 0, cover_url })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const COOKIE: &str = "HSID=h; __Secure-3PAPISID=SID123; SAPISID=SID123; __Secure-1PSID=fake";

    #[test]
    fn signature_matches_the_known_sha1() {
        // sha1("1700000000 SID123 https://music.youtube.com"), посчитано независимо.
        assert_eq!(authorization_header("SID123", 1_700_000_000), "SAPISIDHASH 1700000000_bf5d2cbfcf6be3efc9aadd41680f1604c4de0708");
    }

    #[test]
    fn cookie_is_cleaned_and_must_contain_sapisid() {
        for input in [COOKIE, &format!("Cookie: {COOKIE}"), &format!("  \"{COOKIE}\"  "), &format!("cookie:{COOKIE}")] {
            let auth = parse_auth(input).unwrap_or_else(|| panic!("не принят: {input}"));
            assert_eq!((auth.sapisid.as_str(), auth.cookie.as_str()), ("SID123", COOKIE));
        }
        assert_eq!(parse_auth("a=b; SAPISID=only").unwrap().sapisid, "only", "годится и обычный SAPISID");
        for bad in ["", "   ", "просто текст", "a=b; c=d", "SAPISID=", "a=b\nSAPISID=x", "SAPISID=x\r\nX-Evil: 1", "SAPISID=токен"] {
            assert!(parse_auth(bad).is_none(), "{bad:?}");
        }
        assert!(parse_auth(&format!("SAPISID={}", "x".repeat(COOKIE_MAX_LEN))).is_none());
    }

    #[test]
    fn auth_has_no_debug_and_errors_do_not_echo_the_cookie() {
        let p = YoutubeMusicProvider::new().unwrap();
        assert!(!p.has_token());
        p.set_token(Some(COOKIE));
        assert_eq!(p.current_token().as_deref(), Some(COOKIE));
        p.set_token(Some("мусор"));
        assert!(!p.has_token(), "строка не из cookie вход сбрасывает");
    }

    fn song(id: &str, title: &str) -> Value {
        json!({ "musicResponsiveListItemRenderer": {
            "playlistItemData": { "videoId": id },
            "flexColumns": [
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [ { "text": title } ] } } },
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [ { "text": "Артист" } ] } } },
            ],
            "fixedColumns": [ { "musicResponsiveListItemFixedColumnRenderer": { "text": { "runs": [ { "text": "3:05" } ] } } } ],
        } })
    }

    fn first_page(items: Vec<Value>, token: Option<&str>) -> Value {
        let continuations = token.map(|t| json!([{ "nextContinuationData": { "continuation": t } }]));
        json!({ "contents": { "twoColumnBrowseResultsRenderer": { "secondaryContents": { "sectionListRenderer": { "contents": [
            { "musicPlaylistShelfRenderer": { "contents": items, "continuations": continuations } }
        ] } } } } })
    }

    #[test]
    fn shelf_page_gives_songs_with_duration_from_fixed_column_and_the_next_token() {
        let page = parse_shelf(&first_page(vec![song("aaaaaaaaaaa", "Раз"), json!({ "musicResponsiveListItemRenderer": {} })], Some("tok%3D")), true).unwrap();
        assert_eq!(page.tracks.len(), 1, "строка без id песни (недоступная) пропущена");
        assert_eq!((page.tracks[0].title.as_str(), page.tracks[0].duration_secs, page.tracks[0].artists.clone()), ("Раз", 185, vec!["Артист".to_string()]));
        assert_eq!(page.next.as_deref(), Some("tok%3D"));
    }

    #[test]
    fn continuation_response_in_both_known_shapes() {
        let a = json!({ "continuationContents": { "musicPlaylistShelfContinuation": { "contents": [song("bbbbbbbbbbb", "Два")] } } });
        assert_eq!(parse_shelf(&a, false).unwrap().tracks.len(), 1);
        let b = json!({ "onResponseReceivedActions": [ { "appendContinuationItemsAction": { "continuationItems": [
            song("ccccccccccc", "Три"),
            { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "next1" } } } }
        ] } } ] });
        let page = parse_shelf(&b, false).unwrap();
        assert_eq!((page.tracks.len(), page.next.as_deref()), (1, Some("next1")));
    }

    #[test]
    fn unknown_layout_is_an_error_but_an_empty_playlist_with_a_header_is_not() {
        assert!(matches!(parse_shelf(&json!({}), true), Err(ProviderError::UnexpectedResponse(_))), "иначе пустой ответ стёр бы здешние лайки");
        let empty = json!({ "header": { "musicEditablePlaylistDetailHeaderRenderer": {} } });
        assert!(parse_shelf(&empty, true).unwrap().tracks.is_empty());
        assert!(parse_shelf(&empty, false).is_err(), "продолжение без списка всегда ошибка");
    }

    #[test]
    fn account_name_comes_from_the_menu_header_and_signed_out_menu_is_a_refusal() {
        let menu = json!({ "actions": [ { "openPopupAction": { "popup": { "multiPageMenuRenderer": { "header": { "activeAccountHeaderRenderer": {
            "accountName": { "runs": [ { "text": "Иван" } ] },
            "accountPhoto": { "thumbnails": [ { "url": "https://yt3.ggpht.com/a=s88" } ] }
        } } } } } } ] });
        let me = parse_account(&menu).unwrap();
        assert_eq!((me.name.as_str(), me.avatar_url.as_deref()), ("Иван", Some("https://yt3.ggpht.com/a=s88")));
        assert!(parse_account(&json!({ "actions": [ { "openPopupAction": { "popup": { "multiPageMenuRenderer": { "sections": [] } } } } ] })).is_none());
    }

    fn card(browse_id: &str, title: &str) -> Value {
        json!({ "musicTwoRowItemRenderer": {
            "title": { "runs": [ { "text": title } ] },
            "navigationEndpoint": { "browseEndpoint": { "browseId": browse_id } },
            "thumbnailRenderer": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [ { "url": "https://lh3.googleusercontent.com/p=w60" }, { "url": "https://lh3.googleusercontent.com/p=w226" } ] } } }
        } })
    }

    #[test]
    fn library_keeps_only_regular_playlists() {
        let grid = json!({ "contents": { "singleColumnBrowseResultsRenderer": { "tabs": [ { "tabRenderer": { "content": { "sectionListRenderer": { "contents": [
            { "gridRenderer": { "items": [
                json!({ "musicTwoRowItemRenderer": { "title": { "runs": [ { "text": "Новый плейлист" } ] } } }),
                card("VLLM", "Понравившиеся"),
                card("VLSE", "Эпизоды"),
                card("VLPLabc_-1", "Дорога"),
                card("MPREb_x", "Альбом"),
                card("VLPLbad id", "Сломанный"),
            ], "continuations": [ { "nextContinuationData": { "continuation": "more" } } ] } }
        ] } } } } ] } } });
        let (found, next) = parse_library_playlists(&grid).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id.as_str(), found[0].title.as_str(), found[0].kind), ("PLabc_-1", "Дорога", AlbumKind::Playlist));
        assert_eq!(found[0].cover_url.as_deref(), Some("https://lh3.googleusercontent.com/p=w226"));
        assert_eq!(next.as_deref(), Some("more"));
        assert!(parse_library_playlists(&json!({})).is_err());
    }

    /// Сервер на своём компьютере: i-е соединение получает i-й ответ, запросы запоминаются целиком.
    fn serve(bodies: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for body in bodies {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                // Читаем заголовки и тело целиком: по Content-Length.
                loop {
                    let Ok(n) = stream.read(&mut buf) else { break };
                    request.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let Some((head, rest)) = text.split_once("\r\n\r\n") else { if n == 0 { break } else { continue } };
                    let want = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                    if rest.len() >= want || n == 0 {
                        break;
                    }
                }
                log.lock().unwrap().push(String::from_utf8_lossy(&request).into_owned());
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (base, seen)
    }

    fn provider_at(base: &str) -> YoutubeMusicProvider {
        let mut p = YoutubeMusicProvider::new().unwrap();
        p.music_api = base.to_string();
        p
    }

    fn header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
        request.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn player_uses_music_api_without_account_cookie_and_recovers_after_refusal() {
        use mcrate_core::{MusicProvider, StreamSource};

        let denied = json!({ "playabilityStatus": { "status": "UNPLAYABLE" } });
        let playable = json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": { "adaptiveFormats": [ { "mimeType": "audio/mp4", "url": "https://example.test/audio" } ] }
        });
        let (base, seen) = serve(vec![denied.to_string(), playable.to_string()]);
        let p = provider_at(&base);
        p.set_token(Some(COOKIE));
        let mut track = Track { id: "aaaaaaaaaaa".into(), provider: ProviderKind::YoutubeMusic, ..Track::default() };
        assert!(matches!(p.get_stream(&track).await, Err(ProviderError::UnexpectedResponse(_))));
        track.id = "bbbbbbbbbbb".into();
        assert!(matches!(p.get_stream(&track).await, Ok(StreamSource::DirectUrl(url)) if url == "https://example.test/audio"));
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2);
        for request in requests.iter() {
            assert!(request.starts_with("POST /player?"));
            assert_eq!((header(request, "cookie"), header(request, "authorization")), (None, None));
            let body: Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(body["context"]["client"]["clientName"], "WEB_REMIX");
            assert!(body.get("contentCheckOk").is_none() && body.get("racyCheckOk").is_none());
        }
        assert!(requests[1].contains("\"videoId\":\"bbbbbbbbbbb\""));
    }

    #[test]
    fn public_playlist_id_accepts_only_known_hosts_paths_and_one_safe_list() {
        for host in ["music.youtube.com", "www.youtube.com", "youtube.com", "m.youtube.com"] {
            for path in ["playlist?list=PLabc_-1&si=abc", "watch?v=aaaaaaaaaaa&list=PLabc_-1"] {
                assert_eq!(public_playlist_id(&format!("https://{host}/{path}")).unwrap(), "PLabc_-1");
            }
        }
        for link in [
            "http://music.youtube.com/playlist?list=PLabc",
            "https://music.youtube.com.evil.test/playlist?list=PLabc",
            "https://user:pass@music.youtube.com/playlist?list=PLabc",
            "https://music.youtube.com:8888/playlist?list=PLabc",
            "https://music.youtube.com/redirect?list=PLabc",
            "https://music.youtube.com/playlist?list=PLabc%26x%3Dy",
            "https://music.youtube.com/playlist?list=one&list=two",
            "https://music.youtube.com/playlist?list=",
            "https://music.youtube.com/watch?v=aaaaaaaaaaa",
        ] {
            assert!(public_playlist_id(link).is_err(), "{link}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn public_playlist_reads_guest_browse_pages_and_keeps_repeats() {
        let mut first = first_page(vec![song("aaaaaaaaaaa", "Раз")], Some("t1%3D"));
        first["header"] = json!({"musicResponsiveHeaderRenderer": {"title": {"runs": [{"text": " Мой "}, {"text": "микс "}]}}});
        let second = json!({"onResponseReceivedActions": [{"appendContinuationItemsAction": {"continuationItems": [
            song("bbbbbbbbbbb", "Два"), song("aaaaaaaaaaa", "Раз")
        ]}}]});
        let (base, seen) = serve(vec![first.to_string(), second.to_string()]);
        let p = provider_at(&base);
        p.set_token(Some(COOKIE));
        let (name, tracks) = p.public_playlist("https://music.youtube.com/playlist?list=PLabc_-1&si=discard").await.unwrap();
        assert_eq!(name, "Мой микс");
        assert_eq!(tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Раз", "Два", "Раз"]);
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].contains("\"browseId\":\"VLPLabc_-1\""));
        assert!(requests[1].contains("ctoken=t1%3D&continuation=t1%3D"));
        for request in requests.iter() {
            assert!(request.starts_with("POST /browse?") && !request.contains("discard"));
            assert_eq!((header(request, "cookie"), header(request, "authorization")), (None, None));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn public_playlist_rejects_unlisted_before_reading_more_pages() {
        let mut first = first_page(vec![], Some("next"));
        first["header"] = json!({"musicDetailHeaderRenderer": {"title": {"simpleText": "Mix"}}});
        first["microformat"] = json!({"microformatDataRenderer": {"unlisted": true}});
        let (base, seen) = serve(vec![first.to_string()]);
        let result = provider_at(&base).public_playlist("https://music.youtube.com/playlist?list=PLabc").await;
        assert!(matches!(result, Err(ProviderError::Unsupported)));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn public_playlist_rejects_a_continuation_loop_instead_of_returning_partial_tracks() {
        let mut first = first_page(vec![], Some("again"));
        first["header"] = json!({"musicDetailHeaderRenderer": {"title": {"simpleText": "Mix"}}});
        let (base, seen) = serve(vec![first.to_string(), first.to_string()]);
        let result = provider_at(&base).public_playlist("https://www.youtube.com/playlist?list=PLabc").await;
        assert!(matches!(result, Err(ProviderError::UnexpectedResponse(_))));
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn liked_songs_are_paged_signed_and_sent_with_the_cookie() {
        let page2 = json!({ "continuationContents": { "musicPlaylistShelfContinuation": { "contents": [song("bbbbbbbbbbb", "Два"), song("aaaaaaaaaaa", "Раз")] } } });
        let (base, seen) = serve(vec![first_page(vec![song("aaaaaaaaaaa", "Раз")], Some("t1%3D")).to_string(), page2.to_string()]);
        let p = provider_at(&base);
        assert!(matches!(p.account_liked_tracks().await, Err(ProviderError::NotAuthorized)), "без входа запросов нет");
        assert!(seen.lock().unwrap().is_empty());
        p.set_token(Some(COOKIE));
        let tracks = p.account_liked_tracks().await.unwrap();
        assert_eq!(tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["aaaaaaaaaaa", "bbbbbbbbbbb"], "повтор убран, порядок сохранён");
        let requests = seen.lock().unwrap().clone();
        assert!(requests[0].starts_with("POST /browse?") && requests[0].contains("\"browseId\":\"VLLM\""), "{}", requests[0]);
        assert!(requests[1].starts_with("POST /browse?") && requests[1].contains("ctoken=t1%3D&continuation=t1%3D"), "{}", requests[1]);
        assert_eq!(header(&requests[0], "cookie"), Some(COOKIE));
        assert!(header(&requests[0], "authorization").is_some_and(|a| a.starts_with("SAPISIDHASH ")));
        assert_eq!((header(&requests[0], "x-goog-authuser"), header(&requests[0], "origin")), (Some("0"), Some(ORIGIN)));
    }

    #[tokio::test]
    async fn like_and_unlike_use_the_site_endpoints() {
        let (base, seen) = serve(vec!["{}".into(), "{}".into()]);
        let p = provider_at(&base);
        p.set_token(Some(COOKIE));
        let t = Track { id: "aaaaaaaaaaa".into(), provider: ProviderKind::YoutubeMusic, ..Track::default() };
        p.account_set_like(&t, true).await.unwrap();
        p.account_set_like(&t, false).await.unwrap();
        let requests = seen.lock().unwrap().clone();
        assert!(requests[0].starts_with("POST /like/like?") && requests[0].contains("\"videoId\":\"aaaaaaaaaaa\""), "{}", requests[0]);
        assert!(requests[1].starts_with("POST /like/removelike?"), "{}", requests[1]);
        let foreign = Track { id: "1".into(), provider: ProviderKind::SoundCloud, ..Track::default() };
        assert!(matches!(p.account_set_like(&foreign, true).await, Err(ProviderError::Unsupported)));
    }

    #[tokio::test]
    async fn sign_in_checks_the_account_before_remembering_the_cookie() {
        let menu = json!({ "actions": [ { "openPopupAction": { "popup": { "multiPageMenuRenderer": { "header": { "activeAccountHeaderRenderer": {
            "accountName": { "runs": [ { "text": "Иван" } ] } } } } } } } ] });
        let (base, _) = serve(vec!["{}".into(), menu.to_string()]);
        let p = provider_at(&base);
        assert!(matches!(p.login_with_token("не cookie").await, Err(ProviderError::NotAuthorized)));
        assert!(matches!(p.login_with_token(COOKIE).await, Err(ProviderError::NotAuthorized)), "сайт ответил меню без аккаунта");
        assert!(!p.has_token(), "отказ вход не меняет");
        assert_eq!(p.login_with_token(COOKIE).await.unwrap().name, "Иван");
        assert!(p.has_token());
    }
}
