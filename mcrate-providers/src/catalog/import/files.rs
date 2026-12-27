//! Чтение экспорта Spotify и обычных списков. Записи с адресами вместо названий
//! не отправляем в чужой поиск: среди них могут быть приватные ссылки.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use mcrate_core::import::{IMPORT_MAX_ENTRIES, ImportEntry, ListFormat, ParsedList, decode_text, parse_list};
use serde_json::Value;

use super::text;

pub const FILE_EXTENSIONS: &[&str] = &["csv", "tsv", "m3u", "m3u8", "txt", "json"];
/// С запасом для выгрузки на 5000 записей с дополнительными колонками.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

pub fn read_list(path: &Path) -> Result<ParsedList, &'static str> {
    let mut bytes = Vec::new();
    File::open(path).and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes)).map_err(|_| "Не удалось прочитать файл")?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    parse_list_bytes(&name, &bytes)
}

/// SAF на Android возвращает поток, а не путь. Разбираем тот же формат без временной копии на диске.
pub fn parse_list_bytes(name: &str, bytes: &[u8]) -> Result<ParsedList, &'static str> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Файл больше 8 МБ. Разделите список на части");
    }
    parse(name, &decode_text(bytes))
}

fn parse(name: &str, data: &str) -> Result<ParsedList, &'static str> {
    let mut list = if name.to_ascii_lowercase().ends_with(".json") {
        let json: Value = serde_json::from_str(data).map_err(|_| "Не удалось прочитать JSON")?;
        spotify(&json).ok_or("Нужен файл Spotify YourLibrary.json или Playlist*.json")?
    } else {
        let format = ListFormat::detect(name, data).ok_or("Нужен список CSV, M3U или JSON Spotify")?;
        parse_list(format, data)
    };
    let before = list.entries.len();
    let valid = |s: &str| s.len() <= 1024 && !s.contains("://") && !s.contains('\0') && !s.starts_with("spotify:");
    list.entries.retain(|e| valid(&e.title) && e.artist.as_deref().is_none_or(valid));
    list.skipped += before - list.entries.len();
    Ok(list)
}

/// В архиве данных аккаунта есть два формата: библиотека и один или несколько плейлистов.
/// Файлы истории прослушиваний не читаем: они содержат дополнительные личные данные.
fn spotify(root: &Value) -> Option<ParsedList> {
    let mut list = ParsedList::default();
    let mut add = |title: &Value, artist: &Value| {
        if let Some(title) = text(title) {
            if list.entries.len() == IMPORT_MAX_ENTRIES {
                list.truncated = true;
            } else {
                list.entries.push(ImportEntry { title: title.into(), artist: text(artist).map(str::to_owned), duration_secs: None });
            }
        } else {
            list.skipped += 1;
        }
    };
    if let Some(tracks) = root["tracks"].as_array() {
        for track in tracks {
            add(&track["track"], &track["artist"]);
        }
    } else {
        for playlist in root["playlists"].as_array()? {
            for item in playlist["items"].as_array()? {
                let track = &item["track"];
                add(&track["trackName"], &track["artistName"]);
            }
        }
    }
    Some(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_exports_keep_order_skip_episodes_and_ignore_other_data() {
        let list = parse("YourLibrary.JSON", r#"{"tracks":[{"artist":"A","track":"One","uri":"spotify:track:1"}]}"#).unwrap();
        assert_eq!(list.entries[0].artist.as_deref(), Some("A"));
        let json = r#"{"playlists":[{"items":[{"track":{"trackName":"One","artistName":"A"}},{"episode":{}}]},
            {"items":[{"track":{"trackName":"Two","artistName":"B"}}]}]}"#;
        let list = parse("Playlist1.json", json).unwrap();
        assert_eq!(list.skipped, 1);
        assert_eq!(list.entries.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
        assert!(parse("other.json", "[{}]").is_err());
    }

    #[test]
    fn csv_skips_urls_instead_of_searching_for_them() {
        let list = parse("tracks.csv", "Artist,Track Name\nA,Song\nB,https://example.org/example?key=fake").unwrap();
        assert_eq!((list.entries.len(), list.skipped), (1, 1));
    }
}
