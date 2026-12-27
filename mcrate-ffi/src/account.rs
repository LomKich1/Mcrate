//! SoundCloud: в Kotlin возвращаем только профиль и содержимое коллекции, без токена и текста ответа сервера.
use std::time::Duration;

use crate::online::{OnlineCatalog, SongInfo};
use mcrate_core::{ArtistInfo, MusicProvider, ProviderError, Track};

#[derive(uniffi::Record)]
pub struct CloudProfile {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
}

#[derive(uniffi::Record)]
pub struct CloudList {
    pub id: String,
    pub title: String,
    pub cover: Option<String>,
    pub count: u32,
}

#[derive(uniffi::Record)]
pub struct CachedLikes {
    pub owner: String,
    pub tracks: Vec<SongInfo>,
}

/// Android шифрует снимок отдельно от токена. Здесь нет данных сессии и ссылок на аудио.
#[uniffi::export]
pub fn encode_likes_cache(owner: String, tracks: Vec<SongInfo>) -> Option<String> {
    let items: Vec<_> = tracks.into_iter().map(crate::track).collect::<Option<_>>()?;
    mcrate_core::likes::encode_cloud_likes(&owner, &items)
}

#[uniffi::export]
pub fn decode_likes_cache(text: String) -> Option<CachedLikes> {
    let (owner, items) = mcrate_core::likes::decode_cloud_likes(&text)?;
    Some(CachedLikes { owner, tracks: songs(&items) })
}

#[uniffi::export]
pub fn cloud_refresh_seconds() -> u64 {
    mcrate_core::sync_schedule::SYNC_INTERVAL.as_secs()
}

/// Возвращаем индексы дополнений, чтобы не пересылать через FFI все метаданные при каждом локальном лайке.
#[uniffi::export]
pub fn additional_likes(local: Vec<String>, remote: Vec<String>) -> Vec<u32> {
    let mut seen: std::collections::HashSet<_> = local.into_iter().collect();
    remote.into_iter().enumerate().filter_map(|(i, id)| seen.insert(id).then_some(i as u32)).collect()
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum AccountError {
    #[error("Неверный формат токена")]
    Invalid,
    #[error("Нет доступа к аккаунту")]
    Rejected,
    #[error("SoundCloud требует подтверждения")]
    Challenge,
    #[error("Нет ответа SoundCloud")]
    Network,
    #[error("Не удалось прочитать данные SoundCloud")]
    Unavailable,
}

impl From<ProviderError> for AccountError {
    fn from(error: ProviderError) -> Self {
        match error {
            ProviderError::NotAuthorized => Self::Rejected,
            ProviderError::BotCheck => Self::Challenge,
            ProviderError::Network(_) => Self::Network,
            _ => Self::Unavailable,
        }
    }
}

impl From<ArtistInfo> for CloudProfile {
    fn from(user: ArtistInfo) -> Self {
        Self { id: user.id, name: user.name, avatar: user.avatar_url.filter(|u| u.starts_with("https://")) }
    }
}

/// Вводим только значение токена. Не принимаем заголовки, наборы cookies и произвольный текст.
pub(super) fn token_value(raw: &str) -> Result<&str, AccountError> {
    let raw = raw.trim();
    let value = match raw.split_once(' ') {
        Some((prefix, value)) if prefix.eq_ignore_ascii_case("OAuth") => value.trim(),
        _ => raw,
    };
    if value.contains(['\n', '\r', ';', ':'])
        || value.to_ascii_lowercase().starts_with("oauth_token=")
        || value.contains(char::is_whitespace)
    {
        return Err(AccountError::Invalid);
    }
    if value.is_empty() || value.len() > 2048 || !value.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~+/=".contains(c)) {
        return Err(AccountError::Invalid);
    }
    Ok(value)
}

impl OnlineCatalog {
    fn account_request<T>(&self, request: impl Future<Output = Result<T, ProviderError>>) -> Result<T, AccountError> {
        self.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(35), request).await.map_err(|_| AccountError::Network)?.map_err(AccountError::from)
        })
    }
}

fn songs(tracks: &[Track]) -> Vec<SongInfo> {
    tracks.iter().map(SongInfo::from).collect()
}

#[uniffi::export]
impl OnlineCatalog {
    /// login_with_token проверяет /me до изменения состояния общего провайдера.
    pub fn soundcloud_login(&self, token: String) -> Result<CloudProfile, AccountError> {
        let value = token_value(&token)?;
        self.account_request(self.soundcloud.login_with_token(value)).map(Into::into)
    }

    pub fn soundcloud_logout(&self) {
        self.soundcloud.logout();
    }

    pub fn soundcloud_likes(&self) -> Result<Vec<SongInfo>, AccountError> {
        self.account_request(self.soundcloud.liked_tracks()).map(|tracks| songs(&tracks))
    }

    pub fn soundcloud_lists(&self) -> Result<Vec<CloudList>, AccountError> {
        let lists = self.account_request(self.soundcloud.my_playlists())?;
        Ok(lists
            .into_iter()
            .map(|list| CloudList {
                id: list.id,
                title: list.title,
                cover: list.cover_url.filter(|u| u.starts_with("https://")),
                count: list.track_count,
            })
            .collect())
    }

    pub fn soundcloud_following(&self) -> Result<Vec<CloudProfile>, AccountError> {
        Ok(self.account_request(self.soundcloud.followings())?.into_iter().map(Into::into).collect())
    }

    pub fn soundcloud_playlist(&self, id: String) -> Result<Vec<SongInfo>, AccountError> {
        if !self.soundcloud.has_token() {
            return Err(AccountError::Rejected);
        }
        self.account_request(self.soundcloud.playlist_tracks(&id)).map(|tracks| songs(&tracks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combined_favorites_keep_order_and_distinguish_providers() {
        let local = vec!["soundcloud:1".into(), "youtube-music:2".into()];
        let remote = ["soundcloud:1", "soundcloud:2", "soundcloud:2", "soundcloud:3"].map(String::from);
        assert_eq!(additional_likes(local, remote.into()), [1, 3]);
    }

    #[test]
    fn accepts_only_manual_token_not_cookie_jars() {
        assert_eq!(token_value(" OAuth example.token-123 ").unwrap(), "example.token-123");
        assert_eq!(token_value("fixture").unwrap(), "fixture");
        for bad in ["", "invalid value", "Cookie: oauth_token=fixture", "oauth_token=fixture", "a=b; c=d", "a\nb", &"a".repeat(2049)] {
            assert!(matches!(token_value(bad), Err(AccountError::Invalid)));
        }
    }

    #[test]
    fn errors_do_not_include_remote_content() {
        let error = AccountError::from(ProviderError::Network("private-fixture".into()));
        assert!(!format!("{error:?}: {error}").contains("private-fixture"));
        assert!(matches!(AccountError::from(ProviderError::BotCheck), AccountError::Challenge));
    }
}
