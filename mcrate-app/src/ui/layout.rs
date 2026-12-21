//! Адаптивная раскладка: размеры, которые зависят от ширины окна.
//! Всё в «точках» egui (логических пикселях), поэтому масштаб Windows (125%, 150%) учитывается сам.
//! Правила собраны здесь, а не размазаны по экранам: так их проще менять и проверять тестами.

use crate::ui::autoscroll;
use crate::ui::scroll_visits;
use crate::ui::wheel_ease::{WheelEase, WheelInput};
use egui::scroll_area::{ScrollAreaOutput, ScrollSource};
use egui::{Align, Event, Id, Layout, Margin, Rect, ScrollArea, Ui, UiBuilder, pos2, vec2};
use std::ops::Range;

/// Размерный класс окна (в Material 3 это называется window size class).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Breakpoint {
    /// Узкое окно: навигация сворачивается в одни иконки.
    Compact,
    /// Обычное окно (стартовый размер попадает сюда).
    Medium,
    /// Широкое окно, например fullHD на весь экран.
    Expanded,
}

impl Breakpoint {
    pub(crate) fn from_width(window_width: f32) -> Self {
        if window_width < 1000.0 {
            Self::Compact
        } else if window_width < 1400.0 {
            Self::Medium
        } else {
            Self::Expanded
        }
    }

    /// Ширина левой панели навигации (вместе с отступами).
    pub(crate) fn rail_width(self) -> f32 {
        match self {
            Self::Compact => 88.0,
            Self::Medium => 232.0,
            Self::Expanded => 272.0,
        }
    }
}

/// Ширины колонок нижней панели плеера.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BarColumns {
    /// Ширина левой и правой колонки (они всегда равны).
    pub side: f32,
    /// Ширина центральной колонки с кнопками и перемоткой.
    pub center: f32,
}

/// Центр занимает половину панели, но не уже 360 и не шире 720 px (на широком экране кнопки
/// не должны разъезжаться по всей панели). Боковые колонки делят остаток поровну, поэтому
/// центр всегда точно посередине плавающего плеера.
pub(crate) fn bar_columns(total: f32, gap: f32) -> BarColumns {
    let center = (total * 0.5).clamp(360.0, 720.0);
    let side = ((total - center - gap * 2.0) / 2.0).max(0.0);
    BarColumns { side, center }
}

/// Сторона обложки на экране «Сейчас играет». В компактной высоте допускаем меньшую обложку,
/// чтобы название и метаданные оставались видны без прокрутки.
pub(crate) fn cover_side(avail_w: f32, avail_h: f32, compact_height: bool) -> f32 {
    let minimum = if compact_height { 112.0 } else { 160.0 };
    let preferred = if compact_height { 0.44 } else { 0.50 };
    (avail_h * preferred).min(avail_w * 0.5).clamp(minimum, 440.0)
}

/// Создаёт колонку с ограниченной максимальной шириной и центрирует её в доступной области.
/// Используется для списков, настроек и текстовых страниц на широких окнах.
pub(crate) fn centered_column<R>(ui: &mut Ui, max_width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let available = ui.available_rect_before_wrap();
    let width = available.width().min(max_width.max(1.0));
    let rect = Rect::from_min_size(pos2(available.center().x - width * 0.5, available.top()), vec2(width, available.height()));
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)), add).inner
}

/// Максимальная ширина элементов на экранах настроек. Сама панель и область прокрутки
/// остаются полноширинными; ограничивается только содержимое внутри них.
pub(crate) const SETTINGS_CONTENT_MAX_WIDTH: f32 = 700.0;

/// То же для экранов настроек в Liquid Glass (там карточки шире, чем в Material 3).
pub(crate) const GLASS_SETTINGS_MAX_WIDTH: f32 = 760.0;

/// Максимальная ширина списков треков. Это сохраняет плотную читаемую колонку на широких окнах.
pub(crate) const TRACK_LIST_MAX_WIDTH: f32 = 920.0;

