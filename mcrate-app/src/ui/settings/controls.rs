//! Общие виджеты меню настроек в Material 3. Блоки строк, подписи, пояснения и плашки при Liquid Glass уходят в
//! `apple.rs` (обычный «яблочный» вид без стекла), поэтому содержимое разделов пишется один раз.
//!
//! Что здесь есть:
//! - `group_label` + `settings_group`: подпись раздела и тональный блок со строками без разделителей
//!   (иконка в плитке, название, справа значение/шеврон/переключатель);
//! - сегментированный выбор и переключатель с меняющим форму бегунком.
//!
//! Всё рисуется самим кодом по ролям палитры, поэтому подстраивается под любую из 12 тем.

use crate::ui::anim::{DEFAULT_SPATIAL, spring_to};
use std::sync::Arc;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons as mi;
use mcrate_providers::CoverImage;

use crate::theme::{ShapeRole, TextRole, Theme, with_alpha};
use crate::ui::ripple::{LayerArea, press_sparkles, state_layer};
use crate::ui::widgets::{
    SegmentPos, glide_begin, paint_image, plate_shape, press_content, press_layout, press_rect, pressed_radius, segment_gap,
    segment_radius, snap_plate,
};

/// Рисует глиф Material Symbols по центру точки. Поправка вверх на 5% размера нужна потому, что
/// строка шрифта иконок центрируется по метрикам шрифта, а не по самому рисунку (так же в `icons::paint`).
pub(crate) fn paint_symbol(painter: &Painter, icon: MaterialIcon, center: Pos2, size: f32, color: Color32) {
    crate::icons::paint_material(painter, icon, center, size, color);
}

/// Подпись раздела над блоком строк: «ОФОРМЛЕНИЕ», «ПОДКЛЮЧЕНИЯ»... Мелкие заглавные с разрядкой.
pub(crate) fn group_label(ui: &mut Ui, theme: &Theme, text: &str) {
    if theme.glass_active() {
        return super::apple::group_label(ui, theme, text);
    }
    ui.add_space(22.0);
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        ui.label(
            RichText::new(text.to_uppercase())
                .size(12.0)
                .strong()
                // Разрядка между буквами (в egui её задаёт RichText, в пикселях).
                .extra_letter_spacing(1.6)
                .color(with_alpha(theme.palette.on_surface_variant, 210)),
        );
    });
    ui.add_space(6.0);
}

/// Один чип выбора («Низкое», «3s»...). `locked` = недоступен (замок, нажатие игнорируется).
pub(crate) struct Chip<'a> {
    pub label: &'a str,
    pub locked: bool,
}

impl<'a> Chip<'a> {
    pub(crate) fn new(label: &'a str) -> Self {
        Self { label, locked: false }
    }

    pub(crate) fn locked(label: &'a str) -> Self {
        Self { label, locked: true }
    }
}

/// Выбор одного варианта из нескольких: ряд чипов под названием строки.
pub(crate) struct Choice<'a> {
    pub chips: Vec<Chip<'a>>,
    /// Номер выбранного чипа; по нажатию меняется прямо здесь.
    pub selected: &'a mut usize,
    /// `true`: чипы одинаковой ширины на всю строку (сегменты), `false`: по ширине текста с переносом.
    pub stretch: bool,
}

/// Что стоит справа в строке.
pub(crate) enum Trailing<'a> {
    /// Только шеврон «>» (переход на подэкран).
    Chevron,
    /// Текущее значение и шеврон («Русский >»).
    Value(String),
    /// Только значение справа, без шеврона (строка-сведение).
    Label(String),
    /// Строка-действие: справа ничего нет, строка нажимается (например, «Очистить кэш»).
    Action,
    /// Переключатель. Нажатие на всю строку тоже переключает.
    Switch(&'a mut bool),
    /// Ряд чипов под названием (строка сама не нажимается, нажимаются чипы).
    Choice(Choice<'a>),
}

/// Описание одной строки блока.
pub(crate) struct Row<'a> {
    pub icon: Option<MaterialIcon>,
    /// Пустое название = строка без заголовка (например, только сегменты).
    pub title: &'a str,
    /// Пояснение серым под названием (переносится по ширине).
    pub subtitle: Option<&'a str>,
    pub trailing: Trailing<'a>,
}

