//! Обложка-заглушка и контур загрузки вокруг неё.

use super::cover_images::{blurred_texture, paint_remote_image, paint_track_image};
use crate::icons::{self, Icon};
use crate::settings::Design;
use crate::theme::{Theme, with_alpha};
use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, TextureId, Ui, epaint::shape_transform, layers::ShapeIdx, pos2, vec2};
use mcrate_core::{ProviderKind, Track};

/// Насколько приближаем фото при полном наведении, не меняя границы обложки.
const COVER_ZOOM: f32 = 0.08;

/// Обрабатываем только фигуры обложки до подписей и кнопок. Затемняем их собственные цвета: у отдельного
/// чёрного слоя сглаживание по краям не совпадает с краем фото и оставляет светлый ободок.
pub(in crate::ui) fn cover_hover(ui: &mut Ui, theme: &Theme, hover: f32, dim: f32, paint: impl FnOnce(&mut Ui)) {
    if hover <= 0.0 && dim <= 0.0 {
        return paint(ui);
    }
    let layer = ui.layer_id();
    let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx().0);
    paint(ui);
    let mut photos = Vec::new();
    ui.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        for i in start..list.next_idx().0 {
            list.mutate_shape(ShapeIdx(i), |clipped| {
                let shape = &mut clipped.shape;
                // UV — видимая область текстуры. У каждой плитки коллажа уже есть своя обрезка по пропорциям.
                if hover > 0.0
                    && let Shape::Rect(rect) = shape
                    && let Some(brush) = &mut rect.brush
                {
                    if theme.glass_active() {
                        photos.push((ShapeIdx(i), brush.fill_texture_id));
                    }
                    let uv = &mut std::sync::Arc::make_mut(brush).uv;
                    *uv = Rect::from_center_size(uv.center(), uv.size() / (1.0 + COVER_ZOOM * hover));
                }
                shape_transform::adjust_colors(shape, move |color| {
                    if *color != Color32::PLACEHOLDER {
                        *color = color.lerp_to_gamma(Color32::from_black_alpha(color.a()), dim);
                    }
                });
            });
        }
    });
    // Загрузка текстуры сама обращается к контексту egui: нельзя держать его блокировку graphics_mut.
    for (idx, sharp) in photos {
        if let Some(soft) = blurred_texture(ui.ctx(), sharp) {
            ui.ctx().graphics_mut(|g| g.entry(layer).mutate_shape(idx, |clip| blend_photo(&mut clip.shape, soft, hover)));
        }
    }
}

/// Обе текстуры получают уже приближённый фрагмент и те же скругления. Покрытие края задаёт только
/// первая фигура; вторая добавляет долю цвета без альфы, чтобы не удваивать сглаживание на скруглениях.
fn blend_photo(shape: &mut Shape, soft: TextureId, hover: f32) {
    let Shape::Rect(rect) = shape else { return };
    let Some(brush) = &rect.brush else { return };
    let mut blurred = rect.clone().with_texture(soft, brush.uv);
    if hover >= 1.0 {
        *rect = blurred;
        return;
    }
    let fill = rect.fill;
    blurred.fill = fill.gamma_multiply(hover).additive();
    rect.fill = fill.lerp_to_gamma(Color32::from_black_alpha(fill.a()), hover);
    *shape = Shape::Vec(vec![Shape::Rect(rect.clone()), Shape::Rect(blurred)]);
}

/// Радиус скругления настолько велик, что прямоугольник превращается в круг (у круглых обложек исполнителей он равен
/// половине стороны). Такой `rect_filled` у egui строит вырожденный контур, и полупрозрачная заливка показывает
/// тонкую полосу (шов треугольников): круг рисуют через `circle_filled`.
pub(crate) fn is_circle(rect: Rect, radius: CornerRadius) -> bool {
    let half = rect.width().min(rect.height()) / 2.0;
    rect.width() == rect.height() && [radius.nw, radius.ne, radius.sw, radius.se].iter().all(|&r| f32::from(r) >= half - 0.5)
}

/// Цветная плитка-заглушка: вместо обложки, пока она грузится или её нет (и там, где обложка не трек: рейка, коллекции).
pub(crate) fn cover_tile(ui: &mut Ui, theme: &Theme, rect: Rect, seed: &str, radius: f32) {
    cover_tile_shaped(ui, theme, rect, seed, CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8));
}