/// Колонка элементов настроек. Ограничивается только содержимое: родительская панель
/// и её ScrollArea остаются полноширинными. На узком окне centered_column автоматически
/// использует всю доступную ширину, а на широком центрирует контент с заданным максимумом.
pub(crate) fn responsive_column<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    centered_column(ui, SETTINGS_CONTENT_MAX_WIDTH, add)
}

/// «Вылет» (bleed): на сколько пикселей содержимое страницы может выходить за её отступы
/// к самым краям панели. Страница рисуется с отступом (20 px) от краёв панели, а прокрутка
/// (`ScrollArea`) обрезает содержимое по своей рамке (clip rect), поэтому раньше карточки
/// и заголовки резались жёсткой линией в 20 px ОТ края, а полоса прокрутки сидела внутри.
/// Здесь хранится, сколько отступа лежит с каждой стороны. Liquid Glass: снизу 0 (панель
/// заканчивается там, где плеер), M3: 20 со всех сторон (поля рамки `Surface::Content`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Bleed {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Bleed {
    pub(crate) const fn same(v: f32) -> Self {
        Self { left: v, top: v, right: v, bottom: v }
    }

    /// Только левая и правая сторона: для экранов, у которых заголовок лежит НАД прокруткой
    /// (иначе прокручиваемое содержимое наезжало бы на заголовок).
    pub(crate) fn sides(self) -> Self {
        Self { top: 0.0, bottom: 0.0, ..self }
    }

    /// Без верхней стороны: заголовок лежит над прокруткой, но снизу и по бокам вылет нужен.
    pub(crate) fn below_header(self) -> Self {
        Self { top: 0.0, ..self }
    }

    /// Прямоугольник, расширенный на вылет.
    pub(crate) fn expand(self, r: Rect) -> Rect {
        Rect::from_min_max(r.min - vec2(self.left, self.top), r.max + vec2(self.right, self.bottom))
    }
}

/// Расширяет область отсечения (clip rect) до краёв панели. Нужно для содержимого, которое
/// не лежит прямо в `pane_scroll` (например, горизонтальная полка внутри страницы): раскладка
/// остаётся прежней, меняется только то, докуда доходит рисование и наведение мыши.
pub(crate) fn bleed_clip(ui: &mut Ui, bleed: Bleed) {
    let c = ui.clip_rect();
    ui.set_clip_rect(bleed.expand(c));
}

/// Геометрия прокрутки внутри поверхности. Область ScrollArea расширяется по Bleed
/// до краёв панели, а отступы содержимого компенсируют это расширение. Скругления здесь
/// намеренно не маскируются и не меняют длину дорожки скроллбара.
fn pane_scroll_geometry(page: Rect, bleed: Bleed) -> (Rect, Margin) {
    let scroll_rect = bleed.expand(page);
    let margin = Margin { left: bleed.left.max(0.0) as i8, right: bleed.right.max(0.0) as i8, top: bleed.top.max(0.0) as i8, bottom: 0 };
    (scroll_rect, margin)
}

/// Часть верхнего вылета, не поместившаяся в поле содержимого: `Margin` хранит `i8`, то есть не больше 127 px.
/// Высокую шапку (поиск и вкладки) вызывающий добирает пустым местом в начале прокрутки, иначе первая строка уехала бы под неё.
pub(crate) fn top_margin_overflow(bleed: Bleed) -> f32 {
    (bleed.top - f32::from(i8::MAX)).max(0.0)
}

/// На сколько полоса прокрутки отступает от верхнего и нижнего края поверхности. Скругление
/// поверхностей 28 px: с отступом ползунок лежит внутри скруглённой рамки, а не торчит из углов.
const SCROLLBAR_END_INSET: f32 = 24.0;

/// Прямоугольник полосы прокрутки: вся область по ширине, но короче на `SCROLLBAR_END_INSET` сверху и снизу.
/// `bar_top`: ещё ниже (экран закрывает верх области шапкой или затемнением; полоса начинается под ними). Выше обычного
/// края и ниже нижнего он не поднимает и не опускает: слишком большое значение даёт пустую полосу у нижнего края.
fn scroll_bar_rect(scroll_rect: Rect, bar_top: Option<f32>) -> Rect {
    let bottom = scroll_rect.bottom() - SCROLLBAR_END_INSET;
    let top = (scroll_rect.top() + SCROLLBAR_END_INSET).max(bar_top.unwrap_or(f32::MIN)).min(bottom);
    Rect::from_min_max(pos2(scroll_rect.left(), top), pos2(scroll_rect.right(), bottom))
}

