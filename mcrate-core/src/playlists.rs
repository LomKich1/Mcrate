//! Плейлисты владельца: имя и список треков в порядке добавления. Хранятся на диске (`playlists.txt`)
//! и переживают перезапуск.
//!
//! Файл: строка `next<TAB>N` (следующий свободный id), затем для каждого плейлиста строка
//! `playlist<TAB>id<TAB>имя`, а под ней строки `track<TAB>`+строка трека (формат в `track_codec`).
//! Id плейлиста устойчив: удалённый id не выдаётся повторно, поэтому ссылка на плейлист не
//! перескочит на чужой. Битые строки пропускаются.
//!
//! Плейлист, полученный с сервиса (`apply_remote`), помнит свою пару там: сразу за строкой `playlist` идут
//! `remote<TAB>сервис<TAB>id<TAB>название<TAB>число треков` и `synced<TAB>id треков через \u{1f}` (что было на сервисе при последней
//! сверке). Удалённые здесь плейлисты с сервиса записываются строкой `ignored<TAB>сервис<TAB>id`, чтобы сверка
//! не возвращала их обратно. Старые файлы без этих строк читаются как раньше.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::track_codec::{decode_track, encode_track, escape, save_or_log, unescape};
use crate::{PlaylistInfo, ProviderKind, Track};

/// Разделитель id треков в строке `synced`: в `escape` он не встречается в id (так же устроены лайки).
const ID_SEP: char = '\u{1f}';

/// Один плейлист.
#[derive(Debug, Clone)]
pub struct Playlist {
    /// Устойчивый номер (не меняется при переименовании и удалении других).
    pub id: u64,
    pub name: String,
    /// Треки в порядке добавления, без повторов.
    pub tracks: Vec<Track>,
    /// Пара на сервисе, если плейлист получен оттуда. У созданных здесь `None`.
    pub remote: Option<RemoteLink>,
}

/// С каким плейлистом сервиса связан локальный и что там было при последней сверке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteLink {
    pub provider: ProviderKind,
    /// Id плейлиста на сервисе.
    pub remote_id: String,
    /// Название на сервисе при последней сверке: по нему видно, переименовали ли его там (имя здесь можно менять свободно).
    pub title: String,
    /// Сколько треков сервис назвал у плейлиста при последней сверке (0: не знаем). Если число и название те же,
    /// сами треки заново не запрашиваем: так сверка не делает лишних запросов (`Playlists::known_remote`).
    pub count: u32,
    /// Id треков, которые были на сервисе при последней сверке: по ним видно, кто убрал трек, мы или сервис.
    pub synced: Vec<String>,
}

/// Плейлист сервиса для сверки. `tracks == None`: сами треки получить не удалось. Такой плейлист считается живым
/// (не удалённым на сервисе), но его содержимое в этот раз не трогаем.
#[derive(Debug, Clone)]
pub struct RemotePlaylist {
    pub info: PlaylistInfo,
    pub tracks: Option<Vec<Track>>,
}

/// Что изменила сверка плейлистов (для сообщения пользователю).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlaylistsSyncReport {
    pub created: usize,
    pub updated: usize,
    /// Плейлисты, которых на сервисе больше нет: здесь они остаются обычными, без связи.
    pub detached: usize,
}

impl PlaylistsSyncReport {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Плейлисты с сохранением в файл.
#[derive(Debug)]
pub struct Playlists {
    items: Vec<Playlist>,
    /// Какой id получит следующий плейлист.
    next_id: u64,
    /// Плейлисты сервисов, удалённые здесь: сверка не создаёт их заново.
    ignored: Vec<(ProviderKind, String)>,
    /// Избранные плейлисты.
    favorites: HashSet<u64>,
    /// Закрепление в медиатеке не меняет избранное.
    pinned: HashSet<u64>,
    /// Куда сохранять; `None` = только в памяти.
    path: Option<PathBuf>,
}

impl Playlists {
    /// Открывает плейлисты из файла `path` (нет файла = пусто). `None` = только в памяти.
    pub fn open(path: Option<PathBuf>) -> Self {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let (items, next_id, ignored) = parse(&text);
        let favorites = text.lines().filter_map(|line| line.strip_prefix("favorite\t")?.parse().ok()).collect();
        let pinned = text.lines().filter_map(|line| line.strip_prefix("pinned\t")?.parse().ok()).collect();
        Self { items, next_id, ignored, favorites, pinned, path }
    }

