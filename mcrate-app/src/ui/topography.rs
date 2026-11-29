//! «Звуковая топография»: линии высот (изолинии), как на карте рельефа. Рисуется вместо волны и
//! занимает всю область главного экрана, а не только место волны.
//!
//! Как это устроено:
//!   • есть скалярное поле «высоты» на сетке. Основа: гладкий шум, который медленно меняется во времени
//!     (на паузе рельеф лениво дрейфует, при воспроизведении живее);
//!   • поверх шума стоят `BANDS` «источников звука», у каждого своя группа полос спектра из `Controller::visualizer`.
//!     Чем громче полоса, тем выше «гора» вокруг её источника и тем больше вокруг неё колец. Раскладка зеркальная,
//!     как у волны: басы ближе к центру, высокие по краям. На паузе спектр игнорируется, горы плавно оседают;
//!   • изолинии (линии одной высоты) ищет алгоритм marching squares («шагающие квадраты»): на каждой клетке сетки
//!     смотрим, какие углы выше уровня, и соединяем точки пересечения со сторонами клетки;
//!   • каждая пятая линия («главная», как на картах) рисуется основным цветом темы, остальные цветом `secondary`,
//!     а самые высокие пики переходят в `tertiary`. Край панели гасит линии, чтобы они не торчали из скруглённых углов.
//!
//! UI сам звук не трогает: спектр приходит готовым снимком, как и у волны (`ui/wave.rs`).

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

use mcrate_audio::VISUALIZER_POINTS;

use crate::theme::with_alpha;

/// Сколько источников звука на поле (каждый слушает свою группу полос спектра).
pub(crate) const BANDS: usize = 24;
/// Шаг сетки поля, px. Меньше: линии глаже, но дороже для процессора.
const CELL_PX: f32 = 18.0;
/// Шаг сетки в закадровом проходе стекла: через стекло видно только размытое пятно, мелкая сетка не нужна.
const CELL_PX_BACKDROP: f32 = 40.0;
/// Размер самой крупной «горы» шума, px.
const NOISE_SCALE_PX: f32 = 340.0;
/// Перепад высоты между соседними линиями. Поле шума лежит примерно в 0..1, пики от звука добавляют ещё до `AUDIO_GAIN`.
const LEVEL_STEP: f32 = 0.065;
/// Каждая какая по счёту линия «главная» (толще и ярче).
const INDEX_EVERY: i32 = 5;
/// Высота горы вокруг источника при самой громкой полосе.
const AUDIO_GAIN: f32 = 0.85;
/// Радиус горы вокруг источника относительно меньшей стороны области, и его границы в px.
const BUMP_SIGMA_FRAC: f32 = 0.16;
const BUMP_SIGMA_MIN_PX: f32 = 80.0;
const BUMP_SIGMA_MAX_PX: f32 = 190.0;
/// Скорость сдвига шума по времени (в клетках шума за секунду): пауза, воспроизведение, добавка от громкости.
const IDLE_SPEED: f32 = 0.035;
const PLAY_SPEED: f32 = 0.12;
const ENERGY_SPEED: f32 = 0.25;
/// Скорость роста и спада уровня полосы, 1/с (быстро растёт, медленно оседает).
const ATTACK_RATE: f32 = 16.0;
const RELEASE_RATE: f32 = 3.2;
/// Усиление уровней спектра: у высоких частот сигнал слабее, поэтому множитель растёт к высоким полосам.
const LEVEL_GAIN_LOW: f32 = 1.4;
const LEVEL_GAIN_HIGH: f32 = 3.0;
/// Ширина полосы у края области, где линии затухают, px (радиус скругления панелей 28 px).
const EDGE_FADE_PX: f32 = 36.0;
/// Прозрачность обычных и главных линий в тёмной и светлой схеме (0..255), до усиления от громкости.
const LINE_ALPHA_DARK: f32 = 58.0;
const LINE_ALPHA_LIGHT: f32 = 84.0;
const INDEX_ALPHA_DARK: f32 = 150.0;
const INDEX_ALPHA_LIGHT: f32 = 175.0;
/// Толщина обычной и главной линии, px.
const LINE_WIDTH: f32 = 1.0;
const INDEX_WIDTH: f32 = 1.5;
/// На каких высотах обычные линии начинают краситься из `secondary` в `tertiary` (пики от звука).
const PEAK_FROM: f32 = 0.95;
const PEAK_TO: f32 = 1.5;

