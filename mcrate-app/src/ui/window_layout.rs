//! Геометрия каркаса окна: рейка слева, контентная панель, правая панель «Сейчас играет», плавающий мини-плеер.
//! Общая для обеих раскладок (Material 3 и Liquid Glass): все функции чистые, без egui-состояния,
//! поэтому обе раскладки получают одни и те же прямоугольники, а расчёт покрыт тестами.

use egui::{Rect, pos2};

use crate::ui::layout::Breakpoint;

/// Высота общей верхней панели окна (`ui/top_bar.rs`), px. Панели и плеер лежат под ней.
pub(crate) const TOP_BAR_H: f32 = 64.0;
/// Внешний отступ плавающих панелей от края окна, px.
pub(crate) const EDGE: f32 = 12.0;
/// Половина зазора между рейкой и контентной панелью, px: каждая отступает от общей границы на столько.
pub(crate) const PANE_HALF_GAP: f32 = 4.0;
/// Рейка сворачивается до иконок, пока её ширина меньше этого значения (подписи проявляются ближе к концу раскрытия).
pub(crate) const RAIL_COMPACT_BELOW: f32 = 208.0;
/// Рамка `Surface::Content` в Material 3 даёт столько px со всех сторон (см. theme/material3.rs); столько же `Bleed`.
pub(crate) const M3_CONTENT_INSET: f32 = 20.0;

/// Самая узкая правая панель (без отступов), px: меньше в ней не помещается обложка с читаемой подписью.
const SIDE_PANEL_MIN_WIDTH: f32 = 272.0;
/// Самая широкая правая панель по умолчанию, px: на очень широком окне обложка не должна расти без конца.
const SIDE_PANEL_MAX_WIDTH: f32 = 340.0;
/// Самая широкая правая панель, которую можно вытянуть мышью, px.
const SIDE_PANEL_RESIZE_MAX: f32 = 480.0;
/// Рейка, свёрнутая до иконок: ширина вместе с отступами (как у `Breakpoint::Compact`).
pub(crate) const RAIL_COMPACT_WIDTH: f32 = 88.0;
/// Самая широкая рейка, которую можно вытянуть мышью, px (вместе с отступами).
pub(crate) const RAIL_MAX_WIDTH: f32 = 420.0;
/// Ширина полосы вокруг границы панели, за которую можно тянуть (как у разделителя экрана «Сейчас играет»).
pub(crate) const HANDLE_HIT: f32 = 14.0;
/// Какую долю ширины окна занимает правая панель между минимумом и максимумом.
const SIDE_PANEL_WINDOW_SHARE: f32 = 0.2;
/// Наименьшая контентная панель, при которой боковые панели можно раздвигать и показывать: ровно столько остаётся у
/// плеер при узкой рейке (88 px) в окне 880 px: 880 - 88 - `PANE_HALF_GAP` - `EDGE`. Меньше плеер не рассчитан
/// (см. `layout::bar_columns`), поэтому рейка и правая панель уступают друг другу место, а содержимое не сжимают.
pub(crate) const MIN_CONTENT_WIDTH: f32 = 776.0;
/// Самое узкое окно приложения, px. Правая панель видна всегда, поэтому в окне должно поместиться всё сразу: узкая рейка,
/// контент шириной `MIN_CONTENT_WIDTH`, самая узкая правая панель и три зазора между ними (рейка-контент, контент-панель
/// и полузазор у края панели).
pub(crate) const MIN_WINDOW_WIDTH: f32 = RAIL_COMPACT_WIDTH + 3.0 * PANE_HALF_GAP + EDGE + MIN_CONTENT_WIDTH + SIDE_PANEL_MIN_WIDTH;

