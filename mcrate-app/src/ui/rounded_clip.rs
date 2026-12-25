//! Скруглённая обрезка: у egui обрезка (clip rect) только прямоугольная, а окну содержимого и списку в правой панели
//! нужны скруглённые углы на самом срезе, чтобы строки и карточки, уходящие за край, не резались острым прямым углом.
//!
//! Есть два способа, выбор по тому, что лежит за панелью (`Theme::flat_backdrop`):
//! - Фон сплошной (Material 3 без Mica/Acrylic): поверх содержимого в каждом углу рисуется «заглушка» цвета фона,
//!   то есть квадрат без четверти круга. Край дуги у неё сглажен полосой в один физический пиксель, поэтому срез
//!   выглядит так же гладко, как скруглённая рамка главного окна.
//! - Фон не сплошной (стекло, Mica/Acrylic): цвет заглушки взять неоткуда, и содержимое режется на куски. Каждая
//!   фигура, задевающая угол, делится на несколько фигур с разными прямоугольными обрезками. Вместе они повторяют
//!   скруглённый контур: середина и боковые полосы целиком, а на каждом угле узкие горизонтальные полоски в один
//!   физический пиксель. Пиксели, через которые проходит дуга, получают копию фигуры с прозрачностью по доле
//!   площади внутри дуги: это сглаживание.

use egui::epaint::shape_transform::adjust_colors;
use egui::epaint::{ClippedShape, Mesh, PathShape, Vertex, WHITE_UV};
use egui::layers::{PaintList, ShapeIdx};
use egui::{Color32, Pos2, Rect, Shape, Ui, pos2, vec2};

use crate::theme::Theme;

/// Сколько отрезков в дуге заглушки. Огрех хорды при радиусе 28 px и 24 отрезках около 0,02 px: глазом не виден.
const CAP_SEGMENTS: usize = 24;
/// Сколько ступеней прозрачности у сглаженного края нарезки.
const COVERAGE_LEVELS: f32 = 8.0;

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

/// Кусок угла: строки от `from` до `to` (от верхнего края), по горизонтали от `x0` до `x1` (от бокового края внутрь),
/// непрозрачность `coverage`.
#[derive(Clone, Copy)]
struct CornerRun {
    from: f32,
    to: f32,
    x0: f32,
    x1: f32,
    coverage: f32,
}

/// Куски одного угла при пикселе `step`: сплошная часть каждой строки и отдельные пиксели на дуге с долей площади.
fn corner_runs(radius: f32, step: f32) -> Vec<CornerRun> {
    let mut runs: Vec<CornerRun> = Vec::new();
    for k in 0..(radius / step).ceil() as usize {
        let (from, to) = (k as f32 * step, ((k + 1) as f32 * step).min(radius));
        // Дуга на четырёх высотах внутри строки.
        let insets: [f32; 4] = std::array::from_fn(|j| {
            let y = from + (to - from) * (j as f32 + 0.5) / 4.0;
            radius - (radius * radius - (radius - y).powi(2)).max(0.0).sqrt()
        });
        for column in 0..(radius / step).ceil() as usize {
            let x0 = column as f32 * step;
            let end = (x0 + step).min(radius);
            let area = insets.iter().map(|inset| ((end - inset) / (end - x0)).clamp(0.0, 1.0)).sum::<f32>() / 4.0;
            let coverage = (area * COVERAGE_LEVELS).round() / COVERAGE_LEVELS;
            let solid = coverage >= 1.0;
            if coverage > 0.0 {
                push_run(&mut runs, CornerRun { from, to, x0, x1: if solid { radius } else { end }, coverage });
            }
            if solid {
                break;
            }
        }
    }
    runs
}

/// Добавляет кусок, склеивая его с таким же из строки выше: обрезок должно быть поменьше.
fn push_run(runs: &mut Vec<CornerRun>, next: CornerRun) {
    let above = runs.iter_mut().rev().take(8).find(|run| {
        run.to == next.from && run.x0 == next.x0 && run.x1 == next.x1 && run.coverage == next.coverage
    });
    match above {
        Some(run) => run.to = next.to,
        None => runs.push(next),
    }
}