/// Что UI сообщает топографии на этот кадр.
pub(crate) struct TopoInput<'a> {
    /// Время кадра (с). Повторный вызов с тем же временем (второй проход стекла) ничего не меняет.
    pub now: f64,
    pub playing: bool,
    /// Уровни спектра 0..1 (индекс 0 низкие частоты). None или пауза = тишина.
    pub spectrum: Option<&'a [f32]>,
    /// «Уменьшить анимацию»: рельеф замирает и не реагирует на звук.
    pub reduce_motion: bool,
}

/// Состояние топографии между кадрами (хранится в памяти egui).
#[derive(Clone, Default)]
pub(crate) struct TopoSim {
    t_prev: f64,
    started: bool,
    /// Накопленный сдвиг шума по времени. Именно накопленный (+= скорость * dt): иначе при смене скорости рельеф скачет.
    phase: f64,
    /// 0..1: насколько «играет» (плавно).
    play: f32,
    /// Сглаженные уровни источников.
    bands: [f32; BANDS],
    /// Средний уровень всех источников, 0..1.
    energy: f32,
}

/// Доля пути до цели за `dt` при экспоненциальном сглаживании со скоростью `rate`.
fn smooth(dt: f32, rate: f32) -> f32 {
    1.0 - (-dt * rate).exp()
}

/// Плавная ступенька 0..1 между `a` и `b`.
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl TopoSim {
    /// Нужна ли перерисовка с высокой частотой: музыка играет или горы ещё не осели.
    pub(crate) fn busy(&self) -> bool {
        self.play > 0.02 || self.energy > 0.01
    }

    /// Один шаг симуляции.
    pub(crate) fn step(&mut self, inp: &TopoInput) {
        if inp.reduce_motion {
            // Статичная картинка: без дрейфа и без реакции на звук.
            *self = TopoSim::default();
            return;
        }
        let dt = ((inp.now - self.t_prev) as f32).clamp(0.0, 0.1);
        if !self.started {
            self.started = true;
            self.t_prev = inp.now;
            return;
        }
        self.t_prev = inp.now;
        if dt <= 0.0 {
            return;
        }
        let target = if inp.playing { 1.0 } else { 0.0 };
        self.play += (target - self.play) * smooth(dt, if inp.playing { 2.0 } else { 1.1 });

        let levels = band_levels(inp.spectrum.filter(|_| inp.playing));
        let mut sum = 0.0;
        for (band, &goal) in self.bands.iter_mut().zip(levels.iter()) {
            let rate = if goal > *band { ATTACK_RATE } else { RELEASE_RATE };
            *band += (goal - *band) * smooth(dt, rate);
            sum += *band;
        }
        self.energy = sum / BANDS as f32;
        let speed = IDLE_SPEED + (PLAY_SPEED - IDLE_SPEED) * self.play + ENERGY_SPEED * self.energy;
        self.phase += speed as f64 * dt as f64;
    }
}

