//! «Звуковая топография»: линии высот (изолинии), как на карте рельефа. Рисуется вместо волны и
//! занимает всю область главного экрана, а не только место волны.
//!
//! Как это устроено:
//!   • есть скалярное поле «высоты» на сетке. Основа: градиентный шум Перлина (плавнее value-шума: у того линии
//!     вытягиваются вдоль осей сетки и выглядят угловатыми), он медленно меняется во времени
//!     (на паузе рельеф лениво дрейфует, при воспроизведении чуть живее);
//!   • звук влияет на рельеф едва заметно: `BANDS` «источников» добавляют невысокие холмы (`AUDIO_GAIN`, доли шага
//!     между линиями), а при старте трека весь рельеф плавно расходится от центра на `PLAY_EXPAND`.
//!     Спектр сглаживается медленно, поэтому в такт музыке ничего не дёргается. На паузе спектр игнорируется;
//!   • изолинии ищет marching squares («шагающие квадраты»), затем отрезки сшиваются в сплошные ломаные
//!     и сглаживаются алгоритмом Chaikin (срезание углов). Это и убирает «угловатость»: без сшивки каждый отрезок
//!     рисовался отдельно, и на стыках были видны изломы;
//!   • каждая пятая линия («главная», как на картах) рисуется основным цветом темы, остальные цветом `secondary`,
//!     самые высокие места переходят в `tertiary`. Край панели гасит линии, чтобы они не торчали из скруглённых углов.
//!
//! UI сам звук не трогает: спектр приходит готовым снимком, как и у волны (`ui/wave.rs`).

use egui::epaint::{PathShape, PathStroke};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

use mcrate_audio::VISUALIZER_POINTS;

use crate::theme::with_alpha;

/// Сколько источников звука на поле (каждый слушает свою группу полос спектра).
pub(crate) const BANDS: usize = 24;
/// Шаг сетки поля, px. Линии после сшивки сглаживаются, поэтому сетка может быть умеренно мелкой.
const CELL_PX: f32 = 10.0;
/// Шаг сетки в закадровом проходе стекла: через стекло видно только размытое пятно, мелкая сетка не нужна.
const CELL_PX_BACKDROP: f32 = 40.0;
/// Сколько раз срезаются углы ломаной (каждый проход вдвое увеличивает число точек и сглаживает линию).
const SMOOTH_PASSES: usize = 2;
/// Размер самой крупной «горы» шума, px.
const NOISE_SCALE_PX: f32 = 340.0;
/// Размах шума вокруг середины 0.5: поле лежит примерно в 0.1..0.9.
const NOISE_AMP: f32 = 0.6;
/// Перепад высоты между соседними линиями.
const LEVEL_STEP: f32 = 0.065;
/// Каждая какая по счёту линия «главная» (толще и ярче).
const INDEX_EVERY: i32 = 5;
/// Высота холма вокруг источника при самой громкой полосе: треть шага между линиями. Холмы соседних источников
/// перекрываются и складываются, так что даже при самом плотном спектре поле поднимается меньше чем на два шага.
const AUDIO_GAIN: f32 = 0.02;
/// Высота, которая вычитается из каждого холма: он плавно доходит до нуля и пропадает без скачка. Раньше тихие холмы
/// отбрасывались разом при пороге, и на паузе в самом конце затухания линии вздрагивали.
const BUMP_MIN: f32 = 0.0002;
/// Радиус холма вокруг источника относительно меньшей стороны области, и его границы в px.
const BUMP_SIGMA_FRAC: f32 = 0.16;
const BUMP_SIGMA_MIN_PX: f32 = 80.0;
const BUMP_SIGMA_MAX_PX: f32 = 190.0;
/// Дальше скольких радиусов холм не считается (там он ниже 1% высоты).
const BUMP_REACH_SIGMAS: f32 = 3.0;
/// Скорость сдвига шума по времени (в клетках шума за секунду): пауза, воспроизведение, добавка от громкости.
/// Добавка от громкости почти нулевая: скорость, зависящая от звука, выглядела как дёрганье.
const IDLE_SPEED: f32 = 0.035;
const PLAY_SPEED: f32 = 0.09;
const ENERGY_SPEED: f32 = 0.01;
/// Насколько рельеф расходится от центра, когда играет трек (0.04 = на 4%), и насколько добавляет громкость.
const PLAY_EXPAND: f32 = 0.04;
const ENERGY_EXPAND: f32 = 0.006;
/// Скорость расширения при старте и сжатия при паузе, 1/с (медленная: рельеф «вдыхает», а не прыгает).
const EXPAND_RATE_UP: f32 = 1.2;
const EXPAND_RATE_DOWN: f32 = 0.8;
/// Скорость роста и спада уровня полосы, 1/с. Медленнее прежнего: короткие удары (бас, хэт) не дёргают линии.
const ATTACK_RATE: f32 = 4.0;
const RELEASE_RATE: f32 = 1.4;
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
/// Насколько громкость делает линии ярче (0.15 = до +15%).
const LOUDNESS_BOOST: f32 = 0.15;
/// Толщина обычной и главной линии, px.
const LINE_WIDTH: f32 = 1.0;
const INDEX_WIDTH: f32 = 1.5;
/// На каких высотах обычные линии начинают краситься из `secondary` в `tertiary` (самые высокие места).
const PEAK_FROM: f32 = 0.78;
const PEAK_TO: f32 = 1.05;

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
    /// 0..1: насколько рельеф расширен (отдельно от `play`: расширение должно идти медленнее).
    expand: f32,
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
    /// Нужна ли перерисовка с высокой частотой: музыка играет или рельеф ещё не осел.
    pub(crate) fn busy(&self) -> bool {
        self.play > 0.02 || self.energy > 0.01 || self.expand > 0.002
    }

    /// Во сколько раз рельеф растянут от центра: 1.0 в покое, чуть больше при музыке.
    fn zoom(&self) -> f32 {
        1.0 + PLAY_EXPAND * self.expand + ENERGY_EXPAND * self.energy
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
        self.expand += (target - self.expand) * smooth(dt, if inp.playing { EXPAND_RATE_UP } else { EXPAND_RATE_DOWN });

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
    let y = 0.18 + 0.64 * (hash_u32(i as i32, 7, 3) & 0xffff) as f32 / 65535.0;
    pos2(x, y)
}

