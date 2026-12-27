//! Хранилище токенов сервисов в Windows Credential Manager (системное
//! хранилище паролей Windows). Токены не попадают ни в код, ни в файлы проекта.

use crate::ProviderKind; // `crate::` значит «из этого же крейта (mcrate-core)»
use keyring::Entry; // Entry = одна запись в системном хранилище
use thiserror::Error; // макрос для описания ошибок

#[derive(Debug, Error)]
pub enum SecretError {
    // #[from] автоматически превращает keyring::Error в нашу ошибку,
    // поэтому ниже можно писать `?` без ручной конвертации
    #[error("ошибка хранилища секретов: {0}")]
    Keyring(#[from] keyring::Error),
}

/// Сколько символов кладём в одну запись. Credential Manager не принимает секрет длиннее 2560 символов (UTF-16),
/// а, например, заголовок Cookie YouTube Music бывает вдвое длиннее. С запасом: символ вне BMP занимает две единицы UTF-16.
const CHUNK_CHARS: usize = 1000;
/// Больше частей не бывает: так и порча записи не заставит нас читать бесконечно.
const MAX_CHUNKS: usize = 64;
/// Начало основной записи длинного токена: за ним число частей, а сами части лежат в записях `<имя>#1`, `<имя>#2`...
const CHUNKED_PREFIX: &str = "\u{1}mcrate-chunks:";

/// Режет токен на части для записей. Токен, влезающий в одну запись, остаётся как есть (так он хранился и раньше).
fn split_token(token: &str) -> Vec<String> {
    let chars: Vec<char> = token.chars().collect();
    chars.chunks(CHUNK_CHARS).map(|c| c.iter().collect()).collect()
}

/// Сколько частей у длинного токена по содержимому основной записи (`None`: это обычный токен целиком).
fn chunk_count(main: &str) -> Option<usize> {
    main.strip_prefix(CHUNKED_PREFIX)?.parse::<usize>().ok().filter(|n| (1..=MAX_CHUNKS).contains(n))
}

/// Читает и пишет токены. Внутри хранится только имя «папки» в хранилище.
pub struct TokenStore {
    service: String, // под этим именем записи видны в Credential Manager
}

impl TokenStore {
    /// Обычное хранилище приложения.
    pub fn new() -> Self {
        Self::with_service("mcrate")
    }

    /// Хранилище с другим именем. Нужно тестам, чтобы не трогать настоящие токены.
    pub fn with_service(service: &str) -> Self {
        Self { service: service.to_string() }
    }

    /// Имя записи для сервиса: у каждого сервиса свой токен.
    fn key_name(kind: ProviderKind) -> &'static str {
        match kind {
            // match = «выбери ветку по значению», как switch в C++
            ProviderKind::Deezer => "deezer-token",
            ProviderKind::Yandex => "yandex-token",
            ProviderKind::Vk => "vk-token",
            ProviderKind::SoundCloud => "soundcloud-token",
            ProviderKind::Spotify => "spotify-token",
            ProviderKind::YoutubeMusic => "youtube-music-token",
            ProviderKind::Local => "local-unused", // у своих файлов токена нет, имя-заглушка
        }
    }

    /// Создаёт объект Entry. `?` значит «если ошибка, сразу вернуть её наружу».
    fn entry(&self, kind: ProviderKind) -> Result<Entry, SecretError> {
        Ok(Entry::new(&self.service, Self::key_name(kind))?)
    }

    /// Запись для части `n` длинного токена.
    fn part_entry(&self, kind: ProviderKind, n: usize) -> Result<Entry, SecretError> {
        Ok(Entry::new(&self.service, &format!("{}#{n}", Self::key_name(kind)))?)
    }