    /// Все плейлисты в порядке создания.
    pub fn list(&self) -> &[Playlist] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&Playlist> {
        self.items.iter().find(|p| p.id == id)
    }

    pub fn is_pinned(&self, id: u64) -> bool {
        self.pinned.contains(&id)
    }

    pub fn toggle_pin(&mut self, id: u64) {
        if !self.pinned.remove(&id) {
            if self.get(id).is_none() {
                return;
            }
            self.pinned.insert(id);
        }
        self.save();
    }

    pub fn is_favorite(&self, id: u64) -> bool {
        self.favorites.contains(&id)
    }

    /// Добавить в избранное или убрать оттуда.
    pub fn toggle_favorite(&mut self, id: u64) {
        if !self.favorites.remove(&id) && self.get(id).is_some() {
            self.favorites.insert(id);
        }
        self.save();
    }

    /// Создать плейлист. Имя обрезается по краям; пустое имя не принимается (`None`).
    /// Возвращает id нового плейлиста.
    pub fn create(&mut self, name: &str) -> Option<u64> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Playlist { id, name: name.to_string(), tracks: Vec::new(), remote: None });
        self.save();
        Some(id)
    }

    /// Создать плейлист сразу с треками (сохранение альбома или подборки). Повторы треков пропускаются.
    pub fn create_with(&mut self, name: &str, tracks: &[Track]) -> Option<u64> {
        let id = self.create(name)?;
        self.append_tracks(id, tracks)?;
        Some(id)
    }

    /// Пакетное добавление при импорте: один проход и одно сохранение вместо перезаписи файла после каждой строки.
    pub fn append_tracks(&mut self, id: u64, tracks: &[Track]) -> Option<usize> {
        let playlist = self.items.iter_mut().find(|p| p.id == id)?;
        let before = playlist.tracks.len();
        let mut seen: HashSet<_> = playlist.tracks.iter().map(|t| (t.provider, t.id.clone())).collect();
        playlist.tracks.extend(tracks.iter().filter(|t| seen.insert((t.provider, t.id.clone()))).cloned());
        let added = playlist.tracks.len() - before;
        if added > 0 {
            self.save();
        }
        Some(added)
    }

    /// Переименовать. `false`, если плейлиста нет или имя пустое.
    pub fn rename(&mut self, id: u64, name: &str) -> bool {
        let name = name.trim();
        let Some(p) = self.items.iter_mut().find(|p| p.id == id) else { return false };
        if name.is_empty() {
            return false;
        }
        p.name = name.to_string();
        self.save();
        true
    }

    /// Удалить плейлист. `false`, если его нет. Плейлист, полученный с сервиса, запоминается как отвергнутый:
    /// иначе очередная сверка принесла бы его обратно.
    pub fn delete(&mut self, id: u64) -> bool {
        let Some(at) = self.items.iter().position(|p| p.id == id) else { return false };
        self.pinned.remove(&id);
        self.favorites.remove(&id);
        if let Some(link) = self.items.remove(at).remote
            && !self.is_ignored(link.provider, &link.remote_id)
        {
            self.ignored.push((link.provider, link.remote_id));
        }
        self.save();
        true
    }

    /// Добавить трек в конец. `false`, если плейлиста нет или такой трек (сервис и id) в нём уже есть.
    pub fn add_track(&mut self, id: u64, track: &Track) -> bool {
        let Some(p) = self.items.iter_mut().find(|p| p.id == id) else { return false };
        if p.tracks.iter().any(|t| t.provider == track.provider && t.id == track.id) {
            return false;
        }
        p.tracks.push(track.clone());
        self.save();
        true
    }

    /// Индекс назначения относится к итоговому списку. Сохраняем только завершённый перенос.
    pub fn move_track(&mut self, id: u64, provider: ProviderKind, track_id: &str, to: usize) -> bool {
        let Some(p) = self.items.iter_mut().find(|p| p.id == id) else { return false };
        let Some(from) = p.tracks.iter().position(|t| t.provider == provider && t.id == track_id) else { return false };
        if to >= p.tracks.len() || from == to {
            return false;
        }
        let item = p.tracks.remove(from);
        p.tracks.insert(to, item);
        self.save();
        true
    }

    /// Убрать трек. `false`, если плейлиста или трека нет.
    pub fn remove_track(&mut self, id: u64, provider: ProviderKind, track_id: &str) -> bool {
        let Some(p) = self.items.iter_mut().find(|p| p.id == id) else { return false };
        let before = p.tracks.len();
        p.tracks.retain(|t| !(t.provider == provider && t.id == track_id));
        let removed = p.tracks.len() < before;
        if removed {
            self.save();
        }
        removed
    }

    /// Что помним о связанных плейлистах сервиса: id на сервисе → (название, число треков при последней сверке).
    /// Сверка по этим сведениям не запрашивает треки у плейлистов, которые не менялись.
    pub fn known_remote(&self, provider: ProviderKind) -> HashMap<String, (String, u32)> {
        let links = self.items.iter().filter_map(|p| p.remote.as_ref()).filter(|l| l.provider == provider);
        links.map(|l| (l.remote_id.clone(), (l.title.clone(), l.count))).collect()
    }

    fn is_ignored(&self, provider: ProviderKind, remote_id: &str) -> bool {
        self.ignored.iter().any(|(p, id)| *p == provider && id == remote_id)
    }

    /// Сверка с плейлистами аккаунта `provider`: `remote` это ВСЕ его плейлисты (полный список, иначе пропавшие
    /// сочтутся удалёнными). Односторонняя: сервис главный, обратно ничего не отправляем.
    /// Новый плейлист создаётся здесь; у связанного убранные на сервисе треки убираются, новые добавляются в конец,
    /// а трек, убранный здесь, остаётся убранным (он «согласован» и не возвращается). Исчезнувший с сервиса плейлист
    /// остаётся, но связь с ним разрывается: чужое удаление не должно стирать то, что собрано здесь.
    pub fn apply_remote(&mut self, provider: ProviderKind, remote: &[RemotePlaylist]) -> PlaylistsSyncReport {
        let mut report = PlaylistsSyncReport::default();
        for item in remote {
            let id = &item.info.id;
            match self.items.iter().position(|p| p.remote.as_ref().is_some_and(|l| l.provider == provider && l.remote_id == *id)) {
                Some(at) => report.updated += usize::from(merge_into(&mut self.items[at], item)),
                None if self.is_ignored(provider, id) => {}
                None => {
                    self.create_from_remote(provider, item);
                    report.created += 1;
                }
            }
        }
        let alive: HashSet<&str> = remote.iter().map(|r| r.info.id.as_str()).collect();
        let ignored_before = self.ignored.len();
        // Пустой список скорее сбой ответа, чем «удалили всё»: связи при нём не рвём, иначе следующая сверка наплодит копий.
        if !remote.is_empty() {
            for p in &mut self.items {
                if p.remote.as_ref().is_some_and(|l| l.provider == provider && !alive.contains(l.remote_id.as_str())) {
                    p.remote = None;
                    report.detached += 1;
                }
            }
            // Отвергнутый плейлист, которого на сервисе уже нет, забывать можно: вернуться ему неоткуда.
            self.ignored.retain(|(p, id)| *p != provider || alive.contains(id.as_str()));
        }
        if !report.is_empty() || self.ignored.len() != ignored_before {
            self.save();
        }
        report
    }

    /// Новый локальный плейлист по плейлисту сервиса. Если треки не получены, он создаётся пустым и наполнится при следующей сверке.
    fn create_from_remote(&mut self, provider: ProviderKind, item: &RemotePlaylist) {
        let id = self.next_id;
        self.next_id += 1;
        let tracks = item.tracks.clone().unwrap_or_default();
        let synced = tracks.iter().map(|t| t.id.clone()).collect();
        let count = if item.tracks.is_some() { item.info.track_count } else { 0 };
        let link = RemoteLink { provider, remote_id: item.info.id.clone(), title: item.info.title.clone(), count, synced };
        let name = if item.info.title.trim().is_empty() { "Плейлист".to_string() } else { item.info.title.trim().to_string() };
        self.items.push(Playlist { id, name, tracks, remote: Some(link) });
    }

    fn save(&self) {
        save_or_log(&self.path, "плейлисты", &{
            let mut text = serialize(&self.items, self.next_id, &self.ignored);
            // Строки в конце: старые версии незнакомое пропускают.
            for id in &self.pinned {
                text.push_str(&format!("pinned\t{id}\n"));
            }
            for id in self.favorites.iter().filter(|id| self.get(**id).is_some()) {
                text.push_str(&format!("favorite\t{id}\n"));
            }
            text
        });
    }
}

