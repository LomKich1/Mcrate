//! «Понравившиеся»: треки, которым владелец поставил сердечко, самый свежий первым. Без лимита.
//! Хранятся на диске (`likes.txt`, формат строки в `track_codec`) и переживают перезапуск.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::added_log::{AddedLog, now_secs};
use crate::likes_sync::{LikesPushOutcome, LikesSyncPlan};
use crate::track_codec::{decode_track, encode_track, escape, save_or_log, unescape};
use crate::{ProviderKind, Track};

/// Разделитель id в строке `@synced`. Тот же символ, что у подписок: в `escape` он не встречается в id.
const ID_SEP: char = '\u{1f}';
/// Начало служебной строки со списком «согласованных» с аккаунтом id (в `likes.txt` после треков).
const SYNCED_TAG: &str = "@synced";

/// Понравившиеся треки с сохранением в файл.
#[derive(Debug)]
pub struct Likes {
    items: Vec<Track>,
    /// Куда сохранять; `None` = только в памяти (нет папки приложения, или тест).
    path: Option<PathBuf>,
    /// Какие лайки сервиса в последний раз были и там и тут: по ним видно, кто из двух сторон лайк снял.
    /// Запись сервиса есть, если сверка с ним уже шла (пусть и с пустым списком).
    synced: Vec<(ProviderKind, Vec<String>)>,
    /// Односторонний импорт: уже встречавшиеся записи, в том числе снятые локально.
    imported: HashSet<(ProviderKind, String)>,
    /// Когда лайк поставлен (`added_at`). Нет даты у лайков, поставленных до журнала и пришедших при первой сверке с сервисом.
    added: AddedLog,
}

/// Отдельный снимок аккаунта не участвует в сверке и никогда не меняет likes.txt.
pub fn encode_cloud_likes(owner: &str, tracks: &[Track]) -> Option<String> {
    if owner.is_empty() || !owner.bytes().all(|b| b.is_ascii_digit()) || tracks.iter().any(|t| t.provider != ProviderKind::SoundCloud) {
        return None;
    }
    let mut text = format!("sc1\t{owner}\t{}\n", tracks.len());
    for track in tracks {
        let mut item = track.clone();
        // Сохраняем только постоянный адрес обложки без параметров запроса и подписи.
        item.cover_url = item.cover_url.filter(|u| u.starts_with("https://") && !u.contains(['?', '#']));
        text.push_str(&encode_track(&item));
        text.push('\n');
    }
    Some(text)
}

pub fn decode_cloud_likes(text: &str) -> Option<(String, Vec<Track>)> {
    let mut lines = text.lines();
    let mut fields = lines.next()?.split('\t');
    let (version, owner, count) = (fields.next()?, fields.next()?, fields.next()?.parse::<usize>().ok()?);
    if version != "sc1" || fields.next().is_some() || owner.is_empty() || !owner.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let tracks: Vec<_> = lines.map(decode_track).collect::<Option<_>>()?;
    (tracks.len() == count && tracks.iter().all(|t| t.provider == ProviderKind::SoundCloud)).then(|| (owner.into(), tracks))
}

