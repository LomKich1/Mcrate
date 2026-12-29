//! Страница автора: локальный снимок строится независимо от трёх запросов каталога.
use crate::online::CatalogError;
use crate::{MusicLibrary, OnlineCatalog, SongInfo, track};
use mcrate_core::{AlbumKind, ArtistRef, MusicProvider, ProviderError, ProviderKind, Track, known_tracks_by};
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(uniffi::Record)]
pub struct ArtistRelease {
    pub id: Option<String>,
    pub title: String,
    pub cover: Option<String>,
    pub playlist: bool,
    pub count: u32,
    pub tracks: Vec<SongInfo>,
}

#[derive(uniffi::Record)]
pub struct KnownArtist {
    pub popular: Vec<SongInfo>,
    pub albums: Vec<ArtistRelease>,
    pub tracks: Vec<SongInfo>,
}

fn releases(songs: &[SongInfo]) -> Vec<ArtistRelease> {
    let mut albums = BTreeMap::new();
    for song in songs {
        let Some(title) = song.album.as_deref().map(str::trim).filter(|t| !t.is_empty()) else { continue };
        let album = albums.entry(title.to_lowercase()).or_insert_with(|| ArtistRelease {
            id: None,
            title: title.into(),
            cover: None,
            playlist: false,
            count: 0,
            tracks: vec![],
        });
        if album.cover.is_none() {
            album.cover.clone_from(&song.cover);
        }
        album.tracks.push(song.clone());
        album.count += 1;
    }
    albums.into_values().collect()
}

#[uniffi::export]
impl MusicLibrary {
    /// Без рейтинга сервиса популярность определяется своими прослушиваниями, а не порядком выдачи поиска.
    pub fn known_artist(
        &self,
        source: String,
        name: String,
        id: Option<String>,
        context: Vec<SongInfo>,
    ) -> Result<KnownArtist, CatalogError> {
        let provider = ProviderKind::from_key(&source).ok_or(CatalogError::Unavailable)?;
        let artist = ArtistRef::new(name, provider, id);
        let context: Vec<_> = context.into_iter().filter_map(track).collect();
        let state = self.lock();
        let documents = state.documents.snapshot();
        let queue = state.queue.snapshot();
        let mut sources: Vec<&[Track]> =
            vec![&context, &documents.items, state.downloads.items(), state.likes.items(), state.history.items(), &queue.items];
        sources.extend(state.playlists.list().iter().map(|list| list.tracks.as_slice()));
        let found = known_tracks_by(&artist, &sources);
        let mut ranked: Vec<_> = found
            .iter()
            .filter_map(|song| state.history.stats_of(provider, &song.id).map(|stats| (stats.plays, stats.last_played, song)))
            .collect();
        drop(state);
        ranked.sort_by_key(|&(plays, last, _)| std::cmp::Reverse((plays, last)));
        let popular = ranked.into_iter().map(|(_, _, t)| SongInfo::from(t)).collect();
        let tracks: Vec<_> = found.iter().map(SongInfo::from).collect();
        Ok(KnownArtist { popular, albums: releases(&tracks), tracks })
    }
}

impl OnlineCatalog {
    fn artist_request<T>(&self, request: impl Future<Output = Result<T, ProviderError>>) -> Result<T, CatalogError> {
        self.runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(30), request).await })
            .map_err(|_| CatalogError::Network)?
            .map_err(Into::into)
    }
}

#[uniffi::export]
impl OnlineCatalog {
    pub fn search_soundcloud_artists(&self, query: String, job: std::sync::Arc<crate::online::SearchJob>) -> Result<Vec<crate::account::CloudProfile>, CatalogError> {
        let artists = self.runtime.block_on(job.run(self.soundcloud.search_artists(query.trim())))?;
        Ok(artists.into_iter().map(Into::into).collect())
    }

    pub fn artist_tracks(&self, id: String, popular: bool) -> Result<Vec<SongInfo>, CatalogError> {
        let request = if popular { self.soundcloud.artist_top_tracks(&id) } else { self.soundcloud.artist_tracks(&id) };
        Ok(self.artist_request(request)?.iter().map(SongInfo::from).collect())
    }

    pub fn artist_releases(&self, id: String) -> Result<Vec<ArtistRelease>, CatalogError> {
        let releases = self.artist_request(self.soundcloud.artist_playlists(&id))?;
        Ok(releases
            .into_iter()
            .map(|list| ArtistRelease {
                id: Some(list.id),
                title: list.title,
                cover: list.cover_url.filter(|u| u.starts_with("https://")),
                playlist: list.kind == AlbumKind::Playlist,
                count: list.track_count,
                tracks: vec![],
            })
            .collect())
    }

    /// Публичные релизы открываются и без подключения аккаунта.
    pub fn release_tracks(&self, id: String) -> Result<Vec<SongInfo>, CatalogError> {
        Ok(self.artist_request(self.soundcloud.playlist_tracks(&id))?.iter().map(SongInfo::from).collect())
    }
}