/// Приводит связанный плейлист к состоянию на сервисе (правила в `apply_remote`). `true`, если что-то изменилось.
fn merge_into(local: &mut Playlist, remote: &RemotePlaylist) -> bool {
    let Some(link) = local.remote.as_mut() else { return false };
    let mut changed = false;
    // Имя меняем, только если его переименовали на сервисе: здешнее переименование сверка не затирает.
    let title = remote.info.title.trim();
    if !title.is_empty() && title != link.title {
        link.title = title.to_string();
        local.name = title.to_string();
        changed = true;
    }
    let Some(tracks) = &remote.tracks else { return changed };
    if link.count != remote.info.track_count {
        link.count = remote.info.track_count;
        changed = true;
    }
    let remote_ids: HashSet<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
    let was_synced: HashSet<&str> = link.synced.iter().map(String::as_str).collect();
    let before = local.tracks.len();
    // Убрали на сервисе: был согласован, а теперь его там нет.
    local.tracks.retain(|t| t.provider != link.provider || !was_synced.contains(t.id.as_str()) || remote_ids.contains(t.id.as_str()));
    changed |= local.tracks.len() != before;
    for track in tracks {
        let known_here = local.tracks.iter().any(|t| t.provider == track.provider && t.id == track.id);
        // Новое на сервисе (его не было при прошлой сверке) и здесь ещё нет. Согласованный, но убранный здесь трек не возвращаем.
        if !known_here && !was_synced.contains(track.id.as_str()) {
            local.tracks.push(track.clone());
            changed = true;
        }
    }
    let synced: Vec<String> = tracks.iter().map(|t| t.id.clone()).collect();
    if synced != link.synced {
        link.synced = synced;
        changed = true;
    }
    changed
}

