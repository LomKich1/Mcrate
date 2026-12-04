//! Появление строки в списке «Понравившихся»: когда лайк ставят снаружи (мини-плеер, «Сейчас играет», меню трека),
//! строка не должна возникать рывком. Она разворачивается по высоте и проявляется; соседняя строка плавно
//! меняет углы (в Material 3 плашки списка сегментированы).
//!
//! Новые лайки находим по изменению набора лайков между кадрами, а не по тому, кто лайкнул: так анимация
//! работает для любого источника (в том числе для лайка, пришедшего со сверки с SoundCloud, пока список открыт).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use egui::{Context, Id};
use mcrate_core::ProviderKind;

use crate::controller::LikeKey;
use crate::ui::anim::{EMPHASIZED_DECELERATE, cubic_bezier};

/// Длительность появления строки, секунды.
const REVEAL_DURATION: f64 = 0.42;
/// Если новых лайков за кадр больше, это пачка (сверка с аккаунтом), а не клик: анимировать сотни строк незачем.
const MAX_REVEALED_AT_ONCE: usize = 3;
/// Если кадры не шли дольше этого (окно было скрыто или экран не открывали), набор лайков устарел:
/// всё, что в нём добавилось с тех пор, не новое для глаза.
const MAX_FRAME_GAP: f64 = 0.5;
/// Идентификатор общего состояния в памяти egui.
const STATE_ID: &str = "like_reveal_state";

/// Строка, которая сейчас появляется.
#[derive(Clone)]
struct Reveal {
    key: LikeKey,
    started_at: f64,
    /// Где строка стоит в списке и сколько в нём строк (запоминает сама строка при отрисовке):
    /// по этому соседи понимают, чьи углы им менять.
    placement: Option<(usize, usize)>,
}

/// Чистая логика без egui: что появляется и насколько продвинулось. Отдельно от `State`, чтобы её можно было тестировать.
#[derive(Default)]
struct Tracker {
    known: Option<Arc<HashSet<LikeKey>>>,
    last_frame: f64,
    reveals: Vec<Reveal>,
}

impl Tracker {
    /// Один раз за кадр: сравнивает набор лайков с прошлым кадром и заводит появления для новых.
    fn update(&mut self, liked: &Arc<HashSet<LikeKey>>, now: f64, animate: bool) {
        self.reveals.retain(|r| now - r.started_at < REVEAL_DURATION);
        let unchanged = self.known.as_ref().is_some_and(|known| Arc::ptr_eq(known, liked));
        let fresh = self.known.is_some() && now - self.last_frame <= MAX_FRAME_GAP;
        if let (false, true, true, Some(known)) = (unchanged, fresh, animate, self.known.as_ref()) {
            let added: Vec<&LikeKey> = liked.iter().filter(|key| !known.contains(*key)).collect();
            if !added.is_empty() && added.len() <= MAX_REVEALED_AT_ONCE {
                let new: Vec<Reveal> = added.into_iter().map(|key| Reveal { key: key.clone(), started_at: now, placement: None }).collect();
                self.reveals.extend(new);
            }
        }
        if !unchanged {
            self.known = Some(Arc::clone(liked));
        }
        self.last_frame = now;
    }

    /// Прогресс появления строки (0..1, с замедлением к концу) и запоминание её места в списке.
    fn row(&mut self, provider: ProviderKind, id: &str, place: (usize, usize), now: f64) -> Option<f32> {
        let reveal = self.reveals.iter_mut().find(|r| r.key.0 == provider && r.key.1 == id)?;
        reveal.placement = Some(place);
        Some(eased(reveal.started_at, now))
    }

    /// Соседу появляющейся строки: какие его углы меняются и насколько они «внешние» (1 = как у края списка).
    /// Угол соседа был внешним (он был крайним), а становится внутренним, поэтому доля идёт от 1 к 0.
    fn neighbor(&self, index: usize, now: f64) -> Option<(bool, bool, f32)> {
        self.reveals.iter().find_map(|r| {
            let (at, count) = r.placement?;
            let (top, bottom) = (at == 0 && index == 1, count >= 2 && at + 1 == count && index + 2 == count);
            (top || bottom).then(|| (top, bottom, 1.0 - eased(r.started_at, now)))
        })
    }
}

fn eased(started_at: f64, now: f64) -> f32 {
    let linear = ((now - started_at) / REVEAL_DURATION).clamp(0.0, 1.0) as f32;
    cubic_bezier(EMPHASIZED_DECELERATE, linear).clamp(0.0, 1.0)
}

#[derive(Default)]
struct State {
    tracker: Tracker,
    /// Сейчас рисуется список «Понравившихся»: только в нём строка разворачивается.
    /// В поиске или на главной тот же трек уже стоит на месте, и сжимать его до нуля было бы ошибкой.
    liked_page: bool,
}

