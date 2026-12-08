//! Листание: плавная смена одной «страницы» другой в той же области.
//!
//! Уходящая страница съезжает в сторону и гаснет, новая приезжает с противоположной и проявляется. Так переключаются
//! «Сейчас играет» и списки правой панели, вкладки «Очередь» и «Недавно прослушано» и играющий трек в очереди.
//! Сама страница рисуется вызывающим (`draw`), здесь только время, смещение и прозрачность. Пока идёт переход, уходящая
//! страница нажатий не принимает, а всё нарисованное обрезается по области листания.

use std::fmt::Debug;
use std::hash::Hash;

use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, Vec2, vec2};

use super::anim::{STANDARD, cubic_bezier};

/// Сколько секунд длится переход.
const SLIDE_SECS: f64 = 0.30;
/// На сколько пикселей съезжает страница при листании вверх и вниз (при листании вбок она съезжает на всю ширину области).
const VERTICAL_SHIFT: f32 = 96.0;

/// Куда уезжает уходящая страница; новая приезжает с противоположной стороны.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Slide {
    /// Уходящая вверх, новая снизу (как будто пролистали вниз).
    Up,
    /// Уходящая вниз, новая сверху.
    Down,
    /// Уходящая влево, новая справа.
    Left,
    /// Уходящая вправо, новая слева.
    Right,
}

/// Текущая страница и, пока идёт переход, уходящая. `K` определяет страницу (`Hash` и `Debug` нужны для устойчивых `Id` внутри неё,
/// например прокрутки: у каждой страницы они свои и не теряются на переходе).
#[derive(Clone, Debug)]
pub(crate) struct Pager<K> {
    shown: K,
    leaving: Option<(K, Slide)>,
    /// Время (секунды `egui`), когда начался переход.
    started: f64,
}

impl<K: Clone + PartialEq + Hash + Debug> Pager<K> {
    /// Показывает `key` без перехода.
    pub(crate) fn new(key: K) -> Self {
        Self { shown: key, leaving: None, started: 0.0 }
    }

    /// Страница, на которой остановится (или уже стоит) переход.
    pub(crate) fn shown(&self) -> &K {
        &self.shown
    }

    /// Сделать `key` текущей страницей. Если она другая, запускает листание в сторону `slide`; при `animate == false`
    /// (включено «уменьшить анимацию») страница меняется сразу. Прежний переход, если он ещё шёл, обрывается.
    pub(crate) fn go(&mut self, key: K, slide: Slide, now: f64, animate: bool) {
        if key == self.shown {
            return;
        }
        let old = std::mem::replace(&mut self.shown, key);
        self.leaving = animate.then_some((old, slide));
        self.started = now;
    }

    /// Рисует страницу (или две, пока идёт переход) в `rect`. `draw` получает ключ страницы. Звать каждый кадр.
    pub(crate) fn show(&mut self, ui: &mut Ui, rect: Rect, mut draw: impl FnMut(&mut Ui, &K)) {
        let now = ui.input(|i| i.time);
        let progress = progress(self.started, now);
        match &self.leaving {
            None => draw_page(ui, rect, &self.shown, Look::idle(ui.clip_rect()), &mut draw),
            Some((old, slide)) => {
                let eased = cubic_bezier(STANDARD, progress);
                let (out_shift, in_shift) = shifts(*slide, rect.size(), eased);
                let clip = rect.intersect(ui.clip_rect());
                draw_page(ui, rect, old, Look { shift: out_shift, alpha: 1.0 - eased, live: false, clip }, &mut draw);
                draw_page(ui, rect, &self.shown, Look { shift: in_shift, alpha: eased, live: true, clip }, &mut draw);
            }
        }
        if self.leaving.is_some() {
            if progress >= 1.0 {
                self.leaving = None;
            }
            ui.ctx().request_repaint(); // переход идёт по времени, а не по событиям
        }
        // Всю область занимаем целиком: уехавшее содержимое не должно раздувать родителя (egui расширяет его доступную ширину).
        ui.allocate_rect(rect, Sense::hover());
    }
}

/// Как рисуется одна страница: смещение, прозрачность, принимает ли нажатия и по какой области обрезается.
struct Look {
    shift: Vec2,
    alpha: f32,
    live: bool,
    clip: Rect,
}

impl Look {
    /// Страница в покое: на своём месте, обычная, без особой обрезки.
    fn idle(clip: Rect) -> Self {
        Self { shift: Vec2::ZERO, alpha: 1.0, live: true, clip }
    }
}