fn serialize(items: &[Playlist], next_id: u64, ignored: &[(ProviderKind, String)]) -> String {
    let mut text = format!("next\t{next_id}\n");
    for (provider, id) in ignored {
        text.push_str(&format!("ignored\t{}\t{}\n", provider.key(), escape(id)));
    }
    for p in items {
        text.push_str(&format!("playlist\t{}\t{}\n", p.id, escape(&p.name)));
        if let Some(link) = &p.remote {
            let ids: Vec<String> = link.synced.iter().map(|id| escape(id)).collect();
            text.push_str(&format!("remote\t{}\t{}\t{}\t{}\n", link.provider.key(), escape(&link.remote_id), escape(&link.title), link.count));
            text.push_str(&format!("synced\t{}\n", ids.join(&ID_SEP.to_string())));
        }
        for t in &p.tracks {
            text.push_str(&format!("track\t{}\n", encode_track(t)));
        }
    }
    text
}

/// Плейлисты, следующий свободный id (не меньше записанного и не меньше `max id + 1`) и отвергнутые плейлисты сервисов.
fn parse(text: &str) -> (Vec<Playlist>, u64, Vec<(ProviderKind, String)>) {
    let mut items: Vec<Playlist> = Vec::new();
    let mut ignored: Vec<(ProviderKind, String)> = Vec::new();
    let mut next_id = 1;
    // Пока идут строки плейлиста с повторным id или битой шапкой, его треки отбрасываются.
    let mut current_ok = false;
    for line in text.lines() {
        if let Some(n) = line.strip_prefix("next\t") {
            next_id = n.parse().unwrap_or(next_id);
        } else if let Some(rest) = line.strip_prefix("playlist\t") {
            current_ok = false;
            let Some((id, name)) = rest.split_once('\t') else { continue };
            let Ok(id) = id.parse::<u64>() else { continue };
            if items.iter().any(|p| p.id == id) {
                continue;
            }
            items.push(Playlist { id, name: unescape(name), tracks: Vec::new(), remote: None });
            current_ok = true;
        } else if let Some(rest) = line.strip_prefix("ignored\t") {
            if let Some((provider, id)) = rest.split_once('\t').and_then(|(p, id)| Some((ProviderKind::from_key(p)?, unescape(id)))) {
                ignored.push((provider, id));
            }
        } else if let Some(rest) = line.strip_prefix("remote\t")
            && current_ok
            && let Some(p) = items.last_mut()
        {
            p.remote = parse_link(rest);
        } else if let Some(rest) = line.strip_prefix("synced\t")
            && current_ok
            && let Some(link) = items.last_mut().and_then(|p| p.remote.as_mut())
        {
            link.synced = rest.split(ID_SEP).filter(|i| !i.is_empty()).map(unescape).collect();
        } else if let Some(rest) = line.strip_prefix("track\t")
            && current_ok
            && let (Some(track), Some(p)) = (decode_track(rest), items.last_mut())
        {
            p.tracks.push(track);
        }
    }
    let min_next = items.iter().map(|p| p.id + 1).max().unwrap_or(1);
    (items, next_id.max(min_next), ignored)
}

