//! Колонки строки списка треков и строка заголовков над ними («#», «Название», «Альбом», «Дата добавления», время).
//!
//! Геометрию считает одно место (`RowMetrics`, `ExtraColumns`) и для строк, и для заголовка: подписи всегда стоят
//! ровно над данными. Колонки «Альбом» и «Дата добавления» включает экран (`ColumnSpec`), но показываются они, только
//! если строка достаточно широка: на узкой панели название не должно остаться без места.

use egui::{Align2, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::text::elided;
use crate::theme::{TextRole, Theme};

/// Какие дополнительные колонки хочет показать экран.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColumnSpec {
    pub album: bool,
    pub date: bool,
}

/// Текст дополнительных колонок одной строки. `None` или пустой текст: ячейка остаётся пустой.
#[derive(Clone, Debug, Default)]
pub(crate) struct RowCells {
    pub album: Option<String>,
    pub date: Option<String>,
}

/// Столбец «Альбом» появляется, когда строка не уже этого, px.
const ALBUM_MIN_ROW_WIDTH: f32 = 620.0;
/// Столбец «Дата добавления» появляется, когда строка не уже этого, px.
const DATE_MIN_ROW_WIDTH: f32 = 740.0;
/// Сколько места всегда остаётся названию (его левый край до правой границы), px.
const MIN_TITLE_WIDTH: f32 = 200.0;
/// Ширина столбца даты («22 сентября 2025 г.» в обычном размере), px.
const DATE_WIDTH: f32 = 132.0;
/// Зазор между столбцами, px.
const COLUMN_GAP: f32 = 16.0;
/// Доля ширины строки под столбец альбома и его границы, px.
const ALBUM_WIDTH_RATIO: f32 = 0.26;
const ALBUM_MIN_WIDTH: f32 = 120.0;
const ALBUM_PREFERRED_MIN_WIDTH: f32 = 150.0;
const ALBUM_MAX_WIDTH: f32 = 300.0;
/// Высота строки заголовков, px.
const COLUMNS_HEADER_HEIGHT: f32 = 36.0;
/// Правый край номера строки от левого края строки (как у `track_row`).
const INDEX_RIGHT: f32 = 26.0;

/// Диаметр кнопки «три точки» (меню действий трека) и её отступ от правого края строки.
pub(super) const MORE_SIZE: f32 = 36.0;
pub(super) const MORE_INSET_RIGHT: f32 = 6.0;
/// Диаметр сердечка «Нравится» перед длительностью.
pub(super) const LIKE_SIZE: f32 = 36.0;
/// Уже этого ширина строки сердечка нет: название осталось бы без места (кнопка «Нравится» есть и в меню трёх точек).
const LIKE_MIN_ROW_WIDTH: f32 = 360.0;
/// Сколько места справа в строке занимают кнопки (без сердечка) вместе с зазором до длительности.
const BUTTONS_SLOT: f32 = MORE_SIZE + MORE_INSET_RIGHT + 4.0;

/// Размеры строки, зависящие только от её ширины и темы. Общие для строки и заголовка.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowMetrics {
    pub compact: bool,
    pub show_index: bool,
    pub cover_size: f32,
    pub show_like: bool,
}

impl RowMetrics {
    pub(super) fn new(row_width: f32, glass: bool) -> Self {
        // На узкой панели убираем номер и уменьшаем обложку, чтобы название и длительность не конкурировали за место.
        let compact = !glass && row_width < 520.0;
        let show_like = row_width >= LIKE_MIN_ROW_WIDTH;
        Self { compact, show_index: glass || row_width >= 460.0, cover_size: if glass || compact { 40.0 } else { 48.0 }, show_like }
    }

    /// Левый край обложки от левого края строки.
    pub(super) fn cover_left(&self) -> f32 {
        if self.show_index { 34.0 } else { 16.0 }
    }

    /// Зазор между обложкой и текстом.
    pub(super) fn text_gap(&self) -> f32 {
        if self.compact { 10.0 } else { 14.0 }
    }

    /// Правый край текста длительности.
    pub(super) fn duration_x(&self, row_right: f32) -> f32 {
        row_right - BUTTONS_SLOT - if self.compact { 6.0 } else { 10.0 }
    }

