//! Значки «вперёд» и «назад» с анимацией по нажатию (Material 3).
//!
//! Треугольник уезжает в полоску и уменьшается, а с другой стороны вырастает новый, с небольшим перелётом по размеру.
//! Полоска стоит на месте. «Назад» это зеркало «вперёд». Кадры и размеры сняты с видео (60 кадров в секунду).

use super::play_pause::rounded;
use egui::{Color32, Id, Pos2, Rect, Shape, Stroke, Ui, Vec2, vec2};

/// Высота полоски на видео, px: в ней записаны сдвиги в таблицах ниже.
const VIDEO_HEIGHT: f32 = 63.4;
/// Частота кадров видео: один шаг таблицы это один кадр.
const VIDEO_FPS: f32 = 60.0;

/// Центр треугольника в покое. Здесь и ниже доли высоты значка, ноль в центре значка, рисунок «вперёд».
const REST_X: f32 = -0.15;
/// Треугольник относительно своего центра: левая сторона, острая вершина и половина высоты (до скругления).
const TRI_LEFT: f32 = -0.35;
const TRI_TIP: f32 = 0.424;
const TRI_HALF_HEIGHT: f32 = 0.558;
/// Скругление вершин треугольника.
const TRI_ROUNDING: f32 = 0.129;
/// Левый и правый край полоски и скругление её углов.
const BAR_LEFT: f32 = 0.341;
const BAR_RIGHT: f32 = 0.5;
const BAR_ROUNDING: f32 = 0.097;

/// Уходящий треугольник по кадрам: сдвиг от покоя (px видео) и размер. После последнего кадра он скрыт за полоской.
const OUTGOING: [[f32; 2]; 14] = [
    [0.0, 1.0],
    [0.5, 1.0],
    [2.3, 0.97],
    [3.3, 0.95],
    [5.0, 0.92],
    [8.4, 0.91],
    [11.8, 0.87],
    [14.3, 0.80],
    [18.1, 0.74],
    [22.4, 0.67],
    [27.0, 0.60],
    [31.4, 0.53],
    [35.7, 0.47],
    [39.0, 0.43],
];
/// Новый треугольник по кадрам: сдвиг от покоя (px видео), размер и непрозрачность. Последний кадр это покой.
const INCOMING: [[f32; 3]; 23] = [
    [-22.6, 0.27, 0.0],
    [-22.6, 0.27, 0.0],
    [-22.6, 0.27, 0.0],
    [-22.6, 0.27, 0.0],
    [-22.6, 0.27, 0.2],
    [-21.6, 0.32, 0.4],
    [-20.1, 0.35, 0.6],
    [-18.1, 0.41, 0.8],
    [-15.1, 0.48, 1.0],
    [-12.1, 0.585, 1.0],
    [-8.1, 0.71, 1.0],
    [-4.1, 0.83, 1.0],
    [0.4, 0.95, 1.0],
    [2.4, 1.035, 1.0],
    [4.4, 1.053, 1.0],
    [3.8, 1.05, 1.0],
    [3.4, 1.04, 1.0],
    [2.9, 1.04, 1.0],
    [2.4, 1.035, 1.0],
    [2.3, 1.03, 1.0],
    [1.8, 1.0, 1.0],
    [1.7, 1.0, 1.0],
    [0.0, 1.0, 1.0],
];

/// Значения таблицы в дробном кадре `frame`, не раньше первой и не позже последней строки.
fn sample<const N: usize>(table: &[[f32; N]], frame: f32) -> [f32; N] {
    let last = table.len() - 1;
    let frame = frame.clamp(0.0, last as f32);
    let index = frame.floor() as usize;
    let (from, to) = (table[index], table[(index + 1).min(last)]);
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * (frame - index as f32))
}

/// Скруглённый треугольник (по часовой стрелке) со сдвигом `shift` от покоя (px видео) и размером `size`.
fn triangle(shift: f32, size: f32) -> Vec<Vec2> {
    let center = vec2(REST_X + shift / VIDEO_HEIGHT, 0.0);
    let corners = [(TRI_LEFT, -TRI_HALF_HEIGHT), (TRI_TIP, 0.0), (TRI_LEFT, TRI_HALF_HEIGHT)];
    let points = corners.map(|(x, y)| center + vec2(x, y) * size);
    rounded(&points, TRI_ROUNDING * size)
}

/// Скруглённая полоска, по часовой стрелке.
fn bar() -> Vec<Vec2> {
    let corners = [vec2(BAR_LEFT, -0.5), vec2(BAR_RIGHT, -0.5), vec2(BAR_RIGHT, 0.5), vec2(BAR_LEFT, 0.5)];
    rounded(&corners, BAR_ROUNDING)
}

/// Сколько кадров видео прошло после нажатия; `None`, если анимация не идёт.
fn running_frame(ui: &Ui, id: Id, clicked: bool) -> Option<f32> {
    let now = ui.input(|input| input.time);
    if clicked {
        ui.ctx().data_mut(|data| data.insert_temp(id, now));
    }
    let start = ui.ctx().data(|data| data.get_temp::<f64>(id))?;
    let frame = (now - start) as f32 * VIDEO_FPS;
    (frame < (INCOMING.len() - 1) as f32).then_some(frame)
}

/// Рисует значок в `center` высотой `height`. `forward`: «вперёд», иначе «назад»; `clicked` запускает анимацию,
/// `still` её отключает (меньше движения).
pub(super) fn paint(ui: &Ui, id: Id, (center, height): (Pos2, f32), (forward, clicked, still): (bool, bool, bool), color: Color32) {
    let frame = running_frame(ui, id.with("skip"), clicked && !still);
    let side = if forward { 1.0 } else { -1.0 };
    let fill = |painter: &egui::Painter, points: Vec<Vec2>, color: Color32| {
        let mut screen: Vec<Pos2> = points.into_iter().map(|v| center + vec2(v.x * side, v.y) * height).collect();
        // Зеркало меняет обход на обратный, а сглаживанию egui нужен порядок по часовой стрелке.
        if !forward {
            screen.reverse();
        }
        painter.add(Shape::convex_polygon(screen, color, Stroke::NONE));
    };
    let painter = ui.painter();
    fill(painter, bar(), color);
    let Some(frame) = frame else {
        fill(painter, triangle(0.0, 1.0), color);
        return;
    };
    if frame <= (OUTGOING.len() - 1) as f32 {
        // Уходящий треугольник не должен выглядывать с внешней стороны полоски.
        let edge = center.x + side * BAR_RIGHT * height;
        let clip = if forward { Rect::everything_left_of(edge) } else { Rect::everything_right_of(edge) };
        let [shift, size] = sample(&OUTGOING, frame);
        fill(&painter.with_clip_rect(clip), triangle(shift, size), color);
    }
    let [shift, size, alpha] = sample(&INCOMING, frame);
    if alpha > 0.0 {
        fill(painter, triangle(shift, size), color.gamma_multiply(alpha));
    }
    ui.ctx().request_repaint();
}
