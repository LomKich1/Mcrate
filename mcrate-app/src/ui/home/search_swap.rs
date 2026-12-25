//! Анимация между обычной главной (волна и полки) и результатами поиска.
//!
//! Тот же приём, что и у переключения экранов (`ui/transition.rs`), но по вертикали и внутри одного экрана:
//! уходящий слой растворяется и опускается, приходящий проявляется и поднимается снизу на место.
//! При открытии поиска так уходит главная, а приходят результаты; при закрытии наоборот.
//! Заголовок и поле поиска стоят на месте: анимируется только то, что под ними.
//!
//! Время идёт по часам основного контекста (`McrateApp::frame_time`) с ограничением шага за кадр: страница Liquid Glass
//! рисуется дважды за кадр, и повторный вызов с тем же временем ничего не двигает (как у `transition::sync`).

use crate::ui::anim::{EMPHASIZED_DECELERATE, STANDARD, STANDARD_ACCELERATE, cubic_bezier};

/// Длительность смены, секунд. Чуть короче смены экранов: путь короче.
const DURATION: f64 = 0.32;
/// Максимальный шаг времени за кадр (долгий кадр не должен съесть кусок анимации).
const MAX_DT: f64 = 0.04;
/// Уходящий слой растворяется за первую половину.
const OUT_END: f32 = 0.50;
/// Приходящий начинается почти сразу: слои перекрываются и пустоты посередине нет.
const IN_START: f32 = 0.05;
/// Какая часть времени уходит на проявление приходящего слоя (остальное он только доезжает).
const IN_FADE_SPAN: f32 = 0.50;
/// Сдвиг по вертикали, px: приходящий слой поднимается с такой высоты, уходящий опускается на долю от неё.
const SLIDE: f32 = 40.0;
const OUT_SLIDE_SHARE: f32 = 0.6;

/// Какой слой лежит под заголовком.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Body {
    Home,
    Search,
}

/// Положение одного слоя: сдвиг вниз (px) и прозрачность.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub dy: f32,
    pub alpha: f32,
}

impl Pose {
    pub(super) const REST: Self = Self { dy: 0.0, alpha: 1.0 };
}

#[derive(Clone, Copy, Debug)]
struct Swap {
    from: Body,
    to: Body,
    elapsed: f64,
    last: f64,
}

/// Состояние анимации. Лежит в `McrateApp`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SearchSwap {
    shown: Body,
    swap: Option<Swap>,
}

impl Default for SearchSwap {
    fn default() -> Self {
        Self { shown: Body::Home, swap: None }
    }
}

/// Что рисовать в этом кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Frame {
    /// Один слой на месте.
    Still(Body),
    /// Идёт смена: уходящий и приходящий слои со своими позами.
    Swapping { out: (Body, Pose), inc: (Body, Pose) },
}

impl Frame {
    /// Прозрачность слоя результатов поиска: с ней проявляются и растворяются закреплённые вкладки сервисов.
    /// 0, если результатов в кадре нет.
    pub(super) fn search_alpha(&self) -> f32 {
        match *self {
            Self::Still(Body::Search) => 1.0,
            Self::Still(Body::Home) => 0.0,
            Self::Swapping { out, inc } => {
                if inc.0 == Body::Search {
                    inc.1.alpha
                } else {
                    out.1.alpha
                }
            }
        }
    }
}

impl SearchSwap {
    /// Двигает анимацию. `want` = какой слой должен быть показан, `now` = время кадра, `animate` = `false` при «Уменьшить анимацию».
    /// Безопасно вызывать несколько раз за кадр.
    pub(super) fn step(&mut self, want: Body, now: f64, animate: bool) -> Frame {
        if !animate {
            self.shown = want;
            self.swap = None;
            return Frame::Still(want);
        }
        if want != self.shown {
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
                let (out, inc) = poses((s.elapsed / DURATION).clamp(0.0, 1.0) as f32);
                Frame::Swapping { out: (s.from, out), inc: (s.to, inc) }
            }
        }
    }
}