impl<'a> Row<'a> {
    pub(crate) fn new(icon: MaterialIcon, title: &'a str, trailing: Trailing<'a>) -> Self {
        Self { icon: Some(icon), title, subtitle: None, trailing }
    }

    /// Строка без иконки слева.
    pub(crate) fn plain(title: &'a str, trailing: Trailing<'a>) -> Self {
        Self { icon: None, title, subtitle: None, trailing }
    }

    /// Серое пояснение под названием (`subtitle`); переносится по ширине строки.
    pub(crate) fn with_subtitle(mut self, text: &'a str) -> Self {
        self.subtitle = Some(text);
        self
    }
}

/// Минимальная высота строки блока.
const ROW_H: f32 = 60.0;
/// Отступ содержимого строки от краёв её плашки по горизонтали.
const ROW_INSET: f32 = 8.0;
/// Сторона плитки с иконкой слева в строке.
const ROW_ICON_TILE: f32 = 38.0;
const CHIP_H: f32 = 40.0;
const CHIP_GAP: f32 = 8.0;
/// С такой ширины строки чипы не растягиваются на всю строку, а собираются в компактную группу не шире `CHIPS_GROUP_MAX_WIDTH`.
const CHIPS_WIDE_MIN_WIDTH: f32 = 900.0;
const CHIPS_GROUP_MAX_WIDTH: f32 = 560.0;

/// Сегментированный список строк (Material 3): каждая строка на своей плашке, зазор между плашками, крупные углы у
/// первой сверху и у последней снизу, мелкие на стыках (`widgets::segment`). Возвращает номер строки, на которую нажали (переключатели и чипы
/// сами меняют своё значение и сюда не попадают). `id` отличает блоки друг от друга.
/// Вдавливаются только строки действий. У переключателей остаётся волна нажатия.
pub(crate) fn settings_group(ui: &mut Ui, theme: &Theme, id: &str, rows: Vec<Row<'_>>) -> Option<usize> {
    if theme.glass_active() {
        return super::apple::apple_group(ui, theme, id, rows);
    }
    let mut clicked = None;
    let count = rows.len();

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = segment_gap(ui);
        ui.set_width(ui.available_width());
        for (i, row) in rows.into_iter().enumerate() {
            // Слои под строкой резервируем до неё: плашка (самый нижний), затем волна нажатия; текст рисуется поверх.
            let bg_slot = glide_begin(ui);
            let wave_slot = glide_begin(ui);
            let out = row_ui(ui, theme, id, i, row);
            let rest = segment_radius(theme, SegmentPos { index: i, count });
            let radius = pressed_radius(theme, rest, (out.resp.rect, out.plate));
            // В покое плашка ложится на пиксели экрана (ровный зазор между соседями); при нажатии она сжата целиком
            // (`press_rect`), и привязывать её к пикселям не нужно: это сломало бы плавность.
            let pressed = (out.resp.rect.size() - out.plate.size()).abs().max_elem() > 0.01;
            let plate = if pressed { out.plate } else { snap_plate(ui, out.resp.rect) };
            ui.painter().set(bg_slot, plate_shape(theme, plate, rest, (out.resp.rect, out.plate), theme.palette.surface_container_high));
            if out.interactive {
                press_sparkles(ui, theme, wave_slot, &out.resp, LayerArea { rect: plate, corner: radius });
            }
            if out.activated {
                clicked = Some(i);
            }
        }
    });
    clicked
}