/// Состояние прокрутки колесом одной области (хранится в памяти egui).
#[derive(Clone, Copy, Default)]
struct WheelScroll {
    /// Текущее движение от щелчков колеса (`None`: колесо сейчас ничего не двигает).
    ease: Option<WheelEase>,
    /// Что мы передали в `ScrollArea` в этом движении (чтобы заметить чужое смещение, например перетаскивание ползунка).
    applied: f32,
    /// Смещение области по данным egui в прошлом кадре.
    offset: f32,
    /// Максимально допустимое смещение (из прошлого кадра).
    max: f32,
    /// Прокрутка средней кнопкой (`ui/autoscroll.rs`): точное смещение с дробной частью (без него медленная
    /// прокрутка округлялась бы до физического пикселя и стояла на месте), что отдали области, и номер кадра.
    auto_pos: f32,
    auto_applied: f32,
    auto_frame: u64,
    auto_on: bool,
}

/// Что принесло колесо за этот кадр (см. `wheel_ease::WheelInput`). С Shift (горизонталь) и Ctrl (масштаб)
/// не реагируем: их обрабатывает egui отдельно.
fn wheel_input(ui: &Ui) -> WheelInput {
    let page = ui.ctx().viewport_rect().height();
    ui.input(|i| {
        let mut wheel = WheelInput::default();
        if !i.modifiers.any() {
            for event in &i.events {
                if let Event::MouseWheel { unit, delta, .. } = event {
                    wheel.add(*unit, delta.y, page);
                }
            }
        }
        wheel
    })
}

/// Шаг прокрутки области `scroll_rect` за кадр: колесо и средняя кнопка. Возвращает смещение, которое нужно
/// навязать `ScrollArea` в этом кадре (`None`: область едет сама, как обычно).
///
/// Колесо идёт по алгоритму Chromium (`wheel_ease.rs`): щелчок двигает цель на 100 пт, страница идёт к ней по
/// кривой ease-in-out за 100-200 мс, а следующий щелчок во время движения подхватывает его с той же скоростью.
/// Встроенное сглаживание egui было экспонентой от кадра: резкий старт, длинный хвост и ступеньки на высокой
/// частоте обновления. Дробные шаги тачпада двигают страницу сразу. Ползунок и остальные способы работают как раньше.
fn wheel_step(ui: &Ui, st: &mut WheelScroll, scroll_rect: Rect) -> Option<f32> {
    let ppp = ui.ctx().pixels_per_point();
    let (now, dt) = ui.input(|i| (i.time, i.unstable_dt.clamp(0.0, 0.05)));
    // Привязка к физическим пикселям: текст не «дрожит» на дробных смещениях.
    let snap = |value: f32| (value * ppp).round() / ppp;

    // Область сдвинул кто-то другой (ползунок, scroll_to): уступаем.
    if st.ease.is_some() && (st.offset - st.applied).abs() > 1.0 {
        st.ease = None;
    }

    let mut wheel = if ui.rect_contains_pointer(scroll_rect) { wheel_input(ui) } else { WheelInput::default() };
    let mut forced = None;
    if wheel.precise != 0.0 {
        // Точные шаги двигают сразу и обрывают начатое движение; щелчки того же кадра прибавляем к ним.
        wheel.precise += std::mem::take(&mut wheel.notch);
        let base = if st.ease.is_some() { st.applied } else { st.offset };
        st.ease = None;
        st.applied = snap((base - wheel.precise).clamp(0.0, st.max));
        forced = Some(st.applied);
    } else if wheel.notch != 0.0 {
        match st.ease.as_mut() {
            Some(ease) => {
                let target = (ease.target() as f32 - wheel.notch).clamp(0.0, st.max);
                ease.retarget(now, f64::from(target));
            }
            None => {
                let target = (st.offset - wheel.notch).clamp(0.0, st.max);
                // У края (уже на границе) двигаться некуда: движение не заводим.
                if (target - st.offset).abs() > 0.01 {
                    st.ease = Some(WheelEase::start(now, f64::from(st.offset), f64::from(target)));
                    st.applied = st.offset;
                }
            }
        }
    }

    // Прокрутка средней кнопкой: едем без сглаживания, скорость задаёт расстояние курсора от значка.
    let auto = autoscroll::current(ui.ctx()).filter(|a| scroll_rect.contains(a.origin));
    if let Some(a) = auto {
        st.ease = None;
        if st.auto_frame != a.nr {
            // Новый кадр (закадровый проход Liquid Glass получает копию с тем же номером и пропускает этот блок).
            if !st.auto_on || (st.offset - st.auto_applied).abs() > 1.0 {
                st.auto_pos = st.offset; // начало, либо область сдвинул кто-то другой (ползунок)
            }
            st.auto_pos = (st.auto_pos + a.speed * dt).clamp(0.0, st.max);
            st.auto_applied = snap(st.auto_pos);
            st.auto_frame = a.nr;
            forced = Some(st.auto_applied);
        }
        st.auto_on = true;
    } else {
        st.auto_on = false;
    }

    if let Some(ease) = st.ease {
        st.applied = snap(ease.value(now) as f32);
        forced = Some(st.applied);
        if ease.is_done(now) {
            st.ease = None; // последний кадр уже лёг точно в цель
        }
        ui.ctx().request_repaint();
    }
    forced
}

