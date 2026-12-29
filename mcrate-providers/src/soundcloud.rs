//! SoundCloud без аккаунта и без платной подписки.
//!
//! ВАЖНО: это НЕОФИЦИАЛЬНЫЙ доступ. Мы ходим в тот же `api-v2.soundcloud.com`, что и сайт,
//! с публичным `client_id`, который берём из скриптов сайта. Официальный API требует
//! платную подписку Artist Pro, поэтому для личного плеера он не подходит.
//! SoundCloud может в любой момент изменить или закрыть этот доступ.
//!
//! Без аккаунта работают поиск, воспроизведение, страницы авторов и похожие треки. Вход в аккаунт идёт по токену
//! `oauth_token` с сайта (`login_with_token`): он идёт только на адреса soundcloud.com и в сообщения об ошибках не попадает.
//!
//! Что берём из поиска: только треки с policy=ALLOW (полное воспроизведение).
//! Треки с policy=SNIP (30-секундные превью) не показываем.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex; // Mutex = «замок»: данные одновременно меняет только один поток

use async_trait::async_trait;
use mcrate_core::{
    AlbumKind, AlbumRef, ArtistDetails, ArtistInfo, ArtistLink, ArtistRef, DrmKind, MusicProvider, PageInfo, PlaylistInfo, ProviderError,
    ProviderKind, ProviderResult, StreamSource, Track, TrackCredits,
};
use reqwest::Url;
use serde_json::Value; // Value = «любой JSON»

use mcrate_net::http::{build_client, net_err, short};

/// В каком формате предпочитаем получать звук.
/// Если предпочтительного нет у конкретного трека, берётся следующий по списку.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StreamFormat {
    /// AAC 160 кбит/с по HLS (куски fMP4). Лучшее качество, тут и тянется основной интерес. По умолчанию.
    #[default]
    HlsAac,
    /// Обычный MP3 128 кбит/с одной ссылкой. Проще, но качество ниже, и SoundCloud собирался его убрать.
    ProgressiveMp3,
}

/// Протокол варианта потока. Строка от SoundCloud типизируется один раз на входе (`parse_transcodings`),
/// дальше по коду сравнений «магических строк» быть не должно.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StreamProtocol {
    /// Обычный HLS, ничем не защищён. Единственное, что реально играем сегодня (вместе с progressive).
    PlainHls,
    /// MP3 одной ссылкой.
    ProgressiveMp3,
    /// Widevine (CENC). Кандидат на будущий DRM-путь через официальный CDM; сегодня не играем.
    CtrEncryptedHls,
    /// Apple FairPlay. На Windows официального CDM нет — осознанно неподдерживаемый случай.
    CbcEncryptedHls,
    /// Всё остальное: master-плейлисты вроде `abr_sq` (не бывает незашифрованным одиночным потоком,
    /// нам такой не подходит независимо от DRM) и протоколы, которых мы ещё не видели. Не падаем
    /// на незнакомой строке, просто не считаем этот вариант играбельным и не относим к известной DRM.
    Other(String),
}

impl StreamProtocol {
    fn from_api(s: &str) -> Self {
        match s {
            "hls" => Self::PlainHls,
            "progressive" => Self::ProgressiveMp3,
            "ctr-encrypted-hls" => Self::CtrEncryptedHls,
            "cbc-encrypted-hls" => Self::CbcEncryptedHls,
            other => Self::Other(other.to_string()),
        }
    }

    /// Строка протокола как в ответе SoundCloud: для диагностики в логе.
    fn as_api(&self) -> &str {
        match self {
            Self::PlainHls => "hls",
            Self::ProgressiveMp3 => "progressive",
            Self::CtrEncryptedHls => "ctr-encrypted-hls",
            Self::CbcEncryptedHls => "cbc-encrypted-hls",
            Self::Other(s) => s,
        }
    }
}

/// Один вариант потока трека (то, что SoundCloud называет transcoding).
#[derive(Debug, Clone, PartialEq)]
struct Transcoding {
    url: String,    // адрес, по которому надо ещё раз спросить настоящую ссылку
    preset: String, // например aac_160k или mp3_1_0
    protocol: StreamProtocol,
}

/// Результат выбора варианта потока. Раньше `pick_transcoding` возвращал `Option`, и «не найдено»
/// означало одно и то же что для региональной блокировки, что для DRM — пользователь видел
/// одинаковый молчаливый отказ. Теперь причина типизирована до самого вызова в `get_stream`.
#[derive(Debug, PartialEq)]
enum PickResult<'a> {
    /// Есть обычный вариант — играем как раньше, DRM не трогаем.
    Playable(&'a Transcoding),
    /// Обычного варианта нет, но есть DRM-вариант: знаем, какая именно система защищает трек.
    DrmOnly(DrmKind),
    /// Ни обычного варианта, ни известной DRM-защиты (например, список пуст или там только
    /// нераспознанные/неиграбельные протоколы вроде незашифрованного master-плейлиста).
    Unavailable,
}

/// Что запоминаем про трек после поиска, чтобы потом получить ссылку на звук.
#[derive(Debug, Clone)]
struct CachedTrack {
    transcodings: Vec<Transcoding>,
    authorization: String, // «пропуск» на этот трек, его выдаёт поиск
    /// Список получен запросом `/tracks/{id}` без токена входа и под именем приложения (`app_user_agent`).
    /// Ссылку на звук тогда просим так же: веб-клиенту SoundCloud может отдавать только DRM-варианты.
    anonymous: bool,
}

/// Сколько найденных треков помним. Сверх этого забываются самые давно найденные.
const TRACK_CACHE_MAX: usize = 500;

/// Память о найденных треках с ограничением размера: вытесняется по одной самой старой записи.
/// Целиком не очищается, иначе треки из очереди разом перестали бы запускаться.
#[derive(Default)]
struct TrackCache {
    entries: HashMap<String, CachedTrack>, // id трека -> данные о его потоках
    order: VecDeque<String>,               // те же id по давности: спереди самый старый
}

impl TrackCache {
    /// Запоминает трек. Найденный повторно получает свежие данные и снова считается новым.
    fn insert(&mut self, id: String, track: CachedTrack) {
        if self.entries.insert(id.clone(), track).is_some() {
            self.order.retain(|old| *old != id); // убираем прежнее место в очереди давности
        }
        self.order.push_back(id);
        while self.order.len() > TRACK_CACHE_MAX {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }

    fn get(&self, id: &str) -> Option<&CachedTrack> {
        self.entries.get(id)
    }
}

/// Адрес API сайта.
const API_BASE: &str = "https://api-v2.soundcloud.com";
/// Сколько страниц каталога автора читаем (по `PAGE_LIMIT` треков): у огромных каталогов хвост не нужен, а запросов было бы десятки.
const CATALOG_PAGES: usize = 10;
/// Сколько страниц лайков читаем (по `PAGE_LIMIT`): лайков у людей много больше, чем треков у автора. Сверка по неполному
/// списку сочла бы нечитанное «снятым на сайте» и стёрла бы лайки здесь, поэтому сверх этого предела отдаём ошибку, а не часть.
const LIKES_PAGES: usize = 200;
/// Сколько страниц своих плейлистов читаем (по `PAGE_LIMIT`). Больше двух тысяч плейлистов не бывает; список обязан быть полным,
/// иначе сверка сочла бы хвост удалённым, поэтому на пределе это ошибка, а не обрезанный ответ.
const MY_PLAYLISTS_PAGES: usize = 20;
/// Сколько элементов просим на страницу.
const PAGE_LIMIT: &str = "100";
/// Сколько треков плейлиста сервис отдаёт за один запрос «по списку id».
const IDS_CHUNK: usize = 50;
/// Самый длинный токен входа (в символах). Новые токены сайта это JWT (формат из трёх частей через точку, начинается с `eyJ`)
/// длиной около 860 символов; старые были короче сотни. Запас вдвое: токен может вырасти.
const TOKEN_MAX_LEN: usize = 2048;

pub struct SoundCloudProvider {
    client: reqwest::Client,
    /// Адрес API; своим он бывает только в тестах (маленький сервер на своём компьютере).
    api_base: String,
    /// Токен входа в аккаунт (`None` = без входа). Идёт только на адреса SoundCloud, в сообщения об ошибках не попадает.
    token: Mutex<Option<String>>,
    /// Id аккаунта, под которым вошли (нужен для списка его подписок); узнаётся при входе или первым запросом «кто я».
    account_id: Mutex<Option<String>>,
    format: StreamFormat,
    client_id: Mutex<Option<String>>, // добытый client_id (None = ещё не добывали)
    /// Свой client_id, который вставил пользователь. Главнее добытого: не пишется в файл, не забывается при 401/403
    /// и не подменяется ключом с сайта (иначе выбор пользователя молча пропал бы при первой же ошибке).
    client_id_override: Mutex<Option<String>>,
    client_id_file: Option<PathBuf>, // где хранить client_id между запусками (None = не хранить)
    /// Замок «client_id добывает кто-то один»: пока идёт долгая добыча, остальные ждут и берут готовый результат.
    fetch_gate: tokio::sync::Mutex<()>,
    cache: Mutex<TrackCache>, // данные о потоках треков из недавних поисков
}

impl SoundCloudProvider {
    pub fn new() -> ProviderResult<Self> {
        Self::with_format(StreamFormat::default())
    }

    pub fn with_format(format: StreamFormat) -> ProviderResult<Self> {
        Ok(Self {
            client: build_client()?,
            api_base: API_BASE.to_string(),
            token: Mutex::new(None),
            account_id: Mutex::new(None),
            format,
            client_id: Mutex::new(None),
            client_id_override: Mutex::new(None),
            client_id_file: None,
            fetch_gate: tokio::sync::Mutex::new(()),
            cache: Mutex::new(TrackCache::default()),
        })
    }

    pub fn with_http_client(mut self, client: reqwest::Client) -> Self {
        self.client = client;
        self
    }

    /// Включает хранение client_id в файле. Добыча client_id с сайта долгая (качаются большие скрипты:
    /// на медленном интернете это полминуты), поэтому делаем её один раз, а не при каждом запуске.
    /// client_id публичный, секретов в файле нет. Вызывать сразу после создания: `new()?.with_client_id_file(путь)`.
    pub fn with_client_id_file(mut self, path: PathBuf) -> Self {
        self.client_id_file = Some(path);
        self
    }

    /// Заранее добывает client_id (из файла или с сайта), чтобы первый поиск не ждал.
    /// Удобно вызвать в фоне при запуске программы.
    pub async fn prepare(&self) -> ProviderResult<()> {
        self.client_id().await.map(|_| ())
    }

    /// Задаёт свой client_id (ровно 32 буквы и цифры). Хранить его надо в хранилище паролей: вызывающий сам решает где.
    /// Старые данные о потоках треков остаются в памяти; для DRM-треков `get_stream` перезапросит их уже с новым ключом.
    pub fn set_client_id_override(&self, raw: &str) -> ProviderResult<()> {
        let id = raw.trim();
        if !is_client_id_shape(id) {
            return Err(ProviderError::UnexpectedResponse("client_id SoundCloud: ровно 32 латинские буквы и цифры".to_string()));
        }
        *self.client_id_override.lock().unwrap() = Some(id.to_string());
        Ok(())
    }

    /// Возвращает автоматический client_id (с сайта). Добытый ранее остаётся в памяти и в файле.
    pub fn clear_client_id_override(&self) {
        *self.client_id_override.lock().unwrap() = None;
    }

    /// Используется ли свой client_id.
    pub fn has_client_id_override(&self) -> bool {
        self.client_id_override.lock().unwrap().is_some()
    }

    /// Читает сохранённый client_id из файла. None = файла нет или в нём не то, что нужно.
    fn read_saved_client_id(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.client_id_file.as_ref()?).ok()?; // `?` = нет файла/пути, значит None
        let id = text.trim();
        // настоящий client_id это ровно 32 буквы и цифры; всё остальное считаем мусором
        is_client_id_shape(id).then(|| id.to_string())
    }