    /// Правая граница, до которой дотягиваются название и дополнительные колонки.
    pub(super) fn content_right(&self, row_right: f32) -> f32 {
        let time_width = if self.compact { 44.0 } else { 56.0 };
        self.duration_x(row_right) - time_width - if self.show_like { LIKE_SIZE } else { 0.0 }
    }

    pub(super) fn like_x(&self, row_right: f32) -> Option<f32> {
        self.show_like.then(|| self.content_right(row_right) + LIKE_SIZE * 0.5)
    }
}

/// Положение дополнительных колонок: `(левый край, ширина)` по горизонтали.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ExtraColumns {
    pub album: Option<(f32, f32)>,
    pub date: Option<(f32, f32)>,
    /// Правая граница названия: до колонок, а без них до длительности.
    pub title_right: f32,
}

impl ExtraColumns {
    /// Дата берёт место первой (она фиксированной ширины), альбом занимает то, что осталось после названия минимальной ширины.
    /// Если альбому не хватает `ALBUM_MIN_WIDTH`, его нет: названию важнее.
    pub(super) fn new(row: Rect, metrics: &RowMetrics, spec: ColumnSpec) -> Self {
        let width = row.width();
        let title_left = row.left() + metrics.cover_left() + metrics.cover_size + metrics.text_gap();
        let content_right = metrics.content_right(row.right());
        let mut right = content_right;
        let date =
            (spec.date && width >= DATE_MIN_ROW_WIDTH && right - DATE_WIDTH - COLUMN_GAP - title_left >= MIN_TITLE_WIDTH).then(|| {
                let left = right - DATE_WIDTH;
                right = left - COLUMN_GAP;
                (left, DATE_WIDTH)
            });
        let album = (spec.album && width >= ALBUM_MIN_ROW_WIDTH)
            .then(|| {
                let wanted = (width * ALBUM_WIDTH_RATIO).clamp(ALBUM_PREFERRED_MIN_WIDTH, ALBUM_MAX_WIDTH);
                wanted.min(right - COLUMN_GAP - title_left - MIN_TITLE_WIDTH)
            })
            .filter(|album_width| *album_width >= ALBUM_MIN_WIDTH)
            .map(|album_width| {
                let left = right - album_width;
                right = left - COLUMN_GAP;
                (left, album_width)
            });
        let none = album.is_none() && date.is_none();
        Self { album, date, title_right: if none { content_right } else { right } }
    }
}

/// Рисует ячейки «Альбом» и «Дата» строки по середине её высоты.
pub(super) fn paint_cells(ui: &Ui, theme: &Theme, row: Rect, columns: &ExtraColumns, cells: &RowCells) {
    let font = FontId::proportional(theme.text_size(if theme.glass_active() { TextRole::BodySmall } else { TextRole::BodyMedium }));
    let color = theme.palette.on_surface_variant;
    let paint = |slot: Option<(f32, f32)>, text: &Option<String>| {
        let (Some((left, width)), Some(text)) = (slot, text.as_deref().filter(|text| !text.is_empty())) else { return };
        let galley = elided(ui.painter(), text, font.clone(), color, width);
        let pos = pos2(left, row.center().y - galley.size().y * 0.5);
        ui.painter().galley(pos, galley, color);
    };
    paint(columns.album, &cells.album);
    paint(columns.date, &cells.date);
}

/// Строка заголовков над списком: «#», «Название», «Альбом», «Дата добавления» и значок времени.
/// `ui` стоит в той же колонке, что и строки списка: подписи совпадают с их данными.
pub(crate) fn track_columns_header(ui: &mut Ui, theme: &Theme, spec: ColumnSpec) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, COLUMNS_HEADER_HEIGHT), Sense::hover());
    let metrics = RowMetrics::new(width, theme.glass_active());
    let columns = ExtraColumns::new(rect, &metrics, spec);
    let color = theme.palette.on_surface_variant;
    let font = FontId::proportional(theme.text_size(TextRole::LabelLarge));
    let painter = ui.painter();
    let y = rect.center().y;
    if metrics.show_index {
        painter.text(pos2(rect.left() + INDEX_RIGHT, y), Align2::RIGHT_CENTER, "#", font.clone(), color);
    }
    painter.text(pos2(rect.left() + metrics.cover_left(), y), Align2::LEFT_CENTER, "Название", font.clone(), color);
    if let Some((left, _)) = columns.album {
        painter.text(pos2(left, y), Align2::LEFT_CENTER, "Альбом", font.clone(), color);
    }
    if let Some((left, _)) = columns.date {
        painter.text(pos2(left, y), Align2::LEFT_CENTER, "Дата добавления", font, color);
    }
    paint_clock(ui, pos2(metrics.duration_x(rect.right()) - CLOCK_RADIUS, y), color);
}

