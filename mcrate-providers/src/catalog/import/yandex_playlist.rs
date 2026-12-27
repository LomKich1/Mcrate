//! Неофициальный API Яндекс Музыки. Карточки треков могут прийти вместе с плейлистом
//! или отдельными пачками в другом порядке. Порядок задаёт только исходный список.

use std::collections::HashMap;

use super::{
    IMPORT_MAX_ENTRIES, ImportEntry, ParsedList, ProviderError, ProviderResult, Value, YandexMusicProvider, id, json, number, yandex_entry,
};

/// Ограничиваем размер формы запроса карточек.
const BATCH: usize = 100;

/// Старые ссылки содержат логин и номер, новые — идентификатор плейлиста с префиксом `lk.` или без него.
pub(super) fn api_path(parts: &[&str]) -> Option<String> {
    match parts {
        ["users", user, "playlists", kind] if valid_user(user) => Some(format!("users/{user}/playlists/{}", number(kind)?)),
        ["playlists", key] if valid_uuid(key.strip_prefix("lk.").unwrap_or(key)) => Some(format!("playlist/{key}")),
        _ => None,
    }
}

fn valid_user(user: &str) -> bool {
    (1..=128).contains(&user.len())
        && user.bytes().any(|b| b.is_ascii_alphanumeric())
        && user.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn valid_uuid(key: &str) -> bool {
    key.len() == 36 && key.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

pub(super) async fn load(api: &YandexMusicProvider, path: &str) -> ProviderResult<ParsedList> {
    let data = json(api.request(path)).await?;
    let playlist = &data["result"];
    let rows = playlist["tracks"].as_array().ok_or(ProviderError::Unsupported)?;
    let mut list = ParsedList { truncated: rows.len() > IMPORT_MAX_ENTRIES, ..Default::default() };
    for chunk in rows[..rows.len().min(IMPORT_MAX_ENTRIES)].chunks(BATCH) {
        let missing: Vec<_> = chunk.iter().filter(|r| yandex_entry(&r["track"]).is_none()).filter_map(|r| id(&r["id"])).collect();
        let mut cards = HashMap::new();
        if !missing.is_empty() {
            let response = json(api.track_batch(&missing)).await?;
            for t in response["result"].as_array().ok_or(ProviderError::Unsupported)? {
                if let (Some(key), Some(entry)) = (id(&t["id"]), yandex_entry(t)) {
                    cards.insert(key, entry);
                }
            }
        }
        append(&mut list, chunk, &cards);
    }
    Ok(list)
}

fn append(list: &mut ParsedList, rows: &[Value], cards: &HashMap<String, ImportEntry>) {
    for row in rows {
        let entry = yandex_entry(&row["track"]).or_else(|| cards.get(&id(&row["id"])?).cloned());
        if let Some(entry) = entry {
            list.entries.push(entry);
        } else {
            list.skipped += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::CatalogLink;
    use serde_json::json;

    #[test]
    fn accepts_only_playlist_paths_with_safe_segments() {
        let key = "lk.01234567-0123-4567-89ab-000000000000";
        let raw = format!("https://music.yandex.ru/playlists/{key}?utm_source=test");
        let parsed = CatalogLink::parse(&raw).unwrap();
        assert_eq!(parsed.0, super::super::Source::YandexPlaylist(format!("playlist/{key}")));
        assert_eq!(api_path(&["users", "a.b-1", "playlists", "3"]).as_deref(), Some("users/a.b-1/playlists/3"));
        for path in ["users/a%2Fb/playlists/3", "users/a/playlists/0", "playlists/abc", "playlists/lk."] {
            assert!(CatalogLink::parse(&format!("https://music.yandex.ru/{path}")).is_none());
        }
    }

    #[test]
    fn cards_follow_source_order_and_missing_entries_are_counted() {
        let rows = json!([{"id":4}, {"track":{"title":"B","artists":[{"name":"Artist"}]}}, {"id":"5"}, {"id":4}, {"id":3}]);
        let entry = |title: &str| ImportEntry { title: title.to_owned(), artist: None, duration_secs: None };
        let cards = HashMap::from([("3".into(), entry("C")), ("4".into(), entry("A"))]);
        let mut list = ParsedList::default();
        append(&mut list, rows.as_array().unwrap(), &cards);
        assert_eq!(list.skipped, 1);
        assert_eq!(list.entries.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["A", "B", "A", "C"]);
    }
}
