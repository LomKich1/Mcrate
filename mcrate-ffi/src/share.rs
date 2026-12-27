//! Для обмена нужна страница трека, а не временная ссылка на аудиопоток.

use crate::online::{CatalogError, OnlineCatalog, key};
use mcrate_core::{MusicProvider, ProviderKind};

#[uniffi::export]
impl OnlineCatalog {
    pub fn track_link(&self, media_id: String) -> Result<String, CatalogError> {
        let (provider, id) = key(&media_id)?;
        match provider {
            ProviderKind::YoutubeMusic if id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') => {
                Ok(format!("https://music.youtube.com/watch?v={id}"))
            }
            ProviderKind::SoundCloud => self
                .runtime
                .block_on(self.soundcloud.page_info(false, id))?
                .url
                .filter(|url| public_soundcloud_link(url))
                .ok_or(CatalogError::Unavailable),
            _ => Err(CatalogError::Unavailable),
        }
    }
}

// У публичного трека два сегмента. Не передаём параметры или третий сегмент с ключом доступа.
fn public_soundcloud_link(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://soundcloud.com/") else { return false };
    let Some((artist, track)) = path.trim_end_matches('/').split_once('/') else { return false };
    !artist.is_empty() && artist != "search" && !track.is_empty() && !track.contains('/') && !path.contains(['?', '#', '\\'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_link_uses_only_the_video_id_and_rejects_local_documents() {
        let catalog = OnlineCatalog::open(std::env::temp_dir().to_string_lossy().into_owned()).unwrap();
        let link = catalog.track_link("youtube-music:aB_123-xYz0".into()).unwrap();
        assert_eq!(link, "https://music.youtube.com/watch?v=aB_123-xYz0");
        assert!(catalog.track_link("youtube-music:aB_123&xYz0".into()).is_err());
        assert!(catalog.track_link("local:content://music/1".into()).is_err());
    }

    #[test]
    fn soundcloud_requires_a_public_track_page() {
        assert!(public_soundcloud_link("https://soundcloud.com/artist/song"));
        assert!(!public_soundcloud_link("https://soundcloud.com/search/sounds"));
        assert!(!public_soundcloud_link("https://soundcloud.com/artist/song/private"));
        assert!(!public_soundcloud_link("https://soundcloud.com/artist/song?extra"));
        assert!(!public_soundcloud_link("https://example.org/artist/song"));
    }
}