/// Спектр (до 128 полос) сворачивается в `BANDS` уровней 0..1: берём среднее по группе полос.
/// Без спектра (None) все уровни нули.
fn band_levels(spectrum: Option<&[f32]>) -> [f32; BANDS] {
    let mut out = [0.0; BANDS];
    let Some(spectrum) = spectrum else { return out };
    let n = spectrum.len().min(VISUALIZER_POINTS);
    if n == 0 {
        return out;
    }
    for (i, level) in out.iter_mut().enumerate() {
        let lo = i * n / BANDS;
        let hi = ((i + 1) * n / BANDS).clamp(lo + 1, n);
        let avg = spectrum[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
        let gain = LEVEL_GAIN_LOW + (LEVEL_GAIN_HIGH - LEVEL_GAIN_LOW) * i as f32 / BANDS as f32;
        *level = (avg * gain).clamp(0.0, 1.0).sqrt();
    }
    out
}

/// Положение источника номер `i` в долях области (0..1). Низкие частоты (малые `i`) ближе к центру по горизонтали,
/// чётные номера слева от центра, нечётные справа; высота у каждого своя, но постоянная.
fn anchor(i: usize) -> Pos2 {
    let rank = (i / 2) as f32 + 0.5;
    let side = if i % 2 == 0 { -1.0 } else { 1.0 };
    let x = 0.5 + side * 0.46 * rank / (BANDS / 2) as f32;
    let y = 0.18 + 0.64 * hash3(i as i32, 7, 3);
    pos2(x, y)
}

/// Псевдослучайное число 0..1 по трём целым (хеш-функция: одинаковый вход всегда даёт одинаковый выход).
fn hash3(ix: i32, iy: i32, iz: i32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x8da6_b343) ^ (iy as u32).wrapping_mul(0xd816_3841) ^ (iz as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}

/// Трёхмерный «value noise» (гладкий шум): значения в узлах решётки случайные, между узлами плавная интерполяция.
/// Третья ось это время: двигаясь по ней, рельеф плавно перетекает.
fn noise3(x: f32, y: f32, z: f32) -> f32 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let fade = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy, fz) = (fade(x - x0), fade(y - y0), fade(z - z0));
    let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let corner = |dx: i32, dy: i32, dz: i32| hash3(ix + dx, iy + dy, iz + dz);
    let plane = |dz: i32| {
        let top = lerp(corner(0, 0, dz), corner(1, 0, dz), fx);
        let bottom = lerp(corner(0, 1, dz), corner(1, 1, dz), fx);
        lerp(top, bottom, fy)
    };
    lerp(plane(0), plane(1), fz)
}

/// Две октавы шума (крупные формы и мелкая рябь), результат примерно 0..1.
fn terrain(x: f32, y: f32, z: f32) -> f32 {
    0.68 * noise3(x, y, z) + 0.32 * noise3(2.03 * x + 17.0, 2.03 * y + 5.0, 2.03 * z + 11.0)
}

/// Поле высот на сетке `nx` x `ny` узлов, покрывающей область `size`. Значения лежат по строкам.
struct Field {
    nx: usize,
    ny: usize,
    /// Размер одной клетки, px (подогнан так, чтобы сетка точно закрыла область).
    cell: Vec2,
    values: Vec<f32>,
}

/// Считает поле высот: шум плюс горы вокруг источников звука.
fn sample_field(sim: &TopoSim, size: Vec2, cell_px: f32) -> Field {
    let nx = ((size.x / cell_px).ceil() as usize).max(1) + 1;
    let ny = ((size.y / cell_px).ceil() as usize).max(1) + 1;
    let cell = vec2(size.x / (nx - 1) as f32, size.y / (ny - 1) as f32);
    let sigma = (BUMP_SIGMA_FRAC * size.x.min(size.y)).clamp(BUMP_SIGMA_MIN_PX, BUMP_SIGMA_MAX_PX);
    let (inv_two_sigma2, cutoff2) = (1.0 / (2.0 * sigma * sigma), 9.0 * sigma * sigma);
    let z = sim.phase as f32;
    let drift = z * 0.15; // шум ещё и медленно ползёт вбок, а не только перетекает на месте
    // Активные источники (тихие пропускаем): положение в px и высота горы.
    let bumps: Vec<(Pos2, f32)> = (0..BANDS)
        .filter(|&i| sim.bands[i] > 0.01)
        .map(|i| {
            let a = anchor(i);
            (pos2(a.x * size.x, a.y * size.y), AUDIO_GAIN * sim.bands[i])
        })
        .collect();

    let mut values = Vec::with_capacity(nx * ny);
    for j in 0..ny {
        let y = j as f32 * cell.y;
        for i in 0..nx {
            let x = i as f32 * cell.x;
            let mut h = terrain(x / NOISE_SCALE_PX + drift, y / NOISE_SCALE_PX, z);
            for &(c, amp) in &bumps {
                let d2 = (x - c.x) * (x - c.x) + (y - c.y) * (y - c.y);
                if d2 < cutoff2 {
                    h += amp * (-d2 * inv_two_sigma2).exp();
                }
            }
            values.push(h);
        }
    }
    Field { nx, ny, cell, values }
}