/// Псевдослучайное 32-битное число по трём целым (хеш-функция: одинаковый вход всегда даёт одинаковый выход).
fn hash_u32(ix: i32, iy: i32, iz: i32) -> u32 {
    let mut h = (ix as u32).wrapping_mul(0x8da6_b343) ^ (iy as u32).wrapping_mul(0xd816_3841) ^ (iz as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    h
}

/// Скалярное произведение смещения `(dx, dy, dz)` с одним из 12 направлений градиента (середины рёбер куба,
/// как в улучшенном шуме Перлина 2002 года). Направление выбирается хешем узла решётки.
fn gradient(ix: i32, iy: i32, iz: i32, dx: f32, dy: f32, dz: f32) -> f32 {
    match (hash_u32(ix, iy, iz) >> 8) % 12 {
        0 => dx + dy,
        1 => -dx + dy,
        2 => dx - dy,
        3 => -dx - dy,
        4 => dx + dz,
        5 => -dx + dz,
        6 => dx - dz,
        7 => -dx - dz,
        8 => dy + dz,
        9 => -dy + dz,
        10 => dy - dz,
        _ => -dy - dz,
    }
}

/// Трёхмерный градиентный шум Перлина, результат примерно -1..1. Третья ось это время: двигаясь по ней,
/// рельеф плавно перетекает. Сглаживающая кривая пятой степени даёт непрерывные первую и вторую производные,
/// поэтому изолинии не имеют изломов на границах ячеек решётки.
fn noise3(x: f32, y: f32, z: f32) -> f32 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (dx, dy, dz) = (x - x0, y - y0, z - z0);
    let (fx, fy, fz) = (fade(dx), fade(dy), fade(dz));
    let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let corner = |ox: i32, oy: i32, oz: i32| gradient(ix + ox, iy + oy, iz + oz, dx - ox as f32, dy - oy as f32, dz - oz as f32);
    let plane = |oz: i32| {
        let top = lerp(corner(0, 0, oz), corner(1, 0, oz), fx);
        let bottom = lerp(corner(0, 1, oz), corner(1, 1, oz), fx);
        lerp(top, bottom, fy)
    };
    lerp(plane(0), plane(1), fz)
}

/// Две октавы шума (крупные формы и мелкая рябь), результат примерно 0.1..0.9.
fn terrain(x: f32, y: f32, z: f32) -> f32 {
    let n = 0.68 * noise3(x, y, z) + 0.32 * noise3(2.03 * x + 17.3, 2.03 * y + 5.7, 2.03 * z + 11.1);
    0.5 + NOISE_AMP * n
}

