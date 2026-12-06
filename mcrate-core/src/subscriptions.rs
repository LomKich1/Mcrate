//! Подписки на авторов. Подписка это автор (имя и его страницы на сервисах) плюс то, на каких сервисах она действует:
//! на одном, на нескольких или на всех. Хранятся на диске (`subscriptions.txt`) и переживают перезапуск, как лайки.
//!
//! Для сервисов с аккаунтом (SoundCloud) подписки сверяются с подписками аккаунта. Сверка трёхсторонняя: помимо
//! локального и удалённого списков помнится, что было согласовано в прошлый раз. Благодаря этому отличают
//! «подписался здесь, ещё не отправлено» от «отписался на сайте» и ничего не воскрешают и не теряют.
//!
//! Формат файла, по строке на запись, самая свежая подписка первой (поля через табуляцию):
//! - `s`, имя, область (`*` = все сервисы, иначе ключи сервисов через запятую), страницы автора;
//! - `@synced`, ключ сервиса, id авторов, согласованные в прошлую сверку (через 0x1F).
//!
//! Страницы автора: записи через 0x1F, в записи ключ сервиса и id (может быть пуст) через 0x1E.
//! Строки, которые не удалось прочитать, пропускаются: так формат можно расширять.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::track_codec::{escape, save_or_log, unescape};
use crate::{ArtistInfo, ArtistRef, MusicProvider, ProviderError, ProviderKind};

const LIST_SEP: char = '\u{1f}';
const PART_SEP: char = '\u{1e}';

/// На каких сервисах действует подписка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// На всех сервисах, где у автора есть страница (в том числе на тех, что появятся позже).
    All,
    /// Только на перечисленных (один или несколько).
    Only(Vec<ProviderKind>),
}

impl Scope {
    /// Действует ли подписка на этом сервисе.
    pub fn covers(&self, provider: ProviderKind) -> bool {
        match self {
            Self::All => true,
            Self::Only(list) => list.contains(&provider),
        }
    }

    /// Область без повторов; `Only` с пустым списком считается пустой (`None`).
    fn cleaned(self) -> Option<Self> {
        match self {
            Self::All => Some(Self::All),
            Self::Only(list) => {
                let mut unique: Vec<ProviderKind> = Vec::new();
                for p in list {
                    if !unique.contains(&p) {
                        unique.push(p);
                    }
                }
                (!unique.is_empty()).then_some(Self::Only(unique))
            }
        }
    }

    /// Объединение: «все» поглощает всё, списки складываются.
    fn union(&self, other: &Scope) -> Scope {
        match (self, other) {
            (Self::All, _) | (_, Self::All) => Self::All,
            (Self::Only(a), Self::Only(b)) => {
                let mut merged = a.clone();
                merged.extend(b.iter().copied().filter(|p| !a.contains(p)));
                Self::Only(merged)
            }
        }
    }

    /// Область без сервиса; `None`, если не осталось ни одного. Из «всех» получается список всех остальных.
    fn without(&self, provider: ProviderKind) -> Option<Scope> {
        let rest: Vec<ProviderKind> = match self {
            Self::All => ProviderKind::ALL.into_iter().filter(|p| *p != provider).collect(),
            Self::Only(list) => list.iter().copied().filter(|p| *p != provider).collect(),
        };
        (!rest.is_empty()).then_some(Self::Only(rest))
    }

    fn encode(&self) -> String {
        match self {
            Self::All => "*".to_string(),
            Self::Only(list) => list.iter().map(|p| p.key()).collect::<Vec<_>>().join(","),
        }
    }

    fn decode(text: &str) -> Option<Scope> {
        if text == "*" {
            return Some(Self::All);
        }
        Self::Only(text.split(',').filter_map(ProviderKind::from_key).collect()).cleaned()
    }
}

/// Подписка на одного автора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    /// Имя автора для показа (то, под которым подписались).
    pub name: String,
    /// Страницы автора на сервисах. У одного сервиса их бывает несколько (два аккаунта с одним именем).
    pub refs: Vec<ArtistRef>,
    pub scope: Scope,
}

impl Subscription {
    /// Id автора на сервисе, если подписка действует на нём (для сверки с аккаунтом).
    fn synced_ids(&self, provider: ProviderKind) -> impl Iterator<Item = &str> {
        let active = self.scope.covers(provider);
        self.refs.iter().filter(move |r| active && r.provider == provider).filter_map(|r| r.id.as_deref())
    }
}