/// Непересекающиеся прямоугольники с непрозрачностью, которые вместе повторяют `rect` со скруглёнными углами.
fn clip_pieces(rect: Rect, radius: f32, step: f32) -> Vec<(Rect, f32)> {
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let mut pieces = vec![
        (Rect::from_min_max(pos2(l + radius, t), pos2(r - radius, b)), 1.0), // середина на всю высоту
        (Rect::from_min_max(pos2(l, t + radius), pos2(l + radius, b - radius)), 1.0), // левая полоса между углами
        (Rect::from_min_max(pos2(r - radius, t + radius), pos2(r, b - radius)), 1.0), // правая
    ];
    for run in corner_runs(radius, step) {
        for (top, bottom) in [(t + run.from, t + run.to), (b - run.to, b - run.from)] {
            pieces.push((Rect::from_min_max(pos2(l + run.x0, top), pos2(l + run.x1, bottom)), run.coverage));
            pieces.push((Rect::from_min_max(pos2(r - run.x1, top), pos2(r - run.x0, bottom)), run.coverage));
        }
    }
    pieces.retain(|(piece, _)| piece.width() > 0.0 && piece.height() > 0.0);
    pieces
}

/// Копия фигуры с непрозрачностью `coverage`.
fn faded(shape: &Shape, coverage: f32) -> Shape {
    let mut copy = shape.clone();
    if coverage < 1.0 {
        adjust_colors(&mut copy, move |color| *color = color.gamma_multiply(coverage));
    }
    copy
}

/// Есть ли у прямоугольника площадь или хотя бы длина (линия-разделитель имеет нулевую высоту, но видна).
fn has_extent(rect: Rect) -> bool {
    rect.width() >= 0.0 && rect.height() >= 0.0
}

/// Где фигура видна на экране.
fn visible(shape: &ClippedShape) -> Rect {
    shape.transform_after_tessellation.mul_rect(shape.shape.visual_bounding_rect()).intersect(shape.clip_rect)
}

/// Делит фигуру на части и помечает те, что задевают углы. Ломаная без заливки (линии топографии) делится на участки:
/// по общей рамке длинная линия «задевает» все углы, и её пришлось бы копировать сотни раз за кадр.
fn corner_parts(shape: ClippedShape, corners: &[Rect; 4]) -> Vec<(ClippedShape, bool)> {
    let touches = |rect: Rect| has_extent(rect) && corners.iter().any(|corner| corner.intersects(rect));
    let path = match &shape.shape {
        Shape::Path(path) if path.fill == Color32::TRANSPARENT && path.points.len() > 1 => path,
        _ => {
            let near = touches(visible(&shape));
            return vec![(shape, near)];
        }
    };
    let mut points = path.points.clone();
    if path.closed {
        points.push(points[0]);
    }
    let near: Vec<bool> = points
        .windows(2)
        .map(|pair| {
            let segment = Rect::from_two_pos(pair[0], pair[1]).expand(path.stroke.width);
            touches(shape.transform_after_tessellation.mul_rect(segment).intersect(shape.clip_rect))
        })
        .collect();
    if !near.contains(&true) {
        return vec![(shape, false)];
    }
    let mut parts = Vec::new();
    let mut from = 0;
    for end in 1..=near.len() {
        if end == near.len() || near[end] != near[from] {
            let line = PathShape::line(points[from..=end].to_vec(), path.stroke.clone());
            let part = ClippedShape {
                clip_rect: shape.clip_rect,
                shape: Shape::Path(line),
                transform_after_tessellation: shape.transform_after_tessellation,
            };
            parts.push((part, near[from]));
            from = end;
        }
    }
    parts
}

/// Копии фигуры по кускам скруглённого контура. Пусто, если в контур от неё ничего не попало.
fn clipped_copies(shape: &ClippedShape, pieces: &[(Rect, f32)]) -> Vec<ClippedShape> {
    let bounds = visible(shape);
    pieces
        .iter()
        .filter(|(piece, _)| piece.intersects(bounds))
        .map(|(piece, coverage)| (piece.intersect(shape.clip_rect), *coverage))
        .filter(|(clip, _)| has_extent(*clip))
        // Копия должна сжиматься вместе с оригиналом (`press_content`), поэтому преобразование то же.
        .map(|(clip_rect, coverage)| ClippedShape {
            clip_rect,
            shape: faded(&shape.shape, coverage),
            transform_after_tessellation: shape.transform_after_tessellation,
        })
        .collect()
}

