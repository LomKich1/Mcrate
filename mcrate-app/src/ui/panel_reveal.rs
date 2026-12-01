//! Появление всплывающей панели «из угла», как у меню в Telegram Desktop.
//!
//! Порт `Ui::PanelAnimation` из lib_ui (`ui/effects/panel_animation.cpp`) с параметрами `defaultPanelAnimation` и
//! `defaultPopupMenu` (`ui/widgets/widgets.style`). В Telegram меню целиком рисуется в картинку, а потом на экран
//! выводится её часть: рамка растёт от угла, ближайшего к курсору, содержимое не масштабируется, а открывается.
//! Ширина стартует с 50 % и растёт 60 % времени, высота стартует с 30 % и растёт 90 % времени, обе по кривой
//! `easeOutCirc`; прозрачность за первые 30 % времени поднимается от 0 до 1. Показ идёт 500 мс (в Telegram 200).
//!
//! Здесь только вычисления: размер рамки на данный момент и прямоугольник, который она занимает в окне. Само окно
//! создаётся сразу полного размера и не двигается (`tray_menu.rs`): растёт только видимая область внутри него.

use egui::{Pos2, Rect, Vec2, vec2};

/// Сколько секунд идёт показ (в Telegram `showDuration: 200`, у нас 500).
pub(crate) const SHOW_SECS: f32 = 0.5;
/// С какой доли конечной ширины начинается рамка (`startWidth`).
const START_WIDTH: f32 = 0.5;
/// Доля времени показа, за которую ширина доходит до конца (`widthDuration`).
const WIDTH_SPAN: f32 = 0.6;
/// С какой доли конечной высоты начинается рамка (`startHeight`).
const START_HEIGHT: f32 = 0.3;
/// Доля времени показа, за которую высота доходит до конца (`heightDuration`).
const HEIGHT_SPAN: f32 = 0.9;
/// Доля времени показа, за которую прозрачность доходит до единицы (`opacityDuration`).
const OPACITY_SPAN: f32 = 0.3;

/// Угол, из которого растёт панель: тот, что ближе к курсору, он остаётся на месте (`PanelAnimation::Origin`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Origin {
    pub right: bool,
    pub bottom: bool,
}

/// Состояние показа в один момент.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Reveal {
    /// Размер видимой рамки, целые точки.
    pub size: Vec2,
    /// Прозрачность содержимого, 0..1.
    pub opacity: f32,
}

/// `easeOutCirc` из lib_ui (`anim::easeOutCirc`): быстрый старт, мягкая остановка. `t` обрезается до 0..1.
fn ease_out_circ(t: f32) -> f32 {
    let shifted = t.clamp(0.0, 1.0) - 1.0;
    (1.0 - shifted * shifted).sqrt()
}

/// Доля пути по кривой за первые `span` долей времени; после них всегда 1.
fn eased(progress: f32, span: f32) -> f32 {
    if progress >= span { 1.0 } else { ease_out_circ(progress / span) }
}

/// Прогресс показа 0..1 по времени, прошедшему с первого кадра окна, секунды.
pub(crate) fn progress(elapsed_secs: f64) -> f32 {
    (elapsed_secs as f32 / SHOW_SECS).clamp(0.0, 1.0)
}

/// Рамка и прозрачность в момент `progress` (0..1) для панели конечного размера `full`.
pub(crate) fn reveal(progress: f32, full: Vec2) -> Reveal {
    let progress = progress.clamp(0.0, 1.0);
    let grow = |start: f32, span: f32, full: f32| (full * start + full * (1.0 - start) * eased(progress, span)).round();
    Reveal {
        size: vec2(grow(START_WIDTH, WIDTH_SPAN, full.x), grow(START_HEIGHT, HEIGHT_SPAN, full.y)),
        opacity: eased(progress, OPACITY_SPAN),
    }
}

