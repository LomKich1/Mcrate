//! Затемнение у краёв списка: он уходит под шапку сверху и под плавающий плеер снизу и плавно растворяется в цвет панели.

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Direction, Painter, Rect, Shape, pos2};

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
    paint_fade(painter, rect, color, (Direction::TopDown, solid), None);
}

/// Зеркало `top_fade`: сверху прозрачный, к низу непрозрачный. Для низа списка, где его перекрывает плавающий плеер.
pub(in crate::ui) fn bottom_fade(painter: &Painter, rect: Rect, color: Color32) {
    paint_fade(painter, rect, color, (Direction::BottomUp, 0.0), None);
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

/// Края панели возвращаются к исходным пикселям обоев, а не к однотонной заливке.
/// `image` задаёт текстуру и её UV для всего окна, а не для каждой полосы отдельно.
pub(crate) fn fade_to_wallpaper(
    ui: &egui::Ui, pane: Rect, window: Rect, image: Option<(egui::TextureId, Rect)>, tint: Color32, fade_sides: bool,
) {
    let height = 32.0_f32.min(pane.height() * 0.5);
    if height <= 0.0 || !pane.is_positive() || !window.is_positive() {
        return;
    }
    // Боковой переход уже полей страницы: смягчаем срез, не задевая текст и обложки.
    let width = 8.0_f32.min(pane.width() * 0.5);
    let strips = [
        (pane.with_max_y(pane.top() + height), Direction::TopDown),
        (pane.with_min_y(pane.bottom() - height), Direction::BottomUp),
        (pane.with_max_x(pane.left() + width), Direction::LeftToRight),
        (pane.with_min_x(pane.right() - width), Direction::RightToLeft),
    ];
    for (strip, direction) in strips {
        if !fade_sides && direction.is_horizontal() {
            continue;
        }
        // Для Mica/Acrylic сначала убираем непрозрачность сцены, открывая материал окна.
        if tint.a() < 255 {
            egui_glass::fade_to_transparent(ui, strip, direction);
        }
        if tint.a() > 0 {
            let texture = image.map(|(id, uv)| {
                let map = egui::emath::RectTransform::from_to(window, uv);
                (id, map.transform_rect(strip))
            });
            paint_fade(ui.painter(), strip, tint, (direction, 0.0), texture);
        }
    }
}

/// Направление градиента — от плотного края к прозрачному.
fn paint_fade(
    painter: &Painter, rect: Rect, color: Color32, (direction, solid): (Direction, f32), texture: Option<(egui::TextureId, Rect)>,
) {
    if rect.height() <= 0.0 || rect.width() <= 0.0 {
        return;
    }
    let horizontal = matches!(direction, Direction::LeftToRight | Direction::RightToLeft);
    let reverse = matches!(direction, Direction::RightToLeft | Direction::BottomUp);
    let length = if horizontal { rect.width() } else { rect.height() };
    let mut stops = fade_stops(length, solid);
    let (id, uv) = texture.unwrap_or((egui::TextureId::default(), Rect::from_min_max(WHITE_UV, WHITE_UV)));
    let mut mesh = Mesh::with_texture(id);
    if reverse {
        stops.reverse();
    }
    let map = egui::emath::RectTransform::from_to(rect, uv);
    for (step, (offset, alpha)) in stops.into_iter().enumerate() {
        let d = if reverse { length - offset } else { offset };
        let tinted = color.gamma_multiply(alpha as f32 / 255.0);
        let pair = if horizontal {
            let x = rect.left() + d;
            [pos2(x, rect.bottom()), pos2(x, rect.top())]
        } else {
            let y = rect.top() + d;
            [pos2(rect.left(), y), pos2(rect.right(), y)]
        };
        for pos in pair {
            mesh.vertices.push(Vertex { pos, uv: map.transform_pos(pos), color: tinted });
        }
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
