//! Список строк треков.
//!
//! Цикл «строки → клик» одинаков на всех экранах со списками треков (главная, «Локальная коллекция», история,
//! поиск). Здесь он собран в одном месте. Подсветка строки под курсором (плашка, затемнение обложки,
//! кнопка воспроизведения) рисуется самой строкой (`widgets::track_row`) и ни от списка, ни от соседних строк не зависит.

use crate::theme::Theme;
use crate::ui::widgets::{ColumnSpec, RowCells, RowPlayback, SegmentPos, track_row, track_row_with_columns, track_row_with_provider_badge};
use egui::Ui;
use mcrate_core::{ProviderKind, Track};

/// Играет ли сейчас именно этот трек: сравниваются `id` и провайдер (у разных сервисов `id` могут совпасть).
/// `current` это пара `(id, провайдер)` играющего трека, её берут один раз до цикла по строкам.
pub(crate) fn same_track_as(current: Option<&(String, ProviderKind)>, track: &Track) -> bool {
    current.is_some_and(|(id, kind)| *id == track.id && *kind == track.provider)
}

/// Рисует строки `rows` одним списком и возвращает индекс строки, по которой кликнули.
///
/// * `rows` — пары «номер строки, трек»; номер выводится в первой колонке и возвращается при клике;
/// * `total` — сколько всего строк в списке (рисоваться может только часть): по нему первая и последняя плашки
///   получают крупные углы, см. `widgets::segment`;
/// * `is_current` — как отличить играющий трек (где-то хватает `id`, где-то нужен ещё провайдер).
pub(crate) fn track_list<'a>(
    ui: &mut Ui,
    theme: &Theme,
    rows: impl IntoIterator<Item = (usize, &'a Track)>,
    total: usize,
    is_current: impl Fn(&Track) -> bool,
    playing: bool,
) -> Option<usize> {
    track_list_inner(ui, theme, rows, total, is_current, playing, false)
}

/// Та же строка списка, но с меткой источника на обложке («Скачанные» и поиск главной).
pub(crate) fn badged_track_list<'a>(
    ui: &mut Ui,
    theme: &Theme,
    rows: impl IntoIterator<Item = (usize, &'a Track)>,
    total: usize,
    is_current: impl Fn(&Track) -> bool,
    playing: bool,
) -> Option<usize> {
    track_list_inner(ui, theme, rows, total, is_current, playing, true)
}

/// Строки с колонками «Альбом» и «Дата добавления» (экраны коллекций). `spec` включает колонки, `cells` даёт текст ячеек
/// трека, `show_provider_badge` добавляет метку источника на обложке. Над списком стоит `track_columns_header` с тем же `spec`.
pub(crate) fn columned_track_list<'a>(
    ui: &mut Ui,
    theme: &Theme,
    rows: impl IntoIterator<Item = (usize, &'a Track)>,
    total: usize,
    (is_current, playing): (impl Fn(&Track) -> bool, bool),
    (spec, cells, show_provider_badge): (ColumnSpec, impl Fn(&Track) -> RowCells, bool),
) -> Option<usize> {
    let time = ui.input(|i| i.time);
    let mut clicked = None;
    for (index, track) in rows {
        let current = is_current(track);
        let playback = RowPlayback { is_current: current, is_playing: current && playing, time };
        let pos = SegmentPos { index, count: total };
        let cells = cells(track);
        if track_row_with_columns(ui, theme, index, track, playback, (pos, show_provider_badge, (spec, &cells))).clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

fn track_list_inner<'a>(
    ui: &mut Ui,
    theme: &Theme,
    rows: impl IntoIterator<Item = (usize, &'a Track)>,
    total: usize,
    is_current: impl Fn(&Track) -> bool,
    playing: bool,
    show_provider_badge: bool,
) -> Option<usize> {
    let time = ui.input(|i| i.time);
    let mut clicked = None;
    for (index, track) in rows {
        let current = is_current(track);
        let playback = RowPlayback { is_current: current, is_playing: current && playing, time };
        let pos = SegmentPos { index, count: total };
        let response = if show_provider_badge {
            track_row_with_provider_badge(ui, theme, index, track, playback, pos, true)
        } else {
            track_row(ui, theme, index, track, playback, pos)
        };
        if response.clicked() {
            clicked = Some(index);
        }
    }
    clicked
}