/// Обложка трека: настоящая картинка, а пока она грузится, у трека её нет или не вышло загрузить, цветная заглушка.
/// Загрузку запускает сама (см. `crate::covers`), так что вызывающему достаточно показать трек.
pub(crate) fn track_cover(ui: &mut Ui, theme: &Theme, rect: Rect, track: &Track, radius: f32) {
    let radius = radius.min(rect.width().min(rect.height()) / 2.0 - 1.0).max(0.0); // см. `cover_tile`: полный радиус даёт шов
    track_cover_shaped(ui, theme, rect, track, CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8));
}

/// Обложка альбома или плейлиста по URL; пока картинка загружается, остаётся стандартная заглушка.
pub(crate) fn remote_cover(ui: &mut Ui, theme: &Theme, rect: Rect, url: &str, seed: &str, radius: f32) {
    let radius = radius.min(rect.width().min(rect.height()) / 2.0 - 1.0).max(0.0);
    let shape = CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8);
    if !paint_remote_image(ui, rect, url, shape) {
        cover_tile(ui, theme, rect, seed, radius);
    }
}

/// Аватар автора по URL профиля (`ArtistInfo::avatar_url`). Загрузку запускает вызов (как `track_cover`):
/// UI каждый кадр спрашивает картинку, а хаб обложек сам грузит её в фоне. Без URL или пока нет
/// картинки рисуется цветная заглушка по `seed` (обычно имя автора).
pub(crate) fn artist_avatar(ui: &mut Ui, theme: &Theme, rect: Rect, avatar_url: Option<&str>, seed: &str, radius: f32) {
    match avatar_url.filter(|url| !url.is_empty()) {
        Some(url) => remote_cover(ui, theme, rect, url, seed, radius),
        None => {
            let radius = radius.min(rect.width().min(rect.height()) / 2.0 - 1.0).max(0.0);
            cover_tile(ui, theme, rect, seed, radius);
        }
    }
}

/// То же, но с отдельным радиусом у каждого угла (плитки коллажа).
pub(crate) fn track_cover_shaped(ui: &mut Ui, theme: &Theme, rect: Rect, track: &Track, radius: CornerRadius) {
    if !paint_track_image(ui, rect, track, radius) {
        cover_tile_shaped(ui, theme, rect, &track.id, radius);
    }
}

/// То же, что `cover_tile`, но с отдельным радиусом у каждого угла (плитки составной обложки скруглены только по внешним углам).
fn cover_tile_shaped(ui: &mut Ui, theme: &Theme, rect: Rect, seed: &str, radius: CornerRadius) {
    let p = &theme.palette;
    let h = seed.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let (mut bg, fg) = match h % 3 {
        0 => (p.primary_container, p.on_primary_container),
        1 => (p.secondary_container, p.on_secondary_container),
        _ => (p.tertiary_container, if theme.design() == Design::Material3 { p.on_tertiary_container } else { p.on_surface }),
    };
    // Эти цветные плитки — временная замена обложек, а не M3-контейнеры.
    // В Liquid Glass слегка приглушаем тон, чтобы заглушки не спорили с альбомным рядом.
    if theme.glass_active() {
        bg = bg.lerp_to_gamma(p.surface_container_lowest, 0.26);
    }
    let painter = ui.painter();
    if is_circle(rect, radius) {
        painter.circle_filled(rect.center(), rect.width() / 2.0, bg);
    } else {
        painter.rect_filled(rect, radius, bg);
    }
    icons::paint(theme, painter, Icon::Note, rect.center(), rect.height() * 0.5, with_alpha(fg, 200));
}

/// Зазор между плитками составной обложки плейлиста.
const COLLAGE_GAP: f32 = 2.0;
/// Сколько первых треков плейлиста попадает в обложку.
pub(crate) const COLLAGE_MAX_TILES: usize = 4;
/// Сколько первых треков просматриваем, подбирая плитки коллажа. Список может быть в тысячи треков, а коллажу нужно четыре.
const COLLAGE_SCAN: usize = 24;

