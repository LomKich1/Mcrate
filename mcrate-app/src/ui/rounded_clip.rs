//! Скруглённая обрезка: у egui обрезка (clip rect) только прямоугольная, а списку в правой панели нужны скруглённые
//! углы на самом срезе, чтобы строки и карточки, уходящие за край, не резались острым прямым углом.
//!
//! Есть два способа, выбор по тому, что лежит за панелью (`Theme::flat_backdrop`):
//! - Фон сплошной (Material 3 без Mica/Acrylic): поверх содержимого в каждом углу рисуется «заглушка» цвета фона,
//!   то есть квадрат без четверти круга. Край дуги у неё сглажен полосой в один физический пиксель, поэтому срез
//!   выглядит так же гладко, как скруглённая рамка главного окна.
//! - Фон не сплошной (стекло, Mica/Acrylic): цвет заглушки взять неоткуда, и содержимое режется на куски. Каждая
//!   фигура, задевающая угол, делится на несколько фигур с разными прямоугольными обрезками. Вместе они повторяют
//!   скруглённый контур: середина и боковые полосы целиком, а на каждом угле узкие горизонтальные полоски в один
//!   физический пиксель. Обрезка идёт по пикселям, сглаживания у неё нет: край получается ступенчатым.

use egui::epaint::{ClippedShape, Mesh, Vertex, WHITE_UV};
use egui::layers::{PaintList, ShapeIdx};
use egui::{Color32, Pos2, Rect, Shape, Ui, pos2, vec2};

use crate::theme::Theme;

/// Сколько отрезков в дуге заглушки. Огрех хорды при радиусе 28 px и 24 отрезках около 0,02 px: глазом не виден.
const CAP_SEGMENTS: usize = 24;

/// Выполняет `add` и обрезает всё, что оно нарисовало, по прямоугольнику `rect` со скруглёнными углами `radius`.
/// Рисует `add` в тот же слой, что и `ui`: фигуры забираются из слоя по номерам до и после вызова.
pub(crate) fn rounded_clip<R>(ui: &mut Ui, theme: &Theme, rect: Rect, radius: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let layer = ui.layer_id();
    let ctx = ui.ctx().clone();
    let start = ctx.graphics_mut(|layers| layers.entry(layer).next_idx());
    let out = add(ui);
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    if radius <= 0.0 {
        return out;
    }
    let pixel = 1.0 / ctx.pixels_per_point();
    if let Some(backdrop) = theme.flat_backdrop() {
        paint_corner_caps(ui, rect, radius, (backdrop, pixel));
    } else {
        let pieces = clip_pieces(rect, radius, pixel);
        let corners = corner_squares(rect, radius);
        ctx.graphics_mut(|layers| split_at_corners(layers.entry(layer), start, &corners, &pieces));
    }
    out
}

/// Рисует заглушки в четырёх углах `rect`: цвет `backdrop` с краем дуги, сглаженным полосой шириной `feather`.
/// Звать после содержимого: заглушки ложатся поверх него в том же слое и прячут всё, что вылезло за дугу.
fn paint_corner_caps(ui: &Ui, rect: Rect, radius: f32, (backdrop, feather): (Color32, f32)) {
    let mut painter = ui.painter().clone();
    painter.shrink_clip_rect(rect);
    for (origin, signs) in [
        (rect.left_top(), (-1.0, -1.0)),
        (rect.right_top(), (1.0, -1.0)),
        (rect.left_bottom(), (-1.0, 1.0)),
        (rect.right_bottom(), (1.0, 1.0)),
    ] {
        painter.add(Shape::mesh(corner_cap(origin, signs, radius, (backdrop, feather))));
    }
}

