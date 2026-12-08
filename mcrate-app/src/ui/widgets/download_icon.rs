//! Анимация скачивания на обложке строки и кнопке массовой загрузки коллекции.
//!
//! Сначала стрелка падает в лоток. Если скачивание идёт дольше `SPIN_DELAY_SECS`, лоток под стрелкой плавно
//! загибается в незамкнутое кольцо вокруг неё и начинает вращаться. После конца загрузки значок гаснет.
//! При «уменьшении движения» кольцо появляется сразу и стоит на месте.
//!
//! Кнопка коллекции устроена иначе, лотка у неё нет: в покое стрелка стоит по центру замкнутого круга. Клик опускает
//! стрелку по кривой и возвращает; затем, пока идёт загрузка, круг плавно разрывается (в нём появляется и растёт
//! просвет) и начинает вращаться вокруг стрелки. Когда загрузка кончилась, просвет так же плавно закрывается обратно.
//! При наведении во время загрузки в крестик превращается только стрелка.
//!
//! Лоток и кольцо обложки это одна ломаная: у каждой точки есть доля пути `u` (0..1), и при превращении точка едет по
//! прямой от своего места в лотке к своему месту на кольце.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};

use crate::controller::{DOWNLOAD_ICON_DROP, DOWNLOAD_ICON_FADE, DownloadVisual};
use crate::theme::{Theme, with_alpha};
use crate::ui::anim::{EMPHASIZED_DECELERATE, STANDARD, cubic_bezier};

/// Сколько секунд скачивание должно длиться, чтобы лоток превратился в кольцо.
const SPIN_DELAY_SECS: f32 = 1.0;
/// Длина превращения лотка в кольцо, с. За это же время вращение разгоняется.
const MORPH_SECS: f32 = 0.5;
/// Один оборот кольца, с.
const LAP_SECS: f32 = 1.1;
/// Сторона значка, доля стороны обложки.
const ICON_RATIO: f32 = 0.52;
/// Радиус кольца, доля стороны значка.
const RING_RADIUS: f32 = 0.56;
/// Дуга кольца в радианах (285°): без разрыва вращения не было бы видно.
const RING_SWEEP: f32 = TAU * 285.0 / 360.0;
/// Половина ширины лотка, высота его верха и низа от центра, доли стороны значка.
const TRAY_HALF_WIDTH: f32 = 0.34;
const TRAY_TOP: f32 = 0.06;
const TRAY_BOTTOM: f32 = 0.34;
/// На столько ниже центра значка лежит середина упавшей стрелки; в кольце она поднята в самый центр.
const ARROW_OFF_CENTER: f32 = 0.065;
/// На сколько равных отрезков делим ломаную.
const SEGMENTS: usize = 48;
/// На сколько отрезков делим круг кнопки: целый круг должен быть гладким.
const BUTTON_RING_SEGMENTS: usize = 72;
/// Сторона значка кнопки массовой загрузки, px: по размеру он близок к глифам `Icon::Download` соседних кнопок.
const BUTTON_ICON_SIZE: f32 = 30.0;
/// Радиус круга кнопки, доля стороны значка: круг охватывает стрелку с запасом на толщину линии.
const BUTTON_RING_RADIUS: f32 = 0.46;
/// Высота острия, когда стрелка стоит ровно в центре круга (середина стрелки совпадает с центром).
const BUTTON_CENTERED_TIP: f32 = ARROW_LENGTH / 2.0;
/// На сколько стрелка опускается при нажатии, доля стороны значка. Меньше, чем зазор до круга, чтобы не задеть его.
const BUTTON_DIP: f32 = 0.13;
/// Время падения стрелки при нажатии, с.
const BUTTON_DROP_SECS: f32 = 0.22;
/// Время возврата стрелки на место, с.
const BUTTON_RETURN_SECS: f32 = 0.26;
/// Вся анимация нажатия, с: после неё кольцо вправе раскрыться.
pub(crate) const BUTTON_PRESS_SECS: f32 = BUTTON_DROP_SECS + BUTTON_RETURN_SECS;
/// Время, за которое круг размыкается в кольцо с просветом и обратно смыкается, с.
const BUTTON_RING_SECS: f32 = 0.4;
/// Время превращения стрелки в крестик и обратно, с.
const BUTTON_CROSS_SECS: f32 = 0.18;
/// Половина размаха крестика по каждой оси, доля стороны значка: крестик целиком лежит внутри кольца.
const BUTTON_CROSS_HALF: f32 = 0.17;
/// Длина стрелки от верха стебля до острия и вылет её «усов» вбок и вверх, доли стороны значка.
const ARROW_LENGTH: f32 = 0.43;
const ARROW_HEAD: f32 = 0.20;