/// Треки для коллажа коллекции или плейлиста: первые с РАЗНЫМИ обложками. Четыре трека одного альбома дали бы
/// четыре одинаковые плитки. Пропускаются и онлайн-треки без обложки (показывать там нечего). Если подходящих нет,
/// остаётся один первый трек (одна заглушка), у пустого списка результат пустой.
pub(crate) fn collage_sample(tracks: &[Track]) -> Vec<Track> {
    let mut picked: Vec<Track> = Vec::with_capacity(COLLAGE_MAX_TILES);
    for track in tracks.iter().take(COLLAGE_SCAN) {
        if picked.len() == COLLAGE_MAX_TILES {
            break;
        }
        let has_picture = track.provider == ProviderKind::Local || track.cover_url.is_some(); // у своего файла она может быть в теге
        let repeats = track.cover_url.is_some() && picked.iter().any(|p| p.cover_url == track.cover_url);
        if has_picture && !repeats {
            picked.push(track.clone());
        }
    }
    if picked.is_empty() {
        picked.extend(tracks.first().cloned());
    }
    picked
}

/// Плитка составной обложки: где она лежит и какие её углы внешние (верхний левый, верхний правый, нижний левый,
/// нижний правый): только внешние скругляются.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CollageTile {
    rect: Rect,
    outer: [bool; 4],
}

/// Раскладка плиток в `rect` для `count` треков (от 1 до 4, больше четырёх считается как четыре):
/// 1: одна обложка на весь квадрат; 2: две колонки; 3: слева большая, справа две друг под другом; 4: сетка 2 на 2.
fn collage_tiles(rect: Rect, count: usize) -> Vec<CollageTile> {
    let count = count.clamp(1, COLLAGE_MAX_TILES);
    let half = (COLLAGE_GAP / 2.0).min(rect.width() / 4.0);
    let (cx, cy) = (rect.center().x, rect.center().y);
    let left = Rect::from_min_max(rect.min, pos2(cx - half, rect.bottom()));
    let right = Rect::from_min_max(pos2(cx + half, rect.top()), rect.max);
    let quad = |x: bool, y: bool| {
        let (x0, x1) = if x { (cx + half, rect.right()) } else { (rect.left(), cx - half) };
        let (y0, y1) = if y { (cy + half, rect.bottom()) } else { (rect.top(), cy - half) };
        Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
    };
    match count {
        1 => vec![CollageTile { rect, outer: [true; 4] }],
        2 => vec![
            CollageTile { rect: left, outer: [true, false, true, false] },
            CollageTile { rect: right, outer: [false, true, false, true] },
        ],
        3 => vec![
            CollageTile { rect: left, outer: [true, false, true, false] },
            CollageTile { rect: quad(true, false), outer: [false, true, false, false] },
            CollageTile { rect: quad(true, true), outer: [false, false, false, true] },
        ],
        _ => vec![
            CollageTile { rect: quad(false, false), outer: [true, false, false, false] },
            CollageTile { rect: quad(true, false), outer: [false, true, false, false] },
            CollageTile { rect: quad(false, true), outer: [false, false, true, false] },
            CollageTile { rect: quad(true, true), outer: [false, false, false, true] },
        ],
    }
}

/// Обложка плейлиста из обложек его первых четырёх треков: чем меньше треков, тем меньше плиток (см. `collage_tiles`).
/// Пустой плейлист получает одну плитку-заглушку по названию. Плитка трека без обложки (или пока она грузится)
/// это цветная заглушка по id трека.
pub(crate) fn playlist_cover(ui: &mut Ui, theme: &Theme, rect: Rect, (name, tracks): (&str, &[Track]), radius: f32) {
    let r = radius.round().clamp(0.0, 255.0) as u8;
    let corner = |outer: [bool; 4]| {
        let pick = |on: bool| if on { r } else { 0 };
        CornerRadius { nw: pick(outer[0]), ne: pick(outer[1]), sw: pick(outer[2]), se: pick(outer[3]) }
    };
    if tracks.is_empty() {
        cover_tile_shaped(ui, theme, rect, name, corner([true; 4]));
        return;
    }
    for (tile, track) in collage_tiles(rect, tracks.len()).into_iter().zip(tracks) {
        track_cover_shaped(ui, theme, tile.rect, track, corner(tile.outer));
    }
}

/// Замкнутая ломаная по скруглённому прямоугольнику, по часовой стрелке (ось y экрана смотрит вниз).
/// Последняя точка не повторяет первую.
fn rounded_rect_ring(rect: Rect, r: f32) -> Vec<Pos2> {
    const STEPS: usize = 6; // сегментов на каждый скруглённый угол
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -90.0_f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    let mut pts: Vec<Pos2> = Vec::with_capacity(4 * (STEPS + 1) + 1);
    for (center, start) in corners {
        for i in 0..=STEPS {
            let a = (start + 90.0 * i as f32 / STEPS as f32).to_radians();
            pts.push(center + vec2(a.cos(), a.sin()) * r);
        }
    }
    pts
}

