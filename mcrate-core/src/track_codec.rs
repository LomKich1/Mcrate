//! Запись трека одной строкой текста и атомарная запись файла. Общее для `history.txt`, `likes.txt`
//! и `playlists.txt`, чтобы формат трека жил в одном месте.
//!
//! Строка трека: поля через табуляцию: `сервис`, `длительность в секундах`, `id`, `название`,
//! `исполнители` (через символ 0x1F) и необязательное `адрес обложки`. Шестое поле пишется, только если
//! обложка есть: строки без неё остались такими же, как до появления обложек, и старые файлы читаются как есть.
//!
//! Седьмое поле, `сведения`, пишется, если у трека есть авторы со ссылками, альбом, жанры или отметка об источнике
//! имени артиста (тогда шестое поле пишется всегда, пусть и пустое). Без сведений строка выглядит как раньше.
//! В поле записи через 0x1F, а части записи через 0x1E: `a` (сервис, id автора или пусто, имя), `b` (сервис, id,
//! название, `album`|`playlist`), `g` (жанр), `u` (артист взят из имени загрузившего), `v` (артист взят из метаданных сервиса).
//! Запись неизвестного вида или повреждённая пропускается, остальные читаются: так в формат можно добавлять виды записей,
//! не ломая чтение. Сборка, которая о седьмом поле не знает, такую строку не прочтёт (пропустит как повреждённую).
//! Табуляция, перевод строки, обратная косая, 0x1F и 0x1E внутри текста экранируются (`\t`, `\n`, `\r`, `\\`, `\u`, `\s`). Нечитаемая строка даёт `None`: вызывающий её пропускает,
//! потому что порча одной записи не должна стирать весь файл.

use std::path::{Path, PathBuf};

use crate::{AlbumKind, AlbumRef, ArtistRef, ProviderKind, Track};

/// Разделитель исполнителей внутри одного поля строки (и записей внутри поля сведений).
const ARTIST_SEP: char = '\u{1f}';
/// Разделитель частей одной записи внутри поля сведений.
const PART_SEP: char = '\u{1e}';

/// Трек одной строкой (без перевода строки в конце).
pub(crate) fn encode_track(t: &Track) -> String {
    let artists = t.artists.iter().map(|a| escape(a)).collect::<Vec<_>>().join(&ARTIST_SEP.to_string());
    let line = format!("{}\t{}\t{}\t{}\t{artists}", t.provider.key(), t.duration_secs, escape(&t.id), escape(&t.title));
    let cover = t.cover_url.as_deref().filter(|url| !url.is_empty());
    let meta = encode_meta(t);
    match (cover, meta.is_empty()) {
        (None, true) => line,
        (Some(url), true) => format!("{line}\t{}", escape(url)),
        (cover, false) => format!("{line}\t{}\t{meta}", cover.map(escape).unwrap_or_default()),
    }
}

/// Поле сведений: авторы со ссылками, альбом, жанры и надёжность имени исполнителя.
fn encode_meta(t: &Track) -> String {
    let join = |parts: &[&str]| parts.iter().map(|p| escape(p)).collect::<Vec<_>>().join(&PART_SEP.to_string());
    let mut records: Vec<String> = Vec::new();
    if t.provider == ProviderKind::SoundCloud {
        records.push(join(&[if t.artist_is_uploader { "u" } else { "v" }]));
    }
    for a in t.artist_refs.iter().filter(|a| !a.name.is_empty()) {
        records.push(join(&["a", a.provider.key(), a.id.as_deref().unwrap_or(""), &a.name]));
    }
    if let Some(al) = t.album.as_ref().filter(|al| !al.title.is_empty() || !al.id.is_empty()) {
        records.push(join(&["b", al.provider.key(), &al.id, &al.title, al.kind.key()]));
    }
    for g in t.genres.iter().filter(|g| !g.is_empty()) {
        records.push(join(&["g", g]));
    }
    records.join(&ARTIST_SEP.to_string())
}