/// Затемнение обложки и значок скачивания.
pub(super) fn paint_download_overlay(ui: &Ui, theme: &Theme, cover: Rect, radius: f32, download: DownloadVisual) {
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(download.started_at).as_secs_f32();
    let finished = download.finished_at.map(|at| at.saturating_duration_since(download.started_at).as_secs_f32());
    let reduce = theme.settings.reduce_motion;
    let drop = if reduce { 1.0 } else { (elapsed / DOWNLOAD_ICON_DROP.as_secs_f32()).clamp(0.0, 1.0) };
    let ring = RingState::at(elapsed, finished, reduce);
    request_next_frame(ui, download, elapsed, reduce);
    ui.painter().rect_filled(cover, radius, Color32::from_black_alpha(super::track_row::COVER_SCRIM_ALPHA));
    let icon = IconPaint { center: cover.center(), size: cover.height() * ICON_RATIO, alpha: fade_alpha(download, now) };
    icon.paint(ui, drop, ring);
}

/// Прозрачность значка: 1, пока идёт загрузка и падает стрелка, потом гаснет до 0.
fn fade_alpha(download: DownloadVisual, now: Instant) -> f32 {
    let Some(finished_at) = download.finished_at else { return 1.0 };
    let fade_start = (download.started_at + DOWNLOAD_ICON_DROP).max(finished_at);
    (1.0 - now.saturating_duration_since(fade_start).as_secs_f32() / DOWNLOAD_ICON_FADE.as_secs_f32()).clamp(0.0, 1.0)
}

/// Просит следующий кадр: пока что-то движется, сразу; пока ждём начала кольца, к этому моменту.
fn request_next_frame(ui: &Ui, download: DownloadVisual, elapsed: f32, reduce_motion: bool) {
    let falling = elapsed < DOWNLOAD_ICON_DROP.as_secs_f32() && !reduce_motion;
    let spinning = elapsed >= SPIN_DELAY_SECS && !reduce_motion;
    if falling || spinning || download.finished_at.is_some() {
        ui.ctx().request_repaint();
    } else if elapsed < SPIN_DELAY_SECS {
        ui.ctx().request_repaint_after(Duration::from_secs_f32(SPIN_DELAY_SECS - elapsed));
    }
}

/// Насколько лоток превратился в кольцо и куда оно повёрнуто.
#[derive(Clone, Copy, PartialEq, Debug)]
struct RingState {
    /// 0 = лоток, 1 = кольцо.
    morph: f32,
    /// Поворот кольца по часовой стрелке, радианы.
    turn: f32,
}

impl RingState {
    /// `elapsed`: секунд от начала скачивания; `finished`: на какой секунде оно закончилось.
    /// Скачивание, уложившееся в `SPIN_DELAY_SECS`, остаётся с лотком.
    fn at(elapsed: f32, finished: Option<f32>, reduce_motion: bool) -> Self {
        let since = elapsed - SPIN_DELAY_SECS;
        if since <= 0.0 || finished.is_some_and(|at| at <= SPIN_DELAY_SECS) {
            return Self { morph: 0.0, turn: 0.0 };
        }
        if reduce_motion {
            return Self { morph: 1.0, turn: 0.0 };
        }
        let speed = TAU / LAP_SECS;
        // Разгон с нуля за время превращения, дальше ровное вращение: угол и скорость без скачков.
        let turn = if since < MORPH_SECS { speed * since * since / (2.0 * MORPH_SECS) } else { speed * (since - MORPH_SECS / 2.0) };
        Self { morph: cubic_bezier(STANDARD, since / MORPH_SECS), turn: turn % TAU }
    }
}

/// Где и каким рисуется значок.
#[derive(Clone, Copy)]
struct IconPaint {
    center: Pos2,
    size: f32,
    alpha: f32,
}

impl IconPaint {
    fn paint(self, ui: &Ui, drop: f32, ring: RingState) {
        let color = with_alpha(Color32::WHITE, (255.0 * self.alpha).round() as u8);
        let stroke = Stroke::new((self.size * 0.085).max(1.5), color);
        ui.painter().add(Shape::line(base_points(self.center, self.size, ring), stroke));
        self.paint_arrow(ui, stroke, drop, ring.morph);
    }