/// Запоминает смещение и предел области после кадра: по ним следующий кадр начинает и ограничивает движение.
fn wheel_remember<T>(ui: &Ui, state_id: Id, mut st: WheelScroll, out: &ScrollAreaOutput<T>) {
    st.offset = out.state.clamped_offset().y;
    st.max = (out.content_size.y - out.inner_rect.height()).max(0.0);
    ui.ctx().data_mut(|d| d.insert_temp(state_id, st));
}

/// Область прокрутки занимает поверхность целиком. Содержимое остаётся в исходных
/// отступах, а скроллбар не получает дополнительных inset-ов у верхнего и нижнего края.
///
/// Колесо мыши обрабатываем сами (см. `wheel_step`).
pub(crate) fn pane_scroll<T>(
    ui: &mut Ui,
    bleed: Bleed,
    area: ScrollArea,
    show: impl FnOnce(ScrollArea, &mut Ui) -> ScrollAreaOutput<T>,
) -> ScrollAreaOutput<T> {
    pane_scroll_below(ui, bleed, None, area, show)
}

/// `pane_scroll`, у которого полоса прокрутки начинается не выше `bar_top` (координата экрана): для страниц, где верх
/// области закрыт шапкой и затемнением. Содержимое и прокрутка те же, смещается только дорожка полосы.
pub(crate) fn pane_scroll_below<T>(
    ui: &mut Ui,
    bleed: Bleed,
    bar_top: Option<f32>,
    area: ScrollArea,
    show: impl FnOnce(ScrollArea, &mut Ui) -> ScrollAreaOutput<T>,
) -> ScrollAreaOutput<T> {
    let (scroll_rect, margin) = pane_scroll_geometry(ui.available_rect_before_wrap(), bleed);
    ui.scope_builder(UiBuilder::new().max_rect(scroll_rect).layout(Layout::top_down(Align::Min)), |ui| {
        let state_id = ui.make_persistent_id("pane_wheel_scroll");
        let mut st: WheelScroll = ui.ctx().data_mut(|d| d.get_temp(state_id)).unwrap_or_default();
        // Экран открыт заново: стоим наверху, а недоехавшее движение колеса прежнего посещения бросаем.
        let top = scroll_visits::needs_reset(ui.ctx(), state_id);
        if top {
            st = WheelScroll::default();
        }
        let forced = wheel_step(ui, &mut st, scroll_rect);

        let mut area = area
            .scroll_source(ScrollSource { mouse_wheel: false, ..ScrollSource::default() })
            .content_margin(margin)
            .scroll_bar_rect(scroll_bar_rect(scroll_rect, bar_top));
        if let Some(offset) = forced {
            area = area.vertical_scroll_offset(offset);
        }
        if top {
            area = area.vertical_scroll_offset(0.0);
        }
        let out = show(area, ui);
        wheel_remember(ui, state_id, st, &out);
        out
    })
    .inner
}

