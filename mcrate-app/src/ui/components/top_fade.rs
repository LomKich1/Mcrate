//! Затемнение у краёв списка: он уходит под шапку сверху и под плавающий плеер снизу и плавно растворяется в цвет панели.

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Painter, Rect, Shape, pos2};

/// Число полос градиента. Столько отрезков хватает, чтобы переход выглядел гладким без видимых ступеней.
const FADE_STEPS: usize = 12;

/// Непрозрачность затемнения на доле пути `t` от верха (0.0) к низу (1.0): сверху полностью цвет панели, снизу ничего.
/// Кривая сглажена (smoothstep), поэтому у нижней кромки нет заметной границы, а строки исчезают плавно.
fn fade_alpha(t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    let eased = t * t * (3.0 - 2.0 * t);
    ((1.0 - eased) * 255.0).round() as u8
}

/// Рисует в `rect` вертикальный градиент цвета `color`: сверху непрозрачный, к низу прозрачный. Верхние `solid` px
/// закрашены целиком (место под шапкой, где строки не должны просвечивать), градиент идёт ниже них.
/// Вызывать после списка и до шапки: затемнение ложится на строки, а шапка остаётся поверх него.
pub(in crate::ui) fn top_fade(painter: &Painter, rect: Rect, color: Color32, solid: f32) {
    paint_fade(painter, rect, color, (false, solid));
}

/// Зеркало `top_fade`: сверху прозрачный, к низу непрозрачный. Для низа списка, где его перекрывает плавающий плеер.
pub(in crate::ui) fn bottom_fade(painter: &Painter, rect: Rect, color: Color32) {
    paint_fade(painter, rect, color, (true, 0.0));
}

/// Опорные точки затемнения: расстояние от плотного края и непрозрачность там. Первые `solid` px плотные, дальше градиент.
fn fade_stops(height: f32, solid: f32) -> Vec<(f32, u8)> {
    let solid = solid.clamp(0.0, height);
    let mut stops = vec![(0.0, u8::MAX)];
    if solid > 0.0 {
        stops.push((solid, u8::MAX));
    }
    for step in 1..=FADE_STEPS {
        let t = step as f32 / FADE_STEPS as f32;
        stops.push((solid + (height - solid) * t, fade_alpha(t)));
    }
    stops
}

/// Общий рисунок градиента. `(opaque_at_bottom, solid)`: плотная сторона внизу (иначе вверху) и сколько px у неё закрашено целиком.
fn paint_fade(painter: &Painter, rect: Rect, color: Color32, (opaque_at_bottom, solid): (bool, f32)) {
    if rect.height() <= 0.0 || rect.width() <= 0.0 {
        return;
    }
    let mut stops = fade_stops(rect.height(), solid);
    let mut mesh = Mesh::default();
    if opaque_at_bottom {
        stops.reverse(); // y должен расти от верха к низу
    }
    for (step, (offset, alpha)) in stops.into_iter().enumerate() {
        let y = if opaque_at_bottom { rect.bottom() - offset } else { rect.top() + offset };
        // Из неумноженного цвета: egui хранит премультиплицированный, и вершины так интерполируются верно.
        let tinted = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
        mesh.vertices.push(Vertex { pos: pos2(rect.left(), y), uv: WHITE_UV, color: tinted });
        mesh.vertices.push(Vertex { pos: pos2(rect.right(), y), uv: WHITE_UV, color: tinted });
        if step > 0 {
            let i = (step * 2) as u32;
            mesh.indices.extend_from_slice(&[i - 2, i - 1, i, i - 1, i + 1, i]);
        }
    }
    painter.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fade_is_opaque_on_top_and_clear_on_bottom() {
        assert_eq!(fade_alpha(0.0), 255);
        assert_eq!(fade_alpha(1.0), 0);
    }

    #[test]
    fn fade_never_gets_denser_towards_the_bottom() {
        let alphas: Vec<u8> = (0..=FADE_STEPS).map(|s| fade_alpha(s as f32 / FADE_STEPS as f32)).collect();
        assert!(alphas.windows(2).all(|pair| pair[0] >= pair[1]));
    }

    #[test]
    fn solid_part_is_opaque_and_gradient_follows_it() {
        let stops = fade_stops(100.0, 40.0);
        assert_eq!(stops[0], (0.0, 255));
        assert_eq!(stops[1], (40.0, 255), "плотная часть кончается на 40 px");
        assert_eq!(stops.last().copied(), Some((100.0, 0)));
        assert!(stops.windows(2).all(|pair| pair[0].0 <= pair[1].0 && pair[0].1 >= pair[1].1));
    }

    #[test]
    fn zero_solid_has_no_duplicate_stop() {
        let stops = fade_stops(50.0, 0.0);
        assert_eq!(stops[0], (0.0, 255));
        assert!(stops[1].0 > 0.0);
    }
}