fn shared_state(ctx: &Context) -> Arc<Mutex<State>> {
    ctx.data_mut(|data| {
        let id = Id::unique(STATE_ID);
        data.get_temp::<Arc<Mutex<State>>>(id).unwrap_or_else(|| {
            let state = Arc::new(Mutex::new(State::default()));
            data.insert_temp(id, Arc::clone(&state));
            state
        })
    })
}

fn lock(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|error| error.into_inner())
}

/// Зовётся один раз за кадр до отрисовки страниц. `reduce_motion` отключает анимацию, как и у остальных эффектов.
pub(crate) fn begin_frame(ctx: &Context, liked: &Arc<HashSet<LikeKey>>, reduce_motion: bool) {
    let now = ctx.input(|input| input.time);
    let shared = shared_state(ctx);
    let mut state = lock(&shared);
    state.tracker.update(liked, now, !reduce_motion);
    if !state.tracker.reveals.is_empty() {
        ctx.request_repaint(); // без запроса анимация шла бы только пока двигается мышь
    }
}

/// Помечает, что дальше рисуются строки «Понравившихся» (`true`) или уже нет (`false`).
/// Безопасно звать из замыканий стекла: они вызываются дважды за кадр, а флаг ставится и снимается в одном вызове.
pub(crate) fn set_liked_page(ctx: &Context, active: bool) {
    lock(&shared_state(ctx)).liked_page = active;
}

/// Прогресс появления строки трека (0..1); `None`, если она не появляется (почти всегда: быстрый выход).
pub(crate) fn row_progress(ctx: &Context, track: &mcrate_core::Track, place: (usize, usize), now: f64) -> Option<f32> {
    let shared = shared_state(ctx);
    let mut state = lock(&shared);
    if !state.liked_page || state.tracker.reveals.is_empty() {
        return None;
    }
    state.tracker.row(track.provider, &track.id, place, now)
}

/// Изменение углов у соседней строки (см. `Tracker::neighbor`): `(верхние, нижние, доля внешнего радиуса)`.
pub(crate) fn neighbor_corner_progress(ctx: &Context, index: usize, now: f64) -> Option<(bool, bool, f32)> {
    let shared = shared_state(ctx);
    let state = lock(&shared);
    if !state.liked_page {
        return None;
    }
    state.tracker.neighbor(index, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SC: ProviderKind = ProviderKind::SoundCloud;

    fn set(ids: &[&str]) -> Arc<HashSet<LikeKey>> {
        Arc::new(ids.iter().map(|id| (SC, (*id).to_string())).collect())
    }

    #[test]
    fn first_frame_and_stale_frames_do_not_animate() {
        let mut t = Tracker::default();
        t.update(&set(&["1", "2"]), 0.0, true);
        assert!(t.reveals.is_empty(), "лайки, загруженные при запуске, не новые");
        t.update(&set(&["1", "2", "3"]), 5.0, true);
        assert!(t.reveals.is_empty(), "после долгого перерыва набор устарел");
    }

    #[test]
    fn new_like_starts_a_reveal_and_it_expires() {
        let mut t = Tracker::default();
        t.update(&set(&["1"]), 0.0, true);
        t.update(&set(&["1", "2"]), 0.1, true);
        assert_eq!(t.reveals.len(), 1);
        assert!(t.row(SC, "2", (0, 2), 0.1).unwrap() < 0.01);
        assert!(t.row(SC, "1", (1, 2), 0.1).is_none());
        let same = set(&["1", "2"]);
        t.update(&same, 0.2, true);
        t.update(&same, 0.1 + REVEAL_DURATION + 0.01, true);
        assert!(t.reveals.is_empty());
    }

    #[test]
    fn batches_unlikes_and_reduced_motion_are_ignored() {
        let mut t = Tracker::default();
        t.update(&set(&["1"]), 0.0, true);
        t.update(&set(&["1", "2", "3", "4", "5"]), 0.1, true);
        assert!(t.reveals.is_empty(), "пачка со сверки не анимируется");
        t.update(&set(&["1"]), 0.2, true);
        assert!(t.reveals.is_empty(), "снятие лайка тут не при чём (его рисует Танос)");
        t.update(&set(&["1", "9"]), 0.3, false);
        assert!(t.reveals.is_empty(), "при «уменьшить движение» анимации нет");
    }

    #[test]
    fn only_the_neighbor_across_the_list_edge_changes_corners() {
        let mut t = Tracker::default();
        t.update(&set(&["1"]), 0.0, true);
        t.update(&set(&["1", "2"]), 0.1, true);
        assert!(t.neighbor(1, 0.1).is_none(), "место строки ещё не известно");
        t.row(SC, "2", (0, 2), 0.1);
        let (top, bottom, share) = t.neighbor(1, 0.1).unwrap();
        assert!(top && !bottom && share > 0.99, "в начале соседу ещё нужны внешние углы");
        assert!(t.neighbor(0, 0.1).is_none());
        let (_, _, end) = t.neighbor(1, 0.1 + REVEAL_DURATION).unwrap();
        assert!(end < 0.01, "в конце углы внутренние");
    }
}