/// Обычная вертикальная `ScrollArea` (без вылета за панель и своей геометрии полосы) с тем же колесом, что у
/// `pane_scroll`: чтобы списки на разных экранах прокручивались одинаково. `salt` отличает области одного
/// экрана. Прокручивается область, занимающая всё свободное место `ui`. Вкладывать такие области друг в друга
/// нельзя: колесо двигало бы обе сразу (встроенный egui отдаёт остаток внешней, а здесь этого нет).
pub(crate) fn wheel_scroll_area<T>(
    ui: &mut Ui,
    salt: &str,
    area: ScrollArea,
    show: impl FnOnce(ScrollArea, &mut Ui) -> ScrollAreaOutput<T>,
) -> ScrollAreaOutput<T> {
    let scroll_rect = ui.available_rect_before_wrap();
    let state_id = ui.make_persistent_id(("wheel_scroll_area", salt));
    let mut st: WheelScroll = ui.ctx().data_mut(|d| d.get_temp(state_id)).unwrap_or_default();
    // Экран открыт заново: стоим наверху (см. `pane_scroll`).
    let top = scroll_visits::needs_reset(ui.ctx(), state_id);
    if top {
        st = WheelScroll::default();
    }
    let forced = wheel_step(ui, &mut st, scroll_rect);

    let mut area = area.scroll_source(ScrollSource { mouse_wheel: false, ..ScrollSource::default() });
    if let Some(offset) = forced {
        area = area.vertical_scroll_offset(offset);
    }
    if top {
        area = area.vertical_scroll_offset(0.0);
    }
    let out = show(area, ui);
    wheel_remember(ui, state_id, st, &out);
    out
}

/// Обычная область прокрутки egui без колеса `wheel_step` (списки разделов настроек Liquid Glass): при новом посещении
/// экрана встаёт наверх. `key` отличает области одного экрана.
pub(crate) fn scroll_from_top_on_visit(ui: &Ui, key: &str, area: ScrollArea) -> ScrollArea {
    if scroll_visits::needs_reset(ui.ctx(), ui.make_persistent_id(("scroll_visit_area", key))) {
        area.vertical_scroll_offset(0.0)
    } else {
        area
    }
}

/// Единый запас в конце прокручиваемых страниц. В Material 3 это небольшой край,
/// в Liquid Glass к нему добавляется область, перекрываемая плавающим плеером.
pub(crate) fn scroll_end_padding(ui: &mut Ui, bottom_inset: f32) {
    ui.add_space(16.0 + bottom_inset.max(0.0));
}

/// Какие строки однородного списка попадают в видимую полосу. `top`: верх первой строки, `pitch`: шаг строк
/// (высота + зазор). Всегда есть хотя бы одна строка, если список не пуст: так зарезервированное место
/// остаётся частью высоты страницы, и она не «плывёт» при прокрутке.
fn visible_rows(top: f32, clip_top: f32, clip_bottom: f32, pitch: f32, count: usize) -> Range<usize> {
    if count == 0 || pitch <= 0.0 {
        return 0..0;
    }
    let first = (((clip_top - top) / pitch).floor().max(0.0) as usize).min(count - 1);
    let last = (((clip_bottom - top) / pitch).ceil().max(0.0) as usize).clamp(first + 1, count);
    first..last
}