    /// Стрелка падает строго по вертикали по кубической траектории; при появлении кольца поднимается в его центр.
    fn paint_arrow(self, ui: &Ui, stroke: Stroke, drop: f32, morph: f32) {
        let Self { center, size, .. } = self;
        let t = cubic_bezier(EMPHASIZED_DECELERATE, drop);
        // Высоты острия (доли значка): старт и две опорные точки кривой Безье, конец.
        let [start, a, b, end] = [-0.50, -0.30, -0.08, 0.15];
        let u = 1.0 - t;
        let fall = u * u * u * start + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * end;
        let tip = pos2(center.x, center.y + size * (fall + ARROW_OFF_CENTER * morph));
        let painter = ui.painter();
        painter.line_segment([tip - vec2(0.0, size * ARROW_LENGTH), tip], stroke);
        painter.line_segment([pos2(center.x - size * ARROW_HEAD, tip.y - size * ARROW_HEAD), tip], stroke);
        painter.line_segment([tip, pos2(center.x + size * ARROW_HEAD, tip.y - size * ARROW_HEAD)], stroke);
    }
}

/// Что сейчас происходит с кнопкой массовой загрузки.
#[derive(Clone, Copy)]
pub(crate) struct LikedButtonState {
    /// Когда нажали кнопку (запуск анимации нажатия); `None`, если нажатия не было.
    pub(crate) pressed_at: Option<Instant>,
    /// Идёт ли скачивание.
    pub(crate) active: bool,
    /// Наведён ли курсор: во время скачивания стрелка превращается в крестик отмены.
    pub(crate) hovered: bool,
}

/// Смещение стрелки при нажатии, 0..1 от `BUTTON_DIP`: вниз по кривой замедления, назад по стандартной кривой.
fn press_dip(elapsed: f32) -> f32 {
    if elapsed < BUTTON_DROP_SECS {
        cubic_bezier(EMPHASIZED_DECELERATE, elapsed / BUTTON_DROP_SECS)
    } else {
        1.0 - cubic_bezier(STANDARD, (elapsed - BUTTON_DROP_SECS) / BUTTON_RETURN_SECS)
    }
}

/// Высота острия стрелки кнопки (доля стороны значка от центра): стрелка стоит по центру круга, а при нажатии на `dip`
/// (0..1) опускается на `BUTTON_DIP`.
fn button_tip(dip: f32) -> f32 {
    BUTTON_CENTERED_TIP + BUTTON_DIP * dip
}

/// Рисует кнопку коллекции: стрелка по центру замкнутого круга, без подложки.
/// Клик: стрелка падает и возвращается. Затем, пока идёт загрузка, круг разрывается и вращается вокруг стрелки.
/// Наведение во время загрузки превращает в крестик только стрелку, кольцо не трогается.
pub(crate) fn paint_liked_download_button(ui: &Ui, theme: &Theme, rect: Rect, state: LikedButtonState) {
    let reduce = theme.settings.reduce_motion;
    let id = ui.id().with(rect.min.x.to_bits()).with(rect.min.y.to_bits());
    let elapsed = state.pressed_at.map(|at| Instant::now().saturating_duration_since(at).as_secs_f32());
    let pressing = !reduce && elapsed.is_some_and(|e| e < BUTTON_PRESS_SECS);
    let dip = if pressing { press_dip(elapsed.unwrap_or(0.0)) } else { 0.0 };

    // Круг ждёт конца нажатия; смыкается плавно, а не прыжком, когда загрузка кончилась или отменена.
    let ring_wanted = state.active && !pressing;
    let ring_raw = if reduce { f32::from(u8::from(ring_wanted)) } else { ui.ctx().animate_bool_with_time(id.with("ring"), ring_wanted, BUTTON_RING_SECS) };
    let ring = cubic_bezier(STANDARD, ring_raw);
    let cross_wanted = state.active && state.hovered;
    let cross_raw = ui.ctx().animate_bool_with_time(id.with("cross"), cross_wanted, BUTTON_CROSS_SECS);
    let cross = cubic_bezier(STANDARD, cross_raw);

    // Кольцо крутится от часов, а не от начала загрузки: так оно не дёргается при повторном появлении.
    let turn = if reduce { 0.0 } else { (ui.input(|i| i.time) as f32 * TAU / LAP_SECS) % TAU };
    let size = BUTTON_ICON_SIZE;
    let stroke = Stroke::new((size * 0.085).max(1.5), theme.palette.on_surface);
    let points = button_ring_points(rect.center(), size, ring, turn);
    paint_polyline_with_caps(ui, &points, stroke);
    paint_button_arrow(ui, rect.center(), size, button_tip(dip), cross, stroke);

    if pressing || (ring > 0.0 && !reduce) {
        ui.ctx().request_repaint();
    }
}