/// Радиус значка часов над столбцом длительности, px.
const CLOCK_RADIUS: f32 = 7.0;

/// Значок часов (круг и две стрелки): подпись столбца длительности. Своей иконки в наборе нет, да и нужен он в одном месте.
fn paint_clock(ui: &Ui, center: egui::Pos2, color: egui::Color32) {
    let stroke = Stroke::new(1.4, color);
    let painter = ui.painter();
    painter.circle_stroke(center, CLOCK_RADIUS, stroke);
    painter.line_segment([center, center + vec2(0.0, -CLOCK_RADIUS * 0.55)], stroke);
    painter.line_segment([center, center + vec2(CLOCK_RADIUS * 0.4, CLOCK_RADIUS * 0.25)], stroke);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(width: f32) -> RowMetrics {
        RowMetrics::new(width, false)
    }

    fn row(width: f32) -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 72.0))
    }

    #[test]
    fn like_precedes_time_without_shifting_the_clock_column() {
        for glass in [true, false] {
            let narrow = RowMetrics::new(359.0, glass);
            assert!(narrow.like_x(359.0).is_none());
            for w in [360.0, 480.0, 800.0, 1400.0] {
                let m = RowMetrics::new(w, glass);
                let x = m.like_x(w).unwrap();
                assert_eq!(x - LIKE_SIZE / 2.0, m.content_right(w));
                assert!(x + LIKE_SIZE / 2.0 + 44.0 <= m.duration_x(w));
                assert!(m.duration_x(w) < w - MORE_SIZE - MORE_INSET_RIGHT);
            }
        }
    }

    #[test]
    fn narrow_rows_have_no_extra_columns() {
        let columns = ExtraColumns::new(row(600.0), &metrics(600.0), ColumnSpec { album: true, date: true });
        assert_eq!((columns.album, columns.date), (None, None));
        assert_eq!(columns.title_right, metrics(600.0).content_right(600.0));
    }

    #[test]
    fn album_comes_first_then_date_at_larger_width() {
        let spec = ColumnSpec { album: true, date: true };
        let mid = ExtraColumns::new(row(680.0), &metrics(680.0), spec);
        assert!(mid.album.is_some() && mid.date.is_none());
        let wide = ExtraColumns::new(row(1000.0), &metrics(1000.0), spec);
        let ((album_left, album_w), (date_left, _)) = (wide.album.unwrap(), wide.date.unwrap());
        assert!(album_left + album_w < date_left, "колонки не налезают друг на друга");
        assert!(wide.title_right < album_left, "название заканчивается до альбома");
    }

    #[test]
    fn both_columns_fit_in_a_window_with_a_side_panel() {
        // Окно с боковой панелью «Сейчас играет»: на строку остаётся около 750 px.
        let columns = ExtraColumns::new(row(756.0), &metrics(756.0), ColumnSpec { album: true, date: true });
        assert!(columns.album.is_some() && columns.date.is_some());
    }

    #[test]
    fn title_always_keeps_room() {
        let spec = ColumnSpec { album: true, date: true };
        for width in (620..=1400).step_by(20) {
            let width = width as f32;
            let metrics = metrics(width);
            let columns = ExtraColumns::new(row(width), &metrics, spec);
            let title_left = metrics.cover_left() + metrics.cover_size + metrics.text_gap();
            assert!(columns.title_right - title_left >= MIN_TITLE_WIDTH - 0.01, "ширина {width}: названию осталось мало места");
            if let (Some((album_left, album_w)), Some((date_left, _))) = (columns.album, columns.date) {
                assert!(album_left + album_w <= date_left, "ширина {width}: колонки налезают друг на друга");
            }
        }
    }

    #[test]
    fn disabled_columns_are_never_shown() {
        let columns = ExtraColumns::new(row(1200.0), &metrics(1200.0), ColumnSpec { album: false, date: false });
        assert_eq!((columns.album, columns.date), (None, None));
        let only_date = ExtraColumns::new(row(1200.0), &metrics(1200.0), ColumnSpec { album: false, date: true });
        assert!(only_date.album.is_none() && only_date.date.is_some());
    }
}