/// Серая поясняющая строка под блоком.
pub(crate) fn hint_text(ui: &mut Ui, theme: &Theme, text: &str) {
    if theme.glass_active() {
        return super::apple::hint_text(ui, theme, text);
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        ui.add(
            egui::Label::new(
                RichText::new(text).size(theme.text_size(TextRole::BodySmall)).color(with_alpha(theme.palette.on_surface_variant, 200)),
            )
            .wrap(),
        );
    });
}

/// Размеры строки, посчитанные заранее: подписи раскладываются до выделения места, от их высоты зависит высота строки.
struct RowMeasure {
    /// Отступ текста от левого края строки (с иконкой больше).
    text_off: f32,
    title_galley: Option<Arc<Galley>>,
    sub_galley: Option<Arc<Galley>>,
    title_h: f32,
    sub_h: f32,
    /// Положение каждого чипа (x, y, ширина) для рядов чипов, иначе пусто.
    chip_slots: Vec<(f32, f32, f32)>,
    /// Где начинается ряд чипов, считая от верха строки.
    chips_top_rel: f32,
    row_h: f32,
    is_choice: bool,
}

/// Итог одной строки блока.
struct RowOutcome {
    resp: Response,
    /// Плашка строки с учётом нажатия: при нажатии она сжата целиком, вместе с содержимым.
    plate: Rect,
    /// Нажали на действие (для переключателя и чипов `false`: они уже изменили своё значение внутри).
    activated: bool,
    /// Строка нажимаемая (для волны нажатия).
    interactive: bool,
}

/// Одна строка блока.
fn row_ui(ui: &mut Ui, theme: &Theme, group_id: &str, index: usize, mut row: Row<'_>) -> RowOutcome {
    let total_w = ui.available_width();
    let row_id = ui.scope_id().with(("settings_row", group_id, index));
    // Плашка занимает всю ширину, содержимое отступает от её краёв на `ROW_INSET`.
    let mut m = measure_row(ui, theme, &row, total_w - ROW_INSET * 2.0);

    let sense = if m.is_choice { Sense::hover() } else { Sense::click() };
    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, m.row_h), sense);
    let fixed = matches!(row.trailing, Trailing::Choice(_) | Trailing::Switch(_));
    let plate = if fixed { rect } else { press_rect(ui, resp.id, &resp, rect) };
    let (area, shift) = press_layout(theme, rect, plate);
    let shown = area.shrink2(vec2(ROW_INSET, 0.0));
    let activated = press_content(ui, shift, |ui| {
        paint_row_lead(ui.painter(), theme, shown, row.icon, &mut m);
        paint_row_trailing(ui, theme, row_id, shown, &mut row, (&resp, &m))
    });

    if m.is_choice {
        RowOutcome { resp, plate, activated: false, interactive: false }
    } else {
        RowOutcome { resp: resp.on_hover_cursor(CursorIcon::PointingHand), plate, activated, interactive: true }
    }
}