/// Список из `count` строк высотой `row_h` внутри общей прокрутки, где над ним лежит другое содержимое
/// (например, карточка коллекции, которая едет вместе со списком). `ScrollArea::show_rows` для этого не годится:
/// у него своя область прокрутки. Здесь `draw` вызывается только для строк в видимой полосе; выше и ниже
/// резервируется место, поэтому высота страницы и полоса прокрутки как у полного списка.
/// Строки должны занимать ровно `row_h` по высоте.
pub(crate) fn rows_in_view<R>(ui: &mut Ui, count: usize, row_h: f32, draw: impl FnOnce(&mut Ui, Range<usize>) -> R) -> R {
    let spacing = ui.spacing().item_spacing.y;
    let pitch = row_h + spacing;
    let clip = ui.clip_rect();
    let mut range = visible_rows(ui.cursor().top(), clip.top(), clip.bottom(), pitch, count);
    // Когда строка сжимается по высоте, следующая за ней строка может войти в viewport раньше обычного.
    if crate::ui::thanos::has_active_removal(ui.ctx()) {
        if range.start > 0 {
            range.start -= 1;
        }
        if range.end < count {
            range.end += 1;
        }
    }
    ui.add_space(range.start as f32 * pitch);
    let result = draw(ui, range.clone());
    if range.end < count {
        // Место под невидимыми строками ниже: явное выделение, оно точно входит в высоту содержимого прокрутки.
        ui.allocate_space(vec2(1.0, (count - range.end) as f32 * pitch - spacing));
    }
    result
}

#[cfg(test)]
mod tests {
    use egui::vec2;

