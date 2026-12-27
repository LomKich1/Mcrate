//! Анимация смены раздела на экране артиста («Все», «Популярные», «Альбомы»).
//!
//! Два слоя едут одновременно по горизонтали, как страницы одной ленты: уходящий раздел целиком уезжает за край
//! области содержимого, новый въезжает с противоположной стороны и встаёт на место. Направление задаёт порядок вкладок:
//! вкладка правее — старое уезжает влево, новое приходит справа; левее — наоборот.
//! Шапка, мини-шапка и полоса вкладок стоят на месте: движется только то, что под ними.
//!
//! Здесь только время, направление и позиции слоёв (без egui-виджетов), рисует их `ui/artist.rs`.
//! Время идёт по часам основного контекста (`McrateApp::frame_time`) с ограничением шага за кадр: страница Liquid Glass
//! рисуется дважды за кадр, и повторный вызов с тем же временем ничего не двигает (как у `home/search_swap.rs`).
//! Вкладки здесь это индексы `0..` в порядке полосы вкладок.

use crate::ui::anim::{STANDARD, cubic_bezier};

/// Длительность смены, секунд.
const DURATION: f64 = 0.34;
/// Максимальный шаг времени за кадр (долгий кадр не должен съесть кусок анимации).
const MAX_DT: f64 = 0.04;
/// Если экран не рисовался дольше этого, незаконченная смена считается брошенной и пропускается, секунды.
/// Пока смена идёт, перерисовка запрашивается каждый кадр, так что такой перерыв значит: экран был закрыт.
const STALE_AFTER: f64 = 0.5;
/// Уходящий слой растворяется за эту долю времени: пока он уезжает, края не должны резко обрезать читаемый текст.
const OUT_FADE_END: f32 = 0.6;
/// Приходящий слой проявляется за эту долю времени (в начале он ещё за краем и почти не виден).
const IN_FADE_SPAN: f32 = 0.5;

/// Куда едет смена по порядку вкладок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    /// Новая вкладка правее: старое уезжает влево, новое приходит справа.
    Forward,
    /// Новая вкладка левее: старое уезжает вправо, новое приходит слева.
    Backward,
}

impl Direction {
    /// Направление перехода между вкладками по их индексам.
    pub(super) fn between(from: usize, to: usize) -> Self {
        if to >= from { Self::Forward } else { Self::Backward }
    }

    /// `1.0` вперёд (по оси x старое уходит в минус), `-1.0` назад.
    fn sign(self) -> f32 {
        match self {
            Self::Forward => 1.0,
            Self::Backward => -1.0,
        }
    }
}

/// Положение одного слоя: доля пути по горизонтали и прозрачность.
/// `slide` со знаком: отрицательный сдвиг влево, положительный вправо; доля считается от пути до края (см. `Reach`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub slide: f32,
    pub alpha: f32,
}

impl Pose {
    /// Слой на своём месте.
    pub(super) const REST: Self = Self { slide: 0.0, alpha: 1.0 };
}

/// Один слой кадра: какой раздел и в какой позе.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layer {
    pub index: usize,
    pub pose: Pose,
}

/// Что рисовать в этом кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Frame {
    /// Один раздел на месте.
    Still(usize),
    /// Идёт смена: уходящий и приходящий слои.
    Swapping { out: Layer, inc: Layer },
}

/// Сколько места по горизонтали у слоя: его ширина и запас от краёв содержимого до краёв панели (внутренний отступ).
/// Путь считается до самого края панели, а не до края колонки: слой должен уехать целиком, а не остановиться на отступе.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Reach {
    pub width: f32,
    pub room_left: f32,
    pub room_right: f32,
}

impl Reach {
    /// По колонке содержимого `[left, left + width]` и области, где она видна (`clip_left..clip_right`).
    pub(super) fn new(left: f32, width: f32, clip_left: f32, clip_right: f32) -> Self {
        Self { width, room_left: (left - clip_left).max(0.0), room_right: (clip_right - (left + width)).max(0.0) }
    }

    /// Сдвиг слоя в пикселях по его доле пути. Налево слой едет до левого края панели, направо до правого.
    /// Из-за этого между слоями при любой доле остаётся неотрицательный зазор, и они не наезжают друг на друга.
    pub(super) fn shift(self, slide: f32) -> f32 {
        if slide < 0.0 { slide * (self.width + self.room_left) } else { slide * (self.width + self.room_right) }
    }
}

#[derive(Clone, Copy, Debug)]
struct Swap {
    from: usize,
    to: usize,
    elapsed: f64,
    last: f64,
}