/// Строка `remote` без метки: `сервис<TAB>id<TAB>название[<TAB>число треков]`. Непонятная строка даёт `None`, плейлист остаётся обычным.
fn parse_link(rest: &str) -> Option<RemoteLink> {
    let mut parts = rest.splitn(4, '\t');
    let provider = ProviderKind::from_key(parts.next()?)?;
    let remote_id = unescape(parts.next()?);
    let title = unescape(parts.next()?);
    let count = parts.next().and_then(|c| c.parse().ok()).unwrap_or(0);
    Some(RemoteLink { provider, remote_id, title, count, synced: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track_codec::tests::{cleanup, temp_file, track};

    fn local(id: &str) -> Track {
        track(id, ProviderKind::Local)
    }

    #[test]
    fn create_trims_name_and_rejects_empty() {
        let mut pl = Playlists::open(None);
        assert_eq!(pl.create("   "), None);
        let id = pl.create("  Дорога  ").unwrap();
        assert_eq!(pl.get(id).unwrap().name, "Дорога");
        assert_eq!(pl.list().len(), 1);
    }

    #[test]
    fn rename_and_delete() {
        let mut pl = Playlists::open(None);
        let a = pl.create("А").unwrap();
        let b = pl.create("Б").unwrap();
        assert!(pl.rename(a, "Новое"));
        assert!(!pl.rename(a, "  "), "пустое имя не принимается");
        assert!(!pl.rename(99, "x"));
        assert_eq!(pl.get(a).unwrap().name, "Новое");
        assert!(pl.delete(a));
        assert!(!pl.delete(a));
        assert!(pl.get(a).is_none() && pl.get(b).is_some());
    }

    #[test]
    fn import_appends_once_in_source_order() {
        let mut pl = Playlists::open(None);
        let id = pl.create_with("П", &[local("a")]).unwrap();
        let tracks = [local("b"), local("a"), local("b"), track("a", ProviderKind::SoundCloud)];
        assert_eq!(pl.append_tracks(id, &tracks), Some(2));
        assert_eq!(pl.append_tracks(id, &tracks), Some(0));
        assert_eq!(pl.append_tracks(99, &tracks), None);
        let keys: Vec<_> = pl.get(id).unwrap().tracks.iter().map(|t| (t.id.as_str(), t.provider)).collect();
        assert_eq!(keys, [("a", ProviderKind::Local), ("b", ProviderKind::Local), ("a", ProviderKind::SoundCloud)]);
    }

    #[test]
    fn add_track_appends_without_duplicates() {
        let mut pl = Playlists::open(None);
        let id = pl.create("П").unwrap();
        assert!(pl.add_track(id, &local("a")));
        assert!(pl.add_track(id, &local("b")));
        assert!(!pl.add_track(id, &local("a")), "повтор не добавляется");
        assert!(pl.add_track(id, &track("a", ProviderKind::SoundCloud)), "тот же id другого сервиса это другой трек");
        assert!(!pl.add_track(99, &local("a")));
        let ids: Vec<&str> = pl.get(id).unwrap().tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "a"]);
    }

    #[test]
    fn remove_track_only_matching_service() {
        let mut pl = Playlists::open(None);
        let id = pl.create("П").unwrap();
        pl.add_track(id, &local("a"));
        pl.add_track(id, &track("a", ProviderKind::SoundCloud));
        assert!(pl.remove_track(id, ProviderKind::Local, "a"));
        assert!(!pl.remove_track(id, ProviderKind::Local, "a"));
        assert!(!pl.remove_track(99, ProviderKind::Local, "a"));
        let left = &pl.get(id).unwrap().tracks;
        assert_eq!((left.len(), left[0].provider), (1, ProviderKind::SoundCloud));
    }

    #[test]
    fn deleted_id_is_never_reused_even_after_restart() {
        let path = temp_file("playlists", "ids");
        let mut pl = Playlists::open(Some(path.clone()));
        let a = pl.create("А").unwrap();
        let b = pl.create("Б").unwrap();
        pl.delete(b); // удалён плейлист с наибольшим id
        let mut reopened = Playlists::open(Some(path.clone()));
        let c = reopened.create("В").unwrap();
        assert!(c > b && c != a, "новый id {c} не должен совпасть с удалённым {b}");
        cleanup(&path);
    }

    #[test]
    fn moves_survive_restart_and_distinguish_equal_ids() {
        let path = temp_file("playlists", "move");
        let mut pl = Playlists::open(Some(path.clone()));
        let id = pl.create_with("Mix", &[local("1"), track("1", ProviderKind::SoundCloud), local("2")]).unwrap();
        assert!(!pl.move_track(id, ProviderKind::Local, "1", 3));
        assert!(pl.move_track(id, ProviderKind::Local, "1", 2));
        assert_eq!(pl.get(id).unwrap().tracks[0].provider, ProviderKind::SoundCloud);
        assert!(pl.move_track(id, ProviderKind::Local, "2", 0));
        let restored = Playlists::open(Some(path.clone()));
        let rows = &restored.get(id).unwrap().tracks;
        assert_eq!(rows[0].id, "2");
        assert_eq!(rows[1].provider, ProviderKind::SoundCloud);
        assert_eq!(rows[2].provider, ProviderKind::Local);
        cleanup(&path);
    }

    #[test]
    fn survives_restart_with_tracks_and_special_names() {
        let path = temp_file("playlists", "restart");
        let mut pl = Playlists::open(Some(path.clone()));
        let id = pl.create("Имя\tс табом\nи строкой\\").unwrap();
        pl.add_track(id, &local("1"));
        pl.add_track(id, &track("2", ProviderKind::SoundCloud));
        let other = pl.create("Пустой").unwrap();
        let re = Playlists::open(Some(path.clone()));
        assert_eq!(re.list().len(), 2);
        let p = re.get(id).unwrap();
        assert_eq!(p.name, "Имя\tс табом\nи строкой\\");
        assert_eq!(p.tracks.len(), 2);
        assert_eq!((p.tracks[1].id.as_str(), p.tracks[1].provider), ("2", ProviderKind::SoundCloud));
        assert_eq!(p.tracks[0].artists, ["А", "Б"]);
        assert!(re.get(other).unwrap().tracks.is_empty());
        cleanup(&path);
    }

    #[test]
    fn broken_lines_are_skipped_not_fatal() {
        let good = encode_track(&local("ok"));
        let text = format!(
            "next\tчепуха\nмусор\nplaylist\tне число\tИмя\ntrack\t{good}\nplaylist\t7\tЖивой\ntrack\tсломан\ntrack\t{good}\nplaylist\t7\tДубль\ntrack\t{good}\n"
        );
        let (items, next, _) = parse(&text);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].id, items[0].name.as_str(), items[0].tracks.len()), (7, "Живой", 1));
        assert_eq!(next, 8);
    }

    use crate::{AlbumKind, PlaylistInfo};

    const SC: ProviderKind = ProviderKind::SoundCloud;

    fn remote(id: &str, title: &str, tracks: &[&str]) -> RemotePlaylist {
        let info = PlaylistInfo { provider: SC, id: id.into(), title: title.into(), kind: AlbumKind::Playlist, track_count: tracks.len() as u32, cover_url: None };
        RemotePlaylist { info, tracks: Some(tracks.iter().map(|t| track(t, SC)).collect()) }
    }

    fn ids(pl: &Playlists, id: u64) -> Vec<String> {
        pl.get(id).unwrap().tracks.iter().map(|t| t.id.clone()).collect()
    }

    #[test]
    fn first_sync_creates_linked_playlists_and_second_changes_nothing() {
        let mut pl = Playlists::open(None);
        let mine = pl.create("Моё").unwrap();
        let list = [remote("10", "Дорога", &["a", "b"])];
        let report = pl.apply_remote(SC, &list);
        assert_eq!((report.created, report.updated, report.detached), (1, 0, 0));
        assert_eq!(pl.list().len(), 2, "свой плейлист не тронут");
        assert!(pl.get(mine).unwrap().remote.is_none());
        let created = pl.list().iter().find(|p| p.remote.is_some()).unwrap();
        assert_eq!((created.name.as_str(), created.tracks.len()), ("Дорога", 2));
        assert!(pl.apply_remote(SC, &list).is_empty(), "повторная сверка без перемен ничего не меняет");
        assert_eq!(pl.list().len(), 2);
    }

    #[test]
    fn known_remote_reports_title_and_count_only_for_the_asked_service() {
        let mut pl = Playlists::open(None);
        pl.apply_remote(SC, &[remote("10", "Дорога", &["a", "b"])]);
        pl.apply_remote(ProviderKind::YoutubeMusic, &[remote("PL1", "YT", &["x"])]);
        let known = pl.known_remote(SC);
        assert_eq!(known.len(), 1);
        assert_eq!(known["10"], ("Дорога".to_string(), 2));
        let mut no_tracks = remote("11", "Без треков", &["q"]);
        no_tracks.tracks = None;
        pl.apply_remote(SC, &[remote("10", "Дорога", &["a", "b"]), no_tracks]);
        assert_eq!(pl.known_remote(SC)["11"].1, 0, "число запоминается только вместе с треками: иначе их так и не запросят");
    }

    #[test]
    fn remote_changes_are_pulled_and_local_removals_stay_removed() {
        let mut pl = Playlists::open(None);
        pl.apply_remote(SC, &[remote("10", "П", &["a", "b", "c"])]);
        let id = pl.list()[0].id;
        pl.remove_track(id, SC, "b"); // убрали здесь
        pl.add_track(id, &track("mine", SC)); // добавили здесь
        let report = pl.apply_remote(SC, &[remote("10", "П", &["a", "b", "d"])]); // на сервисе убрали c, добавили d
        assert_eq!(report.updated, 1);
        assert_eq!(ids(&pl, id), ["a", "mine", "d"], "c убран на сервисе, b не возвращается, свой трек сохранён");
    }

    #[test]
    fn remote_rename_wins_but_local_rename_survives_a_quiet_sync() {
        let mut pl = Playlists::open(None);
        pl.apply_remote(SC, &[remote("10", "Старое", &["a"])]);
        let id = pl.list()[0].id;
        pl.rename(id, "Моё имя");
        assert!(pl.apply_remote(SC, &[remote("10", "Старое", &["a"])]).is_empty());
        assert_eq!(pl.get(id).unwrap().name, "Моё имя");
        pl.apply_remote(SC, &[remote("10", "Новое", &["a"])]);
        assert_eq!(pl.get(id).unwrap().name, "Новое");
    }

    #[test]
    fn deleted_here_is_not_recreated_and_vanished_remote_is_detached_not_deleted() {
        let mut pl = Playlists::open(None);
        pl.apply_remote(SC, &[remote("10", "А", &["a"]), remote("11", "Б", &["b"])]);
        let (a, b) = (pl.list()[0].id, pl.list()[1].id);
        assert!(pl.delete(a));
        let report = pl.apply_remote(SC, &[remote("10", "А", &["a"]), remote("11", "Б", &["b"])]);
        assert_eq!((report.created, pl.list().len()), (0, 1), "удалённый здесь не возвращается");
        let report = pl.apply_remote(SC, &[remote("12", "В", &["c"])]);
        assert_eq!((report.created, report.detached), (1, 1));
        assert!(pl.get(b).is_some() && pl.get(b).unwrap().remote.is_none(), "исчезнувший на сервисе остаётся обычным плейлистом");
    }

    #[test]
    fn empty_remote_list_and_missing_tracks_do_not_wipe_anything() {
        let mut pl = Playlists::open(None);
        pl.apply_remote(SC, &[remote("10", "А", &["a", "b"])]);
        let id = pl.list()[0].id;
        assert!(pl.apply_remote(SC, &[]).is_empty(), "пустой ответ не рвёт связи");
        let mut no_tracks = remote("10", "А", &[]);
        no_tracks.tracks = None;
        assert!(pl.apply_remote(SC, &[no_tracks]).is_empty());
        assert_eq!(ids(&pl, id), ["a", "b"]);
        assert!(pl.get(id).unwrap().remote.is_some());
    }

    #[test]
    fn other_services_playlists_are_untouched() {
        let mut pl = Playlists::open(None);
        pl.apply_remote(ProviderKind::YoutubeMusic, &[remote("10", "YT", &["a"])]);
        pl.apply_remote(SC, &[remote("20", "SC", &["b"])]);
        assert_eq!(pl.list().len(), 2, "сверка SoundCloud не отвязывает плейлисты YouTube Music");
        assert!(pl.list().iter().all(|p| p.remote.is_some()));
    }

    #[test]
    fn links_and_ignored_survive_restart() {
        let path = temp_file("playlists", "remote");
        let mut pl = Playlists::open(Some(path.clone()));
        pl.apply_remote(SC, &[remote("10", "А\tс табом", &["a", "b"]), remote("11", "Б", &["c"])]);
        let gone = pl.list()[1].id;
        pl.delete(gone);
        let mut re = Playlists::open(Some(path.clone()));
        let p = &re.list()[0];
        let link = p.remote.as_ref().unwrap();
        assert_eq!((link.remote_id.as_str(), link.title.as_str(), link.synced.len()), ("10", "А\tс табом", 2));
        let report = re.apply_remote(SC, &[remote("10", "А\tс табом", &["a", "b"]), remote("11", "Б", &["c"])]);
        assert!(report.is_empty(), "после перезапуска отвергнутый плейлист остаётся отвергнутым: {report:?}");
        cleanup(&path);
    }

    #[test]
    fn no_file_means_no_playlists() {
        assert!(Playlists::open(Some(temp_file("playlists", "missing"))).list().is_empty());
    }

    #[test]
    fn pin_follows_id_until_unpinned_or_deleted() {
        let path = temp_file("playlists", "pin");
        let mut lists = Playlists::open(Some(path.clone()));
        let first = lists.create("a").unwrap();
        let second = lists.create("a").unwrap();
        lists.toggle_pin(first);
        lists.rename(first, "b");
        let mut lists = Playlists::open(Some(path.clone()));
        assert!(lists.is_pinned(first));
        assert!(!lists.is_pinned(second));
        assert!(!lists.is_favorite(first));
        lists.toggle_pin(first);
        assert!(!lists.is_pinned(first));
        lists.toggle_pin(first);
        lists.delete(first);
        assert!(!Playlists::open(Some(path.clone())).is_pinned(first));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn favorite_survives_reopening() {
        let path = std::env::temp_dir().join(format!("mcrate-fav-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut lists = Playlists::open(Some(path.clone()));
        let id = lists.create("a").unwrap();
        lists.toggle_favorite(id);
        assert!(Playlists::open(Some(path.clone())).is_favorite(id));
        let _ = std::fs::remove_file(&path);
    }
}