/// Размеры строки `row` при ширине `total_w`: отступ текста, подписи, раскладка чипов и итоговая высота.
fn measure_row(ui: &Ui, theme: &Theme, row: &Row<'_>, total_w: f32) -> RowMeasure {
    let p = &theme.palette;
    let text_off = if row.icon.is_some() { 10.0 + ROW_ICON_TILE + 16.0 } else { 14.0 };
    let reserve = match row.trailing {
        Trailing::Switch(_) => 14.0 + 52.0 + 16.0,
        Trailing::Chevron | Trailing::Value(_) => 52.0,
        Trailing::Label(_) => 150.0,
        _ => 14.0,
    };
    let title_font = FontId::proportional(theme.text_size(TextRole::BodyLarge));
    let sub_font = FontId::proportional(theme.text_size(TextRole::BodySmall));
    let text_width = (total_w - text_off - reserve).max(40.0);

    // Подписи раскладываем заранее: от их высоты зависит высота строки.
    // На узкой панели длинные названия переносятся, а не наезжают на переключатель или значение.
    let title_galley = (!row.title.is_empty()).then(|| ui.painter().layout(row.title.to_string(), title_font, p.on_surface, text_width));
    let sub_galley = row.subtitle.map(|t| ui.painter().layout(t.to_string(), sub_font, p.on_surface_variant, text_width));
    let title_h = title_galley.as_ref().map_or(0.0, |g| g.size().y);
    let sub_h = sub_galley.as_ref().map_or(0.0, |g| g.size().y);

    // Для рядов чипов считаем расположение каждого чипа заранее (x, y, ширина) относительно начала ряда.
    let (chip_slots, chips_h) = match &row.trailing {
        Trailing::Choice(choice) => layout_chips(ui, theme, choice, total_w, text_off),
        _ => (Vec::new(), 0.0),
    };
    let is_choice = matches!(row.trailing, Trailing::Choice(_));

    // Высота строки.
    let chips_top_rel = if title_galley.is_some() { 29.0 + title_h * 0.5 + 10.0 } else { 14.0 };
    let row_h = if is_choice {
        (chips_top_rel + chips_h + 16.0).max(ROW_H)
    } else {
        let block = title_h + if sub_h > 0.0 { 3.0 + sub_h } else { 0.0 };
        (block + 28.0).max(ROW_H)
    };
    RowMeasure { text_off, title_galley, sub_galley, title_h, sub_h, chip_slots, chips_top_rel, row_h, is_choice }
}

/// Левая часть строки: плитка с иконкой, название и пояснение. Подписи забираются из `m` (рисуются один раз).
fn paint_row_lead(painter: &Painter, theme: &Theme, shown: Rect, icon: Option<MaterialIcon>, m: &mut RowMeasure) {
    let p = &theme.palette;
    let cy = shown.center().y;
    let text_x = shown.left() + m.text_off;
    let (is_choice, title_h, sub_h) = (m.is_choice, m.title_h, m.sub_h);
    let (title_galley, sub_galley) = (m.title_galley.take(), m.sub_galley.take());

    // Плитка с иконкой слева (у рядов чипов она на уровне названия).
    if let Some(icon) = icon {
        let icon_cy = if is_choice { shown.top() + 29.0 } else { cy };
        let tile = Rect::from_center_size(pos2(shown.left() + 10.0 + ROW_ICON_TILE * 0.5, icon_cy), vec2(ROW_ICON_TILE, ROW_ICON_TILE));
        painter.rect_filled(tile, theme.shape_radius(ShapeRole::Medium), p.surface_container_highest);
        paint_symbol(painter, icon, tile.center(), 20.0, p.on_surface);
    }

    // Название и пояснение.
    if is_choice {
        if let Some(g) = title_galley {
            painter.galley(pos2(text_x, shown.top() + 29.0 - title_h * 0.5), g, p.on_surface);
        }
    } else {
        let block = title_h + if sub_h > 0.0 { 3.0 + sub_h } else { 0.0 };
        let top = cy - block * 0.5;
        if let Some(g) = title_galley {
            painter.galley(pos2(text_x, top), g, p.on_surface);
        }
        if let Some(g) = sub_galley {
            painter.galley(pos2(text_x, top + title_h + 3.0), g, p.on_surface_variant);
        }
    }
}