/// Поле высот на сетке `nx` x `ny` узлов, покрывающей область `size`. Значения лежат по строкам.
struct Field {
    nx: usize,
    ny: usize,
    /// Размер одной клетки, px (подогнан так, чтобы сетка точно закрыла область).
    cell: Vec2,
    values: Vec<f32>,
}

/// Считает поле высот: шум плюс невысокие холмы вокруг источников звука.
/// Это числовой цикл по всем узлам сетки, поэтому он длиннее обычного.
fn sample_field(sim: &TopoSim, size: Vec2, cell_px: f32) -> Field {
    let nx = ((size.x / cell_px).ceil() as usize).max(1) + 1;
    let ny = ((size.y / cell_px).ceil() as usize).max(1) + 1;
    let cell = vec2(size.x / (nx - 1) as f32, size.y / (ny - 1) as f32);
    let zoom = sim.zoom();
    let centre = size * 0.5;
    let z = sim.phase as f32;
    let drift = z * 0.15; // шум ещё и медленно ползёт вбок, а не только перетекает на месте
    // Растяжение от центра: точка поля берёт шум из точки, которая ближе к центру в `zoom` раз.
    let xs: Vec<f32> = (0..nx).map(|i| ((i as f32 * cell.x - centre.x) / zoom + centre.x) / NOISE_SCALE_PX + drift).collect();
    let mut values = Vec::with_capacity(nx * ny);
    for j in 0..ny {
        let y = ((j as f32 * cell.y - centre.y) / zoom + centre.y) / NOISE_SCALE_PX;
        values.extend(xs.iter().map(|&x| terrain(x, y, z)));
    }
    let mut field = Field { nx, ny, cell, values };
    add_bumps(&mut field, size, sim, zoom);
    field
}

/// Диапазон узлов сетки `0..n`, лежащих не дальше `reach` от точки `c` (одна ось). None, если диапазон пуст.
fn node_range(c: f32, reach: f32, cell: f32, n: usize) -> Option<(usize, usize)> {
    let lo = ((c - reach) / cell).floor().max(0.0);
    let hi = ((c + reach) / cell).ceil().min((n - 1) as f32);
    (lo <= hi).then_some((lo as usize, hi as usize))
}

/// Добавляет в поле холмы источников. Гауссиана раскладывается на множитель по X и по Y, поэтому `exp` считается
/// только для строки и столбца окна, а не для каждого узла: это в десятки раз дешевле.
fn add_bumps(field: &mut Field, size: Vec2, sim: &TopoSim, zoom: f32) {
    let sigma = (BUMP_SIGMA_FRAC * size.x.min(size.y)).clamp(BUMP_SIGMA_MIN_PX, BUMP_SIGMA_MAX_PX);
    let (inv_two_sigma2, reach) = (1.0 / (2.0 * sigma * sigma), BUMP_REACH_SIGMAS * sigma);
    let centre = size * 0.5;
    let (nx, cell) = (field.nx, field.cell);
    for band in 0..BANDS {
        let amp = AUDIO_GAIN * sim.bands[band] - BUMP_MIN;
        if amp <= 0.0 {
            continue;
        }
        let a = anchor(band);
        // Источники разъезжаются от центра вместе с рельефом.
        let c = centre + (vec2(a.x * size.x, a.y * size.y) - centre) * zoom;
        let (Some((i0, i1)), Some((j0, j1))) = (node_range(c.x, reach, cell.x, nx), node_range(c.y, reach, cell.y, field.ny)) else {
            continue;
        };
        let bell = |n: usize, step: f32, c: f32| (-(n as f32 * step - c).powi(2) * inv_two_sigma2).exp();
        let gx: Vec<f32> = (i0..=i1).map(|i| bell(i, cell.x, c.x)).collect();
        for j in j0..=j1 {
            let wy = amp * bell(j, cell.y, c.y);
            let row = &mut field.values[j * nx + i0..=j * nx + i1];
            for (v, g) in row.iter_mut().zip(&gx) {
                *v += wy * g;
            }
        }
    }
}

