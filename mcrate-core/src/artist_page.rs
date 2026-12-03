//! Что приложение знает об авторе без сети: какие из уже известных ему треков принадлежат автору.
//!
//! Нужно в двух случаях: у своих файлов нет страницы на сервисе (автора собирают из тегов, т.е. по имени),
//! а у сервиса, который не подключён или не ответил, экран автора всё равно покажет хотя бы то, что уже есть
//! в библиотеке, скачанном, лайках, плейлистах и истории.

use std::collections::HashSet;

use crate::subscriptions::normalize_name;
use crate::{ArtistRef, ProviderKind, Track};

/// Одно и то же ли имя автора (без учёта регистра и лишних пробелов). Пустое имя не совпадает ни с чем.
pub fn same_artist_name(a: &str, b: &str) -> bool {
    let a = normalize_name(a);
    !a.is_empty() && a == normalize_name(b)
}

/// Принадлежит ли трек автору `artist`.
///
/// Трек должен быть с того же сервиса (у разных сервисов один автор не бывает общим). Если у автора и у трека
/// есть id сервиса, решает id: два аккаунта с одинаковым именем это два разных автора. Иначе (теги своих файлов,
/// сервис не отдал id) сравниваются имена.
pub fn track_is_by(track: &Track, artist: &ArtistRef) -> bool {
    if track.provider != artist.provider {
        return false;
    }
    if let Some(id) = artist.id.as_deref() {
        let ids: Vec<&str> = track.artist_refs.iter().filter_map(|r| r.id.as_deref()).collect();
        if !ids.is_empty() {
            return ids.contains(&id);
        }
    }
    track.artists.iter().any(|name| same_artist_name(name, &artist.name))
}

/// Треки автора из нескольких списков (`sources`), без повторов: трек, лежащий и в лайках, и в истории, берётся один раз.
/// Порядок: сначала по спискам, внутри списка как есть.
pub fn known_tracks_by(artist: &ArtistRef, sources: &[&[Track]]) -> Vec<Track> {
    let mut seen: HashSet<(ProviderKind, &str)> = HashSet::new();
    let mut found = Vec::new();
    for track in sources.iter().flat_map(|list| list.iter()) {
        // insert возвращает false, если такой ключ уже был
        if track_is_by(track, artist) && seen.insert((track.provider, track.id.as_str())) {
            found.push(track.clone());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, provider: ProviderKind, artists: &[&str], ids: &[&str]) -> Track {
        let artist_refs = artists.iter().zip(ids).map(|(name, id)| ArtistRef::new(*name, provider, Some((*id).to_owned()))).collect();
        Track { id: id.to_owned(), provider, artists: artists.iter().map(|s| (*s).to_owned()).collect(), artist_refs, ..Track::default() }
    }

    #[test]
    fn names_ignore_case_and_extra_spaces_but_empty_matches_nothing() {
        assert!(same_artist_name("  Кино ", "кино"));
        assert!(same_artist_name("Two  Words", "two words"));
        assert!(!same_artist_name("", ""));
        assert!(!same_artist_name("Кино", "Кино 2"));
    }

    #[test]
    fn local_track_is_matched_by_name_and_only_on_its_own_service() {
        let local = ArtistRef::new("Кино", ProviderKind::Local, None);
        assert!(track_is_by(&track("1", ProviderKind::Local, &["кино"], &[]), &local));
        assert!(!track_is_by(&track("2", ProviderKind::SoundCloud, &["Кино"], &["7"]), &local), "другой сервис — другой автор");
    }

    #[test]
    fn ids_win_over_names_when_both_sides_have_them() {
        let artist = ArtistRef::new("Имя", ProviderKind::SoundCloud, Some("42".into()));
        assert!(track_is_by(&track("a", ProviderKind::SoundCloud, &["Другое имя"], &["42"]), &artist), "имя могли сменить");
        assert!(!track_is_by(&track("b", ProviderKind::SoundCloud, &["Имя"], &["99"]), &artist), "тёзка с другим id");
    }

    #[test]
    fn track_without_ids_falls_back_to_name_even_if_artist_has_id() {
        let artist = ArtistRef::new("Имя", ProviderKind::SoundCloud, Some("42".into()));
        let mut t = track("c", ProviderKind::SoundCloud, &["Имя"], &[]);
        t.artist_refs.clear();
        assert!(track_is_by(&t, &artist));
    }

    #[test]
    fn known_tracks_are_deduplicated_across_sources_in_order() {
        let artist = ArtistRef::new("А", ProviderKind::Local, None);
        let (a1, a2) = (track("1", ProviderKind::Local, &["А"], &[]), track("2", ProviderKind::Local, &["А"], &[]));
        let other = track("3", ProviderKind::Local, &["Б"], &[]);
        let (first, second) = (vec![a1.clone(), other], vec![a2, a1]);
        let ids: Vec<String> = known_tracks_by(&artist, &[&first, &second]).into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["1", "2"]);
    }

    #[test]
    fn duet_is_found_under_each_of_its_artists() {
        let duet = track("d", ProviderKind::Local, &["Первый", "Второй"], &[]);
        for name in ["Первый", "второй"] {
            let artist = ArtistRef::new(name, ProviderKind::Local, None);
            assert_eq!(known_tracks_by(&artist, &[std::slice::from_ref(&duet)]).len(), 1, "{name}");
        }
    }
}