/// Правая часть строки (шеврон, значение, переключатель, чипы). Возвращает «нажали на действие»:
/// у переключателя `false`, он сам обработал нажатие.
fn paint_row_trailing(ui: &Ui, theme: &Theme, row_id: Id, shown: Rect, row: &mut Row<'_>, (resp, m): (&Response, &RowMeasure)) -> bool {
    let p = &theme.palette;
    let painter = ui.painter();
    let cy = shown.center().y;
    let text_x = shown.left() + m.text_off;
    let right = shown.right() - 14.0;
    let mut activated = resp.clicked();
    match &mut row.trailing {
        Trailing::Chevron => {
            paint_symbol(painter, mi::ICON_CHEVRON_RIGHT, pos2(right - 10.0, cy), 24.0, p.on_surface_variant);
        }
        Trailing::Value(value) => {
            paint_symbol(painter, mi::ICON_CHEVRON_RIGHT, pos2(right - 10.0, cy), 24.0, p.on_surface_variant);
            painter.text(
                pos2(right - 26.0, cy),
                Align2::RIGHT_CENTER,
                value.as_str(),
                FontId::proportional(theme.text_size(TextRole::BodyMedium)),
                p.on_surface_variant,
            );
        }
        Trailing::Label(value) => {
            painter.text(
                pos2(right - 4.0, cy),
                Align2::RIGHT_CENTER,
                value.as_str(),
                FontId::proportional(theme.text_size(TextRole::BodyMedium)),
                p.on_surface_variant,
            );
        }
        Trailing::Action => {}
        Trailing::Switch(on) => {
            if activated {
                **on = !**on;
                activated = false; // переключатель сам обработал нажатие
            }
            paint_switch(ui, theme, row_id, pos2(right - 26.0, cy), **on);
            let (label, on_now) = (row.title.to_string(), **on);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on_now, label.clone()));
        }
        Trailing::Choice(choice) => paint_choice(ui, theme, row_id, choice, &m.chip_slots, pos2(text_x, shown.top() + m.chips_top_rel)),
    }
    activated
}

/// Раскладка чипов ряда: положение каждого (x, y, ширина) относительно начала ряда и полная высота ряда чипов.
fn layout_chips(ui: &Ui, theme: &Theme, choice: &Choice<'_>, total_w: f32, text_off: f32) -> (Vec<(f32, f32, f32)>, f32) {
    let p = &theme.palette;
    let mut chip_slots: Vec<(f32, f32, f32)> = Vec::new();
    let avail = (total_w - text_off - 14.0).max(60.0);
    // На широком окне чипы не растягиваются на сотни пикселей каждый:
    // оставляем компактную группу, а при узком окне используем всю доступную ширину.
    let chip_width = if total_w >= CHIPS_WIDE_MIN_WIDTH { avail.min(CHIPS_GROUP_MAX_WIDTH) } else { avail };
    // Резервируем место под галочку независимо от выбора, чтобы границы не прыгали.
    let font = FontId::proportional(theme.text_size(TextRole::LabelLarge));
    let widths: Vec<_> = choice
        .chips
        .iter()
        .map(|chip| ui.painter().layout_no_wrap(chip.label.to_owned(), font.clone(), p.on_surface).size().x + 46.0)
        .collect();
    let equal = chip_width / widths.len().max(1) as f32;
    let spare = (chip_width - widths.iter().sum::<f32>()) / widths.len().max(1) as f32;
    let fits = widths.iter().all(|&w| w <= equal);
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    for width in widths {
        let w = if choice.stretch && fits {
            equal
        } else if choice.stretch && spare >= 0.0 {
            width + spare
        } else {
            width.min(avail)
        };
        if x > 0.0 && x + w > avail + 0.5 {
            x = 0.0;
            y += CHIP_H + CHIP_GAP;
        }
        chip_slots.push((x, y, w));
        x += w;
    }
    let chips_h = y + CHIP_H;
    (chip_slots, chips_h)
}