/// Сплошная изолиния: ломаная одной высоты.
#[derive(Clone, Debug)]
pub(crate) struct Contour {
    /// Номер уровня: высота линии равна `k * LEVEL_STEP`. Главные линии кратны `INDEX_EVERY`.
    pub k: i32,
    /// Точки от левого верхнего угла сетки.
    pub points: Vec<Pos2>,
    /// Замкнута ли линия (кольцо). Незамкнутые линии начинаются и кончаются на краю сетки.
    pub closed: bool,
}

/// Метка «нет соседа» в таблице связей.
const NONE: u32 = u32::MAX;

/// Номер стороны клетки для таблицы связей. Горизонтальная сторона между узлами (i, j) и (i+1, j) имеет номер
/// `2 * (j * nx + i)`, вертикальная между (i, j) и (i, j+1) номер `2 * (j * nx + i) + 1`. По номеру стороны и уровню
/// точка пересечения восстанавливается однозначно, поэтому соседние клетки получают одну и ту же точку.
fn horizontal_edge(nx: usize, i: usize, j: usize) -> u32 {
    (2 * (j * nx + i)) as u32
}

fn vertical_edge(nx: usize, i: usize, j: usize) -> u32 {
    (2 * (j * nx + i) + 1) as u32
}

/// Какие стороны клетки (i, j) соединяет линия, как пара номеров сторон. Номер случая: верхний левый угол выше
/// уровня = 1, верхний правый = 2, нижний правый = 4, нижний левый = 8. Случаи 5 и 10 неоднозначны (седло):
/// решает значение в центре клетки.
fn case_edges(case: u8, center_above: bool, nx: usize, i: usize, j: usize) -> [Option<(u32, u32)>; 2] {
    let top = horizontal_edge(nx, i, j);
    let bottom = horizontal_edge(nx, i, j + 1);
    let left = vertical_edge(nx, i, j);
    let right = vertical_edge(nx, i + 1, j);
    match case {
        1 | 14 => [Some((left, top)), None],
        2 | 13 => [Some((top, right)), None],
        3 | 12 => [Some((left, right)), None],
        4 | 11 => [Some((right, bottom)), None],
        6 | 9 => [Some((top, bottom)), None],
        7 | 8 => [Some((left, bottom)), None],
        5 if center_above => [Some((top, right)), Some((left, bottom))],
        5 => [Some((left, top)), Some((right, bottom))],
        10 if center_above => [Some((left, top)), Some((right, bottom))],
        10 => [Some((top, right)), Some((left, bottom))],
        _ => [None, None], // 0 и 15: линия клетку не пересекает
    }
}

/// Точка, где линия уровня `level` пересекает сторону с номером `edge` (линейная интерполяция между узлами).
fn edge_point(field: &Field, edge: u32, level: f32) -> Pos2 {
    let n = (edge / 2) as usize;
    let (i, j) = (n % field.nx, n / field.nx);
    let v0 = field.values[n];
    let along = |v1: f32| ((level - v0) / (v1 - v0)).clamp(0.0, 1.0);
    if edge % 2 == 0 {
        pos2((i as f32 + along(field.values[n + 1])) * field.cell.x, j as f32 * field.cell.y)
    } else {
        pos2(i as f32 * field.cell.x, (j as f32 + along(field.values[n + field.nx])) * field.cell.y)
    }
}

/// Запоминает, что сторона `a` соединена линией со стороной `b`. У стороны не больше двух соседей:
/// по одному от каждой из двух клеток, которым она принадлежит.
fn add_link(link: &mut [[u32; 2]], a: u32, b: u32) {
    let slot = &mut link[a as usize];
    if slot[0] == NONE {
        slot[0] = b;
    } else {
        slot[1] = b;
    }
}

/// Идёт по цепочке связанных сторон от `start` и собирает ломаную. Пройденные стороны помечаются как использованные
/// (обе ячейки таблицы становятся `NONE`), поэтому таблица после обхода снова чистая и годится для следующего уровня.
fn trace(field: &Field, link: &mut [[u32; 2]], start: u32, level: f32, k: i32) -> Contour {
    let mut points = Vec::new();
    let (mut prev, mut cur, mut closed) = (NONE, start, false);
    loop {
        points.push(edge_point(field, cur, level));
        let [n0, n1] = link[cur as usize];
        link[cur as usize] = [NONE; 2];
        let next = if n0 != NONE && n0 != prev {
            n0
        } else if n1 != NONE && n1 != prev {
            n1
        } else {
            NONE
        };
        if next == NONE {
            break;
        }
        if link[next as usize] == [NONE; 2] {
            // Пришли в уже пройденную сторону: это начало кольца.
            closed = next == start;
            break;
        }
        (prev, cur) = (cur, next);
    }
    Contour { k, points, closed }
}