    #[test]
    fn scroll_bar_starts_lower_on_request_but_never_higher_or_past_the_end() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 500.0));
        let usual = scroll_bar_rect(area, None);
        assert_eq!((usual.top(), usual.bottom()), (SCROLLBAR_END_INSET, 500.0 - SCROLLBAR_END_INSET));
        assert_eq!(scroll_bar_rect(area, Some(120.0)).top(), 120.0);
        assert_eq!(scroll_bar_rect(area, Some(-50.0)).top(), usual.top(), "выше обычного не поднимается");
        assert_eq!(scroll_bar_rect(area, Some(9999.0)).top(), usual.bottom(), "не уходит ниже нижнего края");
    }

    use super::*;

    #[test]
    fn tall_header_keeps_its_full_height_above_the_content() {
        let page = Rect::from_min_size(pos2(0.0, 200.0), vec2(800.0, 600.0));
        for top in [0.0, 72.0, 127.0, 146.0] {
            let bleed = Bleed { top, ..Bleed::same(20.0) };
            let (_, margin) = pane_scroll_geometry(page, bleed);
            assert_eq!(f32::from(margin.top) + top_margin_overflow(bleed), top);
        }
    }

    #[test]
    fn visible_rows_cover_the_clip_and_never_go_empty() {
        // Шаг 80, список начинается на y=100, окно показывает 300..700.
        let r = visible_rows(100.0, 300.0, 700.0, 80.0, 50);
        assert_eq!(r, 2..8);
        // Окно выше списка: показываем начало.
        assert_eq!(visible_rows(100.0, 0.0, 90.0, 80.0, 50), 0..1);
        // Окно ниже конца списка: всё равно одна (последняя) строка.
        assert_eq!(visible_rows(100.0, 9000.0, 9400.0, 80.0, 50), 49..50);
        assert_eq!(visible_rows(100.0, 0.0, 100000.0, 80.0, 5), 0..5);
        assert_eq!(visible_rows(100.0, 0.0, 400.0, 80.0, 0), 0..0);
    }

    #[test]
    fn rows_in_view_keeps_page_height_at_any_scroll_offset() {
        use egui::Sense;
        const COUNT: usize = 200;
        const ROW_H: f32 = 56.0;
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 400.0));
        let mut seen: Vec<(f32, usize)> = Vec::new();
        for offset in [0.0, 137.0, 4000.0, 9000.0, 1.0e7] {
            let (mut height, mut drawn) = (0.0, 0);
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let output = ctx.run_ui(input, |ui| {
                    let out =
                        ScrollArea::vertical().id_salt("t").vertical_scroll_offset(offset).auto_shrink([false, false]).show(ui, |ui| {
                            ui.allocate_space(vec2(100.0, 150.0)); // карточка над списком
                            rows_in_view(ui, COUNT, ROW_H, |ui, range| {
                                drawn = range.len();
                                for _ in range {
                                    ui.allocate_exact_size(vec2(100.0, ROW_H), Sense::hover());
                                }
                            });
                        });
                    height = out.content_size.y;
                });
                output.drop_without_applying_deltas();
            }
            seen.push((height, drawn));
        }
        let (h0, _) = seen[0];
        let spacing = egui::Style::default().spacing.item_spacing.y;
        let expected = 150.0 + spacing + COUNT as f32 * (ROW_H + spacing) - spacing;
        for (h, drawn) in &seen {
            assert!((h - h0).abs() < 0.5, "высота страницы меняется при прокрутке: {seen:?}");
            assert!(*drawn >= 1 && *drawn < 20, "рисуется слишком много строк: {seen:?}");
        }
        assert!((h0 - expected).abs() < 1.5, "высота {h0}, ожидали около {expected}");
    }

    #[test]
    fn breakpoints() {
        assert_eq!(Breakpoint::from_width(880.0), Breakpoint::Compact);
        assert_eq!(Breakpoint::from_width(1180.0), Breakpoint::Medium);
        assert_eq!(Breakpoint::from_width(1920.0), Breakpoint::Expanded);
    }

    #[test]
    fn player_bar_is_symmetric_and_fills_width_at_any_size() {
        let gap = 8.0;
        // От минимального окна (880 px) до 4K.
        for total in [800.0, 830.0, 1000.0, 1130.0, 1536.0, 1880.0, 2560.0, 3800.0] {
            let c = bar_columns(total, gap);
            // Сумма колонок + зазоры = вся ширина панели.
            assert!((c.side * 2.0 + c.center + gap * 2.0 - total).abs() < 0.01, "{total}");
            // Центр ровно посередине: левая и правая колонки равны.
            assert!(c.center >= 360.0 && c.center <= 720.0, "{total}");
            // Левая колонка (обложка 52 + текст) и правая (иконка + ползунок) не вырождаются.
            assert!(c.side >= 190.0, "боковая колонка слишком узкая при {total}: {}", c.side);
        }
    }

    #[test]
    fn glass_player_columns_fit_narrow_content_area() {
        // Минимальное окно 880 px, компактная рейка и симметричные отступы
        // оставляют около 696 px под содержимое плеера после внутренних полей Glass.
        let c = bar_columns(696.0, 8.0);
        assert_eq!(c.center, 360.0);
        assert_eq!(c.side, 160.0);
    }

    #[test]
    fn pane_scroll_fills_surface_without_shifting_content() {
        let page = Rect::from_min_max(pos2(20.0, 20.0), pos2(780.0, 580.0));
        let (scroll, margin) = pane_scroll_geometry(page, Bleed::same(20.0));

        // Область прокрутки доходит до краёв панели, а содержимое начинается там же, где и раньше.
        assert_eq!(scroll, Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0)));
        assert_eq!(scroll.top() + margin.top as f32, page.top());
        assert_eq!(margin.left, 20);
        assert_eq!(margin.right, 20);

        // В Liquid Glass нижнего Bleed нет: прокрутка заканчивается на низу страницы.
        let glass = Bleed { left: 20.0, top: 20.0, right: 20.0, bottom: 0.0 };
        let (glass_scroll, glass_margin) = pane_scroll_geometry(page, glass);
        assert_eq!(glass_scroll.top() + glass_margin.top as f32, page.top());
        assert_eq!(glass_scroll.bottom(), page.bottom());
    }

    #[test]
    fn bleed_expands_rect_to_pane_edges() {
        let page = Rect::from_min_max(pos2(20.0, 20.0), pos2(780.0, 600.0));
        // Liquid Glass: отступ слева, сверху и справа, снизу нет.
        let glass = Bleed { left: 20.0, top: 20.0, right: 20.0, bottom: 0.0 };
        assert_eq!(glass.expand(page), Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 600.0)));
        // Экран с заголовком над прокруткой не должен вылезать вверх.
        assert_eq!(glass.below_header().expand(page).top(), 20.0);
        assert_eq!(Bleed::same(20.0).sides().expand(page).bottom(), 600.0);
    }

    #[test]
    fn cover_scales_but_stays_in_range() {
        assert_eq!(cover_side(300.0, 300.0, false), 160.0);
        assert_eq!(cover_side(1600.0, 800.0, false), 400.0);
        assert_eq!(cover_side(3000.0, 3000.0, false), 440.0);
        assert_eq!(cover_side(500.0, 360.0, true), 158.4);
    }
}