/// Состояние анимации. Лежит в `McrateApp` (не в `ctx.data`: оно копировалось бы в контекст стекла и шагало дважды).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ArtistSwap {
    /// Для какого автора состояние: другой автор открывается сразу на своей вкладке, без смены.
    scope: Option<u64>,
    shown: usize,
    swap: Option<Swap>,
}

impl ArtistSwap {
    /// Двигает анимацию. `scope` — признак открытого автора, `want` — индекс нужной вкладки, `now` — время кадра,
    /// `animate` = `false` при «Уменьшить анимацию». Безопасно вызывать несколько раз за кадр.
    pub(super) fn step(&mut self, scope: u64, want: usize, now: f64, animate: bool) -> Frame {
        if self.scope != Some(scope) {
            *self = Self { scope: Some(scope), shown: want, swap: None };
        }
        if !animate {
            self.shown = want;
            self.swap = None;
            return Frame::Still(want);
        }
        if self.swap.is_some_and(|s| now - s.last > STALE_AFTER) {
            self.swap = None;
        }
        if want != self.shown {
            // Новый клик посреди смены начинает новую смену от уже принятой вкладки: уходящий слой прежней смены отбрасывается.
            self.swap = Some(Swap { from: self.shown, to: want, elapsed: 0.0, last: now });
            self.shown = want;
        } else if let Some(s) = &mut self.swap {
            s.elapsed += (now - s.last).clamp(0.0, MAX_DT);
            s.last = now;
            if s.elapsed >= DURATION {
                self.swap = None;
            }
        }
        match self.swap {
            None => Frame::Still(self.shown),
            Some(s) => {
                let dir = Direction::between(s.from, s.to);
                let (out, inc) = poses(dir, (s.elapsed / DURATION).clamp(0.0, 1.0) as f32);
                Frame::Swapping { out: Layer { index: s.from, pose: out }, inc: Layer { index: s.to, pose: inc } }
            }
        }
    }
}