impl Likes {
    /// Открывает список из файла `path` (нет файла = пусто). `None` = только в памяти.
    pub fn open(path: Option<PathBuf>) -> Self {
        let (items, synced, added, imported) =
            path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|text| parse(&text)).unwrap_or_default();
        Self { items, path, synced, added, imported }
    }

    /// Треки, самый свежий лайк первым.
    pub fn items(&self) -> &[Track] {
        &self.items
    }

    /// Когда поставлен лайк, секунды Unix. `None`, если дата неизвестна: лайк старше журнала или пришёл из аккаунта при первой сверке.
    pub fn added_at(&self, provider: ProviderKind, id: &str) -> Option<u64> {
        self.added.get(provider, id)
    }

    /// Стоит ли лайк на треке (трек определяют сервис и id).
    pub fn contains(&self, provider: ProviderKind, id: &str) -> bool {
        self.items.iter().any(|t| t.provider == provider && t.id == id)
    }

    /// Поставить лайк (трек наверх) или снять его, если он уже стоит; сохранить.
    /// Возвращает, стоит ли лайк теперь.
    pub fn toggle(&mut self, track: &Track) -> bool {
        let liked = toggle_in(&mut self.items, track);
        if liked {
            self.added.mark(track.provider, &track.id, now_secs());
        } else {
            self.added.forget(track.provider, &track.id);
        }
        self.save();
        liked
    }

    /// Ставит лайк, если его ещё нет (трек наверх), и сохраняет. В отличие от `toggle` повторный вызов ничего не снимает:
    /// нужен импорту, который можно запускать повторно. `false`, если лайк уже стоял.
    pub fn add(&mut self, track: &Track) -> bool {
        if self.contains(track.provider, &track.id) {
            return false;
        }
        self.items.insert(0, track.clone());
        self.added.mark(track.provider, &track.id, now_secs());
        self.save();
        true
    }

    /// Добавляет новые лайки наверх в порядке входного списка. Прежние лайки не перемещает и не меняет их даты.
    pub fn add_tracks(&mut self, tracks: impl IntoIterator<Item = Track>) -> usize {
        let mut seen: HashSet<_> = self.items.iter().map(|t| (t.provider, t.id.clone())).collect();
        let mut fresh = Vec::new();
        let now = now_secs();
        for track in tracks {
            if seen.insert((track.provider, track.id.clone())) {
                self.added.mark(track.provider, &track.id, now);
                fresh.push(track);
            }
        }
        let added = fresh.len();
        if added > 0 {
            self.items.splice(0..0, fresh);
            self.save();
        }
        added
    }

    /// Убирает трек из понравившихся и сохраняет список. Возвращает `true`, если запись была найдена.
    pub fn remove(&mut self, provider: ProviderKind, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|track| !(track.provider == provider && track.id == id));
        let removed = self.items.len() != before;
        if removed {
            self.added.forget(provider, id);
            self.save();
        }
        removed
    }

    /// Односторонне переносит облачные лайки. Пропуски в выдаче не считаем удалениями,
    /// а однажды импортированную запись не возвращаем после ручного снятия отметки.
    pub fn import_cloud(&mut self, provider: ProviderKind, tracks: impl IntoIterator<Item = Track>) -> usize {
        let first = !self.imported.iter().any(|(p, _)| *p == provider);
        let local: HashSet<_> = self.items.iter().filter(|t| t.provider == provider).map(|t| t.id.as_str()).collect();
        let before = self.imported.len();
        let mut fresh = Vec::new();
        for mut track in tracks {
            if track.provider != provider || track.id.is_empty() || !self.imported.insert((provider, track.id.clone())) {
                continue;
            }
            if !local.contains(track.id.as_str()) {
                track.cover_url = track.cover_url.filter(|url| url.starts_with("https://") && !url.contains(['?', '#']));
                fresh.push(track);
            }
        }
        let count = fresh.len();
        if self.imported.len() != before {
            // Существующие локальные отметки и их даты не меняем.
            if first { self.items.extend(fresh); } else { self.items.splice(0..0, fresh); }
            self.save();
        }
        count
    }

    /// Что сделать, чтобы лайки сервиса `provider` совпали с его аккаунтом, если там сейчас `remote`.
    /// Лайк есть только с одной стороны: если он был «согласован» (стоял с обеих), его сняла вторая сторона;
    /// если не был, его поставила первая. Треки других сервисов в `remote` игнорируются.
    pub fn sync_plan(&self, provider: ProviderKind, remote: &[Track]) -> LikesSyncPlan {
        let synced: HashSet<&str> = self.synced_for(provider).iter().map(String::as_str).collect();
        let remote_ids: HashSet<&str> = remote.iter().filter(|t| t.provider == provider).map(|t| t.id.as_str()).collect();
        let local_ids: HashSet<&str> = self.items.iter().filter(|t| t.provider == provider).map(|t| t.id.as_str()).collect();

        let mut plan = LikesSyncPlan::default();
        for track in self.items.iter().filter(|t| t.provider == provider && !remote_ids.contains(t.id.as_str())) {
            if synced.contains(track.id.as_str()) {
                plan.remove_local.push(track.id.clone()); // было и там и тут, на сайте лайк сняли
            } else {
                plan.like_remote.push(track.clone()); // поставили здесь, туда ещё не отправили
            }
        }
        for track in remote.iter().filter(|t| t.provider == provider && !local_ids.contains(t.id.as_str())) {
            if synced.contains(track.id.as_str()) {
                plan.unlike_remote.push(track.clone()); // сняли здесь, туда ещё не отправили
            } else if !plan.add_local.iter().any(|t| t.id == track.id) {
                plan.add_local.push(track.clone()); // лайкнули на сайте
            }
        }
        plan
    }

    /// Применяет к локальным лайкам то, что пришло из аккаунта: снятые на сайте снимаются, новые добавляются.
    /// Первая сверка с сервисом кладёт чужие лайки ПОСЛЕ своих (давних лайков аккаунта могут быть тысячи, и они
    /// не новее того, что поставлено здесь); дальше всё пришедшее новое и ложится наверх, в порядке аккаунта.
    pub fn apply_pulled(&mut self, provider: ProviderKind, plan: &LikesSyncPlan) {
        let first_sync = !self.synced.iter().any(|(p, _)| *p == provider);
        let before = self.items.len();
        self.items.retain(|t| !(t.provider == provider && plan.remove_local.contains(&t.id)));
        let mut changed = self.items.len() != before;
        for id in &plan.remove_local {
            self.added.forget(provider, id);
        }
        let fresh: Vec<Track> = plan.add_local.iter().filter(|t| !self.contains(t.provider, &t.id)).cloned().collect();
        changed |= !fresh.is_empty();
        if first_sync {
            // Даты первой сверки неизвестны: лайки аккаунта могли быть поставлены годами раньше, «сегодня» было бы ложью.
            self.items.extend(fresh);
        } else {
            let now = now_secs();
            for track in &fresh {
                self.added.mark(track.provider, &track.id, now);
            }
            self.items.splice(0..0, fresh);
        }
        if changed {
            self.save();
        }
    }

    /// Запоминает итог сверки: какие лайки теперь есть с обеих сторон. Вызывается после `apply_pulled` и отправки плана.
    /// Не удавшееся снятие лайка в аккаунте остаётся «согласованным»: иначе при следующей сверке лайк вернулся бы сюда.
    pub fn finish_sync(&mut self, provider: ProviderKind, remote: &[Track], outcome: &LikesPushOutcome) {
        let mut remote_after: HashSet<String> = remote.iter().filter(|t| t.provider == provider).map(|t| t.id.clone()).collect();
        remote_after.extend(outcome.liked.iter().cloned());
        for id in &outcome.unliked {
            remote_after.remove(id);
        }
        let mut agreed: Vec<String> =
            self.items.iter().filter(|t| t.provider == provider && remote_after.contains(&t.id)).map(|t| t.id.clone()).collect();
        agreed.extend(outcome.failed_unlike.iter().cloned());
        agreed.sort();
        agreed.dedup();
        match self.synced.iter_mut().find(|(p, _)| *p == provider) {
            Some((_, ids)) => *ids = agreed,
            None => self.synced.push((provider, agreed)),
        }
        self.save();
    }

    /// Забывает, что было согласовано с сервисом (выход из аккаунта): следующая сверка снова первая и ничего не снимает здесь.
    pub fn forget_sync(&mut self, provider: ProviderKind) {
        let before = self.synced.len();
        self.synced.retain(|(p, _)| *p != provider);
        if self.synced.len() != before {
            self.save();
        }
    }

    fn synced_for(&self, provider: ProviderKind) -> &[String] {
        self.synced.iter().find(|(p, _)| *p == provider).map(|(_, ids)| ids.as_slice()).unwrap_or(&[])
    }

    fn save(&self) {
        let mut text = serialize(&self.items, &self.synced, &self.added);
        let mut imported: Vec<_> = self.imported.iter().map(|(p, id)| (p.key(), id)).collect();
        imported.sort_unstable();
        for (provider, id) in imported {
            text.push_str(&format!("@imported\t{provider}\t{}\n", escape(id)));
        }
        save_or_log(&self.path, "понравившиеся", &text);
    }
}

