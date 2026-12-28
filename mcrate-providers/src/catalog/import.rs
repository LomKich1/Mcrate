//! Перенос метаданных, не аудио. Введённую ссылку не открываем: берём только идентификатор,
//! а запрос строим к фиксированному API сервиса, без параметров из ссылки.

mod files;
mod yandex_playlist;
pub use files::{FILE_EXTENSIONS, parse_list_bytes, read_list};

use super::{VkMusicProvider, YandexMusicProvider, client, https, id, json, text, vk};
use mcrate_core::MusicProvider;
use mcrate_core::import::{IMPORT_MAX_ENTRIES, ImportEntry, ParsedList};
use mcrate_core::import::{ImportService, ProviderImport};
use mcrate_core::{ProviderError, ProviderKind, ProviderResult, Track};
use serde_json::Value;
use std::time::Duration;

/// Для большого списка не отправляем запросы к сервису непрерывно. Свои файлы ищутся без ожидания.
pub struct CatalogSearch<'a>(pub &'a dyn MusicProvider);

#[async_trait::async_trait]
impl ImportService for CatalogSearch<'_> {
    fn kind(&self) -> ProviderKind {
        self.0.kind()
    }

    async fn find_track(&self, entry: &ImportEntry) -> ProviderResult<Option<(Track, f32)>> {
        if self.kind() == ProviderKind::Local {
            // Поиск в памяти сам не отдаёт управление: даём возможность отменить длинный список.
            tokio::task::yield_now().await;
        } else {
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
        ProviderImport(self.0).find_track(entry).await
    }
}

/// Проверяем полную ссылку до сети. Провайдер возьмёт из неё только путь или идентификатор списка.
pub(crate) fn playlist_url(link: &str, hosts: &[&str]) -> ProviderResult<reqwest::Url> {
    let link = link.trim();
    https(link)
        .filter(|url| {
            link.get(..8).is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
                && !link.contains(['\\', '\r', '\n', '\t'])
                && url.port().is_none()
                && url.host_str().is_some_and(|host| hosts.contains(&host))
        })
        .ok_or(ProviderError::Unsupported)
}

/// Поддерживаемые ссылки на треки и публичные плейлисты.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogLink(Source);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Yandex(u64),
    YandexPlaylist(String),
    Vk(String),
    Deezer(u64),
    DeezerPlaylist(u64),
}

impl CatalogLink {
    /// Не принимаем короткие ссылки с перенаправлением и фрагменты произвольных адресов.
    pub fn parse(raw: &str) -> Option<Self> {
        let url = https(raw.trim())?;
        if url.port().is_some() {
            return None;
        }
        let path: Vec<_> = url.path().trim_matches('/').split('/').collect();
        let source = match url.host_str()? {
            "music.yandex.ru" | "music.yandex.com" | "music.yandex.by" | "music.yandex.kz" => match path.as_slice() {
                ["track", key] | ["album", _, "track", key] => Source::Yandex(number(key)?),
                _ => Source::YandexPlaylist(yandex_playlist::api_path(&path)?),
            },
            "vk.com" | "vk.ru" | "m.vk.com" | "m.vk.ru" => {
                let key = match path.as_slice() {
                    [s] => s.strip_prefix("audio")?,
                    ["audio", s] => s,
                    _ => return None,
                };
                if !vk::valid_id(key) {
                    return None;
                }
                Source::Vk(key.to_owned())
            }
            "deezer.com" | "www.deezer.com" => match path.as_slice() {
                ["track", key] | [_, "track", key] => Source::Deezer(number(key)?),
                ["playlist", key] | [_, "playlist", key] => Source::DeezerPlaylist(number(key)?),
                _ => return None,
            },
            _ => return None,
        };
        Some(Self(source))
    }

    pub fn kind(&self) -> ProviderKind {
        match self.0 {
            Source::Yandex(_) | Source::YandexPlaylist(_) => ProviderKind::Yandex,
            Source::Vk(_) => ProviderKind::Vk,
            Source::Deezer(_) | Source::DeezerPlaylist(_) => ProviderKind::Deezer,
        }
    }

    /// Ключ нужен только для VK и Яндекса. Метаданные могут быть доступны даже без права воспроизведения.
    pub async fn load(&self, token: Option<&str>) -> ProviderResult<ParsedList> {
        let data = match &self.0 {
            Source::Yandex(key) => {
                let api = YandexMusicProvider::new(token.ok_or(ProviderError::NotAuthorized)?)?;
                json(api.request(&format!("tracks/{key}"))).await?
            }
            Source::YandexPlaylist(path) => {
                let api = YandexMusicProvider::new(token.ok_or(ProviderError::NotAuthorized)?)?;
                return yandex_playlist::load(&api, path).await;
            }
            Source::Vk(key) => {
                let api = VkMusicProvider::new(token.ok_or(ProviderError::NotAuthorized)?)?;
                json(api.request("getById", ("audios", key))).await?
            }
            Source::Deezer(key) => json(client()?.get(format!("https://api.deezer.com/track/{key}"))).await?,
            Source::DeezerPlaylist(key) => return deezer_playlist(*key).await,
        };
        let entry = self.single(&data)?;
        Ok(ParsedList { entries: vec![entry], ..Default::default() })
    }