/// Стрелка кнопки и её превращение в крестик: `cross` = 0 стрелка, 1 крестик с центром в середине стрелки.
/// Стебель становится диагональю «\», «усы» распрямляются в диагональ «/».
fn paint_button_arrow(ui: &Ui, center: Pos2, size: f32, tip_y: f32, cross: f32, stroke: Stroke) {
    let tip = pos2(center.x, center.y + size * tip_y);
    let top = tip - vec2(0.0, size * ARROW_LENGTH);
    let mid = top.lerp(tip, 0.5);
    let head = size * ARROW_HEAD;
    let reach = size * BUTTON_CROSS_HALF;
    let stem = [top.lerp(mid + vec2(-reach, -reach), cross), tip.lerp(mid + vec2(reach, reach), cross)];
    let chevron = [
        pos2(center.x - head, tip.y - head).lerp(mid + vec2(-reach, reach), cross),
        tip.lerp(mid, cross),
        pos2(center.x + head, tip.y - head).lerp(mid + vec2(reach, -reach), cross),
    ];
    paint_polyline_with_caps(ui, &stem, stroke);
    paint_polyline_with_caps(ui, &chevron, stroke);
}

/// Ломаная со скруглёнными концами: у стандартной линии egui концы плоские, а глифы приложения скруглены.
fn paint_polyline_with_caps(ui: &Ui, points: &[Pos2], stroke: Stroke) {
    let painter = ui.painter();
    painter.add(Shape::line(points.to_vec(), stroke));
    for end in [points.first(), points.last()].into_iter().flatten() {
        painter.circle_filled(*end, stroke.width / 2.0, stroke.color);
    }
}

/// Круг кнопки радиуса `BUTTON_RING_RADIUS`: при `ring` = 0 замкнут, при 1 это кольцо с просветом `RING_SWEEP` (дуга
/// сужается от полного оборота, и концы расходятся от верхней точки), `turn` поворачивает всё кольцо вместе с просветом.
fn button_ring_points(center: Pos2, size: f32, ring: f32, turn: f32) -> Vec<Pos2> {
    let sweep = TAU + (RING_SWEEP - TAU) * ring;
    (0..=BUTTON_RING_SEGMENTS)
        .map(|i| {
            let u = i as f32 / BUTTON_RING_SEGMENTS as f32;
            let angle = FRAC_PI_2 + sweep * (0.5 - u) + turn; // ось y смотрит вниз: π/2 это низ
            center + vec2(angle.cos(), angle.sin()) * (size * BUTTON_RING_RADIUS)
        })
        .collect()
}

/// Точки ломаной под стрелкой: от левого верхнего конца через низ к правому.
fn base_points(center: Pos2, size: f32, ring: RingState) -> Vec<Pos2> {
    path_stops().into_iter().map(|u| tray_point(center, size, u).lerp(ring_point(center, size, u, ring.turn), ring.morph)).collect()
}

/// Доли пути, в которых ставим точки: равномерно плюс ровно два угла лотка (иначе они срезались бы).
fn path_stops() -> Vec<f32> {
    let leg = TRAY_BOTTOM - TRAY_TOP;
    let corner = leg / (2.0 * leg + 2.0 * TRAY_HALF_WIDTH);
    let mut stops: Vec<f32> = (0..=SEGMENTS).map(|i| i as f32 / SEGMENTS as f32).chain([corner, 1.0 - corner]).collect();
    stops.sort_by(f32::total_cmp);
    stops
}

/// Точка лотка на доле пути `u`.
fn tray_point(center: Pos2, size: f32, u: f32) -> Pos2 {
    let (leg, width) = (TRAY_BOTTOM - TRAY_TOP, 2.0 * TRAY_HALF_WIDTH);
    let s = u * (2.0 * leg + width);
    let (x, y) = if s < leg {
        (-TRAY_HALF_WIDTH, TRAY_TOP + s)
    } else if s < leg + width {
        (-TRAY_HALF_WIDTH + (s - leg), TRAY_BOTTOM)
    } else {
        (TRAY_HALF_WIDTH, TRAY_BOTTOM - (s - leg - width))
    };
    center + vec2(x, y) * size
}

/// Точка кольца на доле пути `u`: середина пути внизу, концы сходятся к разрыву наверху.
fn ring_point(center: Pos2, size: f32, u: f32, turn: f32) -> Pos2 {
    ring_point_r(center, RING_RADIUS * size, u, turn)
}