/// Отрезок изолинии.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Segment {
    pub a: Pos2,
    pub b: Pos2,
    /// Номер уровня: высота линии равна `k * LEVEL_STEP`. Главные линии кратны `INDEX_EVERY`.
    pub k: i32,
}

/// Стороны клетки: сверху, справа, снизу, слева.
const TOP: u8 = 0;
const RIGHT: u8 = 1;
const BOTTOM: u8 = 2;
const LEFT: u8 = 3;

/// Какие стороны клетки соединяет линия. Номер случая: верхний левый угол выше уровня = 1, верхний правый = 2,
/// нижний правый = 4, нижний левый = 8. Случаи 5 и 10 неоднозначны (седло): решает значение в центре клетки.
fn case_edges(case: u8, center_above: bool) -> [Option<(u8, u8)>; 2] {
    match case {
        1 | 14 => [Some((LEFT, TOP)), None],
        2 | 13 => [Some((TOP, RIGHT)), None],
        3 | 12 => [Some((LEFT, RIGHT)), None],
        4 | 11 => [Some((RIGHT, BOTTOM)), None],
        6 | 9 => [Some((TOP, BOTTOM)), None],
        7 | 8 => [Some((LEFT, BOTTOM)), None],
        5 if center_above => [Some((TOP, RIGHT)), Some((LEFT, BOTTOM))],
        5 => [Some((LEFT, TOP)), Some((RIGHT, BOTTOM))],
        10 if center_above => [Some((LEFT, TOP)), Some((RIGHT, BOTTOM))],
        10 => [Some((TOP, RIGHT)), Some((LEFT, BOTTOM))],
        _ => [None, None], // 0 и 15: линия клетку не пересекает
    }
}

/// Ищет изолинии поля алгоритмом marching squares. Координаты отрезков считаются от левого верхнего угла сетки.
/// Для каждой клетки перебираются только уровни, лежащие между её наименьшим и наибольшим углом.
fn contour_segments(field: &Field, step: f32, out: &mut Vec<Segment>) {
    let (nx, cell) = (field.nx, field.cell);
    let v = |i: usize, j: usize| field.values[j * nx + i];
    for j in 0..field.ny - 1 {
        for i in 0..nx - 1 {
            let (tl, tr, br, bl) = (v(i, j), v(i + 1, j), v(i + 1, j + 1), v(i, j + 1));
            let (lo, hi) = (tl.min(tr).min(br).min(bl), tl.max(tr).max(br).max(bl));
            let (x0, y0) = (i as f32 * cell.x, j as f32 * cell.y);
            let center = (tl + tr + br + bl) * 0.25;
            let (k_from, k_to) = ((lo / step).floor() as i32 + 1, (hi / step).floor() as i32);
            for k in k_from..=k_to {
                let level = k as f32 * step;
                let case = (tl >= level) as u8 | ((tr >= level) as u8) << 1 | ((br >= level) as u8) << 2 | ((bl >= level) as u8) << 3;
                // Точка пересечения линии уровня со стороной клетки (линейная интерполяция между углами).
                let point = |edge: u8| match edge {
                    TOP => pos2(x0 + cell.x * (level - tl) / (tr - tl), y0),
                    RIGHT => pos2(x0 + cell.x, y0 + cell.y * (level - tr) / (br - tr)),
                    BOTTOM => pos2(x0 + cell.x * (level - bl) / (br - bl), y0 + cell.y),
                    _ => pos2(x0, y0 + cell.y * (level - tl) / (bl - tl)),
                };
                for (a, b) in case_edges(case, center >= level).into_iter().flatten() {
                    out.push(Segment { a: point(a), b: point(b), k });
                }
            }
        }
    }
}

/// Цвета темы для топографии (всё берётся из палитры, см. `home_topography`).
#[derive(Clone, Copy)]
pub(crate) struct TopoColors {
    /// Обычные линии на низких высотах (`secondary`).
    pub low: Color32,
    /// Главные линии (`primary`).
    pub index: Color32,
    /// Обычные линии на высоких пиках (`tertiary`).
    pub peak: Color32,
    /// Тёмная ли схема: от неё зависит прозрачность линий.
    pub dark: bool,
}