/// Сетка заглушки одного угла. `origin`: вершина угла прямоугольника, `signs`: куда от неё смотрит наружу (`-1` влево
/// или вверх, `1` вправо или вниз). Заглушка это квадрат `radius` × `radius` без четверти круга с центром в глубине
/// прямоугольника. Дуга задана двумя рядами вершин: внутренний на `radius - feather / 2` прозрачный, внешний на
/// `radius + feather / 2` цвета `backdrop`, между ними видеокарта плавно меняет прозрачность. Это и есть сглаживание.
/// От внешнего ряда веером до вершины угла идёт сплошная часть.
fn corner_cap(origin: Pos2, (sx, sy): (f32, f32), radius: f32, (backdrop, feather): (Color32, f32)) -> Mesh {
    let center = origin - vec2(sx * radius, sy * radius);
    let (inner, outer) = ((radius - feather / 2.0).max(0.0), radius + feather / 2.0);
    let vertex = |pos: Pos2, color: Color32| Vertex { pos, uv: WHITE_UV, color };
    let mut mesh = Mesh::default();
    mesh.vertices.push(vertex(origin, backdrop)); // 0: вершина угла
    for i in 0..=CAP_SEGMENTS {
        let angle = std::f32::consts::FRAC_PI_2 * i as f32 / CAP_SEGMENTS as f32;
        let dir = vec2(sx * angle.cos(), sy * angle.sin());
        mesh.vertices.push(vertex(center + dir * inner, Color32::TRANSPARENT)); // 1 + 2i
        mesh.vertices.push(vertex(center + dir * outer, backdrop)); // 2 + 2i
    }
    for i in 0..CAP_SEGMENTS as u32 {
        let (inner_a, outer_a) = (1 + 2 * i, 2 + 2 * i);
        let (inner_b, outer_b) = (inner_a + 2, outer_a + 2);
        mesh.indices.extend([0, outer_a, outer_b]); // сплошная часть
        mesh.indices.extend([inner_a, outer_a, inner_b, outer_a, outer_b, inner_b]); // сглаженный край
    }
    mesh
}

/// Четыре квадрата `radius` × `radius` в углах `rect`: только фигуры, попавшие в них, надо резать.
fn corner_squares(rect: Rect, radius: f32) -> [Rect; 4] {
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    [
        Rect::from_min_max(pos2(l, t), pos2(l + radius, t + radius)),
        Rect::from_min_max(pos2(r - radius, t), pos2(r, t + radius)),
        Rect::from_min_max(pos2(l, b - radius), pos2(l + radius, b)),
        Rect::from_min_max(pos2(r - radius, b - radius), pos2(r, b)),
    ]
}

/// Строки угла сверху вниз: `(от, до, сдвиг)`. `от` и `до` считаются от верхнего края, `сдвиг` это расстояние от бокового
/// края до дуги на середине строки, округлённое до целого числа шагов `step`. Строки с одинаковым сдвигом склеены.
fn corner_rows(radius: f32, step: f32) -> Vec<(f32, f32, f32)> {
    let count = (radius / step).ceil() as usize;
    let mut rows: Vec<(f32, f32, f32)> = Vec::new();
    for k in 0..count {
        let (from, to) = (k as f32 * step, ((k + 1) as f32 * step).min(radius));
        let middle = (from + to) / 2.0;
        let reach = (radius * radius - (radius - middle).powi(2)).max(0.0).sqrt();
        let inset = (((radius - reach) / step).round() * step).min(radius);
        match rows.last_mut() {
            Some(last) if (last.2 - inset).abs() < step * 0.5 => last.1 = to,
            _ => rows.push((from, to, inset)),
        }
    }
    rows
}

/// Непересекающиеся прямоугольники, которые вместе повторяют `rect` со скруглёнными углами `radius`.
fn clip_pieces(rect: Rect, radius: f32, step: f32) -> Vec<Rect> {
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let mut pieces = vec![
        Rect::from_min_max(pos2(l + radius, t), pos2(r - radius, b)), // середина на всю высоту
        Rect::from_min_max(pos2(l, t + radius), pos2(l + radius, b - radius)), // левая полоса между углами
        Rect::from_min_max(pos2(r - radius, t + radius), pos2(r, b - radius)), // правая
    ];
    for (from, to, inset) in corner_rows(radius, step) {
        for (top, bottom) in [(t + from, t + to), (b - to, b - from)] {
            pieces.push(Rect::from_min_max(pos2(l + inset, top), pos2(l + radius, bottom)));
            pieces.push(Rect::from_min_max(pos2(r - radius, top), pos2(r - inset, bottom)));
        }
    }
    pieces.retain(|piece| piece.width() > 0.0 && piece.height() > 0.0);
    pieces
}