/// Имя для сравнения: без регистра и лишних пробелов.
pub(crate) fn normalize_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Подписки с сохранением в файл.
#[derive(Debug)]
pub struct Subscriptions {
    items: Vec<Subscription>,
    /// Что было согласовано с сервисом в прошлую сверку: id авторов по сервисам.
    synced: Vec<(ProviderKind, Vec<String>)>,
    /// Куда сохранять; `None` = только в памяти (нет папки приложения, или тест).
    path: Option<PathBuf>,
}

impl Subscriptions {
    /// Открывает подписки из файла `path` (нет файла = пусто). `None` = только в памяти.
    pub fn open(path: Option<PathBuf>) -> Self {
        let text = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let (items, synced) = parse(&text);
        Self { items, synced, path }
    }

    /// Подписки, самая свежая первой.
    pub fn items(&self) -> &[Subscription] {
        &self.items
    }

    /// Номер подписки на этого автора. Сначала по странице на сервисе (сервис и id), потом по имени, но имя не
    /// считается совпавшим, если у подписки уже есть другой аккаунт того же сервиса: это другой автор с тем же именем.
    fn position(&self, artist: &ArtistRef) -> Option<usize> {
        if let Some(id) = artist.id.as_deref()
            && let Some(i) = self.items.iter().position(|s| s.refs.iter().any(|r| r.provider == artist.provider && r.id.as_deref() == Some(id)))
        {
            return Some(i);
        }
        let name = normalize_name(&artist.name);
        if name.is_empty() {
            return None;
        }
        self.items.iter().position(|s| {
            normalize_name(&s.name) == name
                && !s.refs.iter().any(|r| r.provider == artist.provider && r.id.is_some() && artist.id.is_some() && r.id != artist.id)
        })
    }

    /// Подписка на этого автора, если есть (не важно, на каких сервисах она действует).
    pub fn find(&self, artist: &ArtistRef) -> Option<&Subscription> {
        self.position(artist).map(|i| &self.items[i])
    }

    /// Подписан ли пользователь на этого автора на сервисе автора (`artist.provider`).
    pub fn is_subscribed(&self, artist: &ArtistRef) -> bool {
        self.find(artist).is_some_and(|s| s.scope.covers(artist.provider))
    }

    /// Подписаться на автора на сервисах `scope`; если подписка уже есть, дополнить её. Возвращает, изменилось ли что-нибудь.
    /// Пустое имя или пустой список сервисов подпиской не считаются.
    pub fn subscribe(&mut self, artist: &ArtistRef, scope: Scope) -> bool {
        let name = artist.name.trim();
        let Some(scope) = scope.cleaned().filter(|_| !name.is_empty()) else { return false };
        let changed = match self.position(artist) {
            Some(i) => {
                let item = &mut self.items[i];
                let mut changed = false;
                match item.refs.iter().position(|r| r.provider == artist.provider && (r.id == artist.id || r.id.is_none())) {
                    Some(at) if item.refs[at].id.is_none() && artist.id.is_some() => {
                        item.refs[at].id = artist.id.clone(); // узнали id: уточняем страницу
                        changed = true;
                    }
                    Some(_) => {}
                    None => {
                        item.refs.push(ArtistRef::new(name, artist.provider, artist.id.clone()));
                        changed = true;
                    }
                }
                let union = item.scope.union(&scope);
                if union != item.scope {
                    item.scope = union;
                    changed = true;
                }
                changed
            }
            None => {
                self.items.insert(0, Subscription { name: name.to_string(), refs: vec![ArtistRef::new(name, artist.provider, artist.id.clone())], scope });
                true
            }
        };
        if changed {
            self.save();
        }
        changed
    }

    /// Отписаться: `from == None` полностью, `Some(сервис)` только на этом сервисе (на остальных подписка остаётся).
    /// Возвращает, изменилось ли что-нибудь.
    pub fn unsubscribe(&mut self, artist: &ArtistRef, from: Option<ProviderKind>) -> bool {
        let Some(i) = self.position(artist) else { return false };
        let changed = match from {
            None => {
                self.items.remove(i);
                true
            }
            Some(provider) => {
                if !self.items[i].scope.covers(provider) {
                    false
                } else {
                    match self.items[i].scope.without(provider) {
                        Some(rest) => self.items[i].scope = rest,
                        None => {
                            self.items.remove(i);
                        }
                    }
                    true
                }
            }
        };
        if changed {
            self.save();
        }
        changed
    }

