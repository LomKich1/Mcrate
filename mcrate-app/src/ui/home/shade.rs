//! Заливка скруглённой карточки одной сеткой. Две фигуры встык давали мерцающий шов, особенно при нажатии,
//! а у невысоких прямоугольников egui урезает радиус, и из-за карточки выглядывали острые углы.

use egui::{Color32, Mesh, Rect, Shape, Ui, pos2};

/// Шагов по высоте на каждое скругление.
const ARC_STEPS: usize = 16;
/// Горизонтальных полос в ровной части.
const BANDS: usize = 6;

/// Заливает скруглённый `rect` цветом `color(x, y)`. `stops`: вертикальные линии, где цвет меняет наклон (по возрастанию x).
pub(in crate::ui) fn fill(ui: &Ui, rect: Rect, radius: f32, stops: &[f32], color: impl Fn(f32, f32) -> Color32) {
    let half = 0.5 / ui.ctx().pixels_per_point();
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let mut ys: Vec<f32> = (0..=BANDS).map(|i| rect.top() + r + (rect.height() - 2.0 * r) * i as f32 / BANDS as f32).collect();
    for step in 0..ARC_STEPS {
        let inset = r * (1.0 - (std::f32::consts::FRAC_PI_2 * step as f32 / ARC_STEPS as f32).sin());
        ys.extend([rect.top() + inset, rect.bottom() - inset]);
    }
    ys.sort_by(f32::total_cmp);
    // Крайние ряды прозрачные: это сглаживание края в один пиксель.
    let mut rows: Vec<(f32, bool)> = vec![(rect.top() - half, false)];
    rows.extend(ys.iter().map(|y| (y.clamp(rect.top() + half, rect.bottom() - half), true)));
    rows.push((rect.bottom() + half, false));

    let mut mesh = Mesh::default();
    let stride = stops.len() as u32 + 4;
    for (row, &(y, solid)) in rows.iter().enumerate() {
        let inset = corner_inset(rect, r, y.clamp(rect.top(), rect.bottom()));
        let (left, right) = (rect.left() + inset, rect.right() - inset);
        let (from, to) = ((left + half).min(rect.center().x), (right - half).max(rect.center().x));
        let mut push = |x: f32, visible: bool| {
            mesh.colored_vertex(pos2(x, y), if visible { color(x, y) } else { Color32::TRANSPARENT });
        };
        push(left - half, false);
        push(from, solid);
        stops.iter().for_each(|x| push(x.clamp(from, to), solid));
        push(to, solid);
        push(right + half, false);
        if row > 0 {
            let below = row as u32 * stride;
            for i in 0..stride - 1 {
                let above = below - stride;
                mesh.add_triangle(above + i, above + i + 1, below + i);
                mesh.add_triangle(above + i + 1, below + i + 1, below + i);
            }
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// Насколько скругление отступает от боковой стороны на высоте `y`.
fn corner_inset(rect: Rect, r: f32, y: f32) -> f32 {
    let from_edge = (y - rect.top()).min(rect.bottom() - y);
    if from_edge >= r {
        return 0.0;
    }
    r - (r * r - (r - from_edge) * (r - from_edge)).max(0.0).sqrt()
}