/// Высота плавающей панели плеера: содержимое 80 (52+4+24) + отступы 12 сверху и снизу.
pub(crate) const BAR_H: f32 = 104.0;
/// Боковой отступ плеера от краёв контентной панели.
const BAR_SIDE_INSET: f32 = 16.0;
/// Расстояние от нижнего края ОКНА до нижнего края плеера. Было `EDGE` (12): тогда низ плеера
/// совпадал с низом рейки. Больше число = плеер выше.
const BAR_BOTTOM_GAP: f32 = 28.0;
/// Плеер в 1,5 раза уже полной ширины панели (за вычетом боковых отступов).
const BAR_WIDTH_DIVISOR: f32 = 1.5;
/// Нижняя граница ширины плеера: уже колонки плеера вырождаются. В узком окне плеер занимает всю ширину.
const BAR_MIN_WIDTH: f32 = 640.0;
/// Запас к высоте, которую плеер закрывает от страницы, px.
const BAR_OVERLAP_MARGIN: f32 = 4.0;

/// Отступ содержимого страницы от краёв контентной панели в Liquid Glass. Содержимое прокрутки
/// при этом уходит под край панели, а не режется в этих 20 px (см. `Bleed`).
pub(crate) const GLASS_PAGE_PAD: f32 = 20.0;

/// Контентная панель (окно содержимого по середине): от рейки (с зазором) до отступов `EDGE` сверху, справа и снизу.
/// `side_width` — сколько ширины справа забрала правая панель (`side_panel_target`, у закрытой 0): контентная панель кончается раньше на столько же.
/// Её углы всегда скруглены: всё, что рисует экран, обрезает `view_host` (ui/transition.rs).
pub(crate) fn content_pane_rect(full: Rect, rail_width: f32, side_width: f32) -> Rect {
    let pane = full.shrink(EDGE);
    Rect::from_min_max(pos2(full.left() + rail_width + PANE_HALF_GAP, pane.top()), pos2(pane.right() - side_width, pane.bottom()))
}

/// Ширина рейки (вместе с отступами), к которой она стремится. Без выбора пользователя (`wish`) её задаёт размер окна;
/// выбранную ширину ограничиваем: уже `RAIL_COMPACT_BELOW` рейка превращается в узкую полосу иконок, а шире места,
/// которое оставляет контентной панели не меньше `MIN_CONTENT_WIDTH` рядом с самой узкой правой панелью, она не бывает.
/// Это относится и к ширине по размеру окна: в окне, где подписи рейки и правая панель вместе не помещаются, рейка
/// сворачивается до иконок (правая панель видна всегда и уступать не должна).
pub(crate) fn rail_target(window_width: f32, wish: Option<f32>) -> f32 {
    let room = window_width - PANE_HALF_GAP - EDGE - MIN_CONTENT_WIDTH - (SIDE_PANEL_MIN_WIDTH + 2.0 * PANE_HALF_GAP);
    let width = wish.map_or_else(|| Breakpoint::from_width(window_width).rail_width(), |wish| snap_rail(clamp_rail_wish(wish)));
    if width <= room { width } else { snap_rail(room) }
}

/// Рейка уже порога подписей не держит промежуточную ширину: она сразу становится узкой полосой иконок.
fn snap_rail(width: f32) -> f32 {
    if width < RAIL_COMPACT_BELOW { RAIL_COMPACT_WIDTH } else { width }
}

/// Выбранную мышью ширину рейки держим в пределах, которые можно запомнить.
pub(crate) fn clamp_rail_wish(raw: f32) -> f32 {
    raw.clamp(RAIL_COMPACT_WIDTH, RAIL_MAX_WIDTH)
}

/// Выбранную мышью ширину правой панели держим в пределах, которые можно запомнить.
pub(crate) fn clamp_side_panel_wish(raw: f32) -> f32 {
    raw.clamp(SIDE_PANEL_MIN_WIDTH, SIDE_PANEL_RESIZE_MAX)
}

/// Правая колонка целиком (панель и два полузазора). Панель есть всегда: она сужается, чтобы контентной панели осталось
/// `MIN_CONTENT_WIDTH`, но уже `SIDE_PANEL_MIN_WIDTH` не бывает. Окно уже `MIN_WINDOW_WIDTH` свернуть нельзя, поэтому
/// место для самой узкой панели есть всегда. `rail_width`: ширина рейки (её цель, а не анимированное значение).
/// `wish`: ширина панели, выбранная пользователем; без неё её задаёт окно.
pub(crate) fn side_panel_target(window_width: f32, rail_width: f32, wish: Option<f32>) -> f32 {
    let preferred = wish
        .map_or_else(|| (window_width * SIDE_PANEL_WINDOW_SHARE).clamp(SIDE_PANEL_MIN_WIDTH, SIDE_PANEL_MAX_WIDTH), clamp_side_panel_wish);
    let room = window_width - rail_width - PANE_HALF_GAP - EDGE - MIN_CONTENT_WIDTH - 2.0 * PANE_HALF_GAP;
    preferred.min(room).max(SIDE_PANEL_MIN_WIDTH) + 2.0 * PANE_HALF_GAP
}