    /// Id авторов, на которых подписка действует на сервисе (то, что сверяется с аккаунтом).
    pub fn ids_for(&self, provider: ProviderKind) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for id in self.items.iter().flat_map(|s| s.synced_ids(provider)) {
            if !ids.iter().any(|seen| seen == id) {
                ids.push(id.to_string());
            }
        }
        ids
    }

    /// Что нужно сделать, чтобы подписки здесь и в аккаунте совпали. Ничего не меняет.
    /// `remote` это подписки аккаунта сейчас (`MusicProvider::followings`).
    pub fn sync_plan(&self, provider: ProviderKind, remote: &[ArtistInfo]) -> SyncPlan {
        let local = self.ids_for(provider);
        let synced: HashSet<&str> = self.synced_for(provider).iter().map(String::as_str).collect();
        let remote_ids: HashSet<&str> = remote.iter().map(|a| a.id.as_str()).collect();
        let local_set: HashSet<&str> = local.iter().map(String::as_str).collect();

        let mut plan = SyncPlan::default();
        for id in &local {
            if !remote_ids.contains(id.as_str()) {
                if synced.contains(id.as_str()) {
                    plan.remove_local.push(id.clone()); // раньше было и там и тут, на сайте отписались
                } else {
                    plan.follow_remote.push(id.clone()); // подписались здесь, туда ещё не отправили
                }
            }
        }
        for info in remote {
            if !local_set.contains(info.id.as_str()) && info.provider == provider {
                if synced.contains(info.id.as_str()) {
                    plan.unfollow_remote.push(info.id.clone()); // отписались здесь, туда ещё не отправили
                } else if !plan.add_local.iter().any(|a| a.id == info.id) {
                    plan.add_local.push(info.clone()); // подписались на сайте
                }
            }
        }
        plan
    }

    /// Применяет к локальным подпискам то, что пришло из аккаунта: новые подписки добавляются, снятые на сайте снимаются.
    pub fn apply_pulled(&mut self, provider: ProviderKind, plan: &SyncPlan) {
        let mut changed = false;
        for info in &plan.add_local {
            changed |= self.subscribe(&info.to_ref(), Scope::Only(vec![provider]));
        }
        for id in &plan.remove_local {
            changed |= self.remove_account(provider, id);
        }
        if changed {
            self.save();
        }
    }

    /// Убирает страницу автора с сервиса; если на сервисе страниц больше нет, подписка на нём снимается.
    fn remove_account(&mut self, provider: ProviderKind, id: &str) -> bool {
        let Some(i) = self.items.iter().position(|s| s.refs.iter().any(|r| r.provider == provider && r.id.as_deref() == Some(id))) else {
            return false;
        };
        self.items[i].refs.retain(|r| !(r.provider == provider && r.id.as_deref() == Some(id)));
        let still_there = self.items[i].refs.iter().any(|r| r.provider == provider && r.id.is_some());
        if !still_there {
            match self.items[i].scope.without(provider) {
                Some(rest) => self.items[i].scope = rest,
                None => {
                    self.items.remove(i);
                    return true;
                }
            }
        }
        if self.items[i].refs.is_empty() {
            self.items.remove(i);
        }
        true
    }

    /// Запоминает итог сверки: что теперь согласовано. Вызывается после `apply_pulled` и `push_plan`; считается по
    /// подпискам аккаунта до сверки (`remote`), локальным подпискам теперь и результату отправки.
    pub fn finish_sync(&mut self, provider: ProviderKind, remote: &[ArtistInfo], outcome: &PushOutcome) {
        let mut remote_after: HashSet<String> = remote.iter().map(|a| a.id.clone()).collect();
        remote_after.extend(outcome.followed.iter().cloned());
        for id in &outcome.unfollowed {
            remote_after.remove(id);
        }
        let local_after: HashSet<String> = self.ids_for(provider).into_iter().collect(); // уже с учётом apply_pulled
        let mut agreed: Vec<String> = remote_after.intersection(&local_after).cloned().collect();
        // Не удалось отписаться на сайте: пусть остаётся «согласованным», иначе в следующий раз подписка вернётся сюда.
        agreed.extend(outcome.failed_unfollow.iter().cloned());
        agreed.sort();
        agreed.dedup();
        match self.synced.iter_mut().find(|(p, _)| *p == provider) {
            Some((_, ids)) => *ids = agreed,
            None => self.synced.push((provider, agreed)),
        }
        self.save();
    }

    fn synced_for(&self, provider: ProviderKind) -> &[String] {
        self.synced.iter().find(|(p, _)| *p == provider).map(|(_, ids)| ids.as_slice()).unwrap_or(&[])
    }

    fn save(&self) {
        save_or_log(&self.path, "подписки", &serialize(&self.items, &self.synced));
    }
}