/// Те же сегменты без заголовка строки настроек. Дополнительная ширина делится поровну.
pub(in crate::ui) fn segmented_choice(ui: &mut Ui, theme: &Theme, id: Id, width: f32, labels: &[&str], selected: &mut usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, CHIP_H), Sense::hover());
    let font = FontId::proportional(theme.text_size(TextRole::LabelLarge));
    let widths: Vec<_> =
        labels.iter().map(|s| ui.painter().layout_no_wrap((*s).to_owned(), font.clone(), theme.palette.on_surface).size().x).collect();
    let padding = (width - widths.iter().sum::<f32>()) / labels.len() as f32;
    let mut x = 0.0;
    let slots: Vec<_> = widths
        .into_iter()
        .map(|w| {
            let slot = (x, 0.0, w + padding);
            x += w + padding;
            slot
        })
        .collect();
    if theme.glass_active() {
        let rects: Vec<_> = slots.iter().map(|&(x, _, w)| Rect::from_min_size(rect.min + vec2(x, 0.0), vec2(w, CHIP_H))).collect();
        ui.painter().rect_filled(rect, CHIP_H * 0.5, with_alpha(theme.palette.on_surface, 22));
        if let Some(i) = crate::ui::liquid_selector::selector(ui, theme, id, &rects, *selected, |i| Some(labels[i])) {
            *selected = i;
        }
        for (i, slot) in rects.iter().enumerate() {
            let color = if i == *selected { theme.palette.on_surface } else { theme.palette.on_surface_variant };
            let text = crate::ui::widgets::elided(ui.painter(), labels[i], font.clone(), color, (slot.width() - 8.0).max(1.0));
            ui.painter().galley(slot.center() - text.size() * 0.5, text, color);
        }
        return;
    }
    let mut choice = Choice { chips: labels.iter().map(|label| Chip::new(label)).collect(), selected, stretch: true };
    paint_choice(ui, theme, id, &mut choice, &slots, rect.min);
}

/// Рисует и обрабатывает чипы ряда: нажатие на доступный чип меняет `choice.selected`.
/// `chip_slots` это раскладка из `layout_chips`, `origin` левый верхний угол ряда чипов.
fn paint_choice(ui: &Ui, theme: &Theme, row_id: Id, choice: &mut Choice<'_>, chip_slots: &[(f32, f32, f32)], origin: Pos2) {
    for (i, (chip, &(dx, dy, w))) in choice.chips.iter().zip(chip_slots.iter()).enumerate() {
        let chip_rect = Rect::from_min_size(origin + vec2(dx, dy), vec2(w, CHIP_H));
        let sense = if chip.locked { Sense::hover() } else { Sense::click() };
        let chip_resp = ui.interact(chip_rect, row_id.with(("chip", i)), sense);
        let first = dx == 0.0;
        let last = chip_slots.get(i + 1).is_none_or(|slot| slot.1 != dy);
        let round = (CHIP_H * 0.5) as u8;
        let left = if first { round } else { 0 };
        let right = if last { round } else { 0 };
        let corners = CornerRadius { nw: left, sw: left, ne: right, se: right };
        let is_selected = *choice.selected == i;
        paint_chip(ui, theme, &chip_resp, chip, is_selected, corners);
        let border = Stroke::new(1.0, theme.palette.outline);
        if !first {
            ui.painter().vline(chip_rect.left(), chip_rect.y_range(), border);
        }
        if last {
            let group = chip_rect.with_min_x(origin.x);
            ui.painter().rect_stroke(group, round, border, StrokeKind::Inside);
        }
        let (label, locked) = (chip.label.to_string(), chip.locked);
        chip_resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, !locked, is_selected, label.clone()));
        let cursor = if chip.locked { CursorIcon::NotAllowed } else { CursorIcon::PointingHand };
        if chip_resp.on_hover_cursor(cursor).clicked() && !chip.locked {
            *choice.selected = i;
        }
    }
}