/// Видимая часть панели: прямоугольник размера `size` внутри раскрытой панели `full`, прижатый к углу `origin`.
/// Этот угол остаётся на месте, остальные расходятся от него. Окно при этом не двигается и не меняет размер.
pub(crate) fn visible_rect(origin: Origin, full: Rect, size: Vec2) -> Rect {
    let min = Pos2::new(
        if origin.right { full.max.x - size.x } else { full.min.x },
        if origin.bottom { full.max.y - size.y } else { full.min.y },
    );
    Rect::from_min_size(min, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: Vec2 = vec2(200.0, 160.0);
    const BOTTOM_RIGHT: Origin = Origin { right: true, bottom: true };
    const TOP_LEFT: Origin = Origin { right: false, bottom: false };

    #[test]
    fn starts_at_half_width_and_a_third_of_height() {
        let start = reveal(0.0, FULL);
        assert_eq!(start.size, vec2(100.0, 48.0));
        assert_eq!(start.opacity, 0.0);
    }

    #[test]
    fn ends_at_full_size_and_opacity() {
        let end = reveal(1.0, FULL);
        assert_eq!(end.size, FULL);
        assert_eq!(end.opacity, 1.0);
    }

    #[test]
    fn width_is_done_at_sixty_percent_and_height_at_ninety() {
        assert_eq!(reveal(WIDTH_SPAN, FULL).size.x, FULL.x);
        assert!(reveal(WIDTH_SPAN, FULL).size.y < FULL.y);
        assert_eq!(reveal(HEIGHT_SPAN, FULL).size.y, FULL.y);
    }

    #[test]
    fn opacity_is_done_at_thirty_percent() {
        assert!(reveal(OPACITY_SPAN - 0.05, FULL).opacity < 1.0);
        assert_eq!(reveal(OPACITY_SPAN, FULL).opacity, 1.0);
    }

    #[test]
    fn frame_never_shrinks_while_opening() {
        let mut previous = reveal(0.0, FULL);
        for step in 1..=100 {
            let now = reveal(step as f32 / 100.0, FULL);
            assert!(now.size.x >= previous.size.x && now.size.y >= previous.size.y);
            assert!(now.opacity >= previous.opacity);
            previous = now;
        }
    }

    #[test]
    fn easing_is_fast_at_the_start() {
        // easeOutCirc: за четверть пути кривая уже далеко за серединой (sqrt(1 - 0.75^2) около 0.66).
        assert!((ease_out_circ(0.25) - 0.661).abs() < 1e-3);
        assert_eq!(ease_out_circ(0.0), 0.0);
        assert_eq!(ease_out_circ(1.0), 1.0);
    }

    #[test]
    fn out_of_range_progress_is_clamped() {
        assert_eq!(reveal(-1.0, FULL), reveal(0.0, FULL));
        assert_eq!(reveal(5.0, FULL), reveal(1.0, FULL));
        assert_eq!(progress(-1.0), 0.0);
        assert_eq!(progress(10.0), 1.0);
        assert!((progress(f64::from(SHOW_SECS) / 2.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn bottom_right_origin_keeps_that_corner_fixed() {
        let full = Rect::from_min_size(Pos2::new(1000.0, 600.0), FULL);
        let visible = visible_rect(BOTTOM_RIGHT, full, vec2(120.0, 70.0));
        assert_eq!(visible.max, full.max, "правый нижний угол не двигается");
        assert_eq!(visible.size(), vec2(120.0, 70.0));
    }

    #[test]
    fn top_left_origin_keeps_the_top_left_corner_fixed() {
        let full = Rect::from_min_size(Pos2::new(10.0, 20.0), FULL);
        let visible = visible_rect(TOP_LEFT, full, vec2(120.0, 70.0));
        assert_eq!(visible.min, full.min);
    }

    #[test]
    fn visible_rect_is_the_whole_panel_at_full_size_and_stays_inside_it() {
        let full = Rect::from_min_size(Pos2::new(1000.0, 600.0), FULL);
        for origin in [BOTTOM_RIGHT, TOP_LEFT, Origin { right: true, bottom: false }, Origin { right: false, bottom: true }] {
            assert_eq!(visible_rect(origin, full, FULL), full, "{origin:?}");
            for step in 0..=20 {
                let size = reveal(step as f32 / 20.0, FULL).size;
                assert!(full.contains_rect(visible_rect(origin, full, size)), "{origin:?} {size:?}");
            }
        }
    }
}