/// Правая панель: от зазора после контентной панели до отступа `EDGE` справа; верх и низ те же, что у контентной
/// панели и рейки. Пока колонка выезжает (`side_width` меньше двух полузазоров), у панели нет ширины.
pub(crate) fn side_panel_rect(full: Rect, side_width: f32) -> Rect {
    let pane = full.shrink(EDGE);
    let left = (pane.right() - side_width + 2.0 * PANE_HALF_GAP).min(pane.right());
    Rect::from_min_max(pos2(left, pane.top()), pane.right_bottom())
}

/// Полоса, за которую тянут правую границу рейки: вдоль середины зазора между рейкой и контентом, на всю высоту панелей.
pub(crate) fn rail_handle_rect(full: Rect, rail_width: f32) -> Rect {
    let pane = full.shrink(EDGE);
    let x = full.left() + rail_width;
    Rect::from_min_max(pos2(x - HANDLE_HIT / 2.0, pane.top()), pos2(x + HANDLE_HIT / 2.0, pane.bottom()))
}

/// Полоса, за которую тянут левую границу правой панели: середина зазора между контентом и панелью, на всю высоту.
pub(crate) fn side_handle_rect(full: Rect, side_width: f32) -> Rect {
    let pane = full.shrink(EDGE);
    let x = pane.right() - side_width + PANE_HALF_GAP;
    Rect::from_min_max(pos2(x - HANDLE_HIT / 2.0, pane.top()), pos2(x + HANDLE_HIT / 2.0, pane.bottom()))
}

/// Ширина рейки, при которой середина зазора справа от неё стоит в `x` (обратное к `rail_handle_rect`).
pub(crate) fn rail_width_at(full: Rect, x: f32) -> f32 {
    x - full.left()
}

/// Ширина правой панели (без отступов), при которой середина зазора слева от неё стоит в `x` (обратное к `side_handle_rect`).
pub(crate) fn side_panel_width_at(full: Rect, x: f32) -> f32 {
    full.right() - EDGE - x - PANE_HALF_GAP
}

/// Плавающая рейка Liquid Glass: те же отступы `EDGE` сверху, слева и снизу, что и у контентной
/// панели, поэтому верх и низ у них на одной линии, независимо от положения плеера.
pub(crate) fn glass_rail_rect(full: Rect, rail_width: f32) -> Rect {
    let pane = full.shrink(EDGE);
    Rect::from_min_max(pane.left_top(), pos2(full.left() + rail_width - PANE_HALF_GAP, pane.bottom()))
}

/// Область страницы внутри контентной панели Liquid Glass: отступ со всех сторон, кроме нижней
/// (страница доходит до низа панели, а над ней лежит плеер).
pub(crate) fn glass_page_rect(content_pane: Rect) -> Rect {
    Rect::from_min_max(
        pos2(content_pane.left() + GLASS_PAGE_PAD, content_pane.top() + GLASS_PAGE_PAD),
        pos2(content_pane.right() - GLASS_PAGE_PAD, content_pane.bottom()),
    )
}

/// Мини-плеер по центру контентной панели; `window_bottom` = нижний край окна.
pub(crate) fn mini_bar_rect(content_pane: Rect, window_bottom: f32) -> Rect {
    let full_w = content_pane.width() - BAR_SIDE_INSET * 2.0;
    let w = (full_w / BAR_WIDTH_DIVISOR).max(BAR_MIN_WIDTH.min(full_w));
    let cx = content_pane.center().x;
    let bottom = window_bottom - BAR_BOTTOM_GAP;
    Rect::from_min_max(pos2(cx - w * 0.5, bottom - BAR_H), pos2(cx + w * 0.5, bottom))
}