/// Сшивает отрезки одного уровня в сплошные ломаные. Сначала идём от концов (сторон с одним соседом), чтобы
/// незамкнутые линии не разорвались посередине, потом собираем оставшиеся кольца.
fn chain_level(field: &Field, link: &mut [[u32; 2]], segs: &[(u32, u32)], k: i32, step: f32, out: &mut Vec<Contour>) {
    for &(a, b) in segs {
        add_link(link, a, b);
        add_link(link, b, a);
    }
    let level = k as f32 * step;
    let ends = segs.iter().flat_map(|&(a, b)| [a, b]);
    for e in ends.clone() {
        let [n0, n1] = link[e as usize];
        if n0 != NONE && n1 == NONE {
            out.push(trace(field, link, e, level, k));
        }
    }
    for e in ends {
        if link[e as usize][0] != NONE {
            out.push(trace(field, link, e, level, k));
        }
    }
}

/// Ищет изолинии поля алгоритмом marching squares и сшивает их в ломаные. Для каждой клетки перебираются только
/// уровни, лежащие между её наименьшим и наибольшим углом. Это числовой цикл по всей сетке, поэтому он длиннее обычного.
fn contour_lines(field: &Field, step: f32) -> Vec<Contour> {
    let (nx, ny) = (field.nx, field.ny);
    let (lo, hi) = field.values.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    let (k_min, k_max) = ((lo / step).floor() as i32 + 1, (hi / step).floor() as i32);
    if !(lo.is_finite() && hi.is_finite()) || k_max < k_min || k_max - k_min > 512 {
        return Vec::new();
    }
    let mut by_level: Vec<Vec<(u32, u32)>> = vec![Vec::new(); (k_max - k_min + 1) as usize];
    let v = |i: usize, j: usize| field.values[j * nx + i];
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let (tl, tr, br, bl) = (v(i, j), v(i + 1, j), v(i + 1, j + 1), v(i, j + 1));
            let (cell_lo, cell_hi) = (tl.min(tr).min(br).min(bl), tl.max(tr).max(br).max(bl));
            let center = (tl + tr + br + bl) * 0.25;
            let (from, to) = (((cell_lo / step).floor() as i32 + 1).max(k_min), ((cell_hi / step).floor() as i32).min(k_max));
            for k in from..=to {
                let level = k as f32 * step;
                let case = (tl >= level) as u8 | ((tr >= level) as u8) << 1 | ((br >= level) as u8) << 2 | ((bl >= level) as u8) << 3;
                for (a, b) in case_edges(case, center >= level, nx, i, j).into_iter().flatten() {
                    by_level[(k - k_min) as usize].push((a, b));
                }
            }
        }
    }
    let mut link = vec![[NONE; 2]; 2 * nx * ny];
    let mut out = Vec::new();
    for (idx, segs) in by_level.iter().enumerate() {
        chain_level(field, &mut link, segs, k_min + idx as i32, step, &mut out);
    }
    out
}

/// Один проход Chaikin: каждый угол ломаной срезается двумя новыми точками на четверти длины звена от его концов.
/// Незамкнутая линия сохраняет крайние точки (они лежат на краю сетки), кольцо обрабатывается по кругу.
fn chaikin(points: &[Pos2], closed: bool) -> Vec<Pos2> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let cut = |a: Pos2, b: Pos2| (a + (b - a) * 0.25, a + (b - a) * 0.75);
    let mut out = Vec::with_capacity(n * 2);
    if closed {
        for i in 0..n {
            let (q, r) = cut(points[i], points[(i + 1) % n]);
            out.extend([q, r]);
        }
        return out;
    }
    out.push(points[0]);
    for i in 0..n - 1 {
        let (q, r) = cut(points[i], points[i + 1]);
        if i > 0 {
            out.push(q);
        }
        if i < n - 2 {
            out.push(r);
        }
    }
    out.push(points[n - 1]);
    out
}

/// Сглаживает ломаную `passes` раз.
fn smooth_line(points: Vec<Pos2>, closed: bool, passes: usize) -> Vec<Pos2> {
    (0..passes).fold(points, |p, _| chaikin(&p, closed))
}