/// Режет фигуры слоя с номера `start` до конца, которые задевают углы. Хвост слоя записывается заново в прежнем
/// порядке: копии нельзя просто дописывать в конец, иначе фон экрана лёг бы поверх того, что нарисовано после него.
fn split_at_corners(list: &mut PaintList, start: ShapeIdx, corners: &[Rect; 4], pieces: &[(Rect, f32)]) {
    let tail: Vec<ClippedShape> = list.all_entries().skip(start.0).cloned().collect();
    let slots = tail.len();
    let mut result = Vec::with_capacity(slots);
    for shape in tail {
        for (part, near) in corner_parts(shape, corners) {
            if near {
                result.extend(clipped_copies(&part, pieces));
            } else {
                result.push(part);
            }
        }
    }
    let mut result = result.into_iter();
    for idx in start.0..start.0 + slots {
        match result.next() {
            Some(shape) => list.mutate_shape(ShapeIdx(idx), |slot| *slot = shape),
            None => list.reset_shape(ShapeIdx(idx)),
        }
    }
    for shape in result {
        let added = list.add(shape.clip_rect, shape.shape);
        list.mutate_shape(added, |slot| slot.transform_after_tessellation = shape.transform_after_tessellation);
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
        let pieces: Vec<Rect> = clip_pieces(RECT, 16.0, 0.5).iter().map(|piece| piece.0).collect();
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
            let got: f32 = clip_pieces(RECT, radius, step).iter().map(|(piece, coverage)| piece.width() * piece.height() * coverage).sum();
            assert!((got - want).abs() < 12.0, "шаг {step}: площадь {got} вместо {want}");
        }
    }

    #[test]
    fn pieces_stay_inside_the_rectangle_and_the_arc() {
        let radius = 16.0_f32;
        for (piece, _) in clip_pieces(RECT, radius, 1.0) {
            assert!(RECT.contains_rect(piece));
            // Дальний от центра угол каждого куска не выходит за дугу больше, чем на шаг.
            let center = RECT.center();
            for corner in [piece.left_top(), piece.right_top(), piece.left_bottom(), piece.right_bottom()] {
                let dx = (corner.x - center.x).abs() - (RECT.width() / 2.0 - radius);
                let dy = (corner.y - center.y).abs() - (RECT.height() / 2.0 - radius);
                if dx > 0.0 && dy > 0.0 {
                    assert!(dx.hypot(dy) <= radius + 1.5, "угол {corner:?} вышел за дугу");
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
        let red: Vec<f32> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Rect(r) if r.rect.width() > 90.0 => Some(s.clip_rect.area() * f32::from(r.fill.a()) / 255.0),
                _ => None,
            })
            .collect();
        assert!(red.len() > 3, "угловая фигура разрезана на куски");
        let want = 100.0 * 100.0 - (4.0 - std::f32::consts::PI) * 16.0 * 16.0;
        let got: f32 = red.iter().sum();
        assert!((got - want).abs() < 16.0, "куски дают площадь {got} вместо {want}");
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

    #[test]
    fn splitting_keeps_the_drawing_order() {
        let ctx = Context::default();
        let glass = theme(Design::LiquidGlass);
        let mut colors = Vec::new();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            rounded_clip(ui, &glass, RECT, 16.0, |ui| {
                let painter = ui.painter().with_clip_rect(RECT);
                painter.rect_filled(RECT, 0.0, Color32::RED); // фон
                painter.rect_filled(Rect::from_center_size(RECT.center(), vec2(20.0, 20.0)), 0.0, Color32::BLUE); // поверх
            });
            let layer = ui.layer_id();
            colors = ui.ctx().graphics_mut(|layers| {
                let list = layers.entry(layer);
                list.all_entries().map(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == Color32::BLUE)).collect()
            });
        });
        output.textures_delta.clear();
        assert_eq!(colors.iter().position(|&blue| blue), Some(colors.len() - 1), "фон не должен лечь поверх");
    }
}