    fn single(&self, data: &Value) -> ProviderResult<ImportEntry> {
        let entry = match &self.0 {
            Source::Yandex(key) => {
                let t = &data["result"][0];
                if id(&t["id"]) != Some(key.to_string()) {
                    return Err(ProviderError::Unsupported);
                }
                yandex_entry(t)
            }
            Source::Vk(key) => {
                let result = vk::result(data)?;
                let t = &result.get("items").unwrap_or(result)[0];
                if vk::audio_id(t).as_ref() != Some(key) {
                    return Err(ProviderError::Unsupported);
                }
                metadata(t, text(&t["artist"]), t["duration"].as_u64())
            }
            Source::Deezer(key) if id(&data["id"]) == Some(key.to_string()) => deezer_entry(data),
            _ => None,
        };
        entry.ok_or(ProviderError::Unsupported)
    }
}

fn number(key: &str) -> Option<u64> {
    key.parse().ok().filter(|n| *n > 0)
}

fn metadata(t: &Value, artist: Option<&str>, seconds: Option<u64>) -> Option<ImportEntry> {
    Some(ImportEntry {
        title: text(&t["title"])?.to_owned(),
        artist: Some(artist?.to_owned()),
        duration_secs: seconds.and_then(|n| n.try_into().ok()).filter(|n| *n > 0),
    })
}

fn yandex_entry(t: &Value) -> Option<ImportEntry> {
    let artists: Vec<_> = t["artists"].as_array()?.iter().filter_map(|a| text(&a["name"])).collect();
    if artists.is_empty() {
        return None;
    }
    metadata(t, Some(&artists.join(", ")), t["durationMs"].as_u64().map(|ms| ms / 1000))
}

fn deezer_entry(t: &Value) -> Option<ImportEntry> {
    metadata(t, text(&t["artist"]["name"]), t["duration"].as_u64())
}

/// Не следуем по `next` из ответа: следующую страницу запрашиваем у того же API по смещению.
async fn deezer_playlist(key: u64) -> ProviderResult<ParsedList> {
    let api = client()?;
    let mut list = ParsedList::default();
    let mut index = 0;
    loop {
        let request = api.get(format!("https://api.deezer.com/playlist/{key}/tracks")).query(&[("index", index), ("limit", 100)]);
        let page = json(request).await?;
        let rows = page["data"].as_array().ok_or(ProviderError::Unsupported)?;
        for t in rows {
            if let Some(entry) = deezer_entry(t) {
                list.entries.push(entry);
            } else {
                list.skipped += 1;
            }
            index += 1;
            if index == IMPORT_MAX_ENTRIES {
                list.truncated = page["total"].as_u64().is_some_and(|n| n > index as u64) || page["next"].is_string();
                return Ok(list);
            }
        }
        if rows.is_empty() || !page["next"].is_string() {
            return Ok(list);
        }
    }
}

/// Длительность превью Deezer не годится для сравнения с полной записью в другом каталоге.
pub fn from_track(track: &Track) -> ImportEntry {
    ImportEntry {
        title: track.title.clone(),
        artist: (!track.artists.is_empty()).then(|| track.artists.join(", ")),
        duration_secs: (track.provider != ProviderKind::Deezer && track.duration_secs > 0).then_some(track.duration_secs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn links_discard_queries_and_accept_only_known_hosts_and_ids() {
        let link = CatalogLink::parse("https://music.yandex.ru/album/2/track/7?from=fake").unwrap();
        assert_eq!(link.0, Source::Yandex(7));
        assert_eq!(CatalogLink::parse("https://www.deezer.com/fr/playlist/5/").unwrap().0, Source::DeezerPlaylist(5));
        for bad in [
            "http://vk.com/audio1_2",
            "https://vk.com.evil.org/audio1_2",
            "https://vk.com/audio1_2,3_4",
            "https://fake@deezer.com/track/1",
            "https://music.yandex.ru/album/2",
            "https://deezer.com/track/0",
        ] {
            assert!(CatalogLink::parse(bad).is_none());
        }
    }

    #[test]
    fn metadata_only_no_stream_required_and_no_wrong_id() {
        let vk = CatalogLink::parse("https://vk.com/audio-1_2").unwrap();
        let data = json!({"response":[{"owner_id":-1,"id":2,"title":"T","artist":"A","duration":177}]});
        assert_eq!(vk.single(&data).unwrap().duration_secs, Some(177));
        assert!(CatalogLink(Source::Vk("1_2".into())).single(&data).is_err());
        let data = json!({"result":[{"id":"7","title":"T","available":false,"artists":[{"name":"A"},{"name":"B"}],"durationMs":180123}]});
        let ym = CatalogLink(Source::Yandex(7)).single(&data).unwrap();
        assert_eq!((ym.artist.as_deref(), ym.duration_secs), (Some("A, B"), Some(180)));
        let data = json!({"id":7,"title":"T","artist":{"name":"A"},"duration":178});
        assert_eq!(CatalogLink(Source::Deezer(7)).single(&data).unwrap().duration_secs, Some(178));
        assert_eq!(from_track(&Track { provider: ProviderKind::Deezer, duration_secs: 30, ..Default::default() }).duration_secs, None);
    }
}