/// Сколько снизу страница закрыта плеером: от верха плеера до низа панели. Прокручиваемые экраны
/// добавляют это как нижний отступ, чтобы последний элемент можно было прокрутить выше плеера.
pub(crate) fn bottom_inset(content_pane: Rect, bar: Rect) -> f32 {
    content_pane.bottom() - bar.top() + BAR_OVERLAP_MARGIN
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(w, h))
    }

    #[test]
    fn content_pane_matches_the_rail_gap_in_both_layouts() {
        for rail_width in [72.0, 150.5, 208.0, 280.0] {
            let full = window(1280.0, 800.0);
            let content = content_pane_rect(full, rail_width, 0.0);
            let rail = glass_rail_rect(full, rail_width);
            // зазор между рейкой и контентом = две половины, как и в раскладке Material 3
            assert!((content.left() - rail.right() - 2.0 * PANE_HALF_GAP).abs() < 1e-3, "рейка {rail_width}");
            assert_eq!((content.top(), content.bottom()), (rail.top(), rail.bottom()), "верх и низ на одной линии");
            assert_eq!(content.right(), full.right() - EDGE);
            assert_eq!(content.top(), EDGE);
        }
    }

    #[test]
    fn mini_bar_is_centered_and_floats_above_the_window_bottom() {
        let full = window(1600.0, 900.0);
        let content = content_pane_rect(full, 240.0, 0.0);
        let bar = mini_bar_rect(content, full.bottom());
        assert!((bar.center().x - content.center().x).abs() < 1e-3);
        assert_eq!(bar.height(), BAR_H);
        assert_eq!(bar.bottom(), full.bottom() - BAR_BOTTOM_GAP);
        assert!((bar.width() - (content.width() - 32.0) / 1.5).abs() < 1e-3, "в широком окне ширина = 1/1.5");
    }

    #[test]
    fn mini_bar_never_gets_narrower_than_the_minimum_or_wider_than_the_pane() {
        // средняя ширина: 1/1.5 дало бы меньше 640, поэтому плеер держит минимум
        let content = content_pane_rect(window(1000.0, 700.0), 240.0, 0.0);
        let bar = mini_bar_rect(content, 700.0);
        assert_eq!(bar.width(), BAR_MIN_WIDTH);
        // узкое окно: места меньше минимума, плеер занимает всю доступную ширину
        let narrow = content_pane_rect(window(520.0, 700.0), 72.0, 0.0);
        let bar = mini_bar_rect(narrow, 700.0);
        assert!((bar.width() - (narrow.width() - 32.0)).abs() < 1e-3);
        assert!(bar.left() >= narrow.left() && bar.right() <= narrow.right());
    }

    #[test]
    fn bottom_inset_covers_the_player_overlap() {
        let full = window(1280.0, 800.0);
        let content = content_pane_rect(full, 240.0, 0.0);
        let bar = mini_bar_rect(content, full.bottom());
        // плеер стоит выше низа панели на (BAR_BOTTOM_GAP - EDGE), и сама высота плеера тоже закрыта
        let expected = BAR_H + (BAR_BOTTOM_GAP - EDGE) + BAR_OVERLAP_MARGIN;
        assert!((bottom_inset(content, bar) - expected).abs() < 1e-3);
    }

    #[test]
    fn glass_page_has_no_bottom_padding() {
        let content = Rect::from_min_max(pos2(100.0, 12.0), pos2(1000.0, 700.0));
        let page = glass_page_rect(content);
        assert_eq!(page.bottom(), content.bottom());
        assert_eq!(page.left() - content.left(), GLASS_PAGE_PAD);
        assert_eq!(page.top() - content.top(), GLASS_PAGE_PAD);
    }

    /// Правая колонка при размере окна по умолчанию: рейка по размеру окна, ширины панели не выбирали.
    fn target(width: f32) -> f32 {
        side_panel_target(width, rail_target(width, None), None)
    }

    #[test]
    fn closed_side_panel_leaves_the_content_pane_as_it_was() {
        let full = window(1280.0, 800.0);
        let content = content_pane_rect(full, 232.0, 0.0);
        assert_eq!(content.right(), full.right() - EDGE);
        assert_eq!(side_panel_rect(full, 0.0).width(), 0.0, "у закрытой панели нет ширины");
    }

    #[test]
    fn side_panel_mirrors_the_rail_gap_and_edges() {
        let full = window(1600.0, 900.0);
        let side = target(full.width());
        assert!(side > 0.0);
        let content = content_pane_rect(full, 272.0, side);
        let panel = side_panel_rect(full, side);
        // Зазор между контентом и правой панелью такой же, как между рейкой и контентом.
        assert!((panel.left() - content.right() - 2.0 * PANE_HALF_GAP).abs() < 1e-3);
        assert_eq!(panel.right(), full.right() - EDGE);
        assert_eq!((panel.top(), panel.bottom()), (content.top(), content.bottom()), "верх и низ на одной линии");
        // Колонка целиком: ширина панели плюс два полузазора.
        assert!((panel.width() + 2.0 * PANE_HALF_GAP - side).abs() < 1e-3);
    }

    #[test]
    fn side_panel_width_stays_between_its_limits() {
        for width in [1400.0, 1593.0, 1920.0, 2560.0, 3840.0] {
            let column = target(width);
            let panel = column - 2.0 * PANE_HALF_GAP;
            assert!((SIDE_PANEL_MIN_WIDTH..=SIDE_PANEL_MAX_WIDTH).contains(&panel), "{width}: панель {panel}");
        }
    }

    #[test]
    fn side_panel_is_always_there_and_never_squeezes_the_player() {
        // Панель есть в окне любой ширины, а контент рядом с ней не уже того, на что рассчитан плеер.
        for width in [MIN_WINDOW_WIDTH, 1180.0, 1300.0, 1400.0, 1593.0, 1920.0, 3840.0] {
            let (rail, side) = (rail_target(width, None), target(width));
            assert!(side >= SIDE_PANEL_MIN_WIDTH + 2.0 * PANE_HALF_GAP, "{width}: колонка {side}");
            let content = content_pane_rect(window(width, 800.0), rail, side);
            assert!(content.width() >= MIN_CONTENT_WIDTH - 1e-3, "{width}: контент {}", content.width());
        }
    }

    #[test]
    fn narrowest_window_fits_icon_rail_content_and_the_narrowest_panel_exactly() {
        let (rail, side) = (rail_target(MIN_WINDOW_WIDTH, None), target(MIN_WINDOW_WIDTH));
        assert_eq!(rail, RAIL_COMPACT_WIDTH, "в самом узком окне рейка из одних иконок");
        assert_eq!(side, SIDE_PANEL_MIN_WIDTH + 2.0 * PANE_HALF_GAP);
        let content = content_pane_rect(window(MIN_WINDOW_WIDTH, 800.0), rail, side);
        assert!((content.width() - MIN_CONTENT_WIDTH).abs() < 1e-3, "контент {}", content.width());
    }

    #[test]
    fn rail_without_a_choice_follows_the_window() {
        // Где подписи рейки и правая панель помещаются вместе, ширину рейки задаёт размер окна.
        for width in [1400.0, 1593.0, 1920.0] {
            assert_eq!(rail_target(width, None), Breakpoint::from_width(width).rail_width());
        }
        // Где вместе они не помещаются, рейка сворачивается до иконок, а не прячет правую панель.
        assert_eq!(rail_target(1180.0, None), RAIL_COMPACT_WIDTH);
    }

    #[test]
    fn chosen_rail_width_is_kept_within_limits_and_snaps_to_icons() {
        let wide = 1920.0;
        assert_eq!(rail_target(wide, Some(300.0)), 300.0);
        assert_eq!(rail_target(wide, Some(5000.0)), RAIL_MAX_WIDTH, "шире предела рейку не вытянуть");
        assert_eq!(rail_target(wide, Some(RAIL_COMPACT_BELOW)), RAIL_COMPACT_BELOW);
        // Уже порога подписей остаётся только полоса иконок, промежуточной ширины нет.
        assert_eq!(rail_target(wide, Some(RAIL_COMPACT_BELOW - 1.0)), RAIL_COMPACT_WIDTH);
        assert_eq!(rail_target(wide, Some(0.0)), RAIL_COMPACT_WIDTH);
    }

    #[test]
    fn chosen_rail_never_squeezes_the_content_below_its_minimum() {
        for width in [MIN_WINDOW_WIDTH, 1300.0, 1500.0, 1920.0] {
            let rail = rail_target(width, Some(RAIL_MAX_WIDTH));
            let side = side_panel_target(width, rail, None);
            let content = content_pane_rect(window(width, 800.0), rail, side);
            assert!(content.width() >= MIN_CONTENT_WIDTH - 1e-3, "{width}: контент {}", content.width());
        }
        assert_eq!(rail_target(MIN_WINDOW_WIDTH, Some(RAIL_MAX_WIDTH)), RAIL_COMPACT_WIDTH, "в самом узком окне рейка остаётся узкой");
    }

    #[test]
    fn chosen_side_panel_width_is_used_and_limited() {
        let rail = 272.0;
        let column = |wish| side_panel_target(2560.0, rail, wish);
        assert_eq!(column(Some(400.0)), 400.0 + 2.0 * PANE_HALF_GAP);
        assert_eq!(column(Some(9999.0)), SIDE_PANEL_RESIZE_MAX + 2.0 * PANE_HALF_GAP);
        assert_eq!(column(Some(10.0)), SIDE_PANEL_MIN_WIDTH + 2.0 * PANE_HALF_GAP, "уже минимума панель не бывает");
    }

    #[test]
    fn side_panel_gives_way_to_the_rail_and_to_the_player() {
        // Окно 1500: широкая рейка отбирает место, и правая панель сужается, а не сжимает содержимое.
        let narrow = side_panel_target(1500.0, 272.0, Some(480.0));
        let wide_rail = side_panel_target(1500.0, 420.0, Some(480.0));
        assert!(wide_rail < narrow, "чем шире рейка, тем уже панель: {wide_rail} против {narrow}");
        for rail in [88.0, 272.0, 420.0] {
            let side = side_panel_target(1500.0, rail, Some(480.0));
            if side > 0.0 {
                let content = content_pane_rect(window(1500.0, 800.0), rail, side);
                assert!(content.width() >= MIN_CONTENT_WIDTH - 1e-3, "рейка {rail}: контент {}", content.width());
            }
        }
        // Совсем широкая рейка не прячет панель: та остаётся самой узкой (рейка при этом сама уступает, см. `rail_target`).
        assert_eq!(side_panel_target(1500.0, 420.0 + 300.0, Some(480.0)), SIDE_PANEL_MIN_WIDTH + 2.0 * PANE_HALF_GAP);
    }

    #[test]
    fn rail_handle_sits_in_the_middle_of_the_gap_over_the_full_height() {
        let full = window(1600.0, 900.0);
        for rail in [88.0, 232.0, 400.0] {
            let handle = rail_handle_rect(full, rail);
            let panel = glass_rail_rect(full, rail);
            let content = content_pane_rect(full, rail, 0.0);
            // Ровно посередине между краем рейки и краем содержимого.
            assert!((handle.center().x - (panel.right() + content.left()) / 2.0).abs() < 1e-3);
            assert_eq!((handle.top(), handle.bottom()), (panel.top(), panel.bottom()));
            assert!((handle.width() - HANDLE_HIT).abs() < 1e-3);
            assert!((rail_width_at(full, handle.center().x) - rail).abs() < 1e-3, "обратный расчёт даёт ту же ширину");
        }
    }

    #[test]
    fn side_handle_sits_in_the_middle_of_the_gap_over_the_full_height() {
        let full = window(1600.0, 900.0);
        for panel_width in [272.0, 340.0, 480.0] {
            let side = panel_width + 2.0 * PANE_HALF_GAP;
            let handle = side_handle_rect(full, side);
            let panel = side_panel_rect(full, side);
            let content = content_pane_rect(full, 272.0, side);
            assert!((handle.center().x - (content.right() + panel.left()) / 2.0).abs() < 1e-3);
            assert_eq!((handle.top(), handle.bottom()), (panel.top(), panel.bottom()));
            assert!((side_panel_width_at(full, handle.center().x) - panel_width).abs() < 1e-3, "обратный расчёт даёт ту же ширину");
        }
    }
}
