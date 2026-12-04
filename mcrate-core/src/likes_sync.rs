//! Сверка понравившихся с аккаунтом сервиса: что взять оттуда, что отправить туда и как поправить список аккаунта
//! на клики, сделанные во время сверки. Сами лайки на диске ведёт `likes::Likes`; здесь только чистая логика и сеть.
//! Устроено как сверка подписок (`subscriptions`): «согласованные» id помнят, кто из двух сторон снял лайк.

use crate::{MusicProvider, ProviderError, Track};

/// Что сделать, чтобы лайки совпали с аккаунтом.
#[derive(Debug, Default, Clone)]
pub struct LikesSyncPlan {
    /// Поставить лайк в аккаунте (поставили здесь, туда ещё не отправили).
    pub like_remote: Vec<Track>,
    /// Снять лайк в аккаунте (сняли здесь). Трек берём из ответа аккаунта: `set_like` принимает трек целиком.
    pub unlike_remote: Vec<Track>,
    /// Добавить здесь (лайкнули на сайте); порядок как в аккаунте: самый свежий первым.
    pub add_local: Vec<Track>,
    /// Снять здесь (сняли лайк на сайте).
    pub remove_local: Vec<String>,
}

impl LikesSyncPlan {
    /// Нечего ни брать, ни отправлять.
    pub fn is_empty(&self) -> bool {
        self.like_remote.is_empty() && self.unlike_remote.is_empty() && self.add_local.is_empty() && self.remove_local.is_empty()
    }
}

/// Итог отправки плана в аккаунт (id треков).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LikesPushOutcome {
    pub liked: Vec<String>,
    pub unliked: Vec<String>,
    pub failed_like: Vec<String>,
    pub failed_unlike: Vec<String>,
    /// Если вход не принят или потребована капча, остальное не отправлялось: здесь причина.
    pub stopped_by: Option<String>,
}

impl LikesPushOutcome {
    /// Сколько отправок не удалось.
    pub fn failed(&self) -> usize {
        self.failed_like.len() + self.failed_unlike.len()
    }
}

/// Отправляет в аккаунт то, что нужно отправить из плана. Ошибки по отдельным трекам не прерывают остальных;
/// отказ во входе или капча антибота прерывают всё: остальные запросы не уходят, а треки записываются как неудавшиеся.
pub async fn push_plan(provider: &dyn MusicProvider, plan: &LikesSyncPlan) -> LikesPushOutcome {
    let mut out = LikesPushOutcome::default();
    let jobs = plan.like_remote.iter().map(|t| (t, true)).chain(plan.unlike_remote.iter().map(|t| (t, false)));
    for (track, like) in jobs {
        let result = if out.stopped_by.is_some() { Err(ProviderError::NotAuthorized) } else { provider.set_like(track, like).await };
        let id = track.id.clone();
        match (result, like) {
            (Ok(()), true) => out.liked.push(id),
            (Ok(()), false) => out.unliked.push(id),
            (Err(e), like) => {
                if matches!(e, ProviderError::NotAuthorized | ProviderError::BotCheck) && out.stopped_by.is_none() {
                    out.stopped_by = Some(e.to_string());
                }
                if like { out.failed_like.push(id) } else { out.failed_unlike.push(id) }
            }
        }
    }
    out
}

/// Поправляет список лайков аккаунта кликами, сделанными здесь, пока шла сверка: список мог быть получен до них,
/// и без поправки сверка вернула бы снятый лайк или сняла новый. `toggles` идут по порядку нажатий:
/// трек и `true` (поставили) или `false` (сняли).
pub fn apply_toggles(remote: &mut Vec<Track>, toggles: &[(Track, bool)]) {
    for (track, liked) in toggles {
        remote.retain(|t| !(t.provider == track.provider && t.id == track.id));
        if *liked {
            remote.insert(0, track.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::block_on;
    use crate::track_codec::tests::track;
    use crate::{ProviderKind, ProviderResult, StreamSource};
    use async_trait::async_trait;
    use std::sync::Mutex;

    const SC: ProviderKind = ProviderKind::SoundCloud;

    /// Провайдер, который запоминает вызовы `set_like` и на заданные id отвечает ошибкой.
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
        async fn set_like(&self, track: &Track, liked: bool) -> ProviderResult<()> {
            self.calls.lock().unwrap().push((track.id.clone(), liked));
            if self.deny_all {
                return Err(ProviderError::NotAuthorized);
            }
            if self.fail.contains(&track.id.as_str()) { Err(ProviderError::Network("сбой".into())) } else { Ok(()) }
        }
    }

    fn plan(like: &[&str], unlike: &[&str]) -> LikesSyncPlan {
        LikesSyncPlan {
            like_remote: like.iter().map(|id| track(id, SC)).collect(),
            unlike_remote: unlike.iter().map(|id| track(id, SC)).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn push_sends_everything_and_keeps_going_after_single_failures() {
        let p = Recorder { calls: Mutex::new(Vec::new()), fail: vec!["2", "3"], deny_all: false };
        let out = block_on(push_plan(&p, &plan(&["1", "2"], &["3", "4"])));
        assert_eq!(
            (out.liked, out.failed_like, out.unliked, out.failed_unlike),
            (vec!["1".into()], vec!["2".into()], vec!["4".into()], vec!["3".into()])
        );
        assert!(out.stopped_by.is_none());
        assert_eq!(p.calls.lock().unwrap().len(), 4);
    }

    #[test]
    fn push_stops_after_login_is_rejected() {
        let p = Recorder { calls: Mutex::new(Vec::new()), fail: vec![], deny_all: true };
        let out = block_on(push_plan(&p, &plan(&["1", "2"], &["3"])));
        assert!(out.stopped_by.is_some());
        assert_eq!(p.calls.lock().unwrap().len(), 1, "после отказа остальные запросы не отправляются");
        assert_eq!((out.failed_like.len(), out.failed_unlike.len(), out.liked.len()), (2, 1, 0));
    }

    #[test]
    fn toggles_fix_a_list_fetched_before_the_clicks() {
        let mut remote = vec![track("old", SC), track("gone", SC)];
        apply_toggles(&mut remote, &[(track("new", SC), true), (track("gone", SC), false)]);
        let ids: Vec<&str> = remote.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["new", "old"]);
    }

    #[test]
    fn last_toggle_of_the_same_track_wins() {
        let mut remote = Vec::new();
        apply_toggles(
            &mut remote,
            &[(track("a", SC), true), (track("a", SC), false), (track("b", SC), true), (track("b", SC), false), (track("b", SC), true)],
        );
        assert_eq!(remote.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["b"]);
    }
}