/// Есть ли у прямоугольника площадь или хотя бы длина (линия-разделитель имеет нулевую высоту, но видна).
fn has_extent(rect: Rect) -> bool {
    rect.width() >= 0.0 && rect.height() >= 0.0
}

/// Режет фигуры слоя с номера `start` до конца, которые задевают углы: первый кусок остаётся на месте фигуры, остальные
/// дописываются в конец слоя (в прежнем порядке фигур: куски не пересекаются, и порядок между ними не важен).
fn split_at_corners(list: &mut PaintList, start: ShapeIdx, corners: &[Rect; 4], pieces: &[Rect]) {
    let visible = |shape: &ClippedShape| shape.shape.visual_bounding_rect().intersect(shape.clip_rect);
    let touching: Vec<(usize, ClippedShape)> = list
        .all_entries()
        .enumerate()
        .skip(start.0)
        .filter(|(_, shape)| {
            let bounds = visible(shape);
            has_extent(bounds) && corners.iter().any(|corner| corner.intersects(bounds))
        })
        .map(|(idx, shape)| (idx, shape.clone()))
        .collect();
    for (idx, shape) in touching {
        let bounds = visible(&shape);
        let mut clips = pieces.iter().filter(|piece| piece.intersects(bounds)).map(|piece| piece.intersect(shape.clip_rect)).filter(|clip| has_extent(*clip));
        let Some(first) = clips.next() else {
            list.reset_shape(ShapeIdx(idx)); // от фигуры в скруглённый контур ничего не попало
            continue;
        };
        list.mutate_shape(ShapeIdx(idx), |slot| slot.clip_rect = first);
        for clip in clips {
            let added = list.add(clip, shape.shape.clone());
            // Копия должна сжиматься вместе с оригиналом (`press_content`).
            list.mutate_shape(added, |slot| slot.transform_after_tessellation = shape.transform_after_tessellation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Design, GraphicsSettings};
    use egui::{Context, RawInput};

    const RECT: Rect = Rect { min: pos2(10.0, 20.0), max: pos2(110.0, 120.0) };

    fn area(rects: &[Rect]) -> f32 {
        rects.iter().map(|r| r.width() * r.height()).sum()
    }

    #[test]
    fn pieces_do_not_overlap() {
        let pieces = clip_pieces(RECT, 16.0, 0.5);
        for (i, a) in pieces.iter().enumerate() {
            for b in &pieces[i + 1..] {
                let overlap = a.intersect(*b);
                assert!(overlap.width() <= 1e-3 || overlap.height() <= 1e-3, "{a:?} и {b:?} пересекаются");
            }
        }
    }

    #[test]
    fn pieces_cover_the_rounded_rectangle() {
        // Площадь скруглённого прямоугольника: прямоугольник минус по (4 - π)·r²/4 на каждый из четырёх углов.
        let radius = 16.0_f32;
        let want = 100.0 * 100.0 - (4.0 - std::f32::consts::PI) * radius * radius;
        for step in [1.0, 0.5, 1.0 / 3.0] {
            let got = area(&clip_pieces(RECT, radius, step));
            assert!((got - want).abs() < 12.0, "шаг {step}: площадь {got} вместо {want}");
        }
    }

    #[test]
    fn pieces_stay_inside_the_rectangle_and_the_arc() {
        let radius = 16.0_f32;
        for piece in clip_pieces(RECT, radius, 1.0) {
            assert!(RECT.contains_rect(piece));
            // Дальний от центра угол каждого куска не выходит за дугу больше, чем на шаг.
            let center = RECT.center();
            for corner in [piece.left_top(), piece.right_top(), piece.left_bottom(), piece.right_bottom()] {
                let dx = (corner.x - center.x).abs() - (RECT.width() / 2.0 - radius);
                let dy = (corner.y - center.y).abs() - (RECT.height() / 2.0 - radius);
                if dx > 0.0 && dy > 0.0 {
                    assert!(dx.hypot(dy) <= radius + 1.01, "угол {corner:?} вышел за дугу");
                }
            }
        }
    }

    fn theme(design: Design) -> Theme {
        Theme::new(&GraphicsSettings { design, ..GraphicsSettings::default() })
    }

    /// Прогоняет один кадр egui: рисует большую и маленькую фигуры через `rounded_clip` и отдаёт фигуры слоя.
    fn painted(theme: &Theme) -> Vec<ClippedShape> {
        let ctx = Context::default();
        let mut shapes = Vec::new();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            rounded_clip(ui, theme, RECT, 16.0, |ui| {
                let painter = ui.painter().with_clip_rect(RECT);
                painter.rect_filled(RECT, 0.0, Color32::RED); // задевает все углы
                painter.rect_filled(Rect::from_center_size(RECT.center(), vec2(20.0, 20.0)), 0.0, Color32::BLUE); // в середине
            });
            let layer = ui.layer_id();
            shapes = ui.ctx().graphics_mut(|layers| layers.entry(layer).all_entries().cloned().collect());
        });
        output.textures_delta.clear(); // egui требует разобрать загрузки текстур, а тесту они не нужны
        shapes
    }

    #[test]
    fn only_corner_shapes_are_split() {
        // Стекло: цвета фона нет, работает нарезка на куски.
        let shapes = painted(&theme(Design::LiquidGlass));
        let blue: Vec<_> = shapes.iter().filter(|s| s.shape.visual_bounding_rect().width() < 30.0).collect();
        assert_eq!(blue.len(), 1, "середина не режется");
        assert_eq!(blue[0].clip_rect, RECT);
        let red: Vec<Rect> = shapes.iter().filter(|s| s.shape.visual_bounding_rect().width() > 90.0).map(|s| s.clip_rect).collect();
        assert!(red.len() > 3, "угловая фигура разрезана на куски");
        let want = 100.0 * 100.0 - (4.0 - std::f32::consts::PI) * 16.0 * 16.0;
        assert!((area(&red) - want).abs() < 16.0, "куски дают площадь {} вместо {want}", area(&red));
    }

    /// Площадь заглушки с учётом прозрачности вершин: сумма площадей треугольников на среднюю прозрачность.
    fn weighted_area(mesh: &Mesh) -> f32 {
        mesh.indices
            .chunks(3)
            .map(|tri| {
                let v = [mesh.vertices[tri[0] as usize], mesh.vertices[tri[1] as usize], mesh.vertices[tri[2] as usize]];
                let area = ((v[1].pos - v[0].pos).x * (v[2].pos - v[0].pos).y - (v[1].pos - v[0].pos).y * (v[2].pos - v[0].pos).x).abs() / 2.0;
                let alpha = v.iter().map(|vertex| f32::from(vertex.color.a())).sum::<f32>() / (3.0 * 255.0);
                area * alpha
            })
            .sum()
    }

    #[test]
    fn corner_cap_area_matches_the_corner_outside_the_arc() {
        // Квадрат radius × radius минус четверть круга: (1 - π/4)·r². Плюс два тонких треугольника, где сглаженный
        // край выходит за стороны прямоугольника на полпикселя: на экране их нет, painter обрезает по `rect`.
        let (radius, feather) = (28.0_f32, 1.0_f32);
        let want = (1.0 - std::f32::consts::FRAC_PI_4) * radius * radius + radius * feather / 2.0;
        for (origin, signs) in [(pos2(0.0, 0.0), (-1.0, -1.0)), (pos2(100.0, 0.0), (1.0, -1.0)), (pos2(0.0, 100.0), (-1.0, 1.0)), (pos2(100.0, 100.0), (1.0, 1.0))] {
            let mesh = corner_cap(origin, signs, radius, (Color32::BLACK, feather));
            let got = weighted_area(&mesh);
            assert!((got - want).abs() < 1.0, "угол {origin:?}: площадь {got} вместо {want}");
            assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
        }
    }

    #[test]
    fn flat_backdrop_draws_caps_instead_of_splitting() {
        let shapes = painted(&theme(Design::Material3));
        // Две фигуры содержимого остались целыми, и к ним добавились четыре заглушки.
        assert_eq!(shapes.len(), 6, "режется или не рисуются заглушки");
        assert_eq!(shapes.iter().filter(|s| matches!(s.shape, Shape::Mesh(_))).count(), 4);
    }
}