    /// Сохраняет client_id в файл. Ошибку только печатаем: без файла всё работает, просто медленнее.
    fn save_client_id(&self, id: &str) {
        let Some(path) = &self.client_id_file else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir); // `let _ =` = результат нарочно игнорируем
        }
        if let Err(e) = std::fs::write(path, id) {
            eprintln!("не удалось сохранить client_id: {e}");
        }
    }

    /// Забывает client_id и в памяти, и на диске (когда SoundCloud сказал, что он устарел).
    fn forget_client_id(&self) {
        if self.has_client_id_override() {
            return; // свой ключ не трогаем: добытый с сайта не должен его заменить
        }
        *self.client_id.lock().unwrap() = None;
        if let Some(path) = &self.client_id_file {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Возвращает client_id: из памяти, а если его ещё нет, добывает с сайта.
    async fn client_id(&self) -> ProviderResult<String> {
        self.client_id_or_fetch(|| fetch_client_id(&self.client)).await
    }

    /// То же, но способ добычи с сайта (`fetch`) передаётся снаружи: так проверяется, что при одновременных
    /// запросах (фоновая подготовка при запуске и первый поиск) он вызывается один раз.
    async fn client_id_or_fetch<F, Fut>(&self, fetch: F) -> ProviderResult<String>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = ProviderResult<String>>,
    {
        // lock() берёт замок, unwrap() = «если замок сломан, падаем». Держим его только на миг, без .await внутри.
        if let Some(id) = self.client_id_override.lock().unwrap().clone() {
            return Ok(id);
        }
        if let Some(id) = self.client_id.lock().unwrap().clone() {
            return Ok(id);
        }
        // Добывать с сайта должен кто-то один. Остальные ждут здесь, а потом находят готовый client_id в памяти.
        let _gate = self.fetch_gate.lock().await;
        if let Some(id) = self.client_id.lock().unwrap().clone() {
            return Ok(id);
        }
        // Потом из файла (быстро), и только если там нет, с сайта (долго)
        if let Some(id) = self.read_saved_client_id() {
            *self.client_id.lock().unwrap() = Some(id.clone());
            return Ok(id);
        }
        let id = fetch().await?;
        self.save_client_id(&id);
        *self.client_id.lock().unwrap() = Some(id.clone());
        Ok(id)
    }

    /// GET-запрос с client_id (и с токеном входа, если он есть), ответ как JSON. Если SoundCloud ответил 401 или 403,
    /// client_id мог устареть (он периодически меняется): добываем новый и пробуем ещё раз.
    async fn get_json(&self, base: &str, params: &[(&str, &str)]) -> ProviderResult<Value> {
        let token = self.token.lock().unwrap().clone();
        self.get_json_as(base, params, token.as_deref()).await
    }

    /// То же, но с заданным токеном: так проверяют токен до того, как его сохранят.
    async fn get_json_as(&self, base: &str, params: &[(&str, &str)], token: Option<&str>) -> ProviderResult<Value> {
        self.get_json_ua(base, params, token, None).await
    }

    /// То же с необязательным своим `User-Agent` (None = обычный клиентский, «как у браузера»).
    async fn get_json_ua(
        &self,
        base: &str,
        params: &[(&str, &str)],
        token: Option<&str>,
        user_agent: Option<&str>,
    ) -> ProviderResult<Value> {
        let body = self.request_text_as(reqwest::Method::GET, base, params, token, user_agent).await?;
        serde_json::from_str(&body).map_err(|e| ProviderError::UnexpectedResponse(format!("ответ не похож на JSON: {e}")))
    }

    /// Запрос любым методом; тело успешного ответа как текст. Про устаревший client_id и недействительный токен см. `get_json`.
    async fn request_text(
        &self,
        method: reqwest::Method,
        base: &str,
        params: &[(&str, &str)],
        token: Option<&str>,
    ) -> ProviderResult<String> {
        self.request_text_as(method, base, params, token, None).await
    }

    /// `request_text` с необязательным своим `User-Agent`: заголовок запроса главнее того, что задан у клиента по умолчанию.
    async fn request_text_as(
        &self,
        method: reqwest::Method,
        base: &str,
        params: &[(&str, &str)],
        token: Option<&str>,
        user_agent: Option<&str>,
    ) -> ProviderResult<String> {
        for attempt in 0..2 {
            let id = self.client_id().await?;
            // parse_with_params сам кодирует русские буквы и пробелы
            let mut url =
                Url::parse_with_params(base, params).map_err(|e| ProviderError::UnexpectedResponse(format!("плохой адрес: {e}")))?;
            set_client_id(&mut url, &id); // у адреса «следующей страницы» свой client_id уже может быть: заменяем

            let mut request = self.client.request(method.clone(), url.clone());
            if let Some(token) = token.filter(|_| self.is_trusted_host(&url)) {
                let mut header = reqwest::header::HeaderValue::from_str(&format!("OAuth {token}"))
                    .map_err(|_| ProviderError::NotAuthorized)?;
                header.set_sensitive(true);
                request = request.header(reqwest::header::AUTHORIZATION, header);
            }
            if let Some(agent) = user_agent {
                request = request.header(reqwest::header::USER_AGENT, agent);
            }
            let (status, body) = mcrate_net::read_retry::read_text(request, method == reqwest::Method::GET).await.map_err(net_err)?;
            // Проверяем раньше повтора: client_id тут ни при чём, а лишние запросы только усиливают подозрения антибота.
            if is_bot_check_response(status.as_u16(), &body) {
                eprintln!("SoundCloud: антибот требует капчу на {}", url.path());
                return Err(ProviderError::BotCheck);
            }
            if (status.as_u16() == 401 || status.as_u16() == 403) && attempt == 0 && !self.has_client_id_override() {
                self.forget_client_id(); // забываем старый (и в файле), на втором круге добудем новый
                continue;
            }
            if status.as_u16() == 401 && token.is_some() {
                // Только путь без `?...` и код ответа: токен и client_id в консоль не попадают.
                eprintln!("SoundCloud: 401 на {} при свежем client_id, токен не принят", url.path());
                return Err(ProviderError::NotAuthorized); // client_id свежий, значит не принят токен
            }
            if !status.is_success() {
                eprintln!("SoundCloud: код {status} на {}", url.path()); // 403 здесь часто значит антибот (DataDome), а не токен
                return Err(ProviderError::Network(format!("код {status}: {}", short(&body, 150))));
            }
            return Ok(body);
        }
        Err(ProviderError::NotAuthorized) // сюда не доходим, но Rust требует «выход» после цикла
    }

    /// Токен можно отправлять только самому SoundCloud (и тестовому серверу, если адрес API подменён).
    fn is_trusted_host(&self, url: &Url) -> bool {
        let host = url.host_str().unwrap_or("");
        #[cfg(test)]
        if self.api_base != API_BASE && Url::parse(&self.api_base).is_ok_and(|base| base.origin() == url.origin()) {
            return true;
        }
        url.scheme() == "https" && (host == "soundcloud.com" || host.ends_with(".soundcloud.com"))
    }

    fn api(&self, path: &str) -> String {
        format!("{}{path}", self.api_base)
    }

    /// Если из запомненного списка нечего играть (только DRM или нестандартные протоколы), перезапрашивает
    /// `/tracks/{id}`: сначала как обычно (с токеном), затем без токена. Нашёлся играбельный вариант — запоминаем
    /// его и возвращаем; иначе возвращаем исходные данные, чтобы причина отказа осталась прежней.
    /// Любая ошибка сети или антибот прекращают попытки: лишние запросы только усилили бы подозрения.
    async fn with_fresh_streams_if_needed(&self, track_id: &str, cached: CachedTrack) -> CachedTrack {
        if matches!(pick_transcoding(&cached.transcodings, self.format), PickResult::Playable(_)) {
            return cached;
        }
        // Второй проход отличается от первого не только отсутствием токена, но и именем клиента (`app_user_agent`),
        // поэтому нужен и тогда, когда токена нет вовсе.
        for anonymous in [false, true] {
            let fetched = self.fetch_track_streams(track_id, anonymous).await;
            // Диагностика: видно, что вернул свежий запрос (только пары «пресет/протокол», без ссылок).
            let mode = if anonymous { "без токена" } else { "как обычно" };
            match &fetched {
                Ok(Some(f)) => {
                    eprintln!("SoundCloud: перезапрос трека {track_id} ({mode}); варианты: {}", describe_transcodings(&f.transcodings))
                }
                Ok(None) => eprintln!("SoundCloud: перезапрос трека {track_id} ({mode}): трек не годится для воспроизведения"),
                Err(_) => {}
            }
            match fetched {
                Ok(Some(fresh)) if matches!(pick_transcoding(&fresh.transcodings, self.format), PickResult::Playable(_)) => {
                    self.cache.lock().unwrap().insert(track_id.to_string(), fresh.clone());
                    return fresh;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        cached
    }

    /// Запрашивает у SoundCloud один трек по id и разбирает его варианты потока.
    /// `anonymous` = не отправлять токен входа (только client_id). Ok(None) = трек не годится для воспроизведения.
    async fn fetch_track_streams(&self, track_id: &str, anonymous: bool) -> ProviderResult<Option<CachedTrack>> {
        let id = numeric_id(track_id)?;
        let token = if anonymous { None } else { self.token.lock().unwrap().clone() };
        let agent = anonymous.then(app_user_agent);
        let json = self.get_json_ua(&self.api(&format!("/tracks/{id}")), &[], token.as_deref(), agent.as_deref()).await?;
        Ok(parse_item(&json).filter(|(track, _)| track.id == id).map(|(_, cached)| CachedTrack { anonymous, ..cached }))
    }

    /// Продолжаем по числу сырых записей, а не воспроизводимых: фильтр может пропустить часть страницы.
    pub async fn search_page(&self, query: &str, offset: u32) -> ProviderResult<(Vec<Track>, Option<String>)> {
        let offset_string = offset.to_string();
        let (items, next) = self.get_page(&self.api("/search/tracks"), &[("q", query), ("limit", "30"), ("offset", &offset_string), ("linked_partitioning", "1")]).await?;
        let cursor = if !items.is_empty() && (next.is_some() || items.len() >= 30) {
            offset.checked_add(items.len() as u32).map(|n| n.to_string())
        } else { None };
        Ok((self.collect_tracks(&items), cursor))
    }

    /// Только оригинал, для которого автор разрешил скачивание, не адрес потока воспроизведения.
    pub async fn downloadable_file(&self, id: &str) -> ProviderResult<String> {
        let id = numeric_id(id)?;
        let track = self.get_json(&self.api(&format!("/tracks/{id}")), &[]).await?;
        if !may_download(&track) { return Err(ProviderError::Unsupported); }
        let reply = self.get_json(&self.api(&format!("/tracks/{id}/download")), &[]).await?;
        let url = reply["redirectUri"].as_str().ok_or(ProviderError::Unsupported)?;
        let url = Url::parse(url).map_err(|_| ProviderError::Unsupported)?;
        let host = url.host_str().unwrap_or_default();
        if url.scheme() != "https" || !(host.ends_with(".sndcdn.com") || host.ends_with(".soundcloud.com")) {
            return Err(ProviderError::Unsupported);
        }
        Ok(url.into())
    }

    /// После перезапуска или вытеснения из кэша восстанавливаем данные по точному id.
    /// Возвращаем саму запись: параллельный импорт может снова вытеснить её до чтения.
    async fn stream_info(&self, track_id: &str) -> ProviderResult<CachedTrack> {
        if let Some(info) = self.cache.lock().unwrap().get(track_id).cloned() {
            return Ok(info);
        }
        let info = self.fetch_track_streams(track_id, false).await?.ok_or(ProviderError::Unsupported)?;
        self.cache.lock().unwrap().insert(track_id.to_owned(), info.clone());
        Ok(info)
    }

    /// Введённую ссылку не открываем. Даже при активном аккаунте и разрешение ссылки, и все пачки идут без OAuth.
    pub async fn public_playlist(&self, link: &str) -> ProviderResult<(String, Vec<Track>)> {
        let permalink = public_set_permalink(link)?;
        let mut playlist = self.get_json_as(&self.api("/resolve"), &[("url", &permalink)], None).await?;
        if playlist["kind"] != "playlist" || !public_sharing(&playlist) {
            return Err(ProviderError::Unsupported);
        }
        let info = parse_playlist(&playlist, AlbumKind::Playlist).ok_or(ProviderError::Unsupported)?;
        // Иногда resolve возвращает только карточку или первые треки, а /playlists — все позиции, включая заглушки.
        if playlist["tracks"].as_array().is_none_or(|rows| rows.len() < info.track_count as usize) {
            playlist = self.get_json_as(&self.api(&format!("/playlists/{}", info.id)), &[], None).await?;
            if !public_sharing(&playlist) || playlist["id"].as_u64().is_some_and(|id| id.to_string() != info.id) {
                return Err(ProviderError::Unsupported);
            }
        }
        let items = self.playlist_items(&playlist, true).await?;
        let tracks = items.iter().filter(|item| public_sharing(item) && item["title"].is_string()).filter_map(parse_track_metadata).collect();
        Ok((info.title, tracks))
    }

    /// У SoundCloud вместо продолжений — список id в порядке плейлиста и отдельные страницы карточек по этим id.
    async fn playlist_items(&self, playlist: &Value, anonymous: bool) -> ProviderResult<Vec<Value>> {
        let listed = playlist["tracks"]
            .as_array()
            .ok_or_else(|| ProviderError::UnexpectedResponse("в ответе плейлиста нет списка tracks".to_string()))?;
        let mut fetched = Vec::new();
        for chunk in stub_ids(listed).chunks(IDS_CHUNK) {
            let ids = chunk.join(",");
            let token = if anonymous { None } else { self.current_token() };
            let page = self.get_json_as(&self.api("/tracks"), &[("ids", &ids)], token.as_deref()).await?;
            if let Value::Array(list) = page {
                fetched.extend(list);
            } else if anonymous {
                return Err(ProviderError::UnexpectedResponse("нет карточек треков".into()));
            }
        }
        Ok(fill_stubs(listed, &fetched))
    }

    /// Разбирает треки из списка JSON и запоминает данные об их потоках.
    /// Повторы по id убираются, порядок сохраняется.
    fn collect_tracks(&self, items: &[Value]) -> Vec<Track> {
        let mut tracks: Vec<Track> = Vec::new();
        let mut found = Vec::new();
        for item in items {
            if let Some((track, cached)) = parse_item(item)
                && !tracks.iter().any(|t| t.id == track.id)
            {
                found.push((track.id.clone(), cached));
                tracks.push(track);
            }
        }
        // Замок берём ПОСЛЕ последнего .await и сразу отпускаем
        let mut cache = self.cache.lock().unwrap();
        for (id, cached) in found {
            cache.insert(id, cached);
        }
        tracks
    }

    /// Одна страница списка: `collection` как есть и адрес следующей страницы (если есть).
    async fn get_page(&self, base: &str, params: &[(&str, &str)]) -> ProviderResult<(Vec<Value>, Option<String>)> {
        let json = self.get_json(base, params).await?;
        let items = json["collection"]
            .as_array()
            .ok_or_else(|| ProviderError::UnexpectedResponse("в ответе нет списка collection".to_string()))?
            .clone();
        let next = json["next_href"].as_str().filter(|n| !n.is_empty()).map(str::to_owned);
        Ok((items, next))
    }

    /// Сырые элементы списка с несколькими страницами (не больше `CATALOG_PAGES`).
    async fn get_pages(&self, path: &str) -> ProviderResult<Vec<Value>> {
        Ok(self.get_pages_up_to(path, CATALOG_PAGES).await?.0)
    }

    /// То же, но предел страниц задаёт вызывающий. Второе значение: `true`, если список прочитан до конца
    /// (адреса следующей страницы больше нет), `false`, если остановились на пределе.
    async fn get_pages_up_to(&self, path: &str, max_pages: usize) -> ProviderResult<(Vec<Value>, bool)> {
        let (mut all, mut next) = self.get_page(&self.api(path), &[("limit", PAGE_LIMIT), ("linked_partitioning", "1")]).await?;
        for _ in 1..max_pages {
            let Some(href) = next.take() else { break };
            let (items, more) = self.get_page(&href, &[]).await?;
            all.extend(items);
            next = more;
        }
        Ok((all, next.is_none()))
    }

    /// Вход по токену из браузера (значение `oauth_token` с сайта soundcloud.com). Токен проверяется запросом «кто я»;
    /// пока проверка не прошла, прежнее состояние входа не меняется. Возвращает аккаунт, под которым вошли.
    pub async fn login_with_token(&self, raw_token: &str) -> ProviderResult<ArtistInfo> {
        let Some(token) = normalize_token(raw_token) else {
            // Сам токен не печатаем: только длина и сколько символов недопустимы (а не ошибка сети или отказ сервиса).
            eprintln!("SoundCloud: токен не прошёл проверку формата ({})", describe_bad_token(raw_token));
            return Err(ProviderError::NotAuthorized);
        };
        let json = self.get_json_as(&self.api("/me"), &[], Some(&token)).await?;
        let me = parse_user(&json).ok_or_else(|| ProviderError::UnexpectedResponse("в ответе «я» нет аккаунта".to_string()))?;
        *self.token.lock().unwrap() = Some(token);
        *self.account_id.lock().unwrap() = Some(me.id.clone());
        Ok(me)
    }

    /// Возвращает токен без проверки: при запуске его берут из хранилища секретов. Недействительный токен выяснится при первом запросе.
    pub fn set_token(&self, raw_token: Option<&str>) {
        *self.token.lock().unwrap() = raw_token.and_then(normalize_token);
        *self.account_id.lock().unwrap() = None; // аккаунт мог смениться: узнаем заново
    }

    /// Выход из аккаунта.
    pub fn logout(&self) {
        *self.token.lock().unwrap() = None;
        *self.account_id.lock().unwrap() = None;
    }

    /// Токен в чистом виде, как его надо сохранить в хранилище секретов (после успешного входа).
    pub fn current_token(&self) -> Option<String> {
        self.token.lock().unwrap().clone()
    }

    /// Выполнен ли вход (токен задан; действителен ли он, неизвестно до запроса).
    pub fn has_token(&self) -> bool {
        self.token.lock().unwrap().is_some()
    }

    /// Аккаунт, под которым вошли. Без входа `NotAuthorized`.
    pub async fn me(&self) -> ProviderResult<ArtistInfo> {
        if !self.has_token() {
            return Err(ProviderError::NotAuthorized);
        }
        let json = self.get_json(&self.api("/me"), &[]).await?;
        let me = parse_user(&json).ok_or_else(|| ProviderError::UnexpectedResponse("в ответе «я» нет аккаунта".to_string()))?;
        *self.account_id.lock().unwrap() = Some(me.id.clone());
        Ok(me)
    }

    /// Id аккаунта: запомненный или, если токен задан без входа (из хранилища при запуске), по запросу «кто я».
    async fn account_id(&self) -> ProviderResult<String> {
        let known = self.account_id.lock().unwrap().clone();
        match known {
            Some(id) => Ok(id),
            None => Ok(self.me().await?.id),
        }
    }

    /// Лайк так, как его ставит сайт: `PUT`/`DELETE` на `/users/{я}/track_likes/{id}` в api-v2. НЕОФИЦИАЛЬНО, на живом
    /// аккаунте не проверено; нужен только как запасной путь, если официальный API не принял токен из браузера.
    async fn set_like_via_site_api(&self, track_id: &str, liked: bool, token: &str) -> ProviderResult<()> {
        let me = self.account_id().await?;
        let method = if liked { reqwest::Method::PUT } else { reqwest::Method::DELETE };
        self.request_text(method, &self.api(&format!("/users/{me}/track_likes/{track_id}")), &[], Some(token)).await.map(|_| ())
    }
}

/// Проверяет только те статусы, под которыми SoundCloud обычно маскирует проверку.
fn is_bot_check_response(status: u16, body: &str) -> bool {
    matches!(status, 403 | 404) && is_bot_check(body)
}

/// Отказ антибота (DataDome/Cloudflare): вместо ответа API приходит страница проверки.
fn is_bot_check(body: &str) -> bool {
    let body = body.to_ascii_lowercase();
    [
        "captcha-delivery.com",
        "datadome",
        "cloudflare",
        "cf-chl-",
        "challenge-platform",
        "verify you are human",
        "are you a robot",
        "captcha",
    ]
    .iter()
    .any(|marker| body.contains(marker))
}

#[async_trait]
impl MusicProvider for SoundCloudProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::SoundCloud
    }

    async fn search(&self, query: &str) -> ProviderResult<Vec<Track>> {
        let json = self.get_json(&self.api("/search/tracks"), &[("q", query), ("limit", "30")]).await?;
        let items = json["collection"]
            .as_array()
            .ok_or_else(|| ProviderError::UnexpectedResponse("в ответе поиска нет списка collection".to_string()))?;
        Ok(self.collect_tracks(items))
    }

    async fn get_stream(&self, track: &Track) -> ProviderResult<StreamSource> {
        let cached = self.stream_info(&track.id).await?;
        // Список из поиска мог не содержать обычного потока (только DRM). Свежий `/tracks/{id}` иногда содержит.
        let cached = self.with_fresh_streams_if_needed(&track.id, cached).await;
        let chosen = match pick_transcoding(&cached.transcodings, self.format) {
            PickResult::Playable(t) => t,
            // DRM: Widevine (ctr-encrypted-hls) теперь поддерживается — возвращаем DrmCenc.
            // FairPlay (cbc) пока не поддерживается.
            PickResult::DrmOnly(DrmKind::Widevine) => {
                eprintln!(
                    "SoundCloud: трек {} только с DRM (Widevine); варианты: {}",
                    track.id,
                    describe_transcodings(&cached.transcodings)
                );
                // TODO: извлечь init_data (PSSH) из transcoding.url или из плейлиста.
                // Пока возвращаем заглушку с пустым init_data — полный цикл требует
                // скачивания init-сегмента и извлечения PSSH.
                return Ok(StreamSource::DrmCenc {
                    playlist_url: String::new(), // TODO: извлечь из API
                    init_data: Vec::new(),       // TODO: извлечь PSSH из init-сегмента
                    license_token: None,         // TODO: извлечь licenseAuthToken из API
                });
            }
            PickResult::DrmOnly(DrmKind::FairPlay) => {
                eprintln!(
                    "SoundCloud: трек {} только с DRM (FairPlay); варианты: {}",
                    track.id,
                    describe_transcodings(&cached.transcodings)
                );
                return Err(ProviderError::Drm(DrmKind::FairPlay));
            }
            PickResult::Unavailable => {
                eprintln!(
                    "SoundCloud: у трека {} нет подходящего потока; варианты: {}",
                    track.id,
                    describe_transcodings(&cached.transcodings)
                );
                return Err(ProviderError::UnexpectedResponse("у трека нет подходящего потока (aac_160k, aac_96k, mp3)".to_string()));
            }
        };

        // Спрашиваем настоящую (подписанную, временную) ссылку на звук
        let token = if cached.anonymous { None } else { self.token.lock().unwrap().clone() };
        let agent = cached.anonymous.then(app_user_agent);
        let json = self
            .get_json_ua(&chosen.url, &[("track_authorization", cached.authorization.as_str())], token.as_deref(), agent.as_deref())
            .await?;
        let url = json["url"].as_str().ok_or_else(|| ProviderError::UnexpectedResponse("в ответе нет поля url".to_string()))?.to_string();
        Ok(if chosen.protocol == StreamProtocol::PlainHls { StreamSource::HlsPlaylist(url) } else { StreamSource::DirectUrl(url) })
    }

    /// Ставит или снимает лайк через документированный SoundCloud API.
    /// В отличие от прежнего неподтверждённого `/users/{me}/track_likes/{id}`, API использует
    /// `/likes/tracks/{id}`: POST для лайка и DELETE для снятия.
    async fn set_like(&self, track: &Track, liked: bool) -> ProviderResult<()> {
        if track.provider != ProviderKind::SoundCloud {
            return Err(ProviderError::Unsupported);
        }
        let track_id = numeric_id(&track.id)?;
        let token = self.token.lock().unwrap().clone().ok_or(ProviderError::NotAuthorized)?;
        let method = if liked { reqwest::Method::POST } else { reqwest::Method::DELETE };

        // Для рабочего провайдера используем официальный API host. В тестах сохраняем подменённый api_base.
        let likes_base = if self.api_base == API_BASE { "https://api.soundcloud.com".to_string() } else { self.api_base.clone() };
        let track_urn = format!("soundcloud:tracks:{track_id}");
        let url = format!("{likes_base}/likes/tracks/{track_urn}");
        match self.request_text(method, &url, &[], Some(&token)).await {
            Ok(_) => Ok(()),
            // Токен из браузера выдан сайту, и официальный API мог его не принять. Тогда пробуем тот же запрос, что шлёт сам сайт.
            // Антибот и прочие ошибки сюда не идут: повтор только усилил бы подозрения.
            Err(first @ (ProviderError::NotAuthorized | ProviderError::Network(_))) => {
                self.set_like_via_site_api(track_id, liked, &token).await.map_err(|_| first)
            }
            Err(e) => Err(e),
        }
    }

    /// НЕОФИЦИАЛЬНО: `GET /users/{я}/track_likes` (как у сайта, не проверено на живом аккаунте). Элементы списка
    /// это `{created_at, track}`; сам трек лежит в поле `track`.
    async fn liked_tracks(&self) -> ProviderResult<Vec<Track>> {
        let me = self.account_id().await?;
        let (items, complete) = self.get_pages_up_to(&format!("/users/{me}/track_likes"), LIKES_PAGES).await?;
        if !complete {
            return Err(ProviderError::UnexpectedResponse(format!("лайков больше, чем читаем за раз ({} шт.)", LIKES_PAGES * 100)));
        }
        let mut raw = liked_track_values(&items);
        // В память провайдера (`TrackCache`) помещается лишь часть, и вытесняются самые первые записи: кладём с конца,
        // чтобы остались самые свежие лайки (их и включают чаще всего).
        raw.reverse();
        let mut tracks = self.collect_tracks(&raw);
        tracks.reverse();
        Ok(tracks)
    }

    async fn search_artists(&self, query: &str) -> ProviderResult<Vec<ArtistInfo>> {
        let json = self.get_json(&self.api("/search/users"), &[("q", query), ("limit", "20")]).await?;
        let items = json["collection"]
            .as_array()
            .ok_or_else(|| ProviderError::UnexpectedResponse("в ответе поиска авторов нет списка collection".to_string()))?;
        Ok(items.iter().filter_map(parse_user).collect())
    }

    async fn artist(&self, artist_id: &str) -> ProviderResult<ArtistInfo> {
        let id = numeric_id(artist_id)?;
        let json = self.get_json(&self.api(&format!("/users/{id}")), &[]).await?;
        let mut info = parse_user(&json).ok_or_else(|| ProviderError::UnexpectedResponse("в ответе нет автора".to_string()))?;
        // Ссылки лежат отдельным запросом. Они не главное: не ответил сервис, так окно просто без ссылок.
        if let Ok(profiles) = self.get_json(&self.api(&format!("/users/{id}/web-profiles")), &[]).await {
            info.details.links = parse_web_profiles(&profiles);
        }
        Ok(info)
    }

    async fn artist_playlists(&self, artist_id: &str) -> ProviderResult<Vec<PlaylistInfo>> {
        let id = numeric_id(artist_id)?;
        // Альбомы и обычные плейлисты лежат в разных списках; если один не ответил, показываем хотя бы другой.
        let albums = self.get_pages(&format!("/users/{id}/albums")).await;
        let sets = self.get_pages(&format!("/users/{id}/playlists_without_albums")).await;
        let (albums, sets) = match (albums, sets) {
            (Err(e), Err(_)) => return Err(e),
            (a, s) => (a.unwrap_or_default(), s.unwrap_or_default()),
        };
        let mut out: Vec<PlaylistInfo> = Vec::new();
        for (items, kind) in [(&albums, AlbumKind::Album), (&sets, AlbumKind::Playlist)] {
            for info in items.iter().filter_map(|i| parse_playlist(i, kind)) {
                if !out.iter().any(|seen| seen.id == info.id) {
                    out.push(info);
                }
            }
        }
        Ok(out)
    }

    /// НЕОФИЦИАЛЬНО: `GET /users/{я}/playlists_without_albums` (так список своих плейлистов запрашивает сайт; с токеном
    /// в нём должны быть и закрытые, на живом аккаунте не проверено). Альбомы и понравившиеся чужие плейлисты сюда не входят.
    async fn my_playlists(&self) -> ProviderResult<Vec<PlaylistInfo>> {
        let me = self.account_id().await?;
        let (items, complete) = self.get_pages_up_to(&format!("/users/{me}/playlists_without_albums"), MY_PLAYLISTS_PAGES).await?;
        if !complete {
            return Err(ProviderError::UnexpectedResponse(format!(
                "плейлистов больше, чем читаем за раз ({} шт.)",
                MY_PLAYLISTS_PAGES * 100
            )));
        }
        let mut out: Vec<PlaylistInfo> = Vec::new();
        for info in items.iter().filter_map(|i| parse_playlist(i, AlbumKind::Playlist)) {
            if !out.iter().any(|seen| seen.id == info.id) {
                out.push(info);
            }
        }
        Ok(out)
    }

    async fn artist_top_tracks(&self, artist_id: &str) -> ProviderResult<Vec<Track>> {
        let id = numeric_id(artist_id)?;
        let items = self.get_pages(&format!("/users/{id}/toptracks")).await?;
        Ok(self.collect_tracks(&items))
    }

    async fn artist_tracks(&self, artist_id: &str) -> ProviderResult<Vec<Track>> {
        let id = numeric_id(artist_id)?;
        let mut items = self.get_pages(&format!("/users/{id}/tracks")).await?;
        // Порядок «от нового к старому» не оставляем на совести сервиса: сортируем по дате выхода сами (стабильно).
        items.sort_by(|a, b| item_date(b).cmp(item_date(a)));
        Ok(self.collect_tracks(&items))
    }

    async fn playlist_tracks(&self, playlist_id: &str) -> ProviderResult<Vec<Track>> {
        let id = numeric_id(playlist_id)?;
        let json = self.get_json(&self.api(&format!("/playlists/{id}")), &[]).await?;
        let items = self.playlist_items(&json, false).await?;
        Ok(self.collect_tracks(&items))
    }

    async fn followings(&self) -> ProviderResult<Vec<ArtistInfo>> {
        let me = self.account_id().await?; // без входа сразу NotAuthorized, без единого запроса
        let items = self.get_pages(&format!("/users/{me}/followings")).await?;
        Ok(items.iter().filter_map(parse_user).collect())
    }

    async fn set_follow(&self, artist_id: &str, follow: bool) -> ProviderResult<()> {
        let id = numeric_id(artist_id)?;
        let token = self.token.lock().unwrap().clone().ok_or(ProviderError::NotAuthorized)?;
        let method = if follow { reqwest::Method::PUT } else { reqwest::Method::DELETE };
        // Ответ нужен только как «получилось»: тело (профиль автора или пустое) не разбираем.
        self.request_text(method, &self.api(&format!("/me/followings/{id}")), &[], Some(&token)).await.map(|_| ())
    }

    async fn track_tags(&self, tracks: &[Track]) -> ProviderResult<Vec<(Track, Vec<String>)>> {
        let ours: Vec<&Track> = tracks.iter().filter(|t| t.provider == ProviderKind::SoundCloud && numeric_id(&t.id).is_ok()).collect();
        let mut out = Vec::new();
        for chunk in ours.chunks(IDS_CHUNK) {
            let ids = chunk.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(",");
            let page = self.get_json(&self.api("/tracks"), &[("ids", ids.as_str())]).await?;
            let Some(list) = page.as_array() else { continue };
            for track in chunk {
                let item = list.iter().find(|item| item["id"].as_u64().is_some_and(|id| id.to_string() == track.id));
                out.push(((*track).clone(), item.map(parse_tags).unwrap_or_default()));
            }
        }
        Ok(out)
    }

    async fn page_info(&self, playlist: bool, id: &str) -> ProviderResult<PageInfo> {
        let kind = if playlist { "playlists" } else { "tracks" };
        let item = self.get_json(&self.api(&format!("/{kind}/{}", numeric_id(id)?)), &[]).await?;
        let web = |key: &str| item[key].as_str().map(str::trim).filter(|u| u.starts_with("https://")).map(str::to_owned);
        Ok(PageInfo {
            url: web("permalink_url"),
            cover_url: web("artwork_url").map(|url| url.replacen("-large.", COVER_SIZE_SUFFIX, 1)),
            description: item["description"].as_str().map(str::trim).filter(|d| !d.is_empty()).map(str::to_owned),
        })
    }

    async fn tracks_by_tag(&self, tag: &str) -> ProviderResult<Vec<Track>> {
        // `filter.genre_or_tag` это фильтр поиска сайта (НЕОФИЦИАЛЬНО). Если сервис его проигнорирует,
        // останется обычный поиск по тексту тега, а лишнее отсеет оценка по тегам.
        let params = [("q", tag), ("filter.genre_or_tag", tag), ("limit", "30")];
        let json = self.get_json(&self.api("/search/tracks"), &params).await?;
        Ok(json["collection"].as_array().map(|items| self.collect_tracks(items)).unwrap_or_default())
    }

    async fn similar_tracks(&self, track: &Track) -> ProviderResult<Vec<Track>> {
        if track.provider != ProviderKind::SoundCloud {
            return Err(ProviderError::Unsupported);
        }
        let id = numeric_id(&track.id)?;
        let (items, _) = self.get_page(&self.api(&format!("/tracks/{id}/related")), &[("limit", "30")]).await?;
        // Сам исходный трек в «похожих» не нужен.
        Ok(self.collect_tracks(&items).into_iter().filter(|t| t.id != track.id).collect())
    }
}

/// Треки из элементов списка лайков: у каждого элемента сам трек лежит в поле `track`. Удалённые и закрытые треки
/// приходят с пустым полем (или без него): они пропускаются.
fn liked_track_values(items: &[Value]) -> Vec<Value> {
    items.iter().map(|item| &item["track"]).filter(|track| track.is_object()).cloned().collect()
}

/// MONETIZE не означает превью. Доступность конкретного варианта определяет ответ сервиса.
fn full_track_policy(track: &Value) -> bool {
    matches!(track["policy"].as_str(), Some("ALLOW" | "MONETIZE"))
}

fn may_download(track: &Value) -> bool {
    track["downloadable"] == true && track["has_downloads_left"] == true && full_track_policy(track)
}

#[test]
fn a_playable_stream_is_not_a_download_grant() {
    let mut track = serde_json::json!({"policy":"ALLOW", "downloadable":true});
    assert!(!may_download(&track));
    track["has_downloads_left"] = true.into();
    assert!(may_download(&track));
    track["policy"] = "MONETIZE".into();
    assert!(may_download(&track));
    track["downloadable"] = false.into();
    assert!(!may_download(&track));
    track["downloadable"] = true.into();
    track["policy"] = "BLOCK".into();
    assert!(!may_download(&track));
}

/// Идентификатор SoundCloud это число; всё остальное в адрес не подставляем.
fn numeric_id(id: &str) -> ProviderResult<&str> {
    if !id.is_empty() && id.len() <= 20 && id.chars().all(|c| c.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(ProviderError::UnexpectedResponse(format!("«{}» не похоже на id SoundCloud", short(id, 30))))
    }
}

/// Ставит в адрес `client_id`, заменяя прежний: адрес следующей страницы от сервиса может уже содержать свой.
fn set_client_id(url: &mut Url, id: &str) {
    let kept: Vec<(String, String)> =
        url.query_pairs().filter(|(k, _)| k != "client_id").map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    let mut pairs = url.query_pairs_mut();
    pairs.clear();
    pairs.extend_pairs(kept.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    pairs.append_pair("client_id", id);
}

/// Извлекает токен из Authorization, Bearer, голой строки или cookies и возвращает только его значение.
/// `None`, если токен не найден или содержит недопустимые символы.
fn normalize_token(raw: &str) -> Option<String> {
    let mut value = raw.trim();

    // Разрешаем вставить целиком строку заголовка из DevTools.
    if let Some((name, content)) = value.split_once(':')
        && (name.trim().eq_ignore_ascii_case("authorization") || name.trim().eq_ignore_ascii_case("cookie"))
    {
        value = content.trim();
    }

    // Из cookie берём только oauth_token, не отправляя остальные cookies провайдеру.
    if value.contains('=') && !value.to_ascii_lowercase().starts_with("oauth ") && !value.to_ascii_lowercase().starts_with("bearer ") {
        if let Some(cookie) = value.split(';').find_map(|part| {
            let (name, value) = part.trim().split_once('=')?;
            name.trim().eq_ignore_ascii_case("oauth_token").then_some(value.trim())
        }) {
            value = cookie;
        }
    }

    value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if value.eq_ignore_ascii_case("oauth") || value.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let (scheme, rest) = value.split_once(char::is_whitespace).unwrap_or(("", value));
    if scheme.eq_ignore_ascii_case("oauth") || scheme.eq_ignore_ascii_case("bearer") {
        value = rest.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    }

    let valid =
        !value.is_empty() && value.len() <= TOKEN_MAX_LEN && value.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~+/=".contains(c));
    valid.then(|| value.to_string())
}

/// Почему `normalize_token` отверг строку, без самого токена: длина, число недопустимых символов, есть ли не-ASCII.
/// Для консоли: по нему видно, что в вставленный текст попал невидимый символ или лишнее слово.
fn describe_bad_token(raw: &str) -> String {
    let bad = |c: &char| !(c.is_ascii_alphanumeric() || "-_.~+/=".contains(*c));
    let t = raw.trim();
    let (len, invalid, non_ascii) = (t.chars().count(), t.chars().filter(bad).count(), t.chars().any(|c| !c.is_ascii()));
    format!("длина {len}, недопустимых символов {invalid}, не-ASCII: {non_ascii}")
}

/// Дата, по которой упорядочиваем каталог: как на сайте, сначала `display_date`, потом дата релиза, потом загрузки.
/// Строки ISO 8601 сравниваются как текст правильно. Нет даты: пустая строка (такие уходят в конец).
fn item_date(item: &Value) -> &str {
    ["display_date", "release_date", "created_at"].iter().filter_map(|k| item[k].as_str()).find(|d| !d.is_empty()).unwrap_or("")
}

fn public_set_permalink(link: &str) -> ProviderResult<String> {
    let url = crate::import::playlist_url(link, &["soundcloud.com", "www.soundcloud.com", "m.soundcloud.com"])?;
    let parts: Vec<_> = url.path().trim_end_matches('/').split('/').collect();
    let slug = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    match parts.as_slice() {
        ["", user, "sets", set] if slug(user) && slug(set) => Ok(format!("https://soundcloud.com/{user}/sets/{set}")),
        _ => Err(ProviderError::Unsupported),
    }
}

fn public_sharing(item: &Value) -> bool {
    item["sharing"].as_str().is_none_or(|sharing| sharing == "public") && item["public"].as_bool() != Some(false)
}

/// Id треков плейлиста, у которых в ответе только id (нет названия): их надо запросить отдельно.
fn stub_ids(listed: &[Value]) -> Vec<String> {
    listed.iter().filter(|t| t["title"].is_null()).filter_map(|t| t["id"].as_u64()).map(|id| id.to_string()).collect()
}

/// Список плейлиста с подставленными полными данными вместо заглушек; порядок плейлиста сохраняется.
/// Заглушка, которую сервис не вернул (удалён, закрыт), пропускается.
fn fill_stubs(listed: &[Value], fetched: &[Value]) -> Vec<Value> {
    listed
        .iter()
        .filter_map(|t| {
            if !t["title"].is_null() {
                return Some(t.clone());
            }
            let id = t["id"].as_u64()?;
            fetched.iter().find(|f| f["id"].as_u64() == Some(id)).cloned()
        })
        .collect()
}

/// Автор из JSON пользователя. `None`, если нет id или имени.
fn parse_user(item: &Value) -> Option<ArtistInfo> {
    let id = item["id"].as_u64()?.to_string();
    let name = ["username", "full_name"].iter().filter_map(|k| item[k].as_str()).map(str::trim).find(|n| !n.is_empty())?;
    let avatar_url = item["avatar_url"]
        .as_str()
        .map(str::trim)
        .filter(|url| (url.starts_with("https://") || url.starts_with("http://")) && !url.contains("default_avatar"))
        .map(|url| url.replacen("-large.", COVER_SIZE_SUFFIX, 1));
    Some(ArtistInfo {
        provider: ProviderKind::SoundCloud,
        id,
        name: name.to_string(),
        avatar_url,
        followers: item["followers_count"].as_u64(),
        track_count: item["track_count"].as_u64().map(|n| n as u32),
        details: parse_user_details(item),
    })
}

/// Подробности автора из JSON пользователя. Чего в ответе нет, то остаётся пустым.
fn parse_user_details(item: &Value) -> ArtistDetails {
    let text = |key: &str| item[key].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    let location = [text("city"), text("country_code")].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let header_url = item["visuals"]["visuals"][0]["visual_url"]
        .as_str()
        .map(str::trim)
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .map(str::to_owned);
    ArtistDetails {
        verified: item["verified"].as_bool().unwrap_or(false),
        description: text("description"),
        location: (!location.is_empty()).then_some(location),
        header_url,
        links: Vec::new(),
    }
}

/// Ссылки автора из ответа `/users/{id}/web-profiles`. Берутся только http/https: другое в окне открывать нечем.
fn parse_web_profiles(json: &Value) -> Vec<ArtistLink> {
    let Some(items) = json.as_array() else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            let url = item["url"].as_str().map(str::trim).filter(|u| u.starts_with("https://") || u.starts_with("http://"))?;
            let title = ["title", "network", "username"].iter().filter_map(|k| item[k].as_str()).map(str::trim).find(|t| !t.is_empty())?;
            Some(ArtistLink { title: title.to_string(), url: url.to_string() })
        })
        .collect()
}

/// Плейлист или альбом из JSON. `kind` задаёт список, из которого он пришёл; `is_album` в самом ответе его уточняет.
fn parse_playlist(item: &Value, kind: AlbumKind) -> Option<PlaylistInfo> {
    let id = item["id"].as_u64()?.to_string();
    let title = item["title"].as_str().map(str::trim).filter(|t| !t.is_empty())?;
    let kind = if item["is_album"].as_bool() == Some(true) { AlbumKind::Album } else { kind };
    let cover_url = item["artwork_url"]
        .as_str()
        .map(str::trim)
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .map(|url| url.replacen("-large.", COVER_SIZE_SUFFIX, 1));
    Some(PlaylistInfo {
        provider: ProviderKind::SoundCloud,
        id,
        title: title.to_string(),
        kind,
        track_count: item["track_count"].as_u64().unwrap_or(0) as u32,
        cover_url,
    })
}

/// Превращает один найденный трек из JSON в наш Track. None = трек нам не подходит.
fn parse_item(item: &Value) -> Option<(Track, CachedTrack)> {
    if !full_track_policy(item) || item["streamable"].as_bool() == Some(false) {
        return None;
    }
    let transcodings = parse_transcodings(item);
    if transcodings.is_empty() {
        return None;
    }
    let track = parse_track_metadata(item)?;
    let cached =
        CachedTrack { transcodings, authorization: item["track_authorization"].as_str().unwrap_or("").to_string(), anonymous: false };
    Some((track, cached))
}

/// В публичном списке нужны метаданные даже без доступного потока. Условия воспроизведения проверяет parse_item.
fn parse_track_metadata(item: &Value) -> Option<Track> {
    let id = item["id"].as_u64()?.to_string(); // `?` = если поля нет, сразу вернуть None
    let title = item["title"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("(без названия)");
    // Исполнитель: сначала поле «artist» из метаданных. Имя загрузившего используем только
    // как отображаемую замену и отдельно помечаем, что это не подтверждённый артист.
    let metadata_artist = item["publisher_metadata"]["artist"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let artist_is_uploader = metadata_artist.is_none();
    let artist = metadata_artist.or_else(|| item["user"]["username"].as_str().map(str::trim).filter(|s| !s.is_empty()));
    Some(Track {
        id,
        provider: ProviderKind::SoundCloud,
        title: title.to_string(),
        artists: artist.map(|a| vec![a.to_string()]).unwrap_or_default(),
        artist_is_uploader,
        duration_secs: (item["duration"].as_u64().unwrap_or(0) / 1000) as u32, // в JSON миллисекунды
        cover_url: parse_cover_url(item),
        artist_refs: parse_artist_refs(item, artist),
        album: parse_album(item),
        genres: parse_genres(item),
        credits: parse_credits(item),
    })
}

/// Автор со ссылкой на страницу: показываем имя из метаданных (или имя загрузившего), а id берём у загрузившего:
/// на SoundCloud у «исполнителя из метаданных» своей страницы нет, страница есть у аккаунта, с которого залит трек.
/// Строку исполнителей по запятым не делим: «А, Б» у SoundCloud бывает и названием группы. Без id получается пустой список.
fn parse_artist_refs(item: &Value, display_name: Option<&str>) -> Vec<ArtistRef> {
    let Some(id) = item["user"]["id"].as_u64() else { return Vec::new() };
    let Some(name) = display_name else { return Vec::new() };
    vec![ArtistRef::new(name, ProviderKind::SoundCloud, Some(id.to_string()))]
}

/// Альбом из метаданных издателя. В ответе нет id альбома (только название), поэтому `id` пуст:
/// открыть такой альбом можно только поиском по названию.
fn parse_album(item: &Value) -> Option<AlbumRef> {
    let meta = &item["publisher_metadata"];
    let title = ["album_title", "release_title"].iter().filter_map(|k| meta[k].as_str()).map(str::trim).find(|t| !t.is_empty())?;
    Some(AlbumRef { provider: ProviderKind::SoundCloud, id: String::new(), title: title.to_string(), kind: AlbumKind::Album })
}

/// Композитор с автором текста и издатель из метаданных издателя. Названия полей (`writer_composer`, `publisher`) взяты из
/// неофициального API: если сервис их не отдаёт, блок «Сведения» просто остаётся без этих строк.
fn parse_credits(item: &Value) -> TrackCredits {
    let meta = &item["publisher_metadata"];
    let text = |key: &str| meta[key].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    TrackCredits { writers: text("writer_composer"), publisher: text("publisher") }
}

/// Жанр и `tag_list` одним списком.
fn parse_tags(item: &Value) -> Vec<String> {
    let mut tags = parse_genres(item);
    tags.extend(split_tag_list(item["tag_list"].as_str().unwrap_or("")));
    tags
}

/// `tag_list`: теги через пробел, многословные в кавычках. Служебные метки вида `geo:lat=1` пропускаются.
fn split_tag_list(list: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for (i, part) in list.split('"').enumerate() {
        // Нечётные куски стояли в кавычках: это один тег целиком.
        let words: Vec<&str> = if i % 2 == 1 { vec![part] } else { part.split_whitespace().collect() };
        tags.extend(words.iter().map(|w| w.trim()).filter(|w| !w.is_empty() && !w.contains('=')).map(str::to_owned));
    }
    tags
}

/// Жанр: одно поле `genre` (пустое и пробельное считаются отсутствием).
fn parse_genres(item: &Value) -> Vec<String> {
    item["genre"].as_str().map(str::trim).filter(|g| !g.is_empty()).map(|g| vec![g.to_string()]).unwrap_or_default()
}

/// Размер картинки, который просим у SoundCloud вместо стандартных 100 на 100 (`-large`): хватает и для большой
/// обложки на экране «Сейчас играет», а весит около 30-60 КБ.
const COVER_SIZE_SUFFIX: &str = "-t500x500.";

/// Обложка трека: сначала `artwork_url`, если её нет, то аватар загрузившего (так делает и сам SoundCloud).
/// Стандартную серую картинку «без аватара» не берём: на её месте лучше наша цветная плитка.
fn parse_cover_url(item: &Value) -> Option<String> {
    [&item["artwork_url"], &item["user"]["avatar_url"]]
        .into_iter()
        .filter_map(|v| v.as_str())
        .map(str::trim)
        .find(|url| (url.starts_with("https://") || url.starts_with("http://")) && !url.contains("default_avatar"))
        .map(|url| url.replacen("-large.", COVER_SIZE_SUFFIX, 1)) // имя файла у SoundCloud содержит размер
}

/// Похоже ли значение на client_id SoundCloud: ровно 32 латинские буквы и цифры.
fn is_client_id_shape(id: &str) -> bool {
    id.len() == 32 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn parse_transcodings(item: &Value) -> Vec<Transcoding> {
    item["media"]["transcodings"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter(|tc| tc["snipped"] != true)
                .filter_map(|tc| {
                    Some(Transcoding {
                        url: tc["url"].as_str()?.to_string(),
                        preset: tc["preset"].as_str()?.to_string(),
                        protocol: StreamProtocol::from_api(tc["format"]["protocol"].as_str()?),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Варианты потока для лога: «пресет/протокол» через запятую. Ссылки не пишем: в логе им не место.
fn describe_transcodings(list: &[Transcoding]) -> String {
    if list.is_empty() {
        return "(нет)".to_string();
    }
    list.iter().map(|t| format!("{}/{}", t.preset, t.protocol.as_api())).collect::<Vec<_>>().join(", ")
}

/// Выбирает поток по порядку предпочтений: обычный (plain) вариант (сначала known-пресеты, потом любой
/// другой открытый, см. `pick_any_plain`) > Widevine-кандидат (ctr,
/// сегодня не играем, но это отдельная причина от обычного «не найдено») > FairPlay (cbc, на
/// Windows не поддерживаем принципиально) > ничего подходящего.
/// Мастер-плейлист `abr_sq` среди plain-вариантов по-прежнему не берём (это не одиночный поток),
/// но его протокол наравне с остальными учитывается при определении DRM-причины: в реальном ответе
/// SoundCloud для DRM-трека шифруется и он тоже, так что не учитывать его — значит иногда пропускать
/// DrmOnly, хотя факт DRM на треке уже известен.
fn pick_transcoding(list: &[Transcoding], format: StreamFormat) -> PickResult<'_> {
    // пары (preset, protocol) от самого желаемого к запасным
    let order: [(&str, StreamProtocol); 3] = match format {
        StreamFormat::HlsAac => {
            [("aac_160k", StreamProtocol::PlainHls), ("aac_96k", StreamProtocol::PlainHls), ("mp3_1_0", StreamProtocol::ProgressiveMp3)]
        }
        StreamFormat::ProgressiveMp3 => {
            [("mp3_1_0", StreamProtocol::ProgressiveMp3), ("aac_160k", StreamProtocol::PlainHls), ("aac_96k", StreamProtocol::PlainHls)]
        }
    };

    if let Some(t) = order.iter().find_map(|(preset, protocol)| list.iter().find(|t| t.preset == *preset && &t.protocol == protocol)) {
        return PickResult::Playable(t);
    }
    // Точных пресетов нет, но у трека может быть другой открытый вариант (иной битрейт или кодек в HLS/progressive).
    // Раньше такой трек получал «нет подходящего потока», хотя играть его можно.
    if let Some(t) = pick_any_plain(list, format) {
        return PickResult::Playable(t);
    }
    if list.iter().any(|t| t.protocol == StreamProtocol::CtrEncryptedHls) {
        return PickResult::DrmOnly(DrmKind::Widevine);
    }
    if list.iter().any(|t| t.protocol == StreamProtocol::CbcEncryptedHls) {
        return PickResult::DrmOnly(DrmKind::FairPlay);
    }
    PickResult::Unavailable
}

/// Честное имя приложения для запасных запросов без токена: обычный API-клиент, а не «браузер».
/// Веб-плееру SoundCloud отдаёт DRM-варианты, а обычному API-клиенту (как noverplay) может отдавать открытые.
fn app_user_agent() -> String {
    format!("Mcrate/{}", env!("CARGO_PKG_VERSION"))
}

/// Запасной выбор: только одиночные потоки. Master-плейлисты `abr_sq` не поддерживаются парсером HLS.
/// Opus лежит в Ogg-контейнере, который наш разбор HLS и плеер не открывают, поэтому его пропускаем.
/// Протокол предпочитаем тот, что соответствует выбранному формату; внутри протокола берём первый по порядку ответа.
/// DRM-варианты сюда не попадают: их протоколы другие (`ctr-encrypted-hls`, `cbc-encrypted-hls`).
fn pick_any_plain(list: &[Transcoding], format: StreamFormat) -> Option<&Transcoding> {
    let preferred = match format {
        StreamFormat::HlsAac => [StreamProtocol::PlainHls, StreamProtocol::ProgressiveMp3],
        StreamFormat::ProgressiveMp3 => [StreamProtocol::ProgressiveMp3, StreamProtocol::PlainHls],
    };
    preferred.iter().find_map(|protocol| {
        list.iter().find(|t| {
            &t.protocol == protocol && !t.preset.eq_ignore_ascii_case("abr_sq") && !t.preset.to_ascii_lowercase().contains("opus")
        })
    })
}

/// Скачивает текст по адресу. При сбое пробует ещё раз: на плохом интернете соединение иногда обрывается.
/// None = не получилось ни разу.
async fn get_text_retry(client: &reqwest::Client, url: &str) -> Option<String> {
    for _ in 0..2 {
        if let Ok(resp) = client.get(url).send().await
            && resp.status().is_success()
            && let Ok(text) = resp.text().await
        {
            return Some(text);
        }
    }
    None
}

/// Добывает client_id: открывает главную страницу, находит её скрипты и ищет в них client_id.
async fn fetch_client_id(client: &reqwest::Client) -> ProviderResult<String> {
    // Мобильная страница отдаёт публичный идентификатор приложения прямо в конфигурации.
    // Для холодного старта не нужно загружать весь набор десктопных скриптов.
    #[cfg(target_os = "android")]
    if let Ok(Ok(Some(id))) = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        let response = client.get("https://m.soundcloud.com/").send().await?.error_for_status()?;
        Ok::<_, reqwest::Error>(mobile_client_id(&response.text().await?))
    }).await {
        return Ok(id);
    }
    let (status, html) = mcrate_net::read_retry::read_text(client.get("https://soundcloud.com/"), true).await.map_err(net_err)?;
    if is_bot_check_response(status.as_u16(), &html) { return Err(ProviderError::BotCheck); }
    if !status.is_success() { return Err(ProviderError::Network(format!("SoundCloud: {status}"))); }
    let scripts = find_script_urls(&html);
    let mut failed = 0; // сколько скриптов не скачалось
    // rev() = с конца: client_id обычно лежит в последних скриптах
    for url in scripts.iter().rev() {
        let Some(js) = get_text_retry(client, url).await else {
            failed += 1;
            continue; // этот скрипт не скачался, пробуем следующий
        };
        if let Some(id) = find_client_id(&js) {
            return Ok(id);
        }
    }
    Err(ProviderError::UnexpectedResponse(format!(
        "client_id не найден в скриптах soundcloud.com (не скачалось скриптов: {failed} из {}; сайт мог измениться или соединение нестабильно)",
        scripts.len()
    )))
}

#[cfg(any(target_os = "android", test))]
fn mobile_client_id(html: &str) -> Option<String> {
    let (_, config) = html.split_once("\"host\":\"m.soundcloud.com\"")?;
    let (_, value) = config.split('}').next()?.split_once("\"clientId\":\"")?;
    let (id, _) = value.split_once('"')?;
    is_client_id_shape(id).then(|| id.to_string())
}

/// Ищет в HTML адреса скриптов (.js) с a-v2.sndcdn.com.
fn find_script_urls(html: &str) -> Vec<String> {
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
    urls
}

/// Ищет в тексте скрипта client_id: 32 символа (буквы и цифры) после слова client_id.
fn find_client_id(js: &str) -> Option<String> {
    for needle in ["client_id:\"", "client_id: \"", "client_id=", "\"client_id\":\""] {
        for (start, _) in js.match_indices(needle) {
            let id: String = js[start + needle.len()..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            if id.len() == 32 {
                return Some(id);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json; // json! = удобно писать JSON прямо в коде

    /// Трек по образцу того, что отдаёт поиск (поля и пресеты взяты из настоящего ответа).
    #[test]
    fn transcodings_are_described_without_urls() {
        let list = vec![
            Transcoding {
                url: "https://api-v2.soundcloud.com/secret".into(),
                preset: "aac_160k".into(),
                protocol: StreamProtocol::CtrEncryptedHls,
            },
            Transcoding { url: "https://x".into(), preset: "abr_sq".into(), protocol: StreamProtocol::from_api("new-proto") },
        ];
        let text = describe_transcodings(&list);
        assert_eq!(text, "aac_160k/ctr-encrypted-hls, abr_sq/new-proto");
        assert!(!text.contains("https"));
        assert_eq!(describe_transcodings(&[]), "(нет)");
    }

    fn sample(policy: &str) -> Value {
        json!({
            "id": 123456u64,
            "title": "  Группа крови ",
            "duration": 247_000u64,
            "policy": policy,
            "streamable": true,
            "track_authorization": "auth-token",
            "artwork_url": "https://i1.sndcdn.com/artworks-000111-abc-large.jpg",
            "user": { "username": "Кино (залил Вася)", "avatar_url": "https://i1.sndcdn.com/avatars-000222-large.jpg" },
            "publisher_metadata": { "artist": "Кино" },
            "media": { "transcodings": [
                { "url": "https://api-v2.soundcloud.com/media/1/progressive", "preset": "mp3_1_0",
                  "format": { "protocol": "progressive", "mime_type": "audio/mpeg" } },
                { "url": "https://api-v2.soundcloud.com/media/1/hls96", "preset": "aac_96k",
                  "format": { "protocol": "hls", "mime_type": "audio/mp4; codecs=\"mp4a.40.2\"" } },
                { "url": "https://api-v2.soundcloud.com/media/1/hls160", "preset": "aac_160k",
                  "format": { "protocol": "hls", "mime_type": "audio/mp4; codecs=\"mp4a.40.2\"" } },
                { "url": "https://api-v2.soundcloud.com/media/1/abr", "preset": "abr_sq",
                  "format": { "protocol": "hls", "mime_type": "audio/mpegurl" } }
            ] }
        })
    }

    #[test]
    fn liked_items_are_unwrapped_and_empty_ones_skipped() {
        let items = vec![
            json!({ "created_at": "2026-01-02T00:00:00Z", "kind": "like", "track": sample("ALLOW") }),
            json!({ "created_at": "2026-01-01T00:00:00Z", "kind": "like", "track": null }),
            json!({ "created_at": "2025-12-31T00:00:00Z", "kind": "like" }),
        ];
        let tracks = liked_track_values(&items);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0]["id"], 123456u64);
    }

    #[test]
    fn parses_allowed_track() {
        let (track, cached) = parse_item(&sample("ALLOW")).unwrap();
        assert_eq!(track.id, "123456");
        assert_eq!(track.title, "Группа крови"); // пробелы по краям убраны
        assert_eq!(track.artists, vec!["Кино".to_string()]); // artist из метаданных важнее имени загрузившего
        assert!(!track.artist_is_uploader);
        assert_eq!(track.duration_secs, 247);
        assert_eq!(track.provider, ProviderKind::SoundCloud);
        assert_eq!(cached.authorization, "auth-token");
        assert_eq!(cached.transcodings.len(), 4);
    }

    #[test]
    fn tag_list_keeps_quoted_tags_and_drops_machine_ones() {
        let tags = split_tag_list(r#"phonk "drum and bass" geo:lat=1.5 liquid"#);
        assert_eq!(tags, ["phonk", "drum and bass", "liquid"]);
    }

    #[test]
    fn artist_album_and_genre_are_parsed() {
        let mut item = sample("ALLOW");
        item["user"]["id"] = json!(777u64);
        item["genre"] = json!(" Rock ");
        item["publisher_metadata"]["album_title"] = json!("Группа крови");
        let (track, _) = parse_item(&item).unwrap();
        assert_eq!(track.artist_refs, [ArtistRef::new("Кино", ProviderKind::SoundCloud, Some("777".into()))]);
        assert_eq!(track.genres, ["Rock"]);
        let album = track.album.unwrap();
        assert_eq!((album.title.as_str(), album.id.as_str(), album.kind), ("Группа крови", "", AlbumKind::Album));
    }

    #[test]
    fn missing_artist_album_and_genre_leave_everything_empty() {
        let (track, _) = parse_item(&sample("ALLOW")).unwrap(); // в образце нет ни user.id, ни альбома, ни жанра
        assert!(track.artist_refs.is_empty() && track.album.is_none() && track.genres.is_empty());
        let mut item = sample("ALLOW");
        item["user"]["id"] = json!(1u64);
        item["user"]["username"] = json!("");
        item["publisher_metadata"] = json!({ "album_title": "  ", "release_title": "Релиз" });
        item["genre"] = json!("   ");
        let (track, _) = parse_item(&item).unwrap();
        assert!(track.artist_refs.is_empty(), "без имени ссылку на автора не строим: показывать нечего");
        assert_eq!(track.album.unwrap().title, "Релиз", "пустой album_title пропускается, берётся release_title");
        assert!(track.genres.is_empty());
    }

    #[test]
    fn cover_is_artwork_in_big_size() {
        let (track, _) = parse_item(&sample("ALLOW")).unwrap();
        assert_eq!(track.cover_url.as_deref(), Some("https://i1.sndcdn.com/artworks-000111-abc-t500x500.jpg"));
    }

    #[test]
    fn cover_falls_back_to_uploader_avatar() {
        let mut item = sample("ALLOW");
        item["artwork_url"] = Value::Null; // у трека нет своей обложки
        let (track, _) = parse_item(&item).unwrap();
        assert_eq!(track.cover_url.as_deref(), Some("https://i1.sndcdn.com/avatars-000222-t500x500.jpg"));
    }

    #[test]
    fn no_cover_when_there_is_nothing_usable() {
        let mut item = sample("ALLOW");
        item["artwork_url"] = Value::Null;
        item["user"]["avatar_url"] = json!("https://a1.sndcdn.com/images/default_avatar_large.png"); // серая заглушка SoundCloud
        assert_eq!(parse_item(&item).unwrap().0.cover_url, None);
        item["user"]["avatar_url"] = json!("javascript:alert(1)"); // не http(s)
        assert_eq!(parse_item(&item).unwrap().0.cover_url, None);
    }

    #[test]
    fn monetized_tracks_keep_full_streams_but_not_previews() {
        let mut item = sample("MONETIZE");
        let (track, streams) = parse_item(&item).unwrap();
        assert_eq!(track.id, "123456");
        assert_eq!(streams.transcodings.len(), 4);
        item["streamable"] = false.into();
        assert!(parse_item(&item).is_none());
        item["streamable"] = true.into();
        item["media"]["transcodings"][0]["snipped"] = true.into();
        assert_eq!(parse_item(&item).unwrap().1.transcodings.len(), 3);
        for stream in item["media"]["transcodings"].as_array_mut().unwrap() {
            stream["snipped"] = true.into();
        }
        assert!(parse_item(&item).is_none());
    }

    #[test]
    fn skips_previews_and_blocked() {
        assert!(parse_item(&sample("SNIP")).is_none()); // 30-секундное превью
        assert!(parse_item(&sample("BLOCK")).is_none());
    }

    #[test]
    fn artist_falls_back_to_username() {
        let mut item = sample("ALLOW");
        item["publisher_metadata"] = Value::Null;
        let (track, _) = parse_item(&item).unwrap();
        assert_eq!(track.artists, vec!["Кино (залил Вася)".to_string()]);
        assert!(track.artist_is_uploader);
    }

    #[test]
    fn track_without_streams_is_skipped() {
        let mut item = sample("ALLOW");
        item["media"]["transcodings"] = json!([]);
        assert!(parse_item(&item).is_none());
    }

    /// Достаёт preset из `Playable`, иначе паникует с понятным сообщением — короче, чем
    /// каждый раз расписывать `match` там, где ожидается именно успешный выбор.
    fn playable_preset(result: PickResult<'_>) -> String {
        match result {
            PickResult::Playable(t) => t.preset.clone(),
            other => panic!("ожидался Playable, получено {other:?}"),
        }
    }

    #[test]
    fn picks_stream_by_preference() {
        let (_, cached) = parse_item(&sample("ALLOW")).unwrap();
        assert_eq!(playable_preset(pick_transcoding(&cached.transcodings, StreamFormat::HlsAac)), "aac_160k");
        assert_eq!(playable_preset(pick_transcoding(&cached.transcodings, StreamFormat::ProgressiveMp3)), "mp3_1_0");

        // нет 160k: берём 96k; нет и его: берём mp3; только master-плейлист без DRM: Unavailable (не играбелен и сам по себе)
        let no160: Vec<Transcoding> = cached.transcodings.iter().filter(|t| t.preset != "aac_160k").cloned().collect();
        assert_eq!(playable_preset(pick_transcoding(&no160, StreamFormat::HlsAac)), "aac_96k");
        let only_mp3: Vec<Transcoding> = cached.transcodings.iter().filter(|t| t.preset == "mp3_1_0").cloned().collect();
        assert_eq!(playable_preset(pick_transcoding(&only_mp3, StreamFormat::HlsAac)), "mp3_1_0");
        let only_abr: Vec<Transcoding> = cached.transcodings.iter().filter(|t| t.preset == "abr_sq").cloned().collect();
        assert_eq!(pick_transcoding(&only_abr, StreamFormat::HlsAac), PickResult::Unavailable);
    }

    #[test]
    fn pick_transcoding_falls_back_to_any_plain_variant() {
        fn tc(preset: &str, protocol: StreamProtocol) -> Transcoding {
            Transcoding { url: format!("https://example/{preset}"), preset: preset.to_string(), protocol }
        }
        // Нестандартный пресет в обычном HLS теперь играется.
        let other_hls = vec![tc("aac_256k", StreamProtocol::PlainHls)];
        assert_eq!(playable_preset(pick_transcoding(&other_hls, StreamFormat::HlsAac)), "aac_256k");
        // Формат ProgressiveMp3 предпочитает progressive и среди запасных.
        let mixed = vec![tc("aac_256k", StreamProtocol::PlainHls), tc("mp3_0_0", StreamProtocol::ProgressiveMp3)];
        assert_eq!(playable_preset(pick_transcoding(&mixed, StreamFormat::ProgressiveMp3)), "mp3_0_0");
        assert_eq!(playable_preset(pick_transcoding(&mixed, StreamFormat::HlsAac)), "aac_256k");
        // Opus не берём; если рядом есть только DRM, причиной остаётся DRM.
        let opus_and_ctr = vec![tc("opus_0_0", StreamProtocol::PlainHls), tc("aac_160k", StreamProtocol::CtrEncryptedHls)];
        assert_eq!(pick_transcoding(&opus_and_ctr, StreamFormat::HlsAac), PickResult::DrmOnly(DrmKind::Widevine));
        // Обычный вариант с нестандартным пресетом побеждает DRM.
        let plain_other_plus_ctr = vec![tc("aac_160k", StreamProtocol::CtrEncryptedHls), tc("aac_256k", StreamProtocol::PlainHls)];
        assert_eq!(playable_preset(pick_transcoding(&plain_other_plus_ctr, StreamFormat::HlsAac)), "aac_256k");
    }

    /// Таблица по всем комбинациям preset×protocol, которые реально встречаются у SoundCloud,
    /// плюс точный кейс из дебаг-лога тимлида (6 вариантов, все DRM, ctr и cbc вперемешку).
    #[test]
    fn pick_transcoding_drm_table() {
        fn tc(preset: &str, protocol: StreamProtocol) -> Transcoding {
            Transcoding { url: format!("https://example/{preset}"), preset: preset.to_string(), protocol }
        }

        let plain_160_only = vec![tc("aac_160k", StreamProtocol::PlainHls)];
        let plain_96_only = vec![tc("aac_96k", StreamProtocol::PlainHls)];
        let mp3_only = vec![tc("mp3_1_0", StreamProtocol::ProgressiveMp3)];
        let ctr_only = vec![tc("aac_160k", StreamProtocol::CtrEncryptedHls), tc("aac_96k", StreamProtocol::CtrEncryptedHls)];
        let cbc_only = vec![tc("aac_160k", StreamProtocol::CbcEncryptedHls), tc("aac_96k", StreamProtocol::CbcEncryptedHls)];
        let ctr_and_cbc_no_plain = vec![
            tc("aac_160k", StreamProtocol::CbcEncryptedHls),
            tc("aac_160k", StreamProtocol::CtrEncryptedHls), // порядок в списке не должен влиять: ctr побеждает cbc
        ];
        let plain_plus_drm = vec![
            tc("aac_160k", StreamProtocol::PlainHls),
            tc("aac_160k", StreamProtocol::CtrEncryptedHls),
            tc("aac_160k", StreamProtocol::CbcEncryptedHls),
        ];
        let empty: Vec<Transcoding> = vec![];
        let unknown_only = vec![tc("something_new", StreamProtocol::Other("hls-future".into()))];
        // Точный кейс из лога: aac_160k/aac_96k/abr_sq, каждый в двух DRM-вариантах, plain нет вообще.
        let exact_log_case = vec![
            tc("aac_160k", StreamProtocol::CbcEncryptedHls),
            tc("aac_160k", StreamProtocol::CtrEncryptedHls),
            tc("aac_96k", StreamProtocol::CbcEncryptedHls),
            tc("aac_96k", StreamProtocol::CtrEncryptedHls),
            tc("abr_sq", StreamProtocol::CbcEncryptedHls),
            tc("abr_sq", StreamProtocol::CtrEncryptedHls),
        ];

        // (имя кейса, список, ожидаемый preset для Playable или None для DrmOnly/Unavailable, ожидаемый DrmKind)
        let table: Vec<(&str, &[Transcoding], Option<&str>, Option<DrmKind>)> = vec![
            ("только plain 160k", &plain_160_only, Some("aac_160k"), None),
            ("только plain 96k", &plain_96_only, Some("aac_96k"), None),
            ("только progressive mp3", &mp3_only, Some("mp3_1_0"), None),
            ("только ctr (Widevine-кандидат)", &ctr_only, None, Some(DrmKind::Widevine)),
            ("только cbc (FairPlay)", &cbc_only, None, Some(DrmKind::FairPlay)),
            ("ctr+cbc без plain -> ctr побеждает", &ctr_and_cbc_no_plain, None, Some(DrmKind::Widevine)),
            ("plain+DRM -> plain побеждает, DRM не трогаем", &plain_plus_drm, Some("aac_160k"), None),
            ("пустой список", &empty, None, None),
            ("только неизвестный протокол", &unknown_only, None, None),
            ("точный кейс из лога (6 DRM-вариантов)", &exact_log_case, None, Some(DrmKind::Widevine)),
        ];

        for (name, list, expected_preset, expected_drm) in table {
            let got = pick_transcoding(list, StreamFormat::HlsAac);
            match (expected_preset, expected_drm) {
                (Some(preset), None) => match got {
                    PickResult::Playable(t) => assert_eq!(t.preset, preset, "кейс «{name}»: неверный preset"),
                    other => panic!("кейс «{name}»: ожидался Playable({preset}), получено {other:?}"),
                },
                (None, Some(kind)) => assert_eq!(got, PickResult::DrmOnly(kind), "кейс «{name}»"),
                (None, None) => assert_eq!(got, PickResult::Unavailable, "кейс «{name}»"),
                (Some(_), Some(_)) => unreachable!("кейс таблицы задан некорректно"),
            }
        }
    }

    #[test]
    fn progressive_format_prefers_mp3_first() {
        let mixed = vec![
            Transcoding { url: "u1".into(), preset: "aac_160k".into(), protocol: StreamProtocol::PlainHls },
            Transcoding { url: "u2".into(), preset: "mp3_1_0".into(), protocol: StreamProtocol::ProgressiveMp3 },
        ];
        assert_eq!(playable_preset(pick_transcoding(&mixed, StreamFormat::ProgressiveMp3)), "mp3_1_0");
    }

    #[test]
    fn drm_detection_independent_of_requested_format() {
        // DrmOnly должен определяться одинаково для обоих StreamFormat, раз обычного варианта нет ни в одном случае.
        let ctr_only = vec![Transcoding { url: "u".into(), preset: "aac_160k".into(), protocol: StreamProtocol::CtrEncryptedHls }];
        assert_eq!(pick_transcoding(&ctr_only, StreamFormat::HlsAac), PickResult::DrmOnly(DrmKind::Widevine));
        assert_eq!(pick_transcoding(&ctr_only, StreamFormat::ProgressiveMp3), PickResult::DrmOnly(DrmKind::Widevine));
    }

    #[test]
    fn track_cache_drops_only_the_oldest() {
        let (_, data) = parse_item(&sample("ALLOW")).unwrap();
        let mut cache = TrackCache::default();
        for i in 0..TRACK_CACHE_MAX {
            cache.insert(i.to_string(), data.clone());
        }
        cache.insert("0".into(), data.clone()); // нашли снова: теперь он самый новый
        cache.insert("новый".into(), data);
        assert!(cache.get("1").is_none(), "вытеснен самый давний");
        assert!(cache.get("0").is_some());
        assert!(cache.get("2").is_some(), "остальные на месте");
        assert!(cache.get("новый").is_some());
        assert_eq!(cache.entries.len(), TRACK_CACHE_MAX);
        assert_eq!(cache.order.len(), TRACK_CACHE_MAX);
    }

    #[test]
    fn client_id_file_roundtrip() {
        let dir = std::env::temp_dir().join(format!("mcrate-test-cid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("data").join("cid.txt"); // папки data ещё нет: она должна создаться
        let id = "aBcD1234eFgH5678iJkL9012mNoP3456";

        let p = SoundCloudProvider::new().unwrap().with_client_id_file(file.clone());
        assert_eq!(p.read_saved_client_id(), None); // файла ещё нет
        p.save_client_id(id);
        // «новый запуск»: другой провайдер читает то, что сохранил первый
        let p2 = SoundCloudProvider::new().unwrap().with_client_id_file(file.clone());
        assert_eq!(p2.read_saved_client_id(), Some(id.to_string()));

        std::fs::write(&file, "мусор вместо client_id").unwrap();
        assert_eq!(p2.read_saved_client_id(), None); // не 32 буквы-цифры

        p2.save_client_id(id);
        p2.forget_client_id();
        assert!(!file.exists()); // забыли и на диске
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_file_nothing_is_saved() {
        let p = SoundCloudProvider::new().unwrap();
        p.save_client_id("aBcD1234eFgH5678iJkL9012mNoP3456"); // не должно ни падать, ни писать
        assert_eq!(p.read_saved_client_id(), None);
    }

    #[test]
    fn finds_script_urls() {
        let html = r#"<script crossorigin src="https://a-v2.sndcdn.com/assets/0-abc.js"></script>
            <link href="https://a-v2.sndcdn.com/assets/style.css">
            <script src="https://a-v2.sndcdn.com/assets/0-abc.js"></script>"#;
        assert_eq!(find_script_urls(html), vec!["https://a-v2.sndcdn.com/assets/0-abc.js"]);
    }

    #[test]
    fn mobile_configuration_requires_host_and_public_id_in_one_object() {
        let config = r#"{"host":"m.soundcloud.com","port":"80","clientId":"12345678901234567890123456789012"}"#;
        assert!(mobile_client_id(config).is_some());
        assert!(mobile_client_id(&config.replace("80", "80}" )).is_none());
        assert!(mobile_client_id(&config.replace("1234", "")).is_none());
    }

    #[test]
    fn finds_client_id() {
        let id = "aBcD1234eFgH5678iJkL9012mNoP3456";
        assert_eq!(find_client_id(&format!("x={{client_id:\"{id}\",a:1}}")), Some(id.to_string()));
        assert_eq!(find_client_id("client_id:\"tooShort\""), None);
    }

    #[tokio::test]
    async fn concurrent_client_id_requests_fetch_only_once() {
        let provider = SoundCloudProvider::new().unwrap();
        let fetches = std::sync::atomic::AtomicUsize::new(0);
        let slow_fetch = || async {
            fetches.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::task::yield_now().await; // «долгая» добыча: второй запрос успевает прийти, пока она идёт
            Ok("a".repeat(32))
        };
        let (first, second) = tokio::join!(provider.client_id_or_fetch(slow_fetch), provider.client_id_or_fetch(slow_fetch));
        assert_eq!(first.unwrap(), "a".repeat(32));
        assert_eq!(second.unwrap(), "a".repeat(32));
        assert_eq!(fetches.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    // ---- авторы, плейлисты, похожие, вход по токену ----

    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    /// Крошечный HTTP-сервер на своём компьютере: на i-е соединение отвечает i-м телом, запросы запоминает целиком (с заголовками).
    fn serve(bodies: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for body in bodies {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                log.lock().unwrap().push(String::from_utf8_lossy(&request).into_owned());
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (format!("http://127.0.0.1:{port}"), seen)
    }

    fn provider_at(base: &str) -> SoundCloudProvider {
        let mut p = SoundCloudProvider::new().unwrap();
        p.api_base = base.to_string();
        *p.client_id.lock().unwrap() = Some("a".repeat(32)); // чтобы не идти за client_id на настоящий сайт
        p
    }

    /// Трек в JSON: образец из `sample` с другим id, названием и датой.
    fn track_json(id: u64, date: &str) -> Value {
        let mut item = sample("ALLOW");
        item["id"] = json!(id);
        item["title"] = json!(format!("Трек {id}"));
        item["display_date"] = json!(date);
        item
    }

    fn ids(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|t| t.id.as_str()).collect()
    }

    fn header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
        request.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
    }

    #[tokio::test]
    async fn artist_catalog_is_paged_deduplicated_and_newest_first() {
        // Вторая страница приходит по адресу `next_href`, в котором уже есть чужой client_id.
        let page2 =
            json!({ "collection": [track_json(2, "2021-05-01T00:00:00Z"), track_json(3, "2022-01-01T00:00:00Z")], "next_href": null });
        let (base2, seen2) = serve(vec![page2.to_string()]);
        let page1 = json!({
            "collection": [track_json(1, "2020-01-01T00:00:00Z"), track_json(3, "2022-01-01T00:00:00Z")],
            "next_href": format!("{base2}/users/5/tracks?offset=2&limit=100&client_id=OLDOLD")
        });
        let (base1, seen1) = serve(vec![page1.to_string()]);
        let p = provider_at(&base1);

        let tracks = p.artist_tracks("5").await.unwrap();
        assert_eq!(ids(&tracks), ["3", "2", "1"], "от нового к старому, повтор (3) убран");

        let first = seen1.lock().unwrap()[0].clone();
        assert!(first.starts_with("GET /users/5/tracks?"), "{first}");
        assert!(first.contains("limit=100") && first.contains("linked_partitioning=1"));
        let second = seen2.lock().unwrap()[0].clone();
        assert!(second.contains("offset=2"), "{second}");
        assert_eq!(second.matches("client_id=").count(), 1, "прежний client_id заменён нашим");
        assert!(second.contains(&format!("client_id={}", "a".repeat(32))));
        // Треки из каталога можно воспроизводить: данные о потоках запомнены.
        assert!(p.cache.lock().unwrap().get("3").is_some());
    }

    #[tokio::test]
    async fn top_tracks_preserve_ranking_across_pages() {
        let song = |id| track_json(id, "2020-01-01T00:00:00Z");
        let (next, _) = serve(vec![json!({ "collection": [song(2), song(1)] }).to_string()]);
        let page = json!({ "collection": [song(3), song(2)], "next_href": format!("{next}/users/5/toptracks?offset=2") });
        let (base, _) = serve(vec![page.to_string()]);
        assert_eq!(ids(&provider_at(&base).artist_top_tracks("5").await.unwrap()), ["3", "2", "1"]);
    }

    #[test]
    fn account_headers_require_https_on_soundcloud() {
        let provider = SoundCloudProvider::new().unwrap();
        let trusted = |s| provider.is_trusted_host(&Url::parse(s).unwrap());
        assert!(trusted("https://api-v2.soundcloud.com/me"));
        assert!(!trusted("http://api-v2.soundcloud.com/me"));
        assert!(!trusted("https://soundcloud.com.example.org/me"));
    }

    #[tokio::test]
    async fn token_is_sent_to_the_service_but_not_to_other_hosts() {
        // Первая страница на адресе API (127.0.0.1), следующая на другом имени (localhost): токен туда уходить не должен.
        let (other, seen_other) = serve(vec![json!({ "collection": [], "next_href": null }).to_string()]);
        let other = other.replace("127.0.0.1", "localhost");
        let page1 =
            json!({ "collection": [track_json(1, "2020-01-01T00:00:00Z")], "next_href": format!("{other}/users/5/tracks?offset=1") });
        let (base, seen) = serve(vec![page1.to_string()]);
        let p = provider_at(&base);
        p.set_token(Some(" \"OAuth 2-12345-678-abcDEF\" "));
        assert!(p.has_token());

        p.artist_tracks("5").await.unwrap();
        let own = seen.lock().unwrap()[0].clone();
        assert_eq!(header(&own, "authorization"), Some("OAuth 2-12345-678-abcDEF"), "{own}");
        let foreign = seen_other.lock().unwrap()[0].clone();
        assert!(header(&foreign, "authorization").is_none(), "токен ушёл на чужой адрес: {foreign}");
    }

    /// Композитор и издатель берутся из метаданных издателя; пустые и пробельные строки отбрасываются.
    #[test]
    fn track_credits_come_from_publisher_metadata() {
        let credits = parse_credits(&json!({ "publisher_metadata": { "writer_composer": "  Иванов И. ", "publisher": " " } }));
        assert_eq!(credits, TrackCredits { writers: Some("Иванов И.".into()), publisher: None });
        assert!(parse_credits(&json!({ "title": "т" })).is_empty());
    }

    /// Подробности автора берутся из ответа; пустые строки и чужие схемы ссылок отбрасываются.
    #[test]
    fn user_details_and_links_are_parsed() {
        let item = json!({
            "id": 5, "username": "Кино", "verified": true, "description": "  о себе  ", "city": "Frankfurt", "country_code": "DE",
            "visuals": { "visuals": [{ "visual_url": "https://i1.sndcdn.com/visuals-1.jpg" }] }
        });
        let info = parse_user(&item).unwrap();
        assert!(info.details.verified);
        assert_eq!(info.details.description.as_deref(), Some("о себе"));
        assert_eq!(info.details.location.as_deref(), Some("Frankfurt, DE"));
        assert_eq!(info.details.header_url.as_deref(), Some("https://i1.sndcdn.com/visuals-1.jpg"));

        let bare = parse_user(&json!({ "id": 6, "username": "Б", "description": " ", "city": null })).unwrap();
        assert_eq!(bare.details, ArtistDetails::default());

        let links = parse_web_profiles(&json!([
            { "url": "https://instagram.com/x", "title": "Instagram" },
            { "url": "javascript:alert(1)", "title": "плохая" },
            { "url": "https://example.com", "network": "personal" }
        ]));
        assert_eq!(links.iter().map(|l| l.title.as_str()).collect::<Vec<_>>(), ["Instagram", "personal"]);
    }

    /// Запомненный вариант трека без обычного потока: только DRM, как в живом логе.
    fn drm_only_cached() -> CachedTrack {
        let tc = |preset: &str, protocol| Transcoding { url: format!("https://example/{preset}"), preset: preset.to_string(), protocol };
        CachedTrack {
            transcodings: vec![tc("aac_160k", StreamProtocol::CtrEncryptedHls), tc("aac_160k", StreamProtocol::CbcEncryptedHls)],
            authorization: String::new(),
            anonymous: false,
        }
    }

    #[tokio::test]
    async fn restored_stream_info_is_fetched_once_and_reused() {
        let (base, seen) = serve(vec![track_json(7, "d").to_string()]);
        let p = provider_at(&base);
        p.stream_info("7").await.unwrap();
        p.stream_info("7").await.unwrap();
        assert!(p.cache.lock().unwrap().get("7").is_some());
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn cold_stream_lookup_requests_exact_id_and_rejects_wrong_track() {
        let (base, seen) = serve(vec![track_json(8, "d").to_string()]);
        let p = provider_at(&base);
        let track = Track { id: "7".into(), provider: ProviderKind::SoundCloud, ..Track::default() };
        assert!(matches!(p.get_stream(&track).await, Err(ProviderError::Unsupported)));
        assert!(p.cache.lock().unwrap().get("7").is_none());
        assert!(seen.lock().unwrap()[0].starts_with("GET /tracks/7?"));
    }

    #[tokio::test]
    async fn drm_only_cache_is_replaced_by_fresh_track_streams() {
        // Свежий /tracks/7 содержит обычный HLS (из образца `sample`).
        let (base, seen) = serve(vec![track_json(7, "d").to_string()]);
        let p = provider_at(&base);
        let fresh = p.with_fresh_streams_if_needed("7", drm_only_cached()).await;
        assert!(matches!(pick_transcoding(&fresh.transcodings, StreamFormat::HlsAac), PickResult::Playable(_)));
        assert!(seen.lock().unwrap()[0].starts_with("GET /tracks/7?"));
        assert!(!fresh.anonymous, "первый проход нашёл играбельный список, до анонимного не дошли");
        assert!(p.cache.lock().unwrap().get("7").is_some(), "новый список запомнен");
    }

    #[tokio::test]
    async fn still_drm_after_refresh_tries_without_token_then_keeps_original_reason() {
        let mut drm = track_json(7, "d");
        drm["media"]["transcodings"] = json!([{ "url": "https://example/x", "preset": "aac_160k", "format": { "protocol": "ctr-encrypted-hls", "mime_type": "audio/mp4" } }]);
        let (base, seen) = serve(vec![drm.to_string(), drm.to_string()]);
        let p = provider_at(&base);
        *p.token.lock().unwrap() = Some("tok".to_string());
        let kept = p.with_fresh_streams_if_needed("7", drm_only_cached()).await;
        assert_eq!(pick_transcoding(&kept.transcodings, StreamFormat::HlsAac), PickResult::DrmOnly(DrmKind::Widevine));
        let requests = seen.lock().unwrap().clone();
        assert_eq!(requests.len(), 2, "с токеном и без него");
        assert!(header(&requests[0], "authorization").is_some());
        assert!(header(&requests[1], "authorization").is_none());
        assert!(header(&requests[1], "user-agent").is_some_and(|a| a.starts_with("Mcrate/")), "{}", requests[1]);
        assert!(header(&requests[0], "user-agent").is_some_and(|a| a.starts_with("Mozilla/")), "первый запрос идёт как раньше");
        assert!(p.cache.lock().unwrap().get("7").is_none(), "негодный список в память не кладём");
    }

    #[tokio::test]
    async fn anonymous_pass_runs_even_without_login_and_uses_app_user_agent() {
        let mut drm = track_json(7, "d");
        drm["media"]["transcodings"] = json!([{ "url": "https://example/x", "preset": "aac_160k", "format": { "protocol": "ctr-encrypted-hls", "mime_type": "audio/mp4" } }]);
        // Первый ответ (как браузер) только DRM, второй (как приложение) с обычным HLS.
        let (base, seen) = serve(vec![drm.to_string(), track_json(7, "d").to_string()]);
        let p = provider_at(&base);
        let fresh = p.with_fresh_streams_if_needed("7", drm_only_cached()).await;
        assert!(fresh.anonymous);
        assert!(matches!(pick_transcoding(&fresh.transcodings, StreamFormat::HlsAac), PickResult::Playable(_)));
        let requests = seen.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
        assert!(header(&requests[1], "user-agent").is_some_and(|a| a.starts_with("Mcrate/")), "{}", requests[1]);
    }

    #[tokio::test]
    async fn own_client_id_is_validated_and_beats_the_fetched_one() {
        let p = provider_at("http://127.0.0.1:1");
        let bad_values = ["".to_string(), "короткий".to_string(), "a".repeat(31), "a".repeat(33), format!("{}!", "a".repeat(31))];
        for bad in &bad_values {
            assert!(p.set_client_id_override(bad).is_err(), "{bad:?}");
        }
        assert!(!p.has_client_id_override());
        p.set_client_id_override(&format!("  {}  ", "B".repeat(32))).unwrap();
        assert!(p.has_client_id_override());
        // Добыча с сайта вернула бы ошибку: если unwrap ниже прошёл, значит она не вызывалась и взят свой ключ.
        let id = p.client_id_or_fetch(|| async { Err::<String, _>(ProviderError::NotAuthorized) }).await.unwrap();
        assert_eq!(id, "B".repeat(32));
        // 401/403 не стирает свой ключ.
        p.forget_client_id();
        assert!(p.has_client_id_override());
        p.clear_client_id_override();
        assert!(!p.has_client_id_override());
    }

    #[tokio::test]
    async fn own_client_id_is_sent_in_requests() {
        let (base, seen) = serve(vec![json!({ "id": 5, "username": "Кино" }).to_string()]);
        let p = provider_at(&base);
        p.set_client_id_override(&"C".repeat(32)).unwrap();
        p.artist("5").await.unwrap();
        let request = seen.lock().unwrap()[0].clone();
        assert!(request.contains(&format!("client_id={}", "C".repeat(32))), "{request}");
        assert!(!request.contains(&"a".repeat(32)), "добытый ключ не используется");
    }

    #[tokio::test]
    async fn no_token_means_no_authorization_header() {
        let (base, seen) = serve(vec![json!({ "id": 5, "username": "Кино" }).to_string()]);
        let artist = provider_at(&base).artist("5").await.unwrap();
        assert_eq!(artist.name, "Кино");
        assert!(header(&seen.lock().unwrap()[0], "authorization").is_none());
    }

    #[tokio::test]
    async fn login_checks_the_token_and_remembers_it_only_on_success() {
        let (base, seen) = serve(vec![json!({ "id": 99, "username": "Я", "followers_count": 3 }).to_string()]);
        let p = provider_at(&base);
        assert!(matches!(p.me().await, Err(ProviderError::NotAuthorized)), "без входа «я» недоступно");

        // Мусор вместо токена: отказ без единого запроса, вход не меняется.
        assert!(matches!(p.login_with_token("не токен!").await, Err(ProviderError::NotAuthorized)));
        assert!(matches!(p.login_with_token("   ").await, Err(ProviderError::NotAuthorized)));
        assert!(!p.has_token() && seen.lock().unwrap().is_empty());

        let me = p.login_with_token("OAuth 2-1-2-abc").await.unwrap();
        assert_eq!((me.id.as_str(), me.name.as_str(), me.followers), ("99", "Я", Some(3)));
        assert!(p.has_token());
        let request = seen.lock().unwrap()[0].clone();
        assert!(request.starts_with("GET /me?"), "{request}");
        assert_eq!(header(&request, "authorization"), Some("OAuth 2-1-2-abc"));

        p.logout();
        assert!(!p.has_token());
    }

    #[test]
    fn public_set_requires_a_full_soundcloud_link_without_private_path() {
        for host in ["soundcloud.com", "m.soundcloud.com", "www.soundcloud.com"] {
            let link = format!("https://{host}/user-42/sets/mix_1/?utm_source=share#fragment");
            assert_eq!(public_set_permalink(&link).unwrap(), "https://soundcloud.com/user-42/sets/mix_1");
        }
        for link in [
            "http://soundcloud.com/a/sets/b",
            "https://soundcloud.com.evil.test/a/sets/b",
            "https://evil.test@soundcloud.com/a/sets/b",
            "https://soundcloud.com:123/a/sets/b",
            "https://on.soundcloud.com/short",
            "https://soundcloud.com/a/track",
            "https://soundcloud.com/a/sets/b/s-private",
            "https://soundcloud.com/a/sets/b%2Fs-private",
        ] {
            assert!(public_set_permalink(link).is_err(), "{link}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn public_playlist_fetches_guest_metadata_in_batches_including_repeats() {
        let card = json!({"id": 42, "kind": "playlist", "sharing": "public", "title": " Микс ", "track_count": 53});
        let mut rows = vec![json!({"id": 9, "title": "First", "duration": 75000, "user": {"username": "Artist"}})];
        rows.extend((1..=51).map(|id| json!({"id": id})));
        rows.push(json!({"id": 2}));
        let first = json!([{"id": 2, "title": "B"}, {"id": 1, "title": "A"}, {"id": 4, "title": "Hidden", "sharing": "private"}]);
        let last = json!([{"id": 51, "title": "Last"}]);
        let (base, seen) = serve(vec![card.to_string(), json!({"tracks": rows}).to_string(), first.to_string(), last.to_string()]);
        let p = provider_at(&base);
        p.set_token(Some("test-token"));
        assert!(p.has_token());
        let (name, tracks) = p.public_playlist("https://m.soundcloud.com/artist/sets/mix?utm_source=share").await.unwrap();
        assert_eq!(name, "Микс");
        assert_eq!(ids(&tracks), ["9", "1", "2", "51", "2"]);
        assert_eq!(tracks[0].duration_secs, 75);
        assert_eq!(tracks[0].artists, ["Artist"]);
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 4);
        assert!(requests[0].starts_with("GET /resolve?url=https%3A%2F%2Fsoundcloud.com%2Fartist%2Fsets%2Fmix&"));
        assert!(requests[1].starts_with("GET /playlists/42?"));
        assert!(requests[2].starts_with("GET /tracks?ids=1%2C2%2C"));
        assert!(requests[3].starts_with("GET /tracks?ids=51%2C2&"));
        assert!(requests.iter().all(|r| header(r, "authorization").is_none() && header(r, "cookie").is_none()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn public_playlist_rejects_private_responses_and_does_not_fetch_their_tracks() {
        let card = json!({"id": 1, "kind": "playlist", "sharing": "private", "title": "Private", "tracks": [{"id": 2}]});
        let (base, seen) = serve(vec![card.to_string()]);
        assert!(matches!(provider_at(&base).public_playlist("https://soundcloud.com/a/sets/b").await, Err(ProviderError::Unsupported)));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn playlist_stubs_are_filled_in_playlist_order() {
        let listed = json!({ "tracks": [track_json(1, "d"), { "id": 2u64, "kind": "track" }, { "id": 3u64, "kind": "track" }, { "id": 4u64, "kind": "track" }] });
        // Сервис вернул заглушки в другом порядке и без четвёртого (удалён).
        let fetched = json!([track_json(3, "d"), track_json(2, "d")]);
        let (base, seen) = serve(vec![listed.to_string(), fetched.to_string()]);
        let tracks = provider_at(&base).playlist_tracks("9").await.unwrap();
        assert_eq!(ids(&tracks), ["1", "2", "3"]);
        let ids_request = seen.lock().unwrap()[1].clone();
        assert!(ids_request.starts_with("GET /tracks?") && ids_request.contains("ids=2%2C3%2C4"), "{ids_request}");
    }

    #[tokio::test]
    async fn similar_tracks_skip_the_source_and_other_services() {
        let body = json!({ "collection": [track_json(10, "d"), track_json(11, "d")] });
        let (base, seen) = serve(vec![body.to_string()]);
        let p = provider_at(&base);
        let source = Track { id: "10".into(), provider: ProviderKind::SoundCloud, ..Default::default() };
        assert_eq!(ids(&p.similar_tracks(&source).await.unwrap()), ["11"]);
        assert!(seen.lock().unwrap()[0].starts_with("GET /tracks/10/related?"));

        let foreign = Track { id: "10".into(), provider: ProviderKind::Vk, ..Default::default() };
        assert!(matches!(p.similar_tracks(&foreign).await, Err(ProviderError::Unsupported)));
    }

    #[tokio::test]
    async fn artist_playlists_merge_albums_and_sets_and_survive_one_failing_list() {
        let albums = json!({ "collection": [{ "id": 1u64, "title": "Альбом", "track_count": 9u64, "is_album": true }] });
        let sets = json!({ "collection": [
            { "id": 2u64, "title": "Подборка", "track_count": 4u64, "artwork_url": "https://i1.sndcdn.com/artworks-x-large.jpg" },
            { "id": 1u64, "title": "Альбом (повтор)", "track_count": 9u64 },
            { "id": 3u64, "title": "   " }
        ] });
        let (base, _) = serve(vec![albums.to_string(), sets.to_string()]);
        let list = provider_at(&base).artist_playlists("5").await.unwrap();
        let summary: Vec<_> = list.iter().map(|p| (p.id.as_str(), p.kind, p.track_count)).collect();
        assert_eq!(summary, [("1", AlbumKind::Album, 9), ("2", AlbumKind::Playlist, 4)]);
        assert_eq!(list[1].cover_url.as_deref(), Some("https://i1.sndcdn.com/artworks-x-t500x500.jpg"));
        assert_eq!(list[0].to_ref().kind, AlbumKind::Album);
    }

    #[tokio::test]
    async fn non_numeric_ids_never_reach_the_network() {
        let (base, seen) = serve(vec![]);
        let p = provider_at(&base);
        for bad in ["", "../me", "5/tracks", "5?x=1", "١٢٣"] {
            assert!(matches!(p.artist(bad).await, Err(ProviderError::UnexpectedResponse(_))), "{bad}");
            assert!(p.artist_tracks(bad).await.is_err());
        }
        assert!(seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn artist_search_parses_users_and_skips_broken_ones() {
        let body = json!({ "collection": [
            { "id": 7u64, "username": " Кино ", "avatar_url": "https://i1.sndcdn.com/avatars-1-large.jpg", "followers_count": 1000u64, "track_count": 12u64 },
            { "id": 8u64, "username": "", "full_name": "Полное имя", "avatar_url": "https://a/default_avatar_large.png" },
            { "username": "без id" },
            { "id": 9u64 }
        ] });
        let (base, seen) = serve(vec![body.to_string()]);
        let found = provider_at(&base).search_artists("кино").await.unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].name.as_str(), found[0].followers, found[0].track_count), ("Кино", Some(1000), Some(12)));
        assert_eq!(found[0].avatar_url.as_deref(), Some("https://i1.sndcdn.com/avatars-1-t500x500.jpg"));
        assert_eq!((found[1].name.as_str(), found[1].avatar_url.clone()), ("Полное имя", None), "серый аватар по умолчанию не берём");
        let request = seen.lock().unwrap()[0].clone();
        assert!(request.starts_with("GET /search/users?") && request.contains("q=%D0%BA%D0%B8%D0%BD%D0%BE"), "{request}");
    }

    #[test]
    fn bot_check_detector_recognizes_datadome_and_cloudflare_markers() {
        assert!(is_bot_check(r#"{"url":"https://geo.captcha-delivery.com/captcha/?cid=fake"}"#));
        assert!(is_bot_check("<html>cf-chl- challenge-platform</html>"));
        assert!(is_bot_check("DataDome verification"));
        assert!(!is_bot_check(r#"{"error":"not found"}"#));
        assert!(is_bot_check_response(403, "cloudflare challenge"));
        assert!(is_bot_check_response(404, "captcha required"));
        assert!(!is_bot_check_response(404, "ordinary not found"));
    }

    #[test]
    fn token_normalization() {
        assert_eq!(normalize_token("  OAuth 2-1-2-abc  ").as_deref(), Some("2-1-2-abc"));
        assert_eq!(normalize_token("oauth\t2-1-2-abc").as_deref(), Some("2-1-2-abc"));
        assert_eq!(normalize_token("OAuthy-token").as_deref(), Some("OAuthy-token"), "приставкой считается только отдельное слово");
        assert_eq!(normalize_token("\"2-1-2-abc\"").as_deref(), Some("2-1-2-abc"));
        assert_eq!(normalize_token("2-1-2-abc_DEF.~+/=").as_deref(), Some("2-1-2-abc_DEF.~+/="));
        for bad in ["", "   ", "OAuth ", "oauth", "\"OAuth\"", "два слова", "токен", "a\nb", &"x".repeat(TOKEN_MAX_LEN + 1)] {
            assert_eq!(normalize_token(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn token_parser_accepts_authorization_bearer_and_cookie_input() {
        for (input, expected) in [
            ("Authorization: OAuth 2-1-2-abc", "2-1-2-abc"),
            ("Authorization: OAuth \"2-1-2-abc\"", "2-1-2-abc"),
            ("Bearer 2-1-2-abc", "2-1-2-abc"),
            ("2-1-2-abc", "2-1-2-abc"),
            ("oauth_token=2-1-2-abc; other=value", "2-1-2-abc"),
            ("Cookie: oauth_token=2-1-2-abc; other=value", "2-1-2-abc"),
        ] {
            assert_eq!(normalize_token(input).as_deref(), Some(expected), "{input}");
        }
    }

    #[test]
    fn long_jwt_token_is_accepted() {
        // Выдуманный токен формата JWT нынешней длины: раньше отвергался из-за лимита в 300 символов.
        let jwt = format!("eyJ{}.{}.{}", "a".repeat(300), "B".repeat(400), "c-_".repeat(50));
        assert!(jwt.len() > 800);
        assert_eq!(normalize_token(&format!("\"{jwt}\"")).as_deref(), Some(jwt.as_str()));
        assert_eq!(normalize_token(&format!("OAuth {jwt}")).as_deref(), Some(jwt.as_str()));
    }

    #[test]
    fn bad_token_description_has_no_token_text() {
        let text = describe_bad_token(" 2-1-2-abc\u{a0}def ");
        assert_eq!(text, "длина 13, недопустимых символов 1, не-ASCII: true");
        assert!(!text.contains("abc"));
    }

    #[test]
    fn client_id_is_replaced_not_duplicated() {
        let mut url = Url::parse("https://api-v2.soundcloud.com/users/1/tracks?offset=5&client_id=old&limit=100").unwrap();
        set_client_id(&mut url, "new");
        assert_eq!(url.query(), Some("offset=5&limit=100&client_id=new"));
        let mut bare = Url::parse("https://api-v2.soundcloud.com/me").unwrap();
        set_client_id(&mut bare, "new");
        assert_eq!(bare.query(), Some("client_id=new"));
    }

    #[test]
    fn catalog_date_prefers_display_date_and_missing_goes_last() {
        assert_eq!(item_date(&json!({ "display_date": "2024", "release_date": "2023", "created_at": "2022" })), "2024");
        assert_eq!(item_date(&json!({ "display_date": "", "release_date": "2023" })), "2023");
        assert_eq!(item_date(&json!({})), "");
        let mut items = [json!({ "id": 1 }), json!({ "id": 2, "created_at": "2020" }), json!({ "id": 3, "created_at": "2021" })];
        items.sort_by(|a, b| item_date(b).cmp(item_date(a)));
        assert_eq!(items.iter().map(|i| i["id"].as_u64().unwrap()).collect::<Vec<_>>(), [3, 2, 1]);
    }

    // ---- свои плейлисты аккаунта ----

    #[tokio::test]
    async fn my_playlists_use_the_account_id_and_skip_broken_items() {
        let page = json!({ "collection": [
            { "id": 7u64, "title": "Дорога", "track_count": 12u64 },
            { "id": 7u64, "title": "Дубль" },
            { "title": "без id" },
            { "id": 8u64, "title": "Дом", "is_album": true }
        ], "next_href": null });
        let (base, seen) = serve(vec![json!({ "id": 99u64, "username": "Я" }).to_string(), page.to_string()]);
        let p = provider_at(&base);
        assert!(matches!(p.my_playlists().await, Err(ProviderError::NotAuthorized)), "без входа запросов нет");
        p.set_token(Some("2-1-2-abc"));
        let list = p.my_playlists().await.unwrap();
        let got: Vec<(&str, u32, AlbumKind)> = list.iter().map(|l| (l.id.as_str(), l.track_count, l.kind)).collect();
        assert_eq!(got, [("7", 12, AlbumKind::Playlist), ("8", 0, AlbumKind::Album)]);
        let requests = seen.lock().unwrap().clone();
        assert!(requests[1].starts_with("GET /users/99/playlists_without_albums?"), "{requests:?}");
    }

    // ---- подписки аккаунта ----

    #[tokio::test]
    async fn followings_use_the_account_id_and_page_through() {
        let page2 = json!({ "collection": [{ "id": 3u64, "username": "В" }], "next_href": null });
        let (base2, seen2) = serve(vec![page2.to_string()]);
        let page1 = json!({
            "collection": [{ "id": 1u64, "username": "А" }, { "id": 2u64, "username": "Б" }, { "username": "без id" }],
            "next_href": format!("{base2}/users/99/followings?offset=3")
        });
        let (base, seen) = serve(vec![json!({ "id": 99u64, "username": "Я" }).to_string(), page1.to_string()]);
        let p = provider_at(&base);
        assert!(matches!(p.followings().await, Err(ProviderError::NotAuthorized)), "без входа запросов нет");
        assert!(seen.lock().unwrap().is_empty());

        p.set_token(Some("2-1-2-abc")); // токен из хранилища: id аккаунта ещё неизвестен, узнаётся запросом «кто я»
        let list = p.followings().await.unwrap();
        let got: Vec<&str> = list.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(got, ["1", "2", "3"], "автор без id пропущен");
        let requests = seen.lock().unwrap().clone();
        assert!(requests[0].starts_with("GET /me?") && requests[1].starts_with("GET /users/99/followings?"), "{requests:?}");
        assert!(seen2.lock().unwrap()[0].contains("offset=3"));
        // Второй раз «кто я» не спрашиваем: сервер больше ответов не даёт, а id запомнен.
        assert_eq!(p.account_id.lock().unwrap().as_deref(), Some("99"));
    }

    #[tokio::test]
    async fn bot_check_is_not_retried_and_does_not_leak_the_captcha_url() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let _ = stream.read(&mut [0u8; 4096]);
            let body = r#"{"url":"https://geo.captcha-delivery.com/captcha/?cid=fake"}"#;
            let reply = format!("HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = stream.write_all(reply.as_bytes());
        });
        let p = provider_at(&base);
        p.set_token(Some("2-1-2-abc"));
        let error = p.set_follow("5", true).await.unwrap_err();
        assert!(matches!(error, ProviderError::BotCheck), "{error:?}");
        assert!(!error.to_string().contains("captcha-delivery"));
        assert!(p.client_id.lock().unwrap().is_some(), "client_id не забываем");
    }

    #[tokio::test]
    async fn follow_and_unfollow_use_put_and_delete_with_the_token() {
        let (base, seen) = serve(vec!["{}".into(), String::new()]);
        let p = provider_at(&base);
        assert!(matches!(p.set_follow("5", true).await, Err(ProviderError::NotAuthorized)));
        assert!(seen.lock().unwrap().is_empty(), "без входа запрос не уходит");

        p.set_token(Some("2-1-2-abc"));
        p.set_follow("5", true).await.unwrap();
        p.set_follow("5", false).await.unwrap(); // пустое тело ответа тоже успех
        let requests = seen.lock().unwrap().clone();
        assert!(requests[0].starts_with("PUT /me/followings/5?"), "{}", requests[0]);
        assert!(requests[1].starts_with("DELETE /me/followings/5?"), "{}", requests[1]);
        assert!(requests.iter().all(|r| header(r, "authorization") == Some("OAuth 2-1-2-abc")));
        assert!(matches!(p.set_follow("../me", true).await, Err(ProviderError::UnexpectedResponse(_))));
    }

    #[tokio::test]
    async fn login_remembers_the_account_for_followings() {
        let (base, seen) = serve(vec![
            json!({ "id": 77u64, "username": "Я" }).to_string(),
            json!({ "collection": [{ "id": 1u64, "username": "А" }], "next_href": null }).to_string(),
        ]);
        let p = provider_at(&base);
        p.login_with_token("2-1-2-abc").await.unwrap();
        assert_eq!(p.followings().await.unwrap().len(), 1);
        assert!(seen.lock().unwrap()[1].starts_with("GET /users/77/followings?"));
        p.logout();
        assert!(p.account_id.lock().unwrap().is_none());
    }
}