/// Контур загрузки: яркий отрезок с затухающим хвостом бежит по периметру обложки, пока трек грузится.
/// Чисел нет. Контур рисуется чуть внутри обложки (`rect`), чтобы его не обрезала область панели.
/// При включённом «уменьшении движения» вместо бега показывается неподвижная рамка.
pub(crate) fn loading_outline(ui: &Ui, theme: &Theme, cover: Rect, radius: f32, time: f64) {
    const TRAIL: f32 = 0.30; // длина бегущего отрезка, доля периметра
    const LAP_SECS: f64 = 1.4; // один круг по периметру
    const SEGMENTS: usize = 28; // на сколько кусочков режем отрезок для затухания хвоста

    let p = &theme.palette;
    let rect = cover.shrink(1.5);
    let r = (radius - 1.5).clamp(0.0, rect.width().min(rect.height()) * 0.5);

    let ring = rounded_rect_ring(rect, r);
    let mut pts = ring.clone();
    pts.push(pts[0]); // замыкаем, чтобы последний отрезок периметра тоже считался

    // Накопленная длина вдоль периметра: по ней находим точку на расстоянии `s` от старта.
    let mut cum: Vec<f32> = Vec::with_capacity(pts.len());
    cum.push(0.0);
    for w in pts.windows(2) {
        let last = *cum.last().unwrap_or(&0.0);
        cum.push(last + (w[1] - w[0]).length());
    }
    let total = *cum.last().unwrap_or(&0.0);
    if total <= f32::EPSILON {
        return;
    }
    let point_at = |s: f32| -> Pos2 {
        let s = s.rem_euclid(total); // за пределами круга заворачиваем в начало
        let i = cum.partition_point(|&c| c <= s).saturating_sub(1).min(pts.len() - 2);
        let seg = cum[i + 1] - cum[i];
        if seg <= f32::EPSILON { pts[i] } else { pts[i].lerp(pts[i + 1], (s - cum[i]) / seg) }
    };

    let painter = ui.painter();
    if theme.settings.reduce_motion {
        let _ = painter.add(Shape::closed_line(ring, Stroke::new(2.0, with_alpha(p.primary, 170))));
        return;
    }
    // Тусклая дорожка по всему периметру, чтобы было видно, где бежит отрезок.
    let _ = painter.add(Shape::closed_line(ring, Stroke::new(1.5, with_alpha(p.primary, 60))));
    let head = ((time / LAP_SECS).fract() as f32) * total;
    let trail = total * TRAIL;
    for k in 0..SEGMENTS {
        let a = k as f32 / SEGMENTS as f32;
        let b = (k + 1) as f32 / SEGMENTS as f32;
        let alpha = (255.0 * b).round() as u8; // хвост тает, голова самая яркая
        painter.line_segment(
            [point_at(head - trail * (1.0 - a)), point_at(head - trail * (1.0 - b))],
            Stroke::new(2.5, with_alpha(p.primary, alpha)),
        );
    }
    ui.ctx().request_repaint(); // анимация идёт сама, без движения мыши
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::GraphicsSettings;

    fn theme(design: Design) -> Theme {
        Theme::new(&GraphicsSettings { design, ..Default::default() })
    }

    fn square() -> Rect {
        Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 100.0))
    }

    #[test]
    fn cover_hover_zooms_each_texture_without_moving_collage_tiles_or_dimming_controls() {
        use egui::{TextureId, epaint::RectShape};

        egui::__run_test_ui(|ui| {
            let uv = Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0));
            let tiles = collage_tiles(square(), 2);
            let radius = CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 };
            let image = |rect| RectShape::filled(rect, radius, Color32::WHITE).with_texture(TextureId::User(1), uv);
            ui.painter().add(image(square()));
            cover_hover(ui, &theme(Design::Material3), 1.0, 0.5, |ui| {
                for tile in &tiles {
                    ui.painter().add(image(tile.rect));
                }
            });
            ui.painter().add(image(square()));
            let mut images = Vec::new();
            ui.painter().for_each_shape(|clipped| {
                if let Shape::Rect(rect) = &clipped.shape
                    && rect.brush.is_some()
                {
                    images.push(rect.clone());
                }
            });
            assert_eq!(images.len(), 4);
            assert_eq!(images[0], image(square()));
            assert_eq!(images[3], image(square()));
            for (rect, tile) in images[1..3].iter().zip(tiles) {
                assert_eq!(rect.rect, tile.rect);
                assert_eq!(rect.corner_radius, radius);
                assert_eq!(rect.fill, Color32::from_gray(128));
                let crop = rect.brush.as_ref().unwrap().uv;
                assert_eq!(crop.center(), uv.center());
                assert!(crop.width() < uv.width() && crop.height() < uv.height());
                assert!((crop.aspect_ratio() - uv.aspect_ratio()).abs() < 1e-6);
            }
        });
    }

    #[test]
    fn cover_hover_blends_only_glass_photos_and_preserves_tile_crop_and_corners() {
        use crate::ui::widgets::paint_image;
        use mcrate_providers::CoverImage;
        use std::sync::Arc;

        egui::__run_test_ui(|ui| {
            let glass = theme(Design::LiquidGlass);
            let material = theme(Design::Material3);
            let tile = collage_tiles(square(), 2)[0].rect;
            let radius = CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 };
            let photo = Arc::new(CoverImage { size: [2, 2], rgba: vec![255; 16] });
            let paint = |ui: &mut Ui| paint_image(ui, tile, &photo, radius);
            cover_hover(ui, &glass, 0.0, 0.5, paint);
            cover_hover(ui, &glass, 0.5, 0.5, paint);
            cover_hover(ui, &glass, 1.0, 0.5, paint);
            cover_hover(ui, &material, 1.0, 0.5, paint);
            paint(ui);
            let mut shapes = Vec::new();
            ui.painter().for_each_shape(|clip| {
                if matches!(clip.shape, Shape::Rect(_) | Shape::Vec(_)) {
                    shapes.push(clip.shape.clone());
                }
            });
            let [Shape::Rect(idle), Shape::Vec(pair), Shape::Rect(full), Shape::Rect(m3), Shape::Rect(outside)] = shapes.as_slice() else {
                panic!("При переходе нужны две текстуры, в покое и при полном наведении — одна");
            };
            let [Shape::Rect(sharp), Shape::Rect(soft)] = pair.as_slice() else { panic!("Нет пары текстур") };
            assert_eq!(idle.fill_texture_id(), sharp.fill_texture_id());
            assert_eq!(m3.fill_texture_id(), sharp.fill_texture_id());
            assert_eq!(outside.fill_texture_id(), sharp.fill_texture_id());
            assert_ne!(sharp.fill_texture_id(), soft.fill_texture_id());
            assert_eq!(full.fill_texture_id(), soft.fill_texture_id());
            assert_eq!(sharp.fill.blend(soft.fill), idle.fill);
            assert_eq!(soft.fill.r(), 64);
            assert_eq!(outside.fill, Color32::WHITE);
            let uv = sharp.brush.as_ref().unwrap().uv;
            assert_eq!(soft.brush.as_ref().unwrap().uv, uv);
            assert!(idle.brush.as_ref().unwrap().uv.width() > uv.width());
            assert!(full.brush.as_ref().unwrap().uv.width() < uv.width());
            for rect in [sharp, soft, full] {
                assert_eq!(rect.rect, tile);
                assert_eq!(rect.corner_radius, radius);
            }
        });
    }

    #[test]
    fn cover_hover_dims_translucent_placeholders_without_changing_opacity() {
        egui::__run_test_ui(|ui| {
            cover_hover(ui, &theme(Design::LiquidGlass), 0.0, 0.5, |ui| {
                ui.painter().circle_filled(square().center(), 50.0, Color32::from_white_alpha(180));
            });
            let mut fills = Vec::new();
            ui.painter().for_each_shape(|clipped| {
                if let Shape::Circle(circle) = &clipped.shape {
                    fills.push(circle.fill);
                }
            });
            assert_eq!(fills, [Color32::from_rgba_premultiplied(90, 90, 90, 180)]);
        });
    }

    fn online(id: &str, cover: Option<&str>) -> Track {
        Track {
            id: id.into(),
            provider: ProviderKind::SoundCloud,
            title: id.into(),
            artists: vec![],
            duration_secs: 1,
            cover_url: cover.map(str::to_string),
            ..Default::default()
        }
    }

    fn local(id: &str) -> Track {
        Track { provider: ProviderKind::Local, ..online(id, None) }
    }

    fn ids(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|t| t.id.as_str()).collect()
    }

    #[test]
    fn collage_sample_takes_distinct_covers_first() {
        // Первые три трека одного альбома: плитка нужна одна, остальные места занимают другие обложки.
        let tracks =
            [online("1", Some("a")), online("2", Some("a")), online("3", Some("a")), online("4", Some("b")), online("5", Some("c"))];
        assert_eq!(ids(&collage_sample(&tracks)), ["1", "4", "5"]);
    }

    #[test]
    fn collage_sample_stops_at_four_and_skips_pictureless_online() {
        let tracks: Vec<Track> = (0..30).map(|i| online(&i.to_string(), Some(&format!("c{i}")))).collect();
        assert_eq!(collage_sample(&tracks).len(), COLLAGE_MAX_TILES);
        let mixed = [online("x", None), online("y", Some("a")), local("z")];
        assert_eq!(ids(&collage_sample(&mixed)), ["y", "z"], "онлайн без обложки пропущен, свой файл берём (обложка может быть в теге)");
    }

    #[test]
    fn collage_sample_falls_back_to_one_placeholder() {
        let bare = [online("x", None), online("y", None)];
        assert_eq!(ids(&collage_sample(&bare)), ["x"]);
        assert!(collage_sample(&[]).is_empty());
    }

    #[test]
    fn collage_sample_does_not_scan_a_huge_list() {
        // Подходящие треки только после окна просмотра: берём заглушку, а не перебираем тысячи.
        let mut tracks: Vec<Track> = (0..COLLAGE_SCAN).map(|i| online(&i.to_string(), None)).collect();
        tracks.push(online("late", Some("a")));
        assert_eq!(ids(&collage_sample(&tracks)), ["0"]);
    }

    #[test]
    fn collage_has_one_tile_per_track_up_to_four() {
        for (count, tiles) in [(1, 1), (2, 2), (3, 3), (4, 4), (9, 4)] {
            assert_eq!(collage_tiles(square(), count).len(), tiles, "треков: {count}");
        }
        assert_eq!(collage_tiles(square(), 0).len(), 1, "ноль считается как один");
    }

    #[test]
    fn collage_tiles_stay_inside_and_do_not_overlap() {
        for count in 1..=4 {
            let tiles = collage_tiles(square(), count);
            for (i, a) in tiles.iter().enumerate() {
                assert!(square().contains_rect(a.rect), "плитка вышла за обложку: {a:?}");
                assert!(a.rect.width() > 1.0 && a.rect.height() > 1.0);
                for b in &tiles[i + 1..] {
                    assert!(!a.rect.intersects(b.rect) || a.rect.intersect(b.rect).area() < 0.01, "плитки пересекаются: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn collage_fills_the_whole_square() {
        for count in 1..=4 {
            let tiles = collage_tiles(square(), count);
            let area: f32 = tiles.iter().map(|t| t.rect.area()).sum();
            let gaps = square().area() - area;
            assert!(gaps >= 0.0 && gaps <= square().area() * 0.06, "треков {count}: зазоры занимают {gaps}");
        }
    }

    #[test]
    fn each_square_corner_is_rounded_by_exactly_one_tile() {
        for count in 1..=4 {
            let tiles = collage_tiles(square(), count);
            for corner in 0..4 {
                let owners = tiles.iter().filter(|t| t.outer[corner]).count();
                assert_eq!(owners, 1, "треков {count}, угол {corner}: внешний угол должен скруглять ровно одна плитка");
            }
        }
    }

    #[test]
    fn tiles_are_separated_by_the_gap() {
        let two = collage_tiles(square(), 2);
        assert_eq!(two[1].rect.left() - two[0].rect.right(), COLLAGE_GAP);
        let grid = collage_tiles(square(), 4);
        assert_eq!(grid[1].rect.left() - grid[0].rect.right(), COLLAGE_GAP);
        assert_eq!(grid[2].rect.top() - grid[0].rect.bottom(), COLLAGE_GAP);
        let three = collage_tiles(square(), 3);
        assert_eq!(three[2].rect.top() - three[1].rect.bottom(), COLLAGE_GAP);
    }
}
