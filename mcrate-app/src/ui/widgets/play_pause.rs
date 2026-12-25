//! Значок паузы и воспроизведения с превращением одного в другой (Material 3).
//!
//! Две полоски паузы поворачиваются на 90° против часовой стрелки, сходятся и становятся треугольником; обратно
//! то же задом наперёд. Наклона с перелётом, как в оригинале, нет. Размеры сняты с видео, в долях высоты паузы.

use egui::{Color32, Id, Pos2, Shape, Stroke, Ui, Vec2, pos2, vec2};

/// Длительность превращения, с.
const DURATION: f32 = 0.17;
/// Скругление вершин в долях высоты паузы.
const ROUNDING: f32 = 0.13;
/// Половина зазора между полосками паузы и доля пути, на которой он закрывается.
const HALF_GAP: f32 = 0.09;
const MERGED_AT: f32 = 0.75;
/// Отрезков в скруглении одной вершины.
const CORNER_STEPS: usize = 6;
/// Точки контура ближе этого (доли высоты) считаются одной.
const SAME_POINT: f32 = 0.002;

/// Правая полоска и верхняя половина треугольника, по часовой стрелке. Треугольник записан до поворота на 90°:
/// вершиной вниз.
const PAUSE: [(f32, f32); 4] = [(HALF_GAP, -0.5), (0.39, -0.5), (0.39, 0.5), (HALF_GAP, 0.5)];
const PLAY: [(f32, f32); 4] = [(0.0, -0.40), (0.545, -0.40), (0.0, 0.50), (0.0, 0.50)];

/// Вершины правой половины при доле пути `p` (0 пауза, 1 треугольник), ещё без поворота.
fn half(p: f32) -> [Vec2; 4] {
    let gap = HALF_GAP * (1.0 - p / MERGED_AT).max(0.0);
    std::array::from_fn(|i| {
        let (from, to) = (PAUSE[i], PLAY[i]);
        let mut x = from.0 + (to.0 - from.0) * p;
        if i == 0 || i == 3 {
            x = gap;
        }
        vec2(x, from.1 + (to.1 - from.1) * p)
    })
}

/// Контуры значка: две полоски, а после слияния один четырёхугольник (иначе на стыке были бы выемки).
fn outlines(p: f32) -> Vec<Vec<Vec2>> {
    let right = half(p);
    // Левая полоска зеркальна правой; порядок вершин снова по часовой стрелке.
    let left = [1, 0, 3, 2].map(|i| vec2(-right[i].x, right[i].y));
    if p >= MERGED_AT {
        vec![vec![left[0], right[1], right[2], left[3]]]
    } else {
        vec![left.to_vec(), right.to_vec()]
    }
}

/// Выпуклый многоугольник со скруглёнными вершинами. Совпавшие вершины считаются одной.
/// Координаты в долях высоты значка: от этого зависит `SAME_POINT`.
pub(super) fn rounded(points: &[Vec2], radius: f32) -> Vec<Vec2> {
    let mut unique: Vec<Vec2> = Vec::with_capacity(points.len());
    for &point in points {
        if unique.iter().all(|&other| (other - point).length() > radius * 0.25) {
            unique.push(point);
        }
    }
    let count = unique.len();
    let mut outline = Vec::with_capacity(count * (CORNER_STEPS + 1));
    for i in 0..count {
        let corner = unique[i];
        let (to_prev, to_next) = (unique[(i + count - 1) % count] - corner, unique[(i + 1) % count] - corner);
        let (a, b) = (to_prev.normalized(), to_next.normalized());
        let half_angle = a.dot(b).clamp(-1.0, 1.0).acos() * 0.5;
        let cut = (radius / half_angle.tan().max(0.05)).min(to_prev.length() * 0.5).min(to_next.length() * 0.5);
        let (start, end) = (corner + a * cut, corner + b * cut);
        for step in 0..=CORNER_STEPS {
            let t = step as f32 / CORNER_STEPS as f32;
            outline.push(start * ((1.0 - t) * (1.0 - t)) + corner * (2.0 * t * (1.0 - t)) + end * (t * t));
        }
    }
    // На короткой стороне срезы соседних вершин сходятся в её середине и дают двойную точку,
    // а на отрезке нулевой длины сглаживание egui ломается.
    outline.dedup_by(|a, b| (*a - *b).length() < SAME_POINT);
    if outline.len() > 1 && (outline[0] - outline[outline.len() - 1]).length() < SAME_POINT {
        outline.pop();
    }
    outline
}

/// Рисует значок в `center`: `height` высота паузы, `playing_icon` что показывать: `true` треугольник.
pub(super) fn paint(ui: &Ui, id: Id, (center, height): (Pos2, f32), (play, still): (bool, bool), color: Color32) {
    let time = if still { 0.0 } else { DURATION };
    let linear = ui.ctx().animate_value_with_time(id.with("play_pause"), if play { 1.0 } else { 0.0 }, time);
    let p = linear * linear * (3.0 - 2.0 * linear);
    let (sin, cos) = (p * std::f32::consts::FRAC_PI_2).sin_cos();
    for points in outlines(p) {
        let outline = rounded(&points, ROUNDING).into_iter().map(|v| {
            // Поворот против часовой стрелки на экране (ось y вниз).
            center + vec2(v.x * cos + v.y * sin, -v.x * sin + v.y * cos) * height
        });
        ui.painter().add(Shape::convex_polygon(outline.map(|v: Pos2| pos2(v.x, v.y)).collect(), color, Stroke::NONE));
    }
}