/// Поправляет список подписок аккаунта переключениями, сделанными здесь, пока шла сверка: список мог быть
/// получен до них, и без поправки сверка вернула бы снятую подписку или сняла новую. `toggles` идут по порядку
/// нажатий: автор и `true` (подписались) или `false` (отписались). Авторы без id пропускаются.
pub fn apply_toggles(remote: &mut Vec<ArtistInfo>, toggles: &[(ArtistRef, bool)]) {
    for (artist, follow) in toggles {
        let Some(id) = artist.id.as_deref() else { continue };
        remote.retain(|a| !(a.provider == artist.provider && a.id == id));
        if *follow {
            remote.push(ArtistInfo {
                provider: artist.provider,
                id: id.to_string(),
                name: artist.name.clone(),
                avatar_url: None,
                followers: None,
                track_count: None,
                details: Default::default(),
            });
        }
    }
}

/// Что сделать, чтобы подписки совпали с аккаунтом.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncPlan {
    /// Подписаться в аккаунте (подписались здесь).
    pub follow_remote: Vec<String>,
    /// Отписаться в аккаунте (отписались здесь).
    pub unfollow_remote: Vec<String>,
    /// Добавить здесь (подписались на сайте).
    pub add_local: Vec<ArtistInfo>,
    /// Снять здесь (отписались на сайте).
    pub remove_local: Vec<String>,
}

impl SyncPlan {
    pub fn is_empty(&self) -> bool {
        self.follow_remote.is_empty() && self.unfollow_remote.is_empty() && self.add_local.is_empty() && self.remove_local.is_empty()
    }
}

/// Итог отправки плана в аккаунт.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PushOutcome {
    pub followed: Vec<String>,
    pub unfollowed: Vec<String>,
    pub failed_follow: Vec<String>,
    pub failed_unfollow: Vec<String>,
    /// Если вход не принят, остальное не отправлялось: здесь причина.
    pub stopped_by: Option<String>,
}

/// Отправляет в аккаунт то, что нужно отправить из плана. Ошибки по отдельным авторам не прерывают остальных;
/// отказ во входе или капча антибота прерывают всё (остальные тоже получат отказ).
pub async fn push_plan(provider: &dyn MusicProvider, plan: &SyncPlan) -> PushOutcome {
    let mut out = PushOutcome::default();
    let jobs = plan.follow_remote.iter().map(|id| (id, true)).chain(plan.unfollow_remote.iter().map(|id| (id, false)));
    for (id, follow) in jobs {
        let result = if out.stopped_by.is_some() { Err(ProviderError::NotAuthorized) } else { provider.set_follow(id, follow).await };
        match (result, follow) {
            (Ok(()), true) => out.followed.push(id.clone()),
            (Ok(()), false) => out.unfollowed.push(id.clone()),
            (Err(e), follow) => {
                if matches!(e, ProviderError::NotAuthorized | ProviderError::BotCheck) && out.stopped_by.is_none() {
                    out.stopped_by = Some(e.to_string());
                }
                if follow { out.failed_follow.push(id.clone()) } else { out.failed_unfollow.push(id.clone()) }
            }
        }
    }
    out
}