/// Рисует одну страницу в дочернем `Ui` со своим устойчивым `Id`.
fn draw_page<K: Hash + Debug>(ui: &mut Ui, rect: Rect, key: &K, look: Look, draw: &mut impl FnMut(&mut Ui, &K)) {
    let builder = UiBuilder::new().id_salt(("pager_page", key)).max_rect(rect.translate(look.shift)).layout(Layout::top_down(Align::Min));
    let mut page = ui.new_child(builder);
    page.set_clip_rect(look.clip);
    if look.alpha < 1.0 {
        page.multiply_opacity(look.alpha);
    }
    if !look.live {
        // Уходящую страницу «выключаем», чтобы по ней нельзя было щёлкнуть; но тусклость `disable` не нужна: гаснет она сама.
        page.visuals_mut().disabled_alpha = 1.0;
        page.disable();
    }
    draw(&mut page, key);
}

/// Доля пройденного перехода от 0 до 1.
fn progress(started: f64, now: f64) -> f32 {
    ((now - started) / SLIDE_SECS).clamp(0.0, 1.0) as f32
}

/// Смещения уходящей и приходящей страниц при доле перехода `eased` (0..=1, после кривой).
fn shifts(slide: Slide, size: Vec2, eased: f32) -> (Vec2, Vec2) {
    // `away`: куда уезжает уходящая; приходящая стартует с противоположной стороны и садится на место.
    let away = match slide {
        Slide::Up => vec2(0.0, -VERTICAL_SHIFT),
        Slide::Down => vec2(0.0, VERTICAL_SHIFT),
        Slide::Left => vec2(-size.x, 0.0),
        Slide::Right => vec2(size.x, 0.0),
    };
    (away * eased, -away * (1.0 - eased))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_start_and_end_in_place() {
        let size = vec2(300.0, 500.0);
        for slide in [Slide::Up, Slide::Down, Slide::Left, Slide::Right] {
            let (out, new) = shifts(slide, size, 0.0);
            assert_eq!(out, Vec2::ZERO, "{slide:?}: уходящая в начале на месте");
            assert_ne!(new, Vec2::ZERO, "{slide:?}: приходящая в начале сдвинута");
            let (out, new) = shifts(slide, size, 1.0);
            assert_eq!(new, Vec2::ZERO, "{slide:?}: приходящая в конце на месте");
            assert_ne!(out, Vec2::ZERO, "{slide:?}: уходящая в конце ушла");
        }
    }

    #[test]
    fn new_page_arrives_from_the_opposite_side() {
        let size = vec2(300.0, 500.0);
        let (out, new) = shifts(Slide::Up, size, 0.25);
        assert!(out.y < 0.0 && new.y > 0.0, "при листании вверх уходящая идёт вверх, а новая приезжает снизу");
        let (out, new) = shifts(Slide::Left, size, 0.25);
        assert!(out.x < 0.0 && new.x > 0.0, "при листании влево новая приезжает справа");
        assert_eq!(shifts(Slide::Left, size, 1.0).0.x, -300.0, "вбок страница уезжает на всю ширину области");
    }

    #[test]
    fn progress_runs_from_zero_to_one() {
        assert_eq!(progress(10.0, 10.0), 0.0);
        assert_eq!(progress(10.0, 10.0 + SLIDE_SECS), 1.0);
        assert_eq!(progress(10.0, 99.0), 1.0);
        assert_eq!(progress(10.0, 5.0), 0.0, "время назад не даёт отрицательной доли");
    }

    #[test]
    fn go_starts_a_transition_only_for_another_page() {
        let mut pager = Pager::new(1);
        pager.go(1, Slide::Up, 1.0, true);
        assert!(pager.leaving.is_none(), "та же страница ничего не запускает");
        pager.go(2, Slide::Up, 1.0, true);
        assert_eq!((*pager.shown(), pager.leaving), (2, Some((1, Slide::Up))));
        let mut calm = Pager::new(1);
        calm.go(2, Slide::Left, 1.0, false);
        assert_eq!((*calm.shown(), calm.leaving), (2, None), "без анимации страница меняется сразу");
    }

    /// В покое рисуется одна страница, на переходе две, и после его конца снова одна.
    #[test]
    fn draws_two_pages_only_while_turning() {
        let ctx = egui::Context::default();
        let mut pager = Pager::new(1);
        let run = |time: f64, pager: &mut Pager<i32>| {
            let mut drawn = Vec::new();
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let rect = ui.available_rect_before_wrap();
                pager.show(ui, rect, |_, key| drawn.push(*key));
            });
            output.textures_delta.clear();
            drawn
        };
        assert_eq!(run(1.0, &mut pager), [1]);
        pager.go(2, Slide::Up, 1.0, true);
        assert_eq!(run(1.1, &mut pager), [1, 2], "посреди перехода видны обе страницы");
        assert_eq!(run(1.0 + SLIDE_SECS + 0.1, &mut pager), [1, 2], "в последнем кадре перехода ещё обе");
        assert_eq!(run(2.0, &mut pager), [2], "после перехода одна");
    }
}