/// Насколько линия видна у края области: 0 на самом краю и 1 дальше `EDGE_FADE_PX` от него.
fn edge_fade(rect: Rect, p: Pos2) -> f32 {
    let d = (p.x - rect.left()).min(rect.right() - p.x).min(p.y - rect.top()).min(rect.bottom() - p.y);
    smoothstep(0.0, EDGE_FADE_PX, d)
}

/// Рисует топографию на всей области `rect`. `backdrop`: закадровый проход стекла (грубая сетка).
/// Рисование это разбор отрезков и раскраска, функция короткая; поле и поиск линий вынесены выше.
pub(crate) fn paint(painter: &Painter, rect: Rect, sim: &TopoSim, colors: TopoColors, backdrop: bool) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let field = sample_field(sim, rect.size(), if backdrop { CELL_PX_BACKDROP } else { CELL_PX });
    let mut segments = Vec::new();
    contour_segments(&field, LEVEL_STEP, &mut segments);

    let (line_alpha, index_alpha) = if colors.dark { (LINE_ALPHA_DARK, INDEX_ALPHA_DARK) } else { (LINE_ALPHA_LIGHT, INDEX_ALPHA_LIGHT) };
    // Громкая музыка делает линии ярче; в закадровом проходе линии толще, чтобы пятно не рассыпалось.
    let boost = 1.0 + 0.9 * sim.energy;
    let width_k = if backdrop { 2.0 } else { 1.0 };
    let mut shapes = Vec::with_capacity(segments.len());
    for seg in &segments {
        let (a, b) = (rect.min + seg.a.to_vec2(), rect.min + seg.b.to_vec2());
        let fade = edge_fade(rect, pos2((a.x + b.x) * 0.5, (a.y + b.y) * 0.5));
        if fade <= 0.0 {
            continue;
        }
        let (color, alpha, width) = if seg.k.rem_euclid(INDEX_EVERY) == 0 {
            (colors.index, index_alpha, INDEX_WIDTH)
        } else {
            let t = smoothstep(PEAK_FROM, PEAK_TO, seg.k as f32 * LEVEL_STEP);
            (colors.low.lerp_to_gamma(colors.peak, t), line_alpha, LINE_WIDTH)
        };
        let alpha = (alpha * boost * fade).min(255.0) as u8;
        shapes.push(Shape::line_segment([a, b], Stroke::new(width * width_k, with_alpha(color, alpha))));
    }
    painter.extend(shapes);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Поле-«конус»: значение равно расстоянию до центра, поэтому линии уровня это окружности.
    fn cone(n: usize) -> Field {
        let c = (n - 1) as f32 * 0.5;
        let mut values = Vec::new();
        for j in 0..n {
            for i in 0..n {
                values.push(((i as f32 - c).powi(2) + (j as f32 - c).powi(2)).sqrt());
            }
        }
        Field { nx: n, ny: n, cell: vec2(1.0, 1.0), values }
    }

    #[test]
    fn cone_gives_circles_at_the_right_radius() {
        let field = cone(41);
        let c = 20.0;
        let mut segments = Vec::new();
        contour_segments(&field, 4.0, &mut segments);
        assert!(!segments.is_empty());
        for seg in &segments {
            let level = seg.k as f32 * 4.0;
            for p in [seg.a, seg.b] {
                let r = ((p.x - c).powi(2) + (p.y - c).powi(2)).sqrt();
                assert!((r - level).abs() < 0.3, "уровень {level}: точка на радиусе {r}");
            }
        }
        // Есть кольца нескольких уровней, а не одно.
        let levels: std::collections::BTreeSet<i32> = segments.iter().map(|s| s.k).collect();
        assert!(levels.len() >= 4, "{levels:?}");
    }

    #[test]
    fn flat_field_has_no_lines() {
        let field = Field { nx: 5, ny: 5, cell: vec2(1.0, 1.0), values: vec![0.5; 25] };
        let mut segments = Vec::new();
        contour_segments(&field, 1.0, &mut segments);
        assert!(segments.is_empty());
    }

    #[test]
    fn saddle_cell_gives_two_segments() {
        // Верхний левый и нижний правый углы выше уровня, остальные ниже, центр тоже выше: две линии в одной клетке.
        let field = Field { nx: 2, ny: 2, cell: vec2(1.0, 1.0), values: vec![3.0, 0.0, 0.0, 3.0] };
        let mut segments = Vec::new();
        contour_segments(&field, 1.0, &mut segments);
        let at_level_one = segments.iter().filter(|s| s.k == 1).count();
        assert_eq!(at_level_one, 2);
    }

    #[test]
    fn segments_stay_inside_the_grid() {
        let sim = TopoSim::default();
        let size = vec2(500.0, 300.0);
        let field = sample_field(&sim, size, CELL_PX);
        let mut segments = Vec::new();
        contour_segments(&field, LEVEL_STEP, &mut segments);
        assert!(!segments.is_empty(), "шум без звука всё равно рисует рельеф");
        for seg in &segments {
            for p in [seg.a, seg.b] {
                assert!(p.x >= -0.01 && p.x <= size.x + 0.01 && p.y >= -0.01 && p.y <= size.y + 0.01, "{p:?}");
            }
        }
    }

    #[test]
    fn silence_and_missing_spectrum_give_zero_levels() {
        assert_eq!(band_levels(None), [0.0; BANDS]);
        assert_eq!(band_levels(Some(&[])), [0.0; BANDS]);
        assert_eq!(band_levels(Some(&[0.0; VISUALIZER_POINTS])), [0.0; BANDS]);
        let loud = band_levels(Some(&[1.0; VISUALIZER_POINTS]));
        assert!(loud.iter().all(|&l| (0.99..=1.0).contains(&l)));
    }

    #[test]
    fn anchors_lie_inside_the_area() {
        for i in 0..BANDS {
            let a = anchor(i);
            assert!((0.0..=1.0).contains(&a.x) && (0.0..=1.0).contains(&a.y), "{i}: {a:?}");
        }
    }

    fn input(now: f64, playing: bool, spectrum: Option<&[f32]>, reduce_motion: bool) -> TopoInput<'_> {
        TopoInput { now, playing, spectrum, reduce_motion }
    }

    #[test]
    fn reduce_motion_freezes_everything() {
        let loud = [1.0; VISUALIZER_POINTS];
        let mut sim = TopoSim::default();
        for t in 0..10 {
            sim.step(&input(t as f64 * 0.016, true, Some(&loud), true));
        }
        assert_eq!(sim.phase, 0.0);
        assert_eq!(sim.energy, 0.0);
        assert!(!sim.busy());
    }

    #[test]
    fn music_raises_energy_and_silence_lowers_it() {
        let loud = [0.8; VISUALIZER_POINTS];
        let mut sim = TopoSim::default();
        let mut t = 0.0;
        for _ in 0..120 {
            t += 0.016;
            sim.step(&input(t, true, Some(&loud), false));
        }
        assert!(sim.energy > 0.3 && sim.busy(), "энергия {}", sim.energy);
        for _ in 0..600 {
            t += 0.016;
            sim.step(&input(t, false, Some(&loud), false)); // на паузе спектр игнорируется
        }
        assert!(sim.energy < 0.01 && !sim.busy(), "энергия {}", sim.energy);
    }

    #[test]
    fn repeated_call_with_same_time_changes_nothing() {
        let mut sim = TopoSim::default();
        sim.step(&input(1.0, true, None, false));
        sim.step(&input(1.05, true, None, false));
        let (phase, play) = (sim.phase, sim.play);
        sim.step(&input(1.05, true, None, false));
        assert_eq!((sim.phase, sim.play), (phase, play));
    }

    #[test]
    fn edge_fade_is_zero_on_the_edge_and_one_inside() {
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(400.0, 300.0));
        assert_eq!(edge_fade(rect, pos2(10.0, 100.0)), 0.0);
        assert_eq!(edge_fade(rect, rect.center()), 1.0);
        assert!(edge_fade(rect, pos2(25.0, 100.0)) > 0.0);
    }
}