/// Цвета темы для топографии (всё берётся из палитры, см. `home_topography`).
#[derive(Clone, Copy)]
pub(crate) struct TopoColors {
    /// Обычные линии на низких высотах (`secondary`).
    pub low: Color32,
    /// Главные линии (`primary`).
    pub index: Color32,
    /// Обычные линии на высоких местах (`tertiary`).
    pub peak: Color32,
    /// Тёмная ли схема: от неё зависит прозрачность линий.
    pub dark: bool,
}

/// Насколько линия видна у края области: 0 на самом краю и 1 дальше `EDGE_FADE_PX` от него.
fn edge_fade(rect: Rect, p: Pos2) -> f32 {
    let d = (p.x - rect.left()).min(rect.right() - p.x).min(p.y - rect.top()).min(rect.bottom() - p.y);
    smoothstep(0.0, EDGE_FADE_PX, d)
}

/// Как нарисовать одну линию: цвет, базовая прозрачность и толщина.
struct LineStyle {
    color: Color32,
    alpha: f32,
    width: f32,
}

/// Собирает фигуру из ломаной. Прозрачность у края области плавно падает до нуля, причём по вершинам, а не по
/// отрезкам: вдоль одной линии она меняется без ступенек. Линии, целиком лежащие вдали от края, рисуются
/// обычным штрихом (это быстрее), целиком у края (невидимые) пропускаются.
fn line_shape(points: Vec<Pos2>, closed: bool, rect: Rect, style: &LineStyle) -> Option<Shape> {
    let (min_fade, max_fade) = points.iter().fold((1.0f32, 0.0f32), |(lo, hi), &p| {
        let f = edge_fade(rect, p);
        (lo.min(f), hi.max(f))
    });
    if max_fade <= 0.0 {
        return None;
    }
    let (color, alpha) = (style.color, style.alpha);
    let stroke: PathStroke = if min_fade >= 1.0 {
        Stroke::new(style.width, with_alpha(color, alpha.min(255.0) as u8)).into()
    } else {
        PathStroke::new_uv(style.width, move |_, p| with_alpha(color, (alpha * edge_fade(rect, p)).min(255.0) as u8))
    };
    Some(Shape::Path(PathShape { points, closed, fill: Color32::TRANSPARENT, stroke }))
}