/// Позы уходящего и приходящего слоёв; `raw` = доля времени 0..1. Оба слоя едут по одной кривой, поэтому лента
/// движется как единое целое: у уходящего путь `0 → край` в сторону движения, у приходящего `край → 0` с противоположной.
pub(super) fn poses(dir: Direction, raw: f32) -> (Pose, Pose) {
    let moved = cubic_bezier(STANDARD, raw);
    let sign = dir.sign();
    let out = Pose { slide: -sign * moved, alpha: 1.0 - cubic_bezier(STANDARD, raw / OUT_FADE_END) };
    let inc = Pose { slide: sign * (1.0 - moved), alpha: cubic_bezier(STANDARD, raw / IN_FADE_SPAN) };
    (out, inc)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCOPE: u64 = 7;

    fn finish(s: &mut ArtistSwap, want: usize, mut t: f64) -> f64 {
        for _ in 0..40 {
            t += 0.02;
            s.step(SCOPE, want, t, true);
        }
        t
    }

    #[test]
    fn direction_follows_tab_order() {
        assert_eq!(Direction::between(0, 1), Direction::Forward);
        assert_eq!(Direction::between(0, 2), Direction::Forward);
        assert_eq!(Direction::between(2, 1), Direction::Backward);
        assert_eq!(Direction::between(1, 0), Direction::Backward);
    }

    #[test]
    fn poses_begin_and_end_at_rest() {
        for dir in [Direction::Forward, Direction::Backward] {
            let (out, inc) = poses(dir, 0.0);
            assert_eq!(out, Pose::REST);
            assert_eq!(inc.alpha, 0.0);
            assert!((inc.slide.abs() - 1.0).abs() < 1e-3, "приходящий слой начинает у края");
            let (out, inc) = poses(dir, 1.0);
            assert!((out.slide.abs() - 1.0).abs() < 1e-3 && out.alpha.abs() < 1e-3, "уходящий ушёл и растворился");
            assert_eq!(inc, Pose::REST);
        }
    }

    #[test]
    fn layers_move_in_opposite_sides_by_direction() {
        let (out, inc) = poses(Direction::Forward, 0.5);
        assert!(out.slide < 0.0 && inc.slide > 0.0, "вперёд: старое влево, новое справа");
        let (out, inc) = poses(Direction::Backward, 0.5);
        assert!(out.slide > 0.0 && inc.slide < 0.0, "назад: старое вправо, новое слева");
    }

    #[test]
    fn layers_never_overlap_and_leave_the_panel() {
        // Колонка 600 px с отступами 20 слева и 30 справа внутри панели.
        let reach = Reach::new(20.0, 600.0, 0.0, 650.0);
        for dir in [Direction::Forward, Direction::Backward] {
            for i in 0..=100 {
                let (out, inc) = poses(dir, i as f32 / 100.0);
                let (o, n) = (reach.shift(out.slide), reach.shift(inc.slide));
                let (out_l, out_r) = (20.0 + o, 620.0 + o);
                let (in_l, in_r) = (20.0 + n, 620.0 + n);
                match dir {
                    Direction::Forward => assert!(in_l >= out_r - 1e-3, "слои наехали друг на друга"),
                    Direction::Backward => assert!(out_l >= in_r - 1e-3, "слои наехали друг на друга"),
                }
            }
            // В конце уходящий слой целиком за краем панели, в начале приходящий тоже.
            let (out_end, _) = poses(dir, 1.0);
            let o = reach.shift(out_end.slide);
            assert!(20.0 + o >= 650.0 - 1e-2 || 620.0 + o <= 1e-2);
            let (_, inc_start) = poses(dir, 0.0);
            let n = reach.shift(inc_start.slide);
            assert!(20.0 + n >= 650.0 - 1e-2 || 620.0 + n <= 1e-2);
        }
    }

    #[test]
    fn reach_without_padding_travels_one_width() {
        let reach = Reach::new(0.0, 500.0, 0.0, 500.0);
        assert_eq!(reach.shift(-1.0), -500.0);
        assert_eq!(reach.shift(1.0), 500.0);
        assert_eq!(reach.shift(0.0), 0.0);
    }

    #[test]
    fn step_starts_swap_with_right_layers_and_finishes() {
        let mut s = ArtistSwap::default();
        assert_eq!(s.step(SCOPE, 0, 0.0, true), Frame::Still(0));
        let Frame::Swapping { out, inc } = s.step(SCOPE, 2, 1.0, true) else { panic!("должна начаться смена") };
        assert_eq!((out.index, inc.index), (0, 2));
        assert!(out.pose.slide <= 0.0 && inc.pose.slide > 0.0, "вправо по вкладкам: старое влево");
        let t = finish(&mut s, 2, 1.0);
        assert_eq!(s.step(SCOPE, 2, t + 0.02, true), Frame::Still(2));
        let Frame::Swapping { out, inc } = s.step(SCOPE, 1, t + 0.04, true) else { panic!("обратная смена") };
        assert_eq!((out.index, inc.index), (2, 1));
        assert!(out.pose.slide >= 0.0 && inc.pose.slide < 0.0, "влево по вкладкам: старое вправо");
    }

    #[test]
    fn repeated_calls_in_one_frame_do_not_advance_time() {
        let mut s = ArtistSwap::default();
        s.step(SCOPE, 0, 4.0, true);
        s.step(SCOPE, 1, 5.0, true);
        s.step(SCOPE, 1, 5.016, true);
        let a = s.step(SCOPE, 1, 5.016, true);
        let b = s.step(SCOPE, 1, 5.016, true);
        assert_eq!(a, b);
    }

    #[test]
    fn long_frame_is_capped() {
        let mut s = ArtistSwap::default();
        s.step(SCOPE, 0, 0.0, true);
        s.step(SCOPE, 1, 0.1, true);
        // Кадр в 0,4 секунды сдвигает анимацию не дальше `MAX_DT`, а не заканчивает её.
        assert!(matches!(s.step(SCOPE, 1, 0.4 - 0.0001, true), Frame::Swapping { .. }));
    }

    #[test]
    fn reduced_motion_switches_instantly() {
        let mut s = ArtistSwap::default();
        assert_eq!(s.step(SCOPE, 0, 0.0, false), Frame::Still(0));
        assert_eq!(s.step(SCOPE, 2, 0.0, false), Frame::Still(2));
    }

    #[test]
    fn other_artist_opens_without_swap() {
        let mut s = ArtistSwap::default();
        s.step(SCOPE, 2, 0.0, true);
        assert_eq!(s.step(SCOPE + 1, 0, 1.0, true), Frame::Still(0), "новый автор: сразу «Все», без смены с «Альбомов»");
    }

    #[test]
    fn abandoned_swap_is_skipped_after_screen_was_closed() {
        let mut s = ArtistSwap::default();
        s.step(SCOPE, 0, 0.0, true);
        assert!(matches!(s.step(SCOPE, 1, 1.0, true), Frame::Swapping { .. }));
        // Экран не рисовался секунду, при возврате смена не продолжается.
        assert_eq!(s.step(SCOPE, 1, 2.0, true), Frame::Still(1));
    }
}