/// Позы уходящего и приходящего слоёв; `raw` = доля времени 0..1. Оба слоя движутся вниз по оси:
/// уходящий опускается, приходящий начинает ниже и поднимается на место.
fn poses(raw: f32) -> (Pose, Pose) {
    let t_out = (raw / OUT_END).clamp(0.0, 1.0);
    let out = Pose { dy: SLIDE * OUT_SLIDE_SHARE * cubic_bezier(STANDARD_ACCELERATE, t_out), alpha: 1.0 - cubic_bezier(STANDARD, t_out) };

    let t_pos = ((raw - IN_START) / (1.0 - IN_START)).clamp(0.0, 1.0);
    let t_fade = ((raw - IN_START) / IN_FADE_SPAN).clamp(0.0, 1.0);
    let inc = Pose { dy: SLIDE * (1.0 - cubic_bezier(EMPHASIZED_DECELERATE, t_pos)), alpha: cubic_bezier(STANDARD, t_fade) };
    (out, inc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poses_begin_and_end_at_rest() {
        let (out, inc) = poses(0.0);
        assert!(out.dy.abs() < 1e-3 && (out.alpha - 1.0).abs() < 1e-3);
        assert_eq!(inc.alpha, 0.0);
        assert!(inc.dy > 0.0, "приходящий слой начинает ниже места");
        let (out, inc) = poses(1.0);
        assert_eq!(out.alpha, 0.0);
        assert!(out.dy > 0.0, "уходящий слой опустился");
        assert!(inc.dy.abs() < 1e-3 && (inc.alpha - 1.0).abs() < 1e-3);
    }

    #[test]
    fn panel_never_goes_blank() {
        for i in 0..=200 {
            let (out, inc) = poses(i as f32 / 200.0);
            assert!(out.alpha + inc.alpha > 0.45, "посередине смены слои вместе не должны проваливаться");
        }
    }

    #[test]
    fn opens_and_closes_in_opposite_directions() {
        let mut s = SearchSwap::default();
        assert_eq!(s.step(Body::Home, 0.0, true), Frame::Still(Body::Home));
        let Frame::Swapping { out, inc } = s.step(Body::Search, 1.0, true) else { panic!("должна начаться смена") };
        assert_eq!((out.0, inc.0), (Body::Home, Body::Search));
        // Дошли до конца.
        let mut t = 1.0;
        for _ in 0..40 {
            t += 0.02;
            s.step(Body::Search, t, true);
        }
        assert_eq!(s.step(Body::Search, t + 0.02, true), Frame::Still(Body::Search));
        let Frame::Swapping { out, inc } = s.step(Body::Home, t + 0.04, true) else {
            panic!("должна начаться обратная смена")
        };
        assert_eq!((out.0, inc.0), (Body::Search, Body::Home));
    }

    #[test]
    fn repeated_calls_in_one_frame_do_not_advance_time() {
        let mut s = SearchSwap::default();
        s.step(Body::Search, 5.0, true);
        s.step(Body::Search, 5.016, true);
        let a = s.step(Body::Search, 5.016, true);
        let b = s.step(Body::Search, 5.016, true);
        assert_eq!(a, b);
    }

    #[test]
    fn long_frame_is_capped() {
        let mut s = SearchSwap::default();
        s.step(Body::Search, 0.0, true);
        // Кадр на целую секунду сдвигает анимацию не дальше `MAX_DT`.
        assert!(matches!(s.step(Body::Search, 1.0, true), Frame::Swapping { .. }));
    }

    #[test]
    fn search_alpha_follows_the_search_layer() {
        assert_eq!(Frame::Still(Body::Home).search_alpha(), 0.0);
        assert_eq!(Frame::Still(Body::Search).search_alpha(), 1.0);
        let (out, inc) = poses(0.3);
        let opening = Frame::Swapping { out: (Body::Home, out), inc: (Body::Search, inc) };
        assert_eq!(opening.search_alpha(), inc.alpha);
        let closing = Frame::Swapping { out: (Body::Search, out), inc: (Body::Home, inc) };
        assert_eq!(closing.search_alpha(), out.alpha);
    }

    #[test]
    fn reduced_motion_switches_instantly() {
        let mut s = SearchSwap::default();
        assert_eq!(s.step(Body::Search, 0.0, false), Frame::Still(Body::Search));
        assert_eq!(s.step(Body::Home, 0.0, false), Frame::Still(Body::Home));
    }
}
