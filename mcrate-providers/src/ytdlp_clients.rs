//! Порядок клиентов YouTube для yt-dlp, который сработал на этом компьютере.
//!
//! yt-dlp умеет представляться YouTube разными «клиентами» (приложение для ТВ, VR-гарнитура, сайт в Safari...).
//! Какой из них отдаст звук, зависит от сети, страны и настроений YouTube: у одного человека работает `tv`,
//! у другого `android_vr`. Поэтому пробуем клиентов по одному и сработавшего ставим в начало списка: в следующий
//! раз первая же попытка, скорее всего, будет удачной, и не придётся ждать перебора.
//!
//! Файл `ytdlp_clients.json` свой у каждой установки: настройки разных людей друг другу не мешают.
//! Имена клиентов берём только из `KNOWN_CLIENTS`: они уходят аргументом в yt-dlp, а файл мог быть изменён руками.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Клиенты в порядке по умолчанию. `default` в конце: это собственный набор yt-dlp из нескольких клиентов сразу,
/// он медленнее, зато надёжнее, поэтому служит последней попыткой. Имена НЕ проверены на живом сервисе сегодня:
/// yt-dlp меняет набор клиентов; неизвестное имя он пропускает, и мы просто перейдём к следующему.
pub(crate) const KNOWN_CLIENTS: [&str; 5] = ["android_vr", "tv", "web_safari", "mweb", "default"];

/// Версия формата файла. Если формат когда-нибудь поменяется, старый файл просто не будет прочитан.
const FORMAT_VERSION: u64 = 1;

/// Запомненный порядок клиентов и файл, в котором он хранится (`None` = без сохранения на диск).
pub(crate) struct ClientOrder {
    clients: Vec<String>,
    file: Option<PathBuf>,
}

impl ClientOrder {
    /// Читает порядок из файла. Нет файла или он испорчен: порядок по умолчанию, это не ошибка.
    pub(crate) fn load(file: Option<PathBuf>) -> Self {
        let saved = file.as_deref().and_then(|path| std::fs::read_to_string(path).ok()).map(|text| parse(&text)).unwrap_or_default();
        Self { clients: merge(&saved), file }
    }

    /// Клиенты в порядке попыток.
    pub(crate) fn clients(&self) -> Vec<String> {
        self.clients.clone()
    }

    /// Клиент сработал: ставим его первым и сохраняем, если порядок изменился.
    /// Ошибку записи не показываем: это только подсказка для скорости, без неё всё работает.
    pub(crate) fn remember_success(&mut self, client: &str) {
        let Some(at) = self.clients.iter().position(|c| c == client) else { return };
        if at == 0 {
            return;
        }
        let moved = self.clients.remove(at);
        self.clients.insert(0, moved);
        if let Some(path) = &self.file {
            let _ = save(path, &self.clients);
        }
    }
}

/// Имена клиентов из текста файла в сохранённом порядке. Чужая версия или не JSON: пустой список.
fn parse(text: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    if json["version"].as_u64() != Some(FORMAT_VERSION) {
        return Vec::new();
    }
    json["clients"].as_array().map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

/// Сохранённые известные клиенты идут первыми, за ними недостающие из списка по умолчанию.
/// Неизвестные имена и повторы отбрасываются: так новый клиент из обновления попадёт в список сам.
fn merge(saved: &[String]) -> Vec<String> {
    let mut order: Vec<String> = Vec::with_capacity(KNOWN_CLIENTS.len());
    let candidates = saved.iter().map(String::as_str).chain(KNOWN_CLIENTS);
    for name in candidates {
        if KNOWN_CLIENTS.contains(&name) && !order.iter().any(|c| c == name) {
            order.push(name.to_string());
        }
    }
    order
}

/// Пишем во временный файл и переименовываем: при сбое посреди записи старый файл останется целым.
fn save(path: &Path, clients: &[String]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = json!({ "version": FORMAT_VERSION, "clients": clients }).to_string();
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mcrate-ytdlp-clients-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("ytdlp_clients.json")
    }

    #[test]
    fn missing_or_broken_file_gives_default_order() {
        assert_eq!(ClientOrder::load(None).clients(), KNOWN_CLIENTS);
        let path = temp_file("broken");
        save(&path, &[]).unwrap();
        std::fs::write(&path, "{не json").unwrap();
        assert_eq!(ClientOrder::load(Some(path)).clients(), KNOWN_CLIENTS);
    }

    #[test]
    fn saved_order_comes_first_and_unknown_names_are_dropped() {
        let saved = vec!["tv".to_string(), "evil --exec".to_string(), "tv".to_string(), "mweb".to_string()];
        assert_eq!(merge(&saved), ["tv", "mweb", "android_vr", "web_safari", "default"]);
    }

    #[test]
    fn foreign_format_version_is_ignored() {
        assert!(parse(r#"{"version":99,"clients":["tv"]}"#).is_empty());
        assert_eq!(parse(r#"{"version":1,"clients":["tv"]}"#), ["tv"]);
    }

    #[test]
    fn success_moves_client_to_front_and_survives_restart() {
        let path = temp_file("success");
        let mut order = ClientOrder::load(Some(path.clone()));
        order.remember_success("web_safari");
        order.remember_success("неизвестный"); // ничего не меняет
        assert_eq!(order.clients()[0], "web_safari");
        let reloaded = ClientOrder::load(Some(path));
        assert_eq!(reloaded.clients(), ["web_safari", "android_vr", "tv", "mweb", "default"]);
    }
}
