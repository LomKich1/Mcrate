//! Получение плейлистов аккаунта сервиса для сверки (`Playlists::apply_remote`). Здесь только сеть через
//! `MusicProvider`; что делать с полученным, решает `playlists`.

use std::collections::HashMap;

use crate::playlists::RemotePlaylist;
use crate::{MusicProvider, PlaylistInfo, ProviderError};

/// Все плейлисты аккаунта вместе с треками. `known`: что помним о связанных плейлистах (`Playlists::known_remote`).
/// Если у плейлиста то же название и то же число треков, что при прошлой сверке, его треки не запрашиваются
/// (`tracks == None`): плейлист остаётся живым, а запросов меньше. С `refetch_all` треки запрашиваются у всех.
/// Сбой на отдельном плейлисте (сеть, закрытый, пропал) его не прерывает: у такого `tracks == None`, и в этот раз
/// он не меняется. Отказ во входе и капча прерывают всё: дальше запросы бесполезны, а то и вредны.
pub async fn fetch_remote(
    provider: &dyn MusicProvider,
    known: &HashMap<String, (String, u32)>,
    refetch_all: bool,
) -> Result<Vec<RemotePlaylist>, ProviderError> {
    let list = provider.my_playlists().await?;
    let mut out = Vec::with_capacity(list.len());
    for info in list {
        let tracks = if !refetch_all && is_unchanged(&info, known) {
            None
        } else {
            match provider.playlist_tracks(&info.id).await {
                Ok(tracks) => Some(tracks),
                Err(e @ (ProviderError::NotAuthorized | ProviderError::BotCheck)) => return Err(e),
                Err(_) => None,
            }
        };
        out.push(RemotePlaylist { info, tracks });
    }
    Ok(out)
}

/// Название и число треков совпали с прошлой сверкой. Нулевое число значит «сервис его не сообщает»: сравнивать не с чем.
fn is_unchanged(info: &PlaylistInfo, known: &HashMap<String, (String, u32)>) -> bool {
    info.track_count > 0 && known.get(&info.id).is_some_and(|(title, count)| *title == info.title && *count == info.track_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::block_on;
    use crate::track_codec::tests::track;
    use crate::{AlbumKind, ProviderKind, ProviderResult, StreamSource, Track};
    use async_trait::async_trait;
    use std::sync::Mutex;

    const SC: ProviderKind = ProviderKind::SoundCloud;

    /// Провайдер с готовым списком плейлистов; запоминает, у каких просили треки, а на заданные id отвечает ошибкой.
    struct Fake {
        asked: Mutex<Vec<String>>,
        fail: Vec<(&'static str, ProviderError)>,
    }

    fn info(id: &str, title: &str, count: u32) -> PlaylistInfo {
        PlaylistInfo { provider: SC, id: id.into(), title: title.into(), kind: AlbumKind::Playlist, track_count: count, cover_url: None }
    }

    #[async_trait]
    impl MusicProvider for Fake {
        fn kind(&self) -> ProviderKind {
            SC
        }
        async fn search(&self, _: &str) -> ProviderResult<Vec<Track>> {
            Ok(Vec::new())
        }
        async fn get_stream(&self, _: &Track) -> ProviderResult<StreamSource> {
            Err(ProviderError::Unsupported)
        }
        async fn set_like(&self, _: &Track, _: bool) -> ProviderResult<()> {
            Ok(())
        }
        async fn my_playlists(&self) -> ProviderResult<Vec<PlaylistInfo>> {
            Ok(vec![info("1", "Один", 2), info("2", "Два", 1), info("3", "Три", 5)])
        }
        async fn playlist_tracks(&self, id: &str) -> ProviderResult<Vec<Track>> {
            self.asked.lock().unwrap().push(id.to_string());
            match self.fail.iter().find(|(f, _)| *f == id) {
                Some((_, ProviderError::NotAuthorized)) => Err(ProviderError::NotAuthorized),
                Some((_, ProviderError::BotCheck)) => Err(ProviderError::BotCheck),
                Some(_) => Err(ProviderError::Network("сбой".into())),
                None => Ok(vec![track(&format!("{id}-t"), SC)]),
            }
        }
    }

    fn fake(fail: Vec<(&'static str, ProviderError)>) -> Fake {
        Fake { asked: Mutex::new(Vec::new()), fail }
    }

    #[test]
    fn unchanged_playlists_are_not_refetched_unless_forced() {
        let known = HashMap::from([("1".to_string(), ("Один".to_string(), 2)), ("2".to_string(), ("Старое имя".to_string(), 1))]);
        let p = fake(vec![]);
        let out = block_on(fetch_remote(&p, &known, false)).unwrap();
        assert_eq!(*p.asked.lock().unwrap(), ["2", "3"], "первый не менялся, у второго другое название");
        assert!(out[0].tracks.is_none() && out[1].tracks.is_some() && out[2].tracks.is_some());
        let p = fake(vec![]);
        block_on(fetch_remote(&p, &known, true)).unwrap();
        assert_eq!(p.asked.lock().unwrap().len(), 3, "полная сверка запрашивает всё");
    }

    #[test]
    fn a_failing_playlist_does_not_stop_the_others() {
        let p = fake(vec![("2", ProviderError::Network("x".into()))]);
        let out = block_on(fetch_remote(&p, &HashMap::new(), false)).unwrap();
        assert_eq!(out.len(), 3, "плейлист остаётся в списке, чтобы его не сочли удалённым");
        assert!(out[0].tracks.is_some() && out[1].tracks.is_none() && out[2].tracks.is_some());
    }

    #[test]
    fn rejected_login_or_captcha_stops_everything() {
        for e in [ProviderError::NotAuthorized, ProviderError::BotCheck] {
            let p = fake(vec![("2", e)]);
            assert!(block_on(fetch_remote(&p, &HashMap::new(), false)).is_err());
            assert_eq!(p.asked.lock().unwrap().len(), 2, "после отказа третий не запрашивается");
        }
    }

    #[test]
    fn unsupported_service_is_reported_as_such() {
        struct Plain;
        #[async_trait]
        impl MusicProvider for Plain {
            fn kind(&self) -> ProviderKind {
                ProviderKind::Local
            }
            async fn search(&self, _: &str) -> ProviderResult<Vec<Track>> {
                Ok(Vec::new())
            }
            async fn get_stream(&self, _: &Track) -> ProviderResult<StreamSource> {
                Err(ProviderError::Unsupported)
            }
            async fn set_like(&self, _: &Track, _: bool) -> ProviderResult<()> {
                Ok(())
            }
        }
        assert!(matches!(block_on(fetch_remote(&Plain, &HashMap::new(), false)), Err(ProviderError::Unsupported)));
    }
}