/// То же кольцо, но с радиусом в пикселях: кнопка берёт свой радиус.
fn ring_point_r(center: Pos2, radius: f32, u: f32, turn: f32) -> Pos2 {
    let angle = FRAC_PI_2 + RING_SWEEP * (0.5 - u) + turn; // ось y смотрит вниз: π/2 это низ
    center + vec2(angle.cos(), angle.sin()) * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: Pos2 = pos2(24.0, 24.0);
    const SIZE: f32 = 25.0;

    #[test]
    fn quick_download_keeps_the_tray() {
        assert_eq!(RingState::at(0.9, None, false).morph, 0.0);
        assert_eq!(RingState::at(1.15, Some(0.8), false).morph, 0.0);
    }

    #[test]
    fn long_download_turns_into_a_spinning_ring() {
        let middle = RingState::at(SPIN_DELAY_SECS + MORPH_SECS / 2.0, None, false);
        assert!(middle.morph > 0.0 && middle.morph < 1.0);
        let a = RingState::at(2.0, None, false);
        let b = RingState::at(2.1, None, false);
        assert_eq!(a.morph, 1.0);
        assert!(a.turn != b.turn);
    }

    #[test]
    fn animation_has_no_jumps() {
        let frame = |i: u16| base_points(CENTER, SIZE, RingState::at(f32::from(i) / 120.0, None, false));
        for i in 0..600 {
            for (a, b) in frame(i).iter().zip(frame(i + 1)) {
                assert!(a.distance(b) < 2.0, "скачок точки в кадре {i}");
            }
        }
    }

    #[test]
    fn reduced_motion_shows_a_still_ring() {
        assert_eq!(RingState::at(3.0, None, true), RingState { morph: 1.0, turn: 0.0 });
    }

    #[test]
    fn tray_keeps_its_corners_and_ring_is_round() {
        let tray = base_points(CENTER, SIZE, RingState { morph: 0.0, turn: 0.0 });
        let corner = CENTER + vec2(-TRAY_HALF_WIDTH, TRAY_BOTTOM) * SIZE;
        assert!(tray.iter().any(|p| p.distance(corner) < 0.01));
        for p in base_points(CENTER, SIZE, RingState { morph: 1.0, turn: 1.0 }) {
            assert!((p.distance(CENTER) - RING_RADIUS * SIZE).abs() < 0.01);
        }
    }

    #[test]
    fn button_arrow_dips_and_returns_to_rest() {
        assert_eq!(press_dip(0.0), 0.0);
        assert!((press_dip(BUTTON_DROP_SECS) - 1.0).abs() < 1e-3);
        assert!(press_dip(BUTTON_PRESS_SECS).abs() < 1e-3);
        assert_eq!(button_tip(0.0), BUTTON_CENTERED_TIP);
    }

    #[test]
    fn button_arrow_is_centered_in_the_circle() {
        // Середина стрелки (острие минус полдлины) совпадает с центром круга.
        assert!((button_tip(0.0) - ARROW_LENGTH / 2.0).abs() < 1e-6);
    }

    #[test]
    fn button_dip_stays_inside_the_circle() {
        // Острие упавшей стрелки не доходит до круга: запас на половину толщины линии (0,085 стороны) и ещё немного.
        assert!(BUTTON_CENTERED_TIP + BUTTON_DIP < BUTTON_RING_RADIUS - 0.085);
    }

    #[test]
    fn button_circle_is_round_at_every_stage() {
        for ring in [0.0, 0.3, 1.0] {
            for p in button_ring_points(CENTER, SIZE, ring, 0.7) {
                assert!((p.distance(CENTER) - BUTTON_RING_RADIUS * SIZE).abs() < 0.01);
            }
        }
    }

    #[test]
    fn button_circle_is_closed_at_rest_and_breaks_open() {
        let closed = button_ring_points(CENTER, SIZE, 0.0, 0.3);
        assert!(closed[0].distance(closed[closed.len() - 1]) < 1e-3, "в покое круг замкнут");
        let mut gap = 0.0;
        for ring in (0..=20).map(|i| i as f32 / 20.0) {
            let points = button_ring_points(CENTER, SIZE, ring, 0.3);
            let now = points[0].distance(points[points.len() - 1]);
            assert!(now >= gap - 1e-3, "просвет только растёт, а не дёргается");
            gap = now;
        }
        assert!(gap > BUTTON_RING_RADIUS * SIZE, "в конце между концами заметный просвет");
    }

    #[test]
    fn button_circle_has_no_jumps_while_breaking() {
        let frame = |i: u16| button_ring_points(CENTER, SIZE, f32::from(i) / 60.0, 0.3);
        for i in 0..60 {
            for (a, b) in frame(i).iter().zip(frame(i + 1)) {
                assert!(a.distance(b) < 2.0, "скачок точки в кадре {i}");
            }
        }
    }
}