/// Разбор поля сведений в трек. Нечитаемые записи пропускаются.
fn decode_meta(field: &str, track: &mut Track) {
    for record in field.split(ARTIST_SEP).filter(|r| !r.is_empty()) {
        let parts: Vec<String> = record.split(PART_SEP).map(unescape).collect();
        let part = |i: usize| parts.get(i).map(String::as_str);
        match part(0) {
            Some("a") => {
                if let (Some(provider), Some(id), Some(name)) = (part(1).and_then(ProviderKind::from_key), part(2), part(3))
                    && !name.is_empty()
                {
                    track.artist_refs.push(ArtistRef::new(name, provider, Some(id.to_owned()).filter(|id| !id.is_empty())));
                }
            }
            Some("b") => {
                if let (Some(provider), Some(id), Some(title), Some(kind)) =
                    (part(1).and_then(ProviderKind::from_key), part(2), part(3), part(4).and_then(AlbumKind::from_key))
                {
                    track.album = Some(AlbumRef { provider, id: id.to_owned(), title: title.to_owned(), kind });
                }
            }
            Some("g") => {
                if let Some(genre) = part(1).filter(|g| !g.is_empty()) {
                    track.genres.push(genre.to_owned());
                }
            }
            Some("u") => track.artist_is_uploader = true,
            Some("v") => track.artist_is_uploader = false,
            _ => {} // запись вида, которого эта сборка не знает
        }
    }
}

/// Трек из строки; `None`, если строка битая (неизвестный сервис, не число, пустой id, больше семи полей).
pub(crate) fn decode_track(line: &str) -> Option<Track> {
    let mut f = line.split('\t');
    let provider = ProviderKind::from_key(f.next()?)?;
    let duration_secs = f.next()?.parse().ok()?;
    let id = unescape(f.next()?);
    let title = unescape(f.next()?);
    let artists_field = f.next()?;
    let cover_url = f.next().map(unescape).filter(|url| !url.is_empty()); // шестого поля у старых строк нет
    let meta_field = f.next(); // седьмого тоже
    if f.next().is_some() || id.is_empty() {
        return None;
    }
    let artists = if artists_field.is_empty() { Vec::new() } else { artists_field.split(ARTIST_SEP).map(unescape).collect() };
    let mut track = Track {
        id,
        provider,
        title,
        artists,
        duration_secs,
        cover_url,
        // Old SoundCloud history rows did not record whether this name came from the uploader.
        artist_is_uploader: provider == ProviderKind::SoundCloud,
        ..Default::default()
    };
    if let Some(field) = meta_field {
        decode_meta(field, &mut track);
    }
    Some(track)
}

/// Экранирует текст поля: см. описание формата в начале файла.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            ARTIST_SEP => out.push_str("\\u"),
            PART_SEP => out.push_str("\\s"),
            c => out.push(c),
        }
    }
    out
}

/// Обратно к `escape`.
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('u') => out.push(ARTIST_SEP),
            Some('s') => out.push(PART_SEP),
            Some(other) => out.push(other), // `\\` и неизвестное: берём символ как есть
            None => out.push('\\'),
        }
    }
    out
}