    /// Сохранить токен (если уже был, перезапишется). Слишком длинный для одной записи делится на части.
    pub fn save(&self, kind: ProviderKind, token: &str) -> Result<(), SecretError> {
        let parts = split_token(token);
        if parts.len() <= 1 {
            self.entry(kind)?.set_password(token)?;
            self.delete_parts(kind)?; // прежние части длинного токена больше не нужны
            return Ok(());
        }
        // Сначала части, потом основная запись: оборванная запись не станет похожей на целый токен.
        for (i, part) in parts.iter().enumerate() {
            self.part_entry(kind, i + 1)?.set_password(part)?;
        }
        self.entry(kind)?.set_password(&format!("{CHUNKED_PREFIX}{}", parts.len()))?;
        // Лишние части от прежнего, более длинного токена.
        for n in parts.len() + 1..=MAX_CHUNKS {
            match self.part_entry(kind, n)?.delete_credential() {
                Ok(()) => {}
                Err(keyring::Error::NoEntry) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// Удаляет части длинного токена (`<имя>#1`...), пока они находятся.
    fn delete_parts(&self, kind: ProviderKind) -> Result<(), SecretError> {
        for n in 1..=MAX_CHUNKS {
            match self.part_entry(kind, n)?.delete_credential() {
                Ok(()) => {}
                Err(keyring::Error::NoEntry) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// Получить токен. Option = «значение может быть или не быть»:
    /// Some(токен) если сохранён, None если ещё не подключали.
    pub fn load(&self, kind: ProviderKind) -> Result<Option<String>, SecretError> {
        let main = match self.entry(kind)?.get_password() {
            Ok(token) => token,
            Err(keyring::Error::NoEntry) => return Ok(None), // записи нет: это не ошибка
            Err(e) => return Err(e.into()),                  // настоящая ошибка
        };
        let Some(count) = chunk_count(&main) else { return Ok(Some(main)) };
        let mut token = String::new();
        for n in 1..=count {
            match self.part_entry(kind, n)?.get_password() {
                Ok(part) => token.push_str(&part),
                // Часть пропала: целого токена нет. Лучше войти заново, чем отправлять обрезок.
                Err(keyring::Error::NoEntry) => return Ok(None),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(Some(token))
    }

    /// Удалить токен («отключить сервис»). Если его и не было, тоже успех.
    pub fn delete(&self, kind: ProviderKind) -> Result<(), SecretError> {
        self.delete_parts(kind)?;
        match self.entry(kind)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

// Default позволяет писать TokenStore::default() вместо TokenStore::new()
impl Default for TokenStore {
    fn default() -> Self {
        Self::new()
    }
}

// Блок ниже компилируется только при `cargo test`
#[cfg(test)]
mod tests {
    use super::*; // подтянуть всё из файла выше

    #[test] // помечает функцию как тест
    fn save_load_delete_roundtrip() {
        // Отдельное имя "mcrate-test", настоящие токены не затрагиваются
        let store = TokenStore::with_service("mcrate-test");
        let kind = ProviderKind::SoundCloud;

        store.delete(kind).unwrap(); // чистим следы прошлых запусков
        assert_eq!(store.load(kind).unwrap(), None); // assert_eq! падает, если значения не равны

        store.save(kind, "fake-token-123").unwrap(); // unwrap() = «упади, если ошибка»
        assert_eq!(store.load(kind).unwrap(), Some("fake-token-123".to_string()));

        store.delete(kind).unwrap();
        assert_eq!(store.load(kind).unwrap(), None);

        // Длинный токен (Cookie YouTube Music) идёт по частям, а замена коротким убирает части.
        let long = "k=v; ".repeat(1200);
        store.save(kind, &long).unwrap();
        assert_eq!(store.load(kind).unwrap(), Some(long));
        store.save(kind, "short").unwrap();
        assert_eq!(store.load(kind).unwrap(), Some("short".to_string()));
        store.delete(kind).unwrap();
        assert_eq!(store.load(kind).unwrap(), None);
    }

    #[test]
    fn short_tokens_stay_in_one_piece_and_long_ones_are_split_and_rejoined() {
        assert_eq!(split_token("abc"), ["abc"]);
        assert_eq!(split_token("").len(), 0);
        let long = "я".repeat(CHUNK_CHARS * 2 + 5); // кириллица: деление по символам, не по байтам
        let parts = split_token(&long);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.chars().count() <= CHUNK_CHARS));
        assert_eq!(parts.concat(), long);
        // Заголовок Cookie из жалобы: заведомо длиннее лимита одной записи, но в пределах числа частей.
        assert!(split_token(&"a".repeat(6000)).len() <= MAX_CHUNKS);
    }

    #[test]
    fn chunk_marker_is_recognised_only_when_valid() {
        assert_eq!(chunk_count(&format!("{CHUNKED_PREFIX}3")), Some(3));
        for bad in ["обычный-токен", &format!("{CHUNKED_PREFIX}0"), &format!("{CHUNKED_PREFIX}9999"), &format!("{CHUNKED_PREFIX}x")] {
            assert_eq!(chunk_count(bad), None, "{bad}");
        }
    }
}
