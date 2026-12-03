//! Кликабельные подписи трека: имена авторов (клик открывает экран автора) и название (клик открывает альбом).
//!
//! Каждое имя получает свою область под курсор, поэтому у «А, Б» два разных перехода. Рисуется через `painter`,
//! как и остальной текст плеера. Выделять такой текст мышью нельзя (`selectable.rs`): протяжка спорила бы с нажатием.
//!
//! Области добавляются после области самой строки и лежат выше неё, поэтому клик по подписи не запускает трек.
//! Строки списков и экран «Сейчас играет» ничего не знают о приложении: они только записывают переход во временную
//! память egui (`request_link`), а `McrateApp::sync_row_state` забирает его (`take_link`) в начале следующего кадра.

use std::sync::Arc;

use egui::{Color32, Context, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2};
use mcrate_core::{AlbumKind, AlbumRef, ArtistRef, Track};

use super::elided;

/// Куда просит перейти подпись трека.
#[derive(Clone, Debug)]
pub(crate) enum LinkRequest {
    Artist(ArtistRef),
    Album(AlbumRef),
}

/// Где во временной памяти egui лежит запрос перехода, пока приложение его не заберёт.
fn link_request_id() -> Id {
    Id::unique("track_link_request")
}

/// Подпись просит открыть экран автора или альбома. Кадр просим заранее: следующий кадр заберёт запрос.
pub(crate) fn request_link(ctx: &Context, link: LinkRequest) {
    ctx.data_mut(|d| d.insert_temp(link_request_id(), link));
    ctx.request_repaint();
}

/// Забирает запрошенный переход (и очищает его), если он есть.
pub(crate) fn take_link(ctx: &Context) -> Option<LinkRequest> {
    ctx.data_mut(|d| {
        let link = d.get_temp::<LinkRequest>(link_request_id());
        d.remove::<LinkRequest>(link_request_id());
        link
    })
}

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

/// Находит ссылку конкретного автора в треке, которым он представлен на полке главной.
pub(crate) fn artist_ref_for_name(track: &Track, name: &str) -> Option<ArtistRef> {
    let index = track.artists.iter().position(|candidate| candidate == name)?;
    artist_ref_at(track, index)
}

/// Куда ведёт название трека. Если сервис или тег не назвали альбом, у трека всё равно есть «релиз»: сам трек как сингл
/// (название трека, без id; настоящий экран альбома найдёт его по названию, как автора без id). Так название
/// кликабельно у любого трека, а не только у тех, у кого заполнен альбом (у большинства треков SoundCloud он пуст).
pub(crate) fn album_or_single(track: &Track) -> AlbumRef {
    track.album.clone().unwrap_or_else(|| AlbumRef {
        provider: track.provider,
        id: String::new(),
        title: track.title.clone(),
        kind: AlbumKind::Album,
    })
}

/// Область под курсор для одной подписи: рука, подчёркивание при наведении. Возвращает `true` при щелчке.
fn link_hit(ui: &Ui, painter: &Painter, id: Id, rect: Rect, color: Color32) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    if resp.hovered() {
        let y = rect.bottom() - 1.0;
        painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, color));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Где и как показать название трека.
pub(crate) struct TitleLink {
    pub id: Id,
    /// Левый верхний угол раскладки.
    pub pos: Pos2,
    pub color: Color32,
    /// Куда обрезать текст и область нажатия (в строке списка: до длительности).
    pub clip: Rect,
}

/// Рисует название (`galley`) и, если `linked`, делает его ссылкой на альбом. Возвращает `true` при щелчке.
pub(crate) fn title_link(ui: &Ui, spec: TitleLink, galley: Arc<Galley>, linked: bool) -> bool {
    let painter = ui.painter().with_clip_rect(spec.clip.intersect(ui.clip_rect()));
    let rect = Rect::from_min_size(spec.pos, galley.size()).intersect(spec.clip);
    painter.galley(spec.pos, galley, spec.color);
    linked && rect.is_positive() && link_hit(ui, &painter, spec.id, rect, spec.color)
}

/// Рисует имена через запятую; возвращает автора, по которому щёлкнули в этом кадре.
pub(crate) fn artist_links(ui: &Ui, spec: ArtistLinks, track: &Track) -> Option<ArtistRef> {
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
        painter.galley(rect.min, galley, color);
        if link_hit(ui, &painter, id.with(i), rect, color) {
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
    fn title_without_album_falls_back_to_the_track_itself() {
        let mut t = track(&["А"], vec![]);
        t.title = "Песня".into();
        let single = album_or_single(&t);
        assert_eq!((single.title.as_str(), single.id.as_str()), ("Песня", ""));
        t.album = Some(AlbumRef { provider: t.provider, id: "7".into(), title: "Альбом".into(), kind: AlbumKind::Album });
        assert_eq!(album_or_single(&t).id, "7", "известный альбом важнее");
    }


    #[test]
    fn name_lookup_preserves_the_matching_service_artist_reference() {
        let refs = vec![
            ArtistRef::new("А", ProviderKind::SoundCloud, Some("1".into())),
            ArtistRef::new("Б", ProviderKind::SoundCloud, Some("2".into())),
        ];
        let track = track(&["А", "Б"], refs);
        assert_eq!(artist_ref_for_name(&track, "Б").unwrap().id.as_deref(), Some("2"));
        assert!(artist_ref_for_name(&track, "В").is_none());
    }

    #[test]
    fn index_out_of_range_gives_none() {
        assert!(artist_ref_at(&track(&["А"], vec![]), 3).is_none());
    }
}
