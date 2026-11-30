//! Скользящая подсветка пункта под курсором (`glide_*`) и «продавливание» при нажатии (`squish`).

use crate::theme::Theme;
use crate::ui::anim::{PRESS, cubic_bezier, spring_step};
use egui::{Id, Pos2, Rect, Response, Shape, Ui, Vec2, layers::ShapeIdx, pos2, vec2};

/// Какую долю полного посветления наведения даёт скользящая подсветка (она крупнее кнопки).
const GLIDE_LIFT: f32 = 0.7;

/// Плавное «сжатие» при нажатии (в демо `scale(.88, .94)` у кнопки): прямоугольник уменьшается
/// вокруг центра на `sx`/`sy` (доли) с перелётом при нажатии и отпускании.
pub(in crate::ui) fn squish(ui: &Ui, id: Id, resp: &Response, rect: Rect, sx: f32, sy: f32) -> Rect {
    let t = ui.ctx().animate_bool_with_time(id.with("press"), resp.is_pointer_button_down_on(), 0.18);
    let k = cubic_bezier(PRESS, t);
    Rect::from_center_size(rect.center(), vec2(rect.width() * (1.0 - sx * k), rect.height() * (1.0 - sy * k)))
}

/// На сколько кнопка «вдавливается» при нажатии (доля размера). Одно значение для всех кнопок: его задали стрелки
/// полки «Быстрый выбор» (круг 40 px сжимается примерно до 34 px).
pub(in crate::ui) const BUTTON_PRESS: f32 = 0.16;
/// Диаметр кнопки-стрелки, px: от него считается глубина нажатия у широких элементов (`press_body`).
const PRESS_REFERENCE: f32 = 40.0;

/// Нажатие кнопки как у стрелок полки: вся кнопка (подложка, значок, подпись) уменьшается вокруг центра на
/// `BUTTON_PRESS`. Возвращает сжатый прямоугольник и масштаб: 1.0 в покое, около 0.84 при нажатии. Масштабом умножают
/// всё, что рисуется внутри: размер значка и текста, отступы, радиусы. Иначе подложка уменьшится, а содержимое нет.
pub(in crate::ui) fn press_button(ui: &Ui, id: Id, resp: &Response, rect: Rect) -> (Rect, f32) {
    let shown = squish(ui, id, resp, rect, BUTTON_PRESS, BUTTON_PRESS);
    (shown, shown.width() / rect.width().max(1.0))
}

/// Нажатие широкого элемента (строка трека): тот же сжим, что у стрелки, но в px, а не долей размера. Стрелка в 40 px
/// теряет `BUTTON_PRESS * 40` px по каждой оси; 16% от строки шириной 700 px были бы 112 px.
pub(in crate::ui) fn press_body(ui: &Ui, id: Id, resp: &Response, rect: Rect) -> Rect {
    let depth = BUTTON_PRESS * PRESS_REFERENCE;
    squish(ui, id, resp, rect, depth / rect.width().max(1.0), depth / rect.height().max(1.0))
}

/// Состояние скользящей подсветки (хранится в памяти egui).
/// Положение и скорость разделены для двух углов прямоугольника — так подсветка
/// корректно анимируется и при изменении размеров целевой строки.
#[derive(Clone, Copy)]
struct Glide {
    key: u64,
    target: Rect,
    min: Pos2,
    max: Pos2,
    velocity_min: Vec2,
    velocity_max: Vec2,
    alpha: f32,
    alive: bool,
}

impl Default for Glide {
    fn default() -> Self {
        Self {
            key: 0,
            target: Rect::ZERO,
            min: pos2(0.0, 0.0),
            max: pos2(0.0, 0.0),
            velocity_min: Vec2::ZERO,
            velocity_max: Vec2::ZERO,
            alpha: 0.0,
            alive: false,
        }
    }
}

/// Резервирует слой, на котором после отрисовки строк будет нарисована подсветка.
pub(crate) fn glide_begin(ui: &Ui) -> ShapeIdx {
    ui.painter().add(Shape::Noop)
}

/// Новая цель подсветки: после полного исчезновения она появляется сразу под новым пунктом,
/// иначе меняется только цель (положение и импульс сохраняются).
fn glide_retarget(g: &mut Glide, key: u64, rect: Rect) {
    if !g.alive || g.alpha < 0.02 {
        // После полного исчезновения подсветка появляется сразу под новым пунктом.
        g.key = key;
        g.target = rect;
        g.min = rect.min;
        g.max = rect.max;
        g.velocity_min = Vec2::ZERO;
        g.velocity_max = Vec2::ZERO;
        g.alive = true;
    } else {
        // Меняем только цель. Текущее положение и импульс сохраняются.
        if g.key != key {
            g.key = key;
        }
        g.target = rect;
    }
}

/// Шаг пружин границ и прозрачности подсветки; `has_target`: курсор над пунктом (подсветка проявляется, иначе гаснет).
/// Возвращает `true`, пока что-то ещё движется и нужен следующий кадр.
fn glide_step(g: &mut Glide, has_target: bool, dt: f32) -> bool {
    let mut moving = false;
    if g.alive {
        moving |= spring_step(&mut g.min.x, &mut g.velocity_min.x, g.target.min.x, dt);
        moving |= spring_step(&mut g.min.y, &mut g.velocity_min.y, g.target.min.y, dt);
        moving |= spring_step(&mut g.max.x, &mut g.velocity_max.x, g.target.max.x, dt);
        moving |= spring_step(&mut g.max.y, &mut g.velocity_max.y, g.target.max.y, dt);
    }

    if has_target {
        g.alpha += (1.0 - g.alpha) * (1.0 - (-dt * 20.0).exp());
        if g.alpha > 0.99 {
            g.alpha = 1.0;
        } else {
            moving = true;
        }
    } else {
        g.alpha -= g.alpha * (1.0 - (-dt * 14.0).exp());
        if g.alpha < 0.01 {
            g.alpha = 0.0;
            g.alive = false;
        } else {
            moving = true;
        }
    }
    moving
}

/// Скользящая подсветка под курсором: одна на весь список. При переходе на другую
/// строку пружина получает новую цель, сохраняя текущую скорость — даже при быстрых
/// перемещениях курсора она не телепортируется и не начинает движение с нуля.
///
/// Только Liquid Glass: светлая подложка. В Material 3 скользящей подсветки нет (нажатие рисует `ripple.rs`).
pub(crate) fn glide_end(ui: &Ui, theme: &Theme, slot: ShapeIdx, salt: Id, target: Option<(u64, Rect)>, radius: f32) {
    let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.064);
    let mut g: Glide = ui.ctx().data_mut(|d| d.get_temp(salt)).unwrap_or_default();

    if let Some((key, rect)) = target {
        glide_retarget(&mut g, key, rect);
    }
    let moving = glide_step(&mut g, target.is_some(), dt);

    if g.alive && g.alpha > 0.0 {
        let shown = Rect::from_min_max(g.min, g.max);
        // Наведение это лёгкое посветление без стекла и обводки. Кладём в слот, который
        // резервирует glide_begin: фигура оказывается ПОД текстом и обложками.
        ui.painter().set(slot, Shape::rect_filled(shown, radius, theme.hover_lift(g.alpha * GLIDE_LIFT)));
    }
    if moving {
        ui.ctx().request_repaint();
    }
    ui.ctx().data_mut(|d| d.insert_temp(salt, g));
}