/// Рисует топографию на всей области `rect`. `backdrop`: закадровый проход стекла (грубая сетка, без сглаживания,
/// толстые линии). Рисование это раскраска линий; поле и поиск линий вынесены выше.
pub(crate) fn paint(painter: &Painter, rect: Rect, sim: &TopoSim, colors: TopoColors, backdrop: bool) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let field = sample_field(sim, rect.size(), if backdrop { CELL_PX_BACKDROP } else { CELL_PX });
    let contours = contour_lines(&field, LEVEL_STEP);

    let (line_alpha, index_alpha) = if colors.dark { (LINE_ALPHA_DARK, INDEX_ALPHA_DARK) } else { (LINE_ALPHA_LIGHT, INDEX_ALPHA_LIGHT) };
    // Громкая музыка делает линии чуть ярче; в закадровом проходе линии толще, чтобы пятно не рассыпалось.
    let boost = 1.0 + LOUDNESS_BOOST * sim.energy;
    let width_k = if backdrop { 2.0 } else { 1.0 };
    let passes = if backdrop { 0 } else { SMOOTH_PASSES };
    let mut shapes = Vec::with_capacity(contours.len());
    for c in contours {
        let style = if c.k.rem_euclid(INDEX_EVERY) == 0 {
            LineStyle { color: colors.index, alpha: index_alpha * boost, width: INDEX_WIDTH * width_k }
        } else {
            let t = smoothstep(PEAK_FROM, PEAK_TO, c.k as f32 * LEVEL_STEP);
            LineStyle { color: colors.low.lerp_to_gamma(colors.peak, t), alpha: line_alpha * boost, width: LINE_WIDTH * width_k }
        };
        let points = smooth_line(c.points, c.closed, passes).into_iter().map(|p| rect.min + p.to_vec2()).collect();
        shapes.extend(line_shape(points, c.closed, rect, &style));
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

    fn radius(p: Pos2, c: f32) -> f32 {
        ((p.x - c).powi(2) + (p.y - c).powi(2)).sqrt()
    }

    #[test]
    fn cone_gives_circles_at_the_right_radius() {
        let contours = contour_lines(&cone(41), 4.0);
        assert!(!contours.is_empty());
        for c in &contours {
            let level = c.k as f32 * 4.0;
            for &p in &c.points {
                assert!((radius(p, 20.0) - level).abs() < 0.3, "уровень {level}: точка на радиусе {}", radius(p, 20.0));
            }
        }
        // Кольца, целиком лежащие в сетке (радиус меньше 20), сшиты в одну замкнутую линию на уровень.
        for k in 1..=4 {
            let rings: Vec<_> = contours.iter().filter(|c| c.k == k).collect();
            assert_eq!(rings.len(), 1, "уровень {k}: линий {}", rings.len());
            assert!(rings[0].closed, "уровень {k} должен быть замкнут");
        }
    }

    #[test]
    fn open_lines_start_and_end_on_the_grid_edge() {
        // Радиус 24 больше половины сетки: дуги упираются в края, и каждый уровень это несколько открытых линий.
        let contours = contour_lines(&cone(41), 4.0);
        let outer: Vec<_> = contours.iter().filter(|c| c.k == 6).collect();
        assert!(!outer.is_empty());
        for c in outer {
            assert!(!c.closed);
            for end in [c.points[0], *c.points.last().unwrap()] {
                let on_edge = end.x < 0.01 || end.y < 0.01 || end.x > 39.99 || end.y > 39.99;
                assert!(on_edge, "конец линии {end:?} не на краю сетки");
            }
        }
    }

    #[test]
    fn flat_field_has_no_lines() {
        let field = Field { nx: 5, ny: 5, cell: vec2(1.0, 1.0), values: vec![0.5; 25] };
        assert!(contour_lines(&field, 1.0).is_empty());
    }

    #[test]
    fn saddle_cell_gives_two_lines() {
        // Верхний левый и нижний правый углы выше уровня, остальные ниже, центр тоже выше: две линии в одной клетке.
        let field = Field { nx: 2, ny: 2, cell: vec2(1.0, 1.0), values: vec![3.0, 0.0, 0.0, 3.0] };
        let contours = contour_lines(&field, 1.0);
        assert_eq!(contours.iter().filter(|c| c.k == 1).count(), 2);
    }

    #[test]
    fn lines_stay_inside_the_grid_also_after_smoothing() {
        let sim = TopoSim::default();
        let size = vec2(500.0, 300.0);
        let field = sample_field(&sim, size, CELL_PX);
        let contours = contour_lines(&field, LEVEL_STEP);
        assert!(!contours.is_empty(), "шум без звука всё равно рисует рельеф");
        for c in contours {
            for p in smooth_line(c.points, c.closed, SMOOTH_PASSES) {
                assert!(p.x >= -0.01 && p.x <= size.x + 0.01 && p.y >= -0.01 && p.y <= size.y + 0.01, "{p:?}");
            }
        }
    }

    #[test]
    fn smoothing_removes_corners() {
        // Угол 90 градусов после двух проходов превращается в пологую дугу: наибольший поворот между звеньями мал.
        let corner = vec![pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0)];
        let smoothed = smooth_line(corner, false, 2);
        assert_eq!((smoothed[0], *smoothed.last().unwrap()), (pos2(0.0, 0.0), pos2(10.0, 10.0)));
        let turn = |a: Pos2, b: Pos2, c: Pos2| {
            let (u, w) = (b - a, c - b);
            (u.x * w.y - u.y * w.x).atan2(u.x * w.x + u.y * w.y).abs()
        };
        let sharpest = smoothed.windows(3).map(|w| turn(w[0], w[1], w[2])).fold(0.0f32, f32::max);
        assert!(sharpest < 0.6, "самый резкий поворот {sharpest} рад (до сглаживания 1.57)");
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

    #[test]
    fn noise_is_smooth_and_in_range() {
        // Соседние точки на расстоянии в 1/100 клетки решётки отличаются мало (нет скачков), значения в разумных пределах.
        let (mut lo, mut hi, mut worst_jump) = (f32::MAX, f32::MIN, 0.0f32);
        for i in 0..4000 {
            let x = i as f32 * 0.01;
            let (a, b) = (terrain(x, 1.3, 0.7), terrain(x + 0.01, 1.3, 0.7));
            lo = lo.min(a);
            hi = hi.max(a);
            worst_jump = worst_jump.max((a - b).abs());
        }
        assert!(lo > -0.1 && hi < 1.1, "диапазон {lo}..{hi}");
        assert!(worst_jump < 0.03, "скачок {worst_jump}");
    }

    fn input(now: f64, playing: bool, spectrum: Option<&[f32]>, reduce_motion: bool) -> TopoInput<'_> {
        TopoInput { now, playing, spectrum, reduce_motion }
    }

    /// Прогоняет симуляцию `frames` кадров по 16 мс.
    fn run(sim: &mut TopoSim, t: &mut f64, frames: usize, playing: bool, spectrum: &[f32]) {
        for _ in 0..frames {
            *t += 0.016;
            sim.step(&input(*t, playing, Some(spectrum), false));
        }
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
        let (mut sim, mut t) = (TopoSim::default(), 0.0);
        run(&mut sim, &mut t, 240, true, &loud);
        assert!(sim.energy > 0.3 && sim.busy(), "энергия {}", sim.energy);
        run(&mut sim, &mut t, 1200, false, &loud); // на паузе спектр игнорируется
        assert!(sim.energy < 0.01 && !sim.busy(), "энергия {}", sim.energy);
    }

    #[test]
    fn repeated_call_with_same_time_changes_nothing() {
        let mut sim = TopoSim::default();
        sim.step(&input(1.0, true, None, false));
        sim.step(&input(1.05, true, None, false));
        let (phase, play, expand) = (sim.phase, sim.play, sim.expand);
        sim.step(&input(1.05, true, None, false));
        assert_eq!((sim.phase, sim.play, sim.expand), (phase, play, expand));
    }

    #[test]
    fn loud_music_only_nudges_the_terrain() {
        // Самый громкий звук сдвигает высоту поля меньше чем на два шага между линиями (раньше было больше десятка),
        // и рельеф растягивается не больше чем на пять процентов.
        let loud = [1.0; VISUALIZER_POINTS];
        let (mut sim, mut t) = (TopoSim::default(), 0.0);
        run(&mut sim, &mut t, 600, true, &loud);
        assert!(sim.zoom() > 1.03 && sim.zoom() < 1.05, "растяжение {}", sim.zoom());
        let size = vec2(900.0, 600.0);
        let quiet = TopoSim { phase: sim.phase, ..TopoSim::default() };
        let (a, b) = (sample_field(&quiet, size, CELL_PX), sample_field(&sim, size, CELL_PX));
        let rise_of_bumps = {
            let no_zoom = TopoSim { bands: sim.bands, phase: sim.phase, ..TopoSim::default() };
            let c = sample_field(&no_zoom, size, CELL_PX);
            a.values.iter().zip(&c.values).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max)
        };
        assert!(rise_of_bumps < 2.0 * LEVEL_STEP, "холмы подняли поле на {rise_of_bumps}");
        assert_eq!(a.values.len(), b.values.len());
    }

    #[test]
    fn fading_bump_leaves_without_a_jump() {
        // Холм у порога пропадания не должен менять поле скачком: рывок высоты в конце затухания был виден как дёрганье.
        let size = vec2(900.0, 600.0);
        let with_band = |level: f32| {
            let mut sim = TopoSim::default();
            sim.bands[0] = level;
            sample_field(&sim, size, CELL_PX)
        };
        let edge = BUMP_MIN / AUDIO_GAIN;
        let (above, below) = (with_band(edge * 1.01), with_band(edge * 0.99));
        let jump = above.values.iter().zip(&below.values).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(jump < 1e-5, "скачок высоты у порога {jump}");
    }

    #[test]
    fn start_of_track_expands_slowly() {
        // Через 0.1 с после старта расширение ещё почти нулевое, через несколько секунд почти полное.
        let (mut sim, mut t) = (TopoSim::default(), 0.0);
        run(&mut sim, &mut t, 1, true, &[]); // первый кадр только запоминает время
        run(&mut sim, &mut t, 6, true, &[]);
        assert!(sim.expand < 0.15, "через 0.1 с расширение {}", sim.expand);
        run(&mut sim, &mut t, 400, true, &[]);
        assert!(sim.expand > 0.95, "через 6 с расширение {}", sim.expand);
    }

    #[test]
    fn edge_fade_is_zero_on_the_edge_and_one_inside() {
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(400.0, 300.0));
        assert_eq!(edge_fade(rect, pos2(10.0, 100.0)), 0.0);
        assert_eq!(edge_fade(rect, rect.center()), 1.0);
        assert!(edge_fade(rect, pos2(25.0, 100.0)) > 0.0);
    }
}