/// Запись во временный файл и переименование: сбой посреди записи оставляет старый файл целым.
/// Нужной папки может не быть: создаём.
pub(crate) fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Сохраняет, если путь задан (`None` = только память). Ошибку только печатает: данные в памяти
/// из-за неудачной записи не теряем. `what` это название для сообщения («историю»).
pub(crate) fn save_or_log(path: &Option<PathBuf>, what: &str, text: &str) {
    let Some(path) = path else { return };
    if let Err(e) = write_atomic(path, text) {
        eprintln!("не удалось сохранить {what}: {e}");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn track(id: &str, provider: ProviderKind) -> Track {
        Track {
            id: id.to_string(),
            provider,
            title: format!("Трек {id}"),
            artists: vec!["А".into(), "Б".into()],
            duration_secs: 200,
            cover_url: None,
            ..Default::default()
        }
    }

    /// Путь к файлу в свежей временной папке (самой папки ещё нет: запись должна её создать).
    pub(crate) fn temp_file(prefix: &str, name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mcrate-{prefix}-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("sub").join(format!("{prefix}.txt"))
    }

    pub(crate) fn cleanup(path: &Path) {
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn catalog_provider_keys_roundtrip() {
        for (kind, key) in [(ProviderKind::Deezer, "deezer"), (ProviderKind::Yandex, "yandex"), (ProviderKind::Vk, "vk")] {
            let saved = encode_track(&track("42", kind));
            assert_eq!(saved.split('\t').next(), Some(key));
            assert_eq!(decode_track(&saved).unwrap().provider, kind);
        }
    }

    #[test]
    fn special_characters_roundtrip() {
        let t = Track {
            id: "C:\\музыка\\a\tb.mp3".into(),
            provider: ProviderKind::Local,
            title: "Строка\nс переводом\\и\tтабом".into(),
            artists: vec!["Б\u{1f}В".into(), "Г".into()],
            duration_secs: 7,
            cover_url: None,
            ..Default::default()
        };
        let line = encode_track(&t);
        assert!(!line.contains('\n'), "строка трека не должна содержать перевод строки");
        let back = decode_track(&line).unwrap();
        assert_eq!((back.id.as_str(), back.title.as_str()), (t.id.as_str(), t.title.as_str()));
        assert_eq!(back.artists, t.artists);
    }

    #[test]
    fn broken_lines_give_none() {
        let good = encode_track(&track("ok", ProviderKind::Local));
        assert!(decode_track(&good).is_some());
        assert!(decode_track("мусор").is_none());
        assert!(decode_track("local\tне число\tx\ty\t").is_none());
        assert!(decode_track("vk\t1\t\tпустой id\t").is_none());
        assert!(decode_track(&format!("{good}\tобложка\t\tлишнее поле")).is_none(), "после сведений полей быть не должно");
    }

    #[test]
    fn cover_url_roundtrips_and_is_written_only_when_present() {
        // У SoundCloud седьмое поле обязательно: там хранится происхождение имени исполнителя.
        for kind in [ProviderKind::Deezer, ProviderKind::Yandex, ProviderKind::Vk, ProviderKind::SoundCloud] {
            let mut t = track("1", kind);
            let plain = encode_track(&t);
            let has_meta = kind == ProviderKind::SoundCloud;
            assert_eq!(plain.split('\t').count(), if has_meta { 7 } else { 5 });
            assert_eq!(decode_track(&plain).unwrap().cover_url, None);
            t.cover_url = Some("https://example.test/cover.jpg?a=1\tb".into());
            let line = encode_track(&t);
            assert_eq!(line.split('\t').count(), if has_meta { 7 } else { 6 });
            assert_eq!(decode_track(&line).unwrap().cover_url, t.cover_url, "адрес с табуляцией должен пережить запись");
        }
    }

    #[test]
    fn line_from_before_covers_still_reads() {
        let old = "soundcloud\t247\t123456\tГруппа крови\tКино";
        let t = decode_track(old).unwrap();
        assert_eq!((t.title.as_str(), t.cover_url), ("Группа крови", None));
        assert_eq!(decode_track(&format!("{old}\t")).unwrap().cover_url, None, "пустое шестое поле это отсутствие обложки");
    }

    fn rich(id: &str) -> Track {
        Track {
            artist_refs: vec![
                ArtistRef::new("Кино", ProviderKind::SoundCloud, Some("42".into())),
                ArtistRef::new("Без id", ProviderKind::Local, None),
            ],
            album: Some(AlbumRef {
                provider: ProviderKind::SoundCloud,
                id: "7".into(),
                title: "Группа крови".into(),
                kind: AlbumKind::Album,
            }),
            genres: vec!["Rock".into(), "Post-punk".into()],
            ..track(id, ProviderKind::SoundCloud)
        }
    }

    #[test]
    fn meta_roundtrips() {
        let t = rich("m1");
        let back = decode_track(&encode_track(&t)).unwrap();
        assert_eq!((back.artist_refs, back.album, back.genres), (t.artist_refs, t.album, t.genres));
        assert!(!back.artist_is_uploader, "пометка verified должна пережить запись");
        assert_eq!(back.cover_url, None, "пустое шестое поле остаётся «без обложки»");
    }

    #[test]
    fn uploader_artist_flag_roundtrips() {
        let mut t = track("uploader", ProviderKind::SoundCloud);
        t.artist_is_uploader = true;
        let back = decode_track(&encode_track(&t)).unwrap();
        assert!(back.artist_is_uploader);
    }

    #[test]
    fn meta_with_cover_and_special_characters_roundtrips() {
        let mut t = rich("m2");
        t.cover_url = Some("https://x/y.jpg".into());
        t.artist_refs[0].name = "Имя\twith\u{1f}sep\u{1e}и\\косая\nстрока".into();
        t.genres = vec!["Drum\u{1e}n\u{1f}Bass".into()];
        t.album.as_mut().unwrap().title = "A\tB".into();
        let line = encode_track(&t);
        assert!(!line.contains('\n'));
        assert_eq!(line.split('\t').count(), 7);
        let back = decode_track(&line).unwrap();
        assert_eq!(back.cover_url, t.cover_url);
        assert_eq!(back.artist_refs, t.artist_refs);
        assert_eq!(back.genres, t.genres);
        assert_eq!(back.album, t.album);
    }

    #[test]
    fn track_without_meta_is_written_exactly_as_before() {
        // Строки без сведений не меняются: старые сборки читают их так же, как раньше.
        let plain = track("p", ProviderKind::Local);
        assert_eq!(encode_track(&plain).split('\t').count(), 5);
        let mut with_cover = plain;
        with_cover.cover_url = Some("https://x".into());
        assert_eq!(encode_track(&with_cover).split('\t').count(), 6);
    }

    #[test]
    fn old_lines_read_with_empty_meta() {
        for old in ["soundcloud\t247\t123456\tГруппа крови\tКино", "soundcloud\t247\t123456\tГруппа крови\tКино\thttps://x/a.jpg"]
        {
            let t = decode_track(old).unwrap();
            assert!(t.artist_refs.is_empty() && t.album.is_none() && t.genres.is_empty());
            assert!(t.artist_is_uploader, "старые SoundCloud-записи не содержат сведений о происхождении артиста");
        }
    }

    #[test]
    fn unknown_and_broken_meta_records_are_skipped_not_fatal() {
        let t = rich("m3");
        let line = encode_track(&t);
        let (head, meta) = line.rsplit_once('\t').unwrap();
        let sep = ARTIST_SEP;
        let broken = format!(
            "{head}\tзвёзды{sep}x\u{1e}будущее\u{1e}поле{sep}a\u{1e}нет-такого-сервиса\u{1e}1\u{1e}Имя{sep}a\u{1e}local{sep}{meta}"
        );
        // `звёзды` и `x…` неизвестного вида; «a без имени» и «a с чужим сервисом» повреждены: остаются только записи из `meta`.
        let back = decode_track(&broken).unwrap();
        assert_eq!(back.artist_refs, t.artist_refs);
        assert_eq!(back.genres, t.genres);
        assert_eq!(back.album, t.album);
    }

    #[test]
    fn empty_meta_pieces_are_not_written() {
        let mut t = track("e", ProviderKind::Local);
        t.artist_refs = vec![ArtistRef::new("", ProviderKind::Local, None)];
        t.genres = vec![String::new()];
        t.album = Some(AlbumRef { provider: ProviderKind::Local, id: String::new(), title: String::new(), kind: AlbumKind::Playlist });
        assert_eq!(encode_track(&t).split('\t').count(), 5, "пустые сведения не пишутся");
    }

    #[test]
    fn write_atomic_creates_folder_and_leaves_no_tmp() {
        let path = temp_file("codec", "atomic");
        write_atomic(&path, "первый").unwrap();
        write_atomic(&path, "второй").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "второй");
        assert!(!path.with_extension("tmp").exists());
        cleanup(&path);
    }
}