fn toggle_in(items: &mut Vec<Track>, track: &Track) -> bool {
    let before = items.len();
    items.retain(|t| !(t.provider == track.provider && t.id == track.id));
    if items.len() < before {
        return false;
    }
    items.insert(0, track.clone());
    true
}

fn serialize(items: &[Track], synced: &[(ProviderKind, Vec<String>)], added: &AddedLog) -> String {
    let mut text: String = items.iter().map(|t| encode_track(t) + "\n").collect();
    for (provider, ids) in synced {
        let ids: Vec<String> = ids.iter().map(|id| escape(id)).collect();
        text.push_str(&format!("{SYNCED_TAG}\t{}\t{}\n", provider.key(), ids.join(&ID_SEP.to_string())));
    }
    for line in added.lines() {
        text.push_str(&line);
    }
    text
}

/// Разобранный файл лайков: треки, сверенные id по сервисам и журнал дат.
type ParsedLikes = (Vec<Track>, Vec<(ProviderKind, Vec<String>)>, AddedLog, HashSet<(ProviderKind, String)>);

fn parse(text: &str) -> ParsedLikes {
    let mut items = Vec::new();
    let mut synced = Vec::new();
    let mut added = AddedLog::default();
    let mut imported = HashSet::new();
    for line in text.lines() {
        if let Some((key, id)) = line.strip_prefix("@imported\t").and_then(|s| s.split_once('\t')) {
            if let Some(provider) = ProviderKind::from_key(key) { imported.insert((provider, unescape(id))); }
            continue;
        }
        if added.read_line(line) {
            continue;
        }
        if let Some(rest) = line.strip_prefix(SYNCED_TAG).and_then(|r| r.strip_prefix('\t')) {
            let Some((provider, ids)) = rest.split_once('\t') else { continue };
            if let Some(provider) = ProviderKind::from_key(provider) {
                synced.push((provider, ids.split(ID_SEP).filter(|i| !i.is_empty()).map(unescape).collect()));
            }
        } else if let Some(track) = decode_track(line) {
            items.push(track);
        }
    }
    (items, synced, added, imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track_codec::tests::{cleanup, temp_file, track};

    #[test]
    fn add_is_idempotent_unlike_toggle() {
        let mut likes = Likes::open(None);
        let t = track("a", ProviderKind::Local);
        assert!(likes.add(&t));
        assert!(!likes.add(&t));
        assert_eq!(likes.items().len(), 1);
    }

    #[test]
    fn cloud_import_survives_partial_responses_and_respects_local_removal() {
        let path = temp_file("likes", "cloud_import");
        let mut likes = Likes::open(Some(path.clone()));
        let sc = ProviderKind::SoundCloud;
        let yt = ProviderKind::YoutubeMusic;
        likes.add(&track("1", yt));
        let batch = [track("1", sc), track("2", sc), track("1", sc)];
        assert_eq!(likes.import_cloud(sc, batch.clone()), 2);
        assert_eq!(likes.items()[0].provider, yt);
        assert_eq!(likes.import_cloud(sc, []), 0);
        assert_eq!(likes.import_cloud(sc, [track("3", sc), track("2", sc)]), 1);
        assert_eq!(ids(likes.items()), ["3", "1", "1", "2"]);
        likes.toggle(&track("1", sc));
        let mut reopened = Likes::open(Some(path.clone()));
        assert_eq!(reopened.import_cloud(sc, batch), 0);
        assert!(!reopened.contains(sc, "1"));
        assert!(reopened.contains(yt, "1"));
        assert!(reopened.contains(sc, "2"));
        assert_eq!(reopened.import_cloud(yt, [track("2", yt)]), 1);
        assert!(reopened.toggle(&track("1", sc)));
        cleanup(&path);
    }

    #[test]
    fn toggle_likes_then_unlikes() {
        let mut likes = Likes::open(None);
        let t = track("a", ProviderKind::Local);
        assert!(likes.toggle(&t));
        assert!(likes.contains(ProviderKind::Local, "a"));
        assert!(!likes.toggle(&t));
        assert!(!likes.contains(ProviderKind::Local, "a"));
        assert!(likes.items().is_empty());
    }

    #[test]
    fn newest_like_is_first() {
        let mut likes = Likes::open(None);
        likes.toggle(&track("a", ProviderKind::Local));
        likes.toggle(&track("b", ProviderKind::Local));
        let ids: Vec<&str> = likes.items().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
    }

    #[test]
    fn same_id_from_different_services_are_different_tracks() {
        let mut likes = Likes::open(None);
        likes.toggle(&track("1", ProviderKind::Local));
        likes.toggle(&track("1", ProviderKind::SoundCloud));
        assert_eq!(likes.items().len(), 2);
        assert!(likes.contains(ProviderKind::SoundCloud, "1"));
        likes.toggle(&track("1", ProviderKind::Local)); // снимаем лайк только у локального
        assert!(!likes.contains(ProviderKind::Local, "1"));
        assert!(likes.contains(ProviderKind::SoundCloud, "1"));
    }

    #[test]
    fn survives_restart_and_has_no_limit() {
        let path = temp_file("likes", "restart");
        let mut likes = Likes::open(Some(path.clone()));
        for i in 0..800 {
            likes.toggle(&track(&i.to_string(), ProviderKind::Local)); // больше лимита истории (700)
        }
        likes.toggle(&track("5", ProviderKind::Local)); // снять
        let reopened = Likes::open(Some(path.clone()));
        assert_eq!(reopened.items().len(), 799);
        assert_eq!(reopened.items()[0].id, "799");
        assert!(!reopened.contains(ProviderKind::Local, "5"));
        assert_eq!(reopened.items()[0].artists, ["А", "Б"]);
        cleanup(&path);
    }

    #[test]
    fn artist_album_and_genres_survive_restart() {
        use crate::{AlbumKind, AlbumRef, ArtistRef};
        let path = temp_file("likes", "meta");
        let mut likes = Likes::open(Some(path.clone()));
        let mut t = track("m", ProviderKind::SoundCloud);
        t.artist_refs = vec![ArtistRef::new("Кино", ProviderKind::SoundCloud, Some("42".into()))];
        t.album = Some(AlbumRef { provider: ProviderKind::SoundCloud, id: "7".into(), title: "Группа крови".into(), kind: AlbumKind::Album });
        t.genres = vec!["Rock".into()];
        likes.toggle(&t);
        let back = Likes::open(Some(path.clone()));
        let got = &back.items()[0];
        assert_eq!((&got.artist_refs, &got.album, &got.genres), (&t.artist_refs, &t.album, &t.genres));
        cleanup(&path);
    }

    #[test]
    fn remove_like_persists_and_does_not_touch_same_id_from_other_provider() {
        let path = temp_file("likes", "remove");
        let mut likes = Likes::open(Some(path.clone()));
        likes.toggle(&track("same", ProviderKind::SoundCloud));
        likes.toggle(&track("same", ProviderKind::Vk));

        assert!(likes.remove(ProviderKind::SoundCloud, "same"));
        assert!(!likes.remove(ProviderKind::SoundCloud, "same"));
        let reopened = Likes::open(Some(path.clone()));
        assert_eq!(reopened.items().len(), 1);
        assert!(reopened.contains(ProviderKind::Vk, "same"));
        cleanup(&path);
    }

    #[test]
    fn broken_lines_are_skipped_not_fatal() {
        let good = encode_track(&track("ok", ProviderKind::Local));
        let (items, _, _, _) = parse(&format!("мусор\n{good}\nlocal\tx\n"));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "ok");
    }

    #[test]
    fn cloud_snapshot_is_separate_and_rejects_partial_data() {
        let mut item = crate::track_codec::tests::track("7", ProviderKind::SoundCloud);
        item.title = "Трек\nс табуляцией\t".into();
        item.cover_url = Some("https://example.org/cover?temporary=value".into());
        let text = encode_cloud_likes("42", &[item.clone()]).unwrap();
        assert!(!text.contains("temporary"));
        let (owner, songs) = decode_cloud_likes(&text).unwrap();
        assert_eq!(owner, "42");
        assert_eq!(songs[0].title, item.title);
        assert!(decode_cloud_likes(text.lines().next().unwrap()).is_none());
        assert!(decode_cloud_likes(&encode_cloud_likes("42", &[]).unwrap()).unwrap().1.is_empty());
        item.provider = ProviderKind::Local;
        assert!(encode_cloud_likes("42", &[item]).is_none());
    }

    #[test]
    fn no_file_means_no_likes() {
        assert!(Likes::open(Some(temp_file("likes", "missing"))).items().is_empty());
    }

    use ProviderKind::{SoundCloud as SC, Vk};

    fn ids(items: &[Track]) -> Vec<&str> {
        items.iter().map(|t| t.id.as_str()).collect()
    }

    fn likes_with(ids: &[&str]) -> Likes {
        let mut likes = Likes::open(None);
        for id in ids.iter().rev() {
            likes.add(&track(id, SC)); // add кладёт наверх, поэтому с конца: порядок как в `ids`
        }
        likes
    }

    #[test]
    fn add_tracks_preserves_order_and_dates_and_deduplicates_by_provider_and_id() {
        let mut likes = likes_with(&["old", "older"]);
        likes.added.mark(SC, "older", 42);
        let batch = [track("a", SC), track("older", SC), track("b", SC), track("a", Vk), track("a", SC)];
        assert_eq!(likes.add_tracks(batch.clone()), 3);
        assert_eq!(likes.add_tracks(batch), 0);
        assert_eq!(ids(likes.items()), ["a", "b", "a", "old", "older"]);
        assert_eq!(likes.items()[0].provider, SC);
        assert_eq!(likes.items()[2].provider, Vk);
        assert_eq!(likes.added_at(SC, "older"), Some(42));
        assert!(likes.added_at(SC, "a").is_some());
        assert_eq!(likes.added_at(SC, "a"), likes.added_at(Vk, "a"));
    }

    #[test]
    fn plan_first_sync_takes_remote_and_sends_local_only() {
        let likes = likes_with(&["mine", "both"]);
        let plan = likes.sync_plan(SC, &[track("site", SC), track("both", SC)]);
        assert_eq!((ids(&plan.add_local), ids(&plan.like_remote)), (vec!["site"], vec!["mine"]));
        assert!(plan.remove_local.is_empty() && plan.unlike_remote.is_empty());
    }

    #[test]
    fn plan_tells_who_removed_a_synced_like() {
        let mut likes = likes_with(&["gone_on_site", "gone_here", "kept"]);
        likes.finish_sync(SC, &[track("gone_on_site", SC), track("gone_here", SC), track("kept", SC)], &Default::default());
        likes.remove(SC, "gone_here"); // сняли здесь
        let plan = likes.sync_plan(SC, &[track("gone_here", SC), track("kept", SC)]); // на сайте сняли gone_on_site
        assert_eq!(plan.remove_local, ["gone_on_site"]);
        assert_eq!(ids(&plan.unlike_remote), ["gone_here"]);
        assert!(plan.add_local.is_empty() && plan.like_remote.is_empty());
    }

    #[test]
    fn plan_ignores_other_services() {
        let mut likes = Likes::open(None);
        likes.add(&track("1", Vk));
        let plan = likes.sync_plan(SC, &[track("1", Vk)]);
        assert!(plan.is_empty(), "лайки VK не касаются сверки с SoundCloud");
    }

    #[test]
    fn first_pull_goes_below_local_and_later_pulls_go_on_top() {
        let mut likes = likes_with(&["mine"]);
        let plan = likes.sync_plan(SC, &[track("s1", SC), track("s2", SC)]);
        likes.apply_pulled(SC, &plan);
        assert_eq!(ids(likes.items()), ["mine", "s1", "s2"]);
        likes.finish_sync(SC, &[track("s1", SC), track("s2", SC), track("mine", SC)], &Default::default());

        let plan = likes.sync_plan(SC, &[track("n1", SC), track("n2", SC), track("s1", SC), track("s2", SC), track("mine", SC)]);
        likes.apply_pulled(SC, &plan);
        assert_eq!(ids(likes.items()), ["n1", "n2", "mine", "s1", "s2"], "новое с сайта наверху, в порядке аккаунта");
    }

    #[test]
    fn like_gets_a_date_and_unlike_forgets_it() {
        let mut likes = Likes::open(None);
        let t = track("a", ProviderKind::Local);
        assert_eq!(likes.added_at(ProviderKind::Local, "a"), None);
        likes.toggle(&t);
        assert!(likes.added_at(ProviderKind::Local, "a").is_some_and(|secs| secs > 1_600_000_000));
        likes.toggle(&t); // снять
        assert_eq!(likes.added_at(ProviderKind::Local, "a"), None);
    }

    #[test]
    fn like_dates_survive_restart_and_old_files_still_load() {
        let path = temp_file("likes", "dates");
        let mut likes = Likes::open(Some(path.clone()));
        likes.add(&track("new", ProviderKind::Local));
        let date = likes.added_at(ProviderKind::Local, "new");
        // Файл от сборки без журнала: только строки треков. Они читаются, дат у них нет.
        let old = serialize(&[track("old", ProviderKind::Local)], &[], &AddedLog::default());
        std::fs::write(&path, format!("{old}{}", serialize(&[track("new", ProviderKind::Local)], &[], &likes.added))).unwrap();
        let reopened = Likes::open(Some(path.clone()));
        assert_eq!(ids(reopened.items()), ["old", "new"]);
        assert_eq!(reopened.added_at(ProviderKind::Local, "old"), None);
        assert_eq!(reopened.added_at(ProviderKind::Local, "new"), date);
        cleanup(&path);
    }

    #[test]
    fn first_pull_has_no_dates_but_later_pulls_do() {
        let mut likes = likes_with(&["mine"]);
        let plan = likes.sync_plan(SC, &[track("s1", SC)]);
        likes.apply_pulled(SC, &plan); // первая сверка
        assert_eq!(likes.added_at(SC, "s1"), None, "когда лайк стоял в аккаунте, неизвестно");
        likes.finish_sync(SC, &[track("s1", SC)], &Default::default());
        let plan = likes.sync_plan(SC, &[track("n1", SC), track("s1", SC)]);
        likes.apply_pulled(SC, &plan);
        assert!(likes.added_at(SC, "n1").is_some(), "позднее пришедшее новое лайкнуто не раньше этого момента");
    }

    #[test]
    fn apply_pulled_removes_likes_taken_off_on_site() {
        let mut likes = likes_with(&["a", "b"]);
        likes.finish_sync(SC, &[track("a", SC), track("b", SC)], &Default::default());
        let plan = likes.sync_plan(SC, &[track("a", SC)]);
        likes.apply_pulled(SC, &plan);
        assert_eq!(ids(likes.items()), ["a"]);
    }

    #[test]
    fn finish_sync_counts_sent_likes_and_keeps_failed_unlikes_for_retry() {
        let mut likes = likes_with(&["sent", "unsent"]);
        let outcome = LikesPushOutcome {
            liked: vec!["sent".into()],
            failed_like: vec!["unsent".into()],
            failed_unlike: vec!["stuck".into()],
            ..Default::default()
        };
        likes.finish_sync(SC, &[], &outcome);
        assert_eq!(likes.synced_for(SC), ["sent", "stuck"]);
        // «stuck» снят здесь, но в аккаунте остался: следующая сверка снова пошлёт снятие, а не вернёт лайк сюда
        let plan = likes.sync_plan(SC, &[track("sent", SC), track("stuck", SC)]);
        assert_eq!(ids(&plan.unlike_remote), ["stuck"]);
        assert!(plan.add_local.is_empty());
    }

    #[test]
    fn forgetting_sync_makes_next_sync_a_merge_that_removes_nothing() {
        let mut likes = likes_with(&["a"]);
        likes.finish_sync(SC, &[track("a", SC)], &Default::default());
        likes.forget_sync(SC); // вышли; зашли под другим аккаунтом, где «a» нет
        let plan = likes.sync_plan(SC, &[track("other", SC)]);
        assert!(plan.remove_local.is_empty(), "чужой аккаунт не должен стирать здешние лайки");
        assert_eq!((ids(&plan.like_remote), ids(&plan.add_local)), (vec!["a"], vec!["other"]));
    }

    #[test]
    fn synced_state_survives_restart_and_tracks_stay_intact() {
        let path = temp_file("likes", "synced");
        let mut likes = Likes::open(Some(path.clone()));
        likes.add(&track("1", SC));
        likes.finish_sync(SC, &[track("1", SC)], &Default::default());
        likes.finish_sync(Vk, &[], &Default::default()); // пустая запись тоже помнится: «сверка с VK уже была»
        let reopened = Likes::open(Some(path.clone()));
        assert_eq!(ids(reopened.items()), ["1"]);
        assert_eq!(reopened.synced_for(SC), ["1"]);
        assert!(reopened.synced.iter().any(|(p, ids)| *p == Vk && ids.is_empty()));
        cleanup(&path);
    }
}