/// Сегменты имеют общий контур. Галочка появляется слева, сдвигая подпись от центра на полширины значка.
fn paint_chip(ui: &Ui, theme: &Theme, resp: &Response, chip: &Chip<'_>, selected: bool, corners: CornerRadius) {
    let p = &theme.palette;
    let painter = ui.painter();
    let rect = resp.rect;
    let secs = if theme.settings.reduce_motion { 0.0 } else { 0.16 };
    let t = ui.ctx().animate_bool_with_time(resp.id.with("selected"), selected, secs);
    painter.rect_filled(rect, corners, p.secondary_container.gamma_multiply(t));
    if !chip.locked {
        state_layer(ui, theme, painter, resp, rect, corners);
    }
    let fg = if chip.locked { with_alpha(p.on_surface, 130) } else { p.on_surface.lerp_to_gamma(p.on_secondary_container, t) };
    let icon = if chip.locked { mi::ICON_LOCK } else { mi::ICON_CHECK };
    let shown = if chip.locked { 1.0 } else { t };
    let icon_width = 24.0 * shown;
    let font = FontId::proportional(theme.text_size(TextRole::LabelLarge));
    let label = crate::ui::widgets::elided(painter, chip.label, font, fg, (rect.width() - icon_width - 16.0).max(1.0));
    let start = rect.center().x - (label.size().x + icon_width) * 0.5;
    if shown > 0.0 {
        paint_symbol(painter, icon, pos2(start + 9.0, rect.center().y), 18.0, fg.gamma_multiply(shown));
    }
    let pos = pos2(start + icon_width, rect.center().y - label.size().y * 0.5);
    painter.galley(pos, label, fg);
}

/// Рисует переключатель Material 3 (52x32) с плавным переходом. `center` это центр дорожки.
/// На середине пути бегунок вытягивается по горизонтали, на обоих концах остаётся круглым.
fn paint_switch(ui: &Ui, theme: &Theme, id: Id, center: Pos2, on: bool) {
    let p = &theme.palette;
    let motion = (DEFAULT_SPATIAL, 0.001, theme.settings.reduce_motion);
    let t = spring_to(ui.ctx(), id.with("switch"), if on { 1.0 } else { 0.0 }, motion).clamp(0.0, 1.0);
    let secs = if theme.settings.reduce_motion { 0.0 } else { 0.08 };
    let mix = ui.ctx().animate_bool_with_time(id.with("switch_color"), on, secs);
    let track = Rect::from_center_size(center, vec2(52.0, 32.0));
    let painter = ui.painter();

    painter.rect_filled(track, crate::theme::radius::FULL, p.surface_container_highest.lerp_to_gamma(p.primary, mix));
    // Контур виден только у выключенного (по мере включения гаснет).
    let outline_alpha = ((1.0 - mix) * 255.0).round() as u8;
    if outline_alpha > 0 {
        painter.rect_stroke(track, crate::theme::radius::FULL, Stroke::new(2.0, with_alpha(p.outline, outline_alpha)), StrokeKind::Inside);
    }

    let diameter = 16.0 + 8.0 * t;
    let stretch = 4.0 * t * (1.0 - t);
    let size = vec2(diameter + 5.0 * stretch, diameter - 1.5 * stretch);
    let thumb = Rect::from_center_size(center + vec2(20.0 * t - 10.0, 0.0), size);
    painter.add(crate::ui::widgets::smooth_rect(thumb, crate::theme::radius::FULL, p.outline.lerp_to_gamma(p.on_primary, mix)));
}

/// Круглая аватарка с центром `center`: картинка владельца, а без неё буква имени на цветном круге.
/// `initial_size` это размер буквы (подбирается под радиус, у карточки и экрана профиля он свой).
pub(crate) fn paint_avatar(
    ui: &Ui,
    theme: &Theme,
    center: Pos2,
    radius: f32,
    initial_size: f32,
    name: &str,
    image: Option<&Arc<CoverImage>>,
) {
    let p = &theme.palette;
    if let Some(image) = image {
        let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        // CornerRadius хранит u8: радиус до 255 точек, дальше egui всё равно обрезал бы до половины стороны.
        paint_image(ui, rect, image, CornerRadius::same(radius.round().min(255.0) as u8));
        return;
    }
    ui.painter().circle_filled(center, radius, p.primary_container);
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    ui.painter().text(center, Align2::CENTER_CENTER, initial, FontId::proportional(initial_size), p.on_primary_container);
}
