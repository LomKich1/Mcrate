//! Имена авторов, по которым можно щёлкнуть: клик открывает экран автора (`McrateApp::open_artist`).
//!
//! Каждое имя получает свою область под курсор, поэтому у «А, Б» два разных перехода. Рисуется через `painter`,
//! как и остальной текст плеера. Выделять такой текст мышью нельзя (`selectable.rs`): протяжка спорила бы с нажатием.

use egui::{Color32, CursorIcon, FontId, Id, Pos2, Rect, Sense, Stroke, Ui, pos2};
use mcrate_core::{ArtistRef, Track};

use super::elided;

/// Где и как показать ряд имён.
pub(crate) struct ArtistLinks {
    /// База номеров областей (`Id::unique`): к ней добавляется номер имени.
    pub id: Id,
    /// Левый верхний угол ряда.
    pub pos: Pos2,
    /// Сколько пикселей ряд может занять; что не влезло, обрезается многоточием.
    pub max_w: f32,
    pub font: FontId,
    pub color: Color32,
}

/// Какую ссылку открыть по имени с номером `index` из `track.artists`.
/// Сервис мог дать ссылки не по одной на имя (одна строка «А, Б» и один id загрузившего), поэтому сперва берём ссылку
/// с тем же номером, если списки одной длины, затем ищем по имени, и в конце собираем ссылку без id (автора найдут по имени).
pub(crate) fn artist_ref_at(track: &Track, index: usize) -> Option<ArtistRef> {
    let name = track.artists.get(index)?;
    if track.artist_refs.len() == track.artists.len() {
        return track.artist_refs.get(index).cloned();
    }
    let found = track.artist_refs.iter().find(|r| r.name == *name).cloned();
    Some(found.unwrap_or_else(|| ArtistRef::new(name.clone(), track.provider, None)))
}

/// Рисует имена через запятую; возвращает автора, по которому щёлкнули в этом кадре.
pub(crate) fn artist_links(ui: &mut Ui, spec: ArtistLinks, track: &Track) -> Option<ArtistRef> {
    let painter = ui.painter().clone();
    let ArtistLinks { id, pos, max_w, font, color } = spec;
    let right = pos.x + max_w;
    let mut x = pos.x;
    let mut clicked = None;
    for (i, name) in track.artists.iter().enumerate() {
        if i > 0 {
            let sep = painter.layout_no_wrap(", ".to_owned(), font.clone(), color);
            if x + sep.size().x >= right {
                break;
            }
            painter.galley(pos2(x, pos.y), sep.clone(), color);
            x += sep.size().x;
        }
        let avail = right - x;
        if avail < 12.0 {
            break;
        }
        let galley = elided(&painter, name, font.clone(), color, avail);
        let rect = Rect::from_min_size(pos2(x, pos.y), galley.size());
        // Область добавляется после обложки и строки времени и лежит выше них: перехватывает клик первой.
        let resp = ui.interact(rect, id.with(i), Sense::click());
        painter.galley(rect.min, galley, color);
        if resp.hovered() {
            let y = rect.bottom() - 1.0;
            painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, color));
        }
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            clicked = artist_ref_at(track, i);
        }
        x = rect.right();
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcrate_core::ProviderKind;

    fn track(artists: &[&str], refs: Vec<ArtistRef>) -> Track {
        Track { artists: artists.iter().map(|s| (*s).to_owned()).collect(), artist_refs: refs, ..Track::default() }
    }

    #[test]
    fn same_length_lists_are_matched_by_index() {
        let refs = vec![
            ArtistRef::new("А", ProviderKind::SoundCloud, Some("1".into())),
            ArtistRef::new("Б", ProviderKind::SoundCloud, Some("2".into())),
        ];
        let t = track(&["А", "Б"], refs);
        assert_eq!(artist_ref_at(&t, 1).unwrap().id.as_deref(), Some("2"));
    }

    #[test]
    fn missing_refs_fall_back_to_name_without_id() {
        let t = track(&["А, Б"], vec![]);
        let got = artist_ref_at(&t, 0).unwrap();
        assert_eq!((got.name.as_str(), got.id), ("А, Б", None));
    }

    #[test]
    fn index_out_of_range_gives_none() {
        assert!(artist_ref_at(&track(&["А"], vec![]), 3).is_none());
    }
}