fn serialize(items: &[Subscription], synced: &[(ProviderKind, Vec<String>)]) -> String {
    let mut text = String::new();
    for s in items {
        let refs: Vec<String> = s.refs.iter().map(|r| format!("{}{PART_SEP}{}", r.provider.key(), escape(r.id.as_deref().unwrap_or("")))).collect();
        text.push_str(&format!("s\t{}\t{}\t{}\n", escape(&s.name), s.scope.encode(), refs.join(&LIST_SEP.to_string())));
    }
    for (provider, ids) in synced.iter().filter(|(_, ids)| !ids.is_empty()) {
        let ids: Vec<String> = ids.iter().map(|id| escape(id)).collect();
        text.push_str(&format!("@synced\t{}\t{}\n", provider.key(), ids.join(&LIST_SEP.to_string())));
    }
    text
}

fn parse(text: &str) -> (Vec<Subscription>, Vec<(ProviderKind, Vec<String>)>) {
    let mut items = Vec::new();
    let mut synced = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["s", name, scope, refs] => {
                let name = unescape(name);
                let Some(scope) = Scope::decode(scope) else { continue };
                let refs: Vec<ArtistRef> = refs
                    .split(LIST_SEP)
                    .filter_map(|r| {
                        let (provider, id) = r.split_once(PART_SEP)?;
                        let id = unescape(id);
                        Some(ArtistRef::new(name.clone(), ProviderKind::from_key(provider)?, Some(id).filter(|id| !id.is_empty())))
                    })
                    .collect();
                if !name.trim().is_empty() {
                    items.push(Subscription { name, refs, scope });
                }
            }
            ["@synced", provider, ids] => {
                if let Some(provider) = ProviderKind::from_key(provider) {
                    let ids = ids.split(LIST_SEP).filter(|i| !i.is_empty()).map(unescape).collect();
                    synced.push((provider, ids));
                }
            }
            _ => {} // неизвестная или повреждённая строка
        }
    }
    (items, synced)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::block_on;
    use crate::track_codec::tests::{cleanup, temp_file};
    use crate::{ProviderResult, StreamSource, Track};
    use async_trait::async_trait;
    use std::sync::Mutex;

    use ProviderKind::{SoundCloud as SC, Vk};

    fn artist(name: &str, provider: ProviderKind, id: Option<&str>) -> ArtistRef {
        ArtistRef::new(name, provider, id.map(str::to_owned))
    }

    #[test]
    fn an_unsubscribe_during_sync_is_not_undone_by_a_stale_list() {
        let subs = Subscriptions::open(None);
        let mut remote = vec![info("1", "A")];
        apply_toggles(&mut remote, &[(artist("A", SC, Some("1")), false)]);
        assert!(subs.sync_plan(SC, &remote).is_empty());
    }

    #[test]
    fn a_subscribe_during_sync_is_not_sent_twice() {
        let mut subs = Subscriptions::open(None);
        let a = artist("A", SC, Some("1"));
        subs.subscribe(&a, Scope::Only(vec![SC]));
        let mut remote = Vec::new();
        apply_toggles(&mut remote, &[(a, true)]);
        assert!(subs.sync_plan(SC, &remote).is_empty());
    }

    #[test]
    fn the_last_toggle_wins() {
        let a = artist("A", SC, Some("1"));
        let mut remote = vec![info("1", "A")];
        apply_toggles(&mut remote, &[(a.clone(), false), (a.clone(), true)]);
        assert_eq!(remote.len(), 1);
        apply_toggles(&mut remote, &[(a.clone(), true), (a, false)]);
        assert!(remote.is_empty());
    }

    fn info(id: &str, name: &str) -> ArtistInfo {
        ArtistInfo { provider: SC, id: id.into(), name: name.into(), avatar_url: None, followers: None, track_count: None, details: Default::default() }
    }

    fn names(s: &Subscriptions) -> Vec<&str> {
        s.items().iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn subscribe_then_unsubscribe() {
        let mut s = Subscriptions::open(None);
        let kino = artist("Кино", SC, Some("1"));
        assert!(!s.is_subscribed(&kino));
        assert!(s.subscribe(&kino, Scope::Only(vec![SC])));
        assert!(s.is_subscribed(&kino));
        assert!(!s.subscribe(&kino, Scope::Only(vec![SC])), "повторная подписка ничего не меняет");
        assert!(s.unsubscribe(&kino, None));
        assert!(!s.is_subscribed(&kino) && s.items().is_empty());
        assert!(!s.unsubscribe(&kino, None));
    }

    #[test]
    fn newest_subscription_is_first() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("А", SC, Some("1")), Scope::All);
        s.subscribe(&artist("Б", SC, Some("2")), Scope::All);
        assert_eq!(names(&s), ["Б", "А"]);
    }

    #[test]
    fn empty_name_or_empty_service_list_is_not_a_subscription() {
        let mut s = Subscriptions::open(None);
        assert!(!s.subscribe(&artist("  ", SC, Some("1")), Scope::All));
        assert!(!s.subscribe(&artist("А", SC, Some("1")), Scope::Only(vec![])));
        assert!(s.items().is_empty());
    }

    #[test]
    fn scope_decides_where_the_subscription_applies() {
        let mut s = Subscriptions::open(None);
        let on_sc = artist("Кино", SC, Some("1"));
        s.subscribe(&on_sc, Scope::Only(vec![Vk]));
        assert!(!s.is_subscribed(&on_sc), "подписка только на VK, на SoundCloud не действует");
        assert!(s.is_subscribed(&artist("Кино", Vk, None)));
        s.subscribe(&on_sc, Scope::All);
        assert!(s.is_subscribed(&on_sc) && s.is_subscribed(&artist("кино", ProviderKind::Spotify, None)), "«все» действует везде");
    }

    #[test]
    fn same_author_on_two_services_is_one_subscription() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("Кино", SC, Some("42")), Scope::Only(vec![SC]));
        s.subscribe(&artist("  кино ", Vk, Some("vk-7")), Scope::Only(vec![Vk]));
        assert_eq!(s.items().len(), 1, "имя без учёта регистра и пробелов совпало");
        let sub = &s.items()[0];
        assert_eq!(sub.refs.len(), 2);
        assert_eq!(sub.scope, Scope::Only(vec![SC, Vk]));
        assert_eq!(s.ids_for(SC), ["42"]);
        assert_eq!(s.ids_for(Vk), ["vk-7"]);
    }

    #[test]
    fn same_name_but_another_account_on_the_same_service_is_another_author() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("Max", SC, Some("1")), Scope::All);
        s.subscribe(&artist("Max", SC, Some("2")), Scope::All);
        assert_eq!(s.items().len(), 2);
        assert!(s.unsubscribe(&artist("Max", SC, Some("2")), None));
        assert!(s.is_subscribed(&artist("Max", SC, Some("1"))) && !s.is_subscribed(&artist("Max", SC, Some("2"))));
    }

    #[test]
    fn name_only_artist_gets_its_id_when_it_becomes_known() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("Кино", SC, None), Scope::Only(vec![SC]));
        assert!(s.ids_for(SC).is_empty(), "без id сверять с аккаунтом нечего");
        assert!(s.subscribe(&artist("Кино", SC, Some("42")), Scope::Only(vec![SC])), "id узнали: это изменение");
        assert_eq!(s.ids_for(SC), ["42"]);
        assert_eq!(s.items().len(), 1);
    }

    #[test]
    fn unsubscribe_from_one_service_keeps_the_others() {
        let mut s = Subscriptions::open(None);
        let kino = artist("Кино", SC, Some("1"));
        s.subscribe(&kino, Scope::Only(vec![SC, Vk]));
        assert!(s.unsubscribe(&kino, Some(SC)));
        assert!(!s.is_subscribed(&kino) && s.is_subscribed(&artist("Кино", Vk, None)));
        assert!(!s.unsubscribe(&kino, Some(SC)), "на SoundCloud уже нет");
        assert!(s.unsubscribe(&kino, Some(Vk)));
        assert!(s.items().is_empty(), "не осталось ни одного сервиса: подписки нет");
    }

    #[test]
    fn unsubscribe_from_one_service_when_subscribed_to_all() {
        let mut s = Subscriptions::open(None);
        let kino = artist("Кино", SC, Some("1"));
        s.subscribe(&kino, Scope::All);
        s.unsubscribe(&kino, Some(SC));
        assert!(!s.is_subscribed(&kino));
        assert!(s.is_subscribed(&artist("Кино", Vk, None)) && s.is_subscribed(&artist("Кино", ProviderKind::Local, None)));
    }

    #[test]
    fn survives_restart_with_special_characters() {
        let path = temp_file("subs", "restart");
        let mut s = Subscriptions::open(Some(path.clone()));
        s.subscribe(&artist("Имя\twith\u{1f}sep\u{1e}и\\косая", SC, Some("1")), Scope::Only(vec![SC, Vk]));
        s.subscribe(&artist("Кино", Vk, None), Scope::All);
        s.finish_sync(SC, &[info("1", "x")], &PushOutcome::default());
        let back = Subscriptions::open(Some(path.clone()));
        assert_eq!(back.items(), s.items());
        assert_eq!(back.synced_for(SC), s.synced_for(SC));
        assert_eq!(back.items()[1].scope, Scope::Only(vec![SC, Vk]));
        assert_eq!(back.items()[0].scope, Scope::All);
        cleanup(&path);
    }

    #[test]
    fn broken_and_unknown_lines_are_skipped() {
        let text = "s\tА\t*\tsoundcloud\u{1e}1\nмусор\ns\t\t*\t\ns\tБ\tнет-такого\t\n@synced\tнет-такого\t1\nbudущее\tполе\ns\tВ\tvk\t";
        let (items, synced) = parse(text);
        assert_eq!(items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["А", "В"]);
        assert!(synced.is_empty());
        assert_eq!(items[1].refs, Vec::<ArtistRef>::new(), "у «В» нет страниц, но подписка читается");
    }

    // ---- сверка с аккаунтом ----

    #[test]
    fn first_sync_merges_both_sides() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("Только здесь", SC, Some("1")), Scope::Only(vec![SC]));
        s.subscribe(&artist("Общий", SC, Some("2")), Scope::Only(vec![SC]));
        let remote = [info("2", "Общий"), info("3", "Только на сайте")];
        let plan = s.sync_plan(SC, &remote);
        assert_eq!(plan.follow_remote, ["1"]);
        assert_eq!(plan.add_local.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["3"]);
        assert!(plan.unfollow_remote.is_empty() && plan.remove_local.is_empty(), "без истории ничего не удаляем");
    }

    #[test]
    fn deletions_propagate_only_after_an_agreed_state() {
        let mut s = Subscriptions::open(None);
        for (name, id) in [("А", "1"), ("Б", "2"), ("В", "3")] {
            s.subscribe(&artist(name, SC, Some(id)), Scope::Only(vec![SC]));
        }
        let remote = vec![info("1", "А"), info("2", "Б"), info("3", "В")];
        let outcome = PushOutcome::default();
        s.finish_sync(SC, &remote, &outcome);
        assert_eq!(s.synced_for(SC), ["1", "2", "3"]);

        // Здесь отписались от «А», на сайте отписались от «Б».
        s.unsubscribe(&artist("А", SC, Some("1")), None);
        let remote_now = vec![info("1", "А"), info("3", "В")];
        let plan = s.sync_plan(SC, &remote_now);
        assert_eq!(plan.unfollow_remote, ["1"]);
        assert_eq!(plan.remove_local, ["2"]);
        assert!(plan.follow_remote.is_empty() && plan.add_local.is_empty());

        s.apply_pulled(SC, &plan);
        assert_eq!(names(&s), ["В"]);
        let pushed = PushOutcome { unfollowed: vec!["1".into()], ..Default::default() };
        s.finish_sync(SC, &remote_now, &pushed);
        assert_eq!(s.synced_for(SC), ["3"]);
        assert!(s.sync_plan(SC, &[info("3", "В")]).is_empty(), "после сверки расхождений нет");
    }

    #[test]
    fn failed_unfollow_is_retried_not_undone() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("А", SC, Some("1")), Scope::Only(vec![SC]));
        s.finish_sync(SC, &[info("1", "А")], &PushOutcome::default());
        s.unsubscribe(&artist("А", SC, Some("1")), None);
        let remote = [info("1", "А")];
        let plan = s.sync_plan(SC, &remote);
        assert_eq!(plan.unfollow_remote, ["1"]);
        let failed = PushOutcome { failed_unfollow: vec!["1".into()], ..Default::default() };
        s.finish_sync(SC, &remote, &failed);
        let again = s.sync_plan(SC, &remote);
        assert_eq!(again.unfollow_remote, ["1"], "в следующий раз отправим снова");
        assert!(again.add_local.is_empty(), "а не вернём подписку обратно");
    }

    #[test]
    fn failed_follow_is_retried() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("А", SC, Some("1")), Scope::Only(vec![SC]));
        assert_eq!(s.sync_plan(SC, &[]).follow_remote, ["1"]);
        let failed = PushOutcome { failed_follow: vec!["1".into()], ..Default::default() };
        s.finish_sync(SC, &[], &failed);
        assert_eq!(s.sync_plan(SC, &[]).follow_remote, ["1"]);
    }

    #[test]
    fn remote_unfollow_removes_only_that_service() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("Кино", SC, Some("42")), Scope::Only(vec![SC]));
        s.subscribe(&artist("Кино", Vk, Some("v1")), Scope::Only(vec![Vk]));
        s.finish_sync(SC, &[info("42", "Кино")], &PushOutcome::default());
        let plan = s.sync_plan(SC, &[]); // на сайте отписались
        assert_eq!(plan.remove_local, ["42"]);
        s.apply_pulled(SC, &plan);
        assert_eq!(s.items().len(), 1);
        assert_eq!(s.items()[0].scope, Scope::Only(vec![Vk]), "на VK подписка осталась");
        assert!(!s.is_subscribed(&artist("Кино", SC, Some("42"))));
    }

    #[test]
    fn pulled_subscription_joins_an_existing_author_by_name() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("Кино", Vk, Some("v1")), Scope::Only(vec![Vk]));
        let plan = s.sync_plan(SC, &[info("42", "кино")]);
        s.apply_pulled(SC, &plan);
        assert_eq!(s.items().len(), 1);
        assert_eq!(s.items()[0].scope, Scope::Only(vec![Vk, SC]));
        assert_eq!(s.ids_for(SC), ["42"]);
    }

    #[test]
    fn other_services_ids_are_not_synced_with_this_one() {
        let mut s = Subscriptions::open(None);
        s.subscribe(&artist("Кино", Vk, Some("same-id")), Scope::Only(vec![Vk]));
        let plan = s.sync_plan(SC, &[info("same-id", "Кино")]);
        assert!(plan.follow_remote.is_empty() && plan.remove_local.is_empty());
        assert_eq!(plan.add_local.len(), 1, "на SoundCloud такой автор новый для подписок на SoundCloud");
    }

    /// Провайдер, который запоминает вызовы `set_follow` и на заданные id отвечает ошибкой.
    struct Recorder {
        calls: Mutex<Vec<(String, bool)>>,
        fail: Vec<&'static str>,
        deny_all: bool,
    }

    #[async_trait]
    impl MusicProvider for Recorder {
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
            Err(ProviderError::Unsupported)
        }
        async fn set_follow(&self, id: &str, follow: bool) -> ProviderResult<()> {
            self.calls.lock().unwrap().push((id.to_string(), follow));
            if self.deny_all {
                return Err(ProviderError::NotAuthorized);
            }
            if self.fail.contains(&id) { Err(ProviderError::Network("сбой".into())) } else { Ok(()) }
        }
    }

    #[test]
    fn push_sends_everything_and_keeps_going_after_single_failures() {
        let plan = SyncPlan { follow_remote: vec!["1".into(), "2".into()], unfollow_remote: vec!["3".into(), "4".into()], ..Default::default() };
        let p = Recorder { calls: Mutex::new(Vec::new()), fail: vec!["2", "3"], deny_all: false };
        let out = block_on(push_plan(&p, &plan));
        assert_eq!((out.followed, out.failed_follow, out.unfollowed, out.failed_unfollow), (vec!["1".into()], vec!["2".into()], vec!["4".into()], vec!["3".into()]));
        assert!(out.stopped_by.is_none());
        assert_eq!(p.calls.lock().unwrap().len(), 4);
    }

    #[test]
    fn push_stops_after_login_is_rejected() {
        let plan = SyncPlan { follow_remote: vec!["1".into(), "2".into()], unfollow_remote: vec!["3".into()], ..Default::default() };
        let p = Recorder { calls: Mutex::new(Vec::new()), fail: vec![], deny_all: true };
        let out = block_on(push_plan(&p, &plan));
        assert!(out.stopped_by.is_some());
        assert_eq!(p.calls.lock().unwrap().len(), 1, "после отказа остальные запросы не отправляются");
        assert_eq!((out.failed_follow.len(), out.failed_unfollow.len(), out.followed.len()), (2, 1, 0));
    }
}
