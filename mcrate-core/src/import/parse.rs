//! Разбор списков треков из файлов: `.m3u`/`.m3u8` и `.csv` (T-32, движок, без сети).
//!
//! Из файла получаем только «что искать»: название, автора и, если указана, длительность (`ImportEntry`). Сами треки
//! находит поиск в сервисе (см. `matching` и `ImportService`).
//!
//! Поддерживаются:
//! - M3U: строки `#EXTINF:секунды,Автор - Название` и пути к файлам; если `#EXTINF` нет, название берётся из имени файла;
//! - CSV: разделитель `,`, `;` или табуляция определяется сам, кавычки и переводы строк внутри кавычек понимаются.
//!   Столбцы находятся по заголовку (английскому или русскому, как в выгрузках Spotify и TuneMyMusic). Без заголовка
//!   один столбец это название, а при двух и более первый это автор, второй название.
//!
//! Кодировка: UTF-8 (с BOM или без), UTF-16 с BOM или Windows-1251 (старые плееры и русская Excel).

use super::matching::collapse_spaces;

/// Сколько записей берём из одного файла. Больше смысла нет: поиск по одному треку идёт по сети.
pub const IMPORT_MAX_ENTRIES: usize = 5_000;

/// Один трек, который нужно найти.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportEntry {
    pub title: String,
    /// Автор (или несколько через `,`/`;`, как записано в файле). `None`, если файл его не даёт.
    pub artist: Option<String>,
    /// Длительность в секундах, если файл её даёт. Помогает отличить версию трека от другой.
    pub duration_secs: Option<u32>,
}

impl ImportEntry {
    /// Запись из сырых строк: пробелы схлопываются, пустое название значит «записи нет».
    fn clean(title: &str, artist: Option<&str>, duration_secs: Option<u32>) -> Option<Self> {
        let title = collapse_spaces(title);
        if title.is_empty() {
            return None;
        }
        let artist = artist.map(collapse_spaces).filter(|a| !a.is_empty());
        Some(Self { title, artist, duration_secs: duration_secs.filter(|d| *d > 0) })
    }
}

/// Разобранный файл.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedList {
    pub entries: Vec<ImportEntry>,
    /// Сколько строк файла пропущено (пустое название и тому подобное).
    pub skipped: usize,
    /// В файле было больше `IMPORT_MAX_ENTRIES` записей, лишние отброшены.
    pub truncated: bool,
}

impl ParsedList {
    fn push(&mut self, entry: Option<ImportEntry>) {
        match entry {
            Some(_) if self.entries.len() >= IMPORT_MAX_ENTRIES => self.truncated = true,
            Some(entry) => self.entries.push(entry),
            None => self.skipped += 1,
        }
    }
}

/// Формат файла со списком.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFormat {
    M3u,
    Csv,
}

impl ListFormat {
    /// Определяет формат по имени файла, а если расширение незнакомое, по началу текста (`#EXTM3U`). `None` = не список.
    pub fn detect(file_name: &str, text: &str) -> Option<Self> {
        let ext = file_name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "m3u" | "m3u8" => Some(Self::M3u),
            "csv" | "tsv" | "txt" => Some(if text.trim_start().starts_with("#EXTM3U") { Self::M3u } else { Self::Csv }),
            _ => text.trim_start().starts_with("#EXTM3U").then_some(Self::M3u),
        }
    }
}

/// Разбирает текст в заданном формате.
pub fn parse_list(format: ListFormat, text: &str) -> ParsedList {
    match format {
        ListFormat::M3u => parse_m3u(text),
        ListFormat::Csv => parse_csv(text),
    }
}

/// Читает байты файла как текст: UTF-8, UTF-16 (по BOM), иначе Windows-1251. BOM отбрасывается.
pub fn decode_text(bytes: &[u8]) -> String {
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => bytes.iter().map(|b| cp1251(*b)).collect(),
        },
    }
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair)).collect();
    String::from_utf16_lossy(&units)
}

/// Символ Windows-1251 по байту. ASCII как есть, 0xC0..=0xFF это «А..я», середину задаёт таблица.
fn cp1251(byte: u8) -> char {
    /// Байты 0x80..=0xBF Windows-1251 (0x98 не определён, на его месте U+FFFD).
    const UPPER_HALF: [char; 64] = [
        'Ђ', 'Ѓ', '‚', 'ѓ', '„', '…', '†', '‡', '€', '‰', 'Љ', '‹', 'Њ', 'Ќ', 'Ћ', 'Џ', //
        'ђ', '‘', '’', '“', '”', '•', '–', '—', '\u{fffd}', '™', 'љ', '›', 'њ', 'ќ', 'ћ', 'џ', //
        '\u{a0}', 'Ў', 'ў', 'Ј', '¤', 'Ґ', '¦', '§', 'Ё', '©', 'Є', '«', '¬', '\u{ad}', '®', 'Ї', //
        '°', '±', 'І', 'і', 'ґ', 'µ', '¶', '·', 'ё', '№', 'є', '»', 'ј', 'Ѕ', 'ѕ', 'ї',
    ];
    match byte {
        0x00..=0x7F => char::from(byte),
        0x80..=0xBF => UPPER_HALF[usize::from(byte - 0x80)],
        _ => char::from_u32(0x0410 + u32::from(byte - 0xC0)).unwrap_or('\u{fffd}'),
    }
}

// ---------------------------------------------------------------- M3U

/// Разбор M3U. `#EXTINF` относится к ближайшей следующей строке пути; прочие `#` пропускаются.
fn parse_m3u(text: &str) -> ParsedList {
    let mut list = ParsedList::default();
    let mut pending: Option<ImportEntry> = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            // Строка `#EXTINF` без пути после неё не должна пропасть: сбрасываем предыдущую, если путь так и не пришёл.
            if let Some(previous) = pending.take() {
                list.push(Some(previous));
            }
            pending = Some(parse_extinf(info)).filter(|e| !e.title.is_empty());
        } else if !line.starts_with('#') {
            let entry = pending.take().or_else(|| from_path(line));
            list.push(entry);
        }
    }
    if let Some(last) = pending {
        list.push(Some(last));
    }
    list
}

/// `секунды[ атрибуты],Автор - Название`. Пустая запись, если названия нет.
fn parse_extinf(info: &str) -> ImportEntry {
    let (head, display) = info.split_once(',').unwrap_or(("", info));
    let seconds = head.split_whitespace().next().and_then(|s| s.parse::<i64>().ok()).filter(|s| *s > 0);
    let (artist, title) = split_display(display);
    ImportEntry::clean(title, artist, seconds.and_then(|s| u32::try_from(s).ok())).unwrap_or(ImportEntry {
        title: String::new(),
        artist: None,
        duration_secs: None,
    })
}

/// Запись из пути или адреса: по имени файла без расширения и без номера трека в начале.
fn from_path(path: &str) -> Option<ImportEntry> {
    // В ссылке на файл могут быть параметры доступа: не переносим их в поисковый запрос.
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = percent_decode(name);
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) => stem,
        _ => name.as_str(),
    };
    let (artist, title) = split_display(strip_track_number(stem));
    ImportEntry::clean(title, artist, None)
}

/// `Автор - Название` по первому тире с пробелами вокруг. Без тире это одно название.
fn split_display(display: &str) -> (Option<&str>, &str) {
    for dash in [" - ", " – ", " — "] {
        if let Some((artist, title)) = display.split_once(dash) {
            return (Some(artist), title);
        }
    }
    (None, display)
}

/// Убирает номер трека в начале имени файла: «01. », «01 - », «1) ». Просто «7 Rings» не трогаем: это название.
fn strip_track_number(name: &str) -> &str {
    let rest = name.trim_start();
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > 3 {
        return name;
    }
    let after = rest[digits..].trim_start_matches(' ');
    let stripped = after.strip_prefix(['.', ')', '-', '_']).map(|s| s.trim_start_matches([' ', '-', '_']));
    match stripped {
        Some(text) if !text.is_empty() => text,
        _ => name,
    }
}

/// `%D0%90` → «А». Некорректные последовательности остаются как есть.
fn percent_decode(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| bytes.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------- CSV

/// Какие столбцы нашлись по заголовку.
#[derive(Debug, Clone, Copy)]
struct Columns {
    title: usize,
    artist: Option<usize>,
    duration: Option<usize>,
    /// Длительность в миллисекундах (так в выгрузке Spotify).
    duration_ms: bool,
}

/// Названия столбцов в порядке предпочтения: «name» последний, потому что бывает и названием плейлиста.
const TITLE_HEADERS: [&str; 11] =
    ["track name", "track title", "title", "track", "song name", "song", "название трека", "название", "трек", "песня", "name"];
const ARTIST_HEADERS: [&str; 12] = [
    "artist name(s)", "artist names", "artist name", "track artist", "track artists", "artists", "artist(s)", "artist", "performer",
    "исполнитель", "исполнители", "артист",
];
const DURATION_HEADERS: [&str; 8] =
    ["duration (ms)", "duration_ms", "duration ms", "duration", "length", "длительность", "продолжительность", "время"];

/// Разбор CSV. Первая строка это заголовок, если в ней нашёлся столбец с названием.
fn parse_csv(text: &str) -> ParsedList {
    let rows = records(text, detect_delimiter(text));
    let mut list = ParsedList::default();
    let (columns, data) = match rows.split_first() {
        Some((first, rest)) => match find_columns(first) {
            Some(columns) => (Some(columns), rest),
            None => (None, &rows[..]),
        },
        None => return list,
    };
    for row in data {
        let cell = |i: usize| row.get(i).map(String::as_str);
        let entry = match columns {
            Some(c) => {
                let duration = c.duration.and_then(cell).and_then(|d| parse_duration(d, c.duration_ms));
                cell(c.title).and_then(|title| ImportEntry::clean(title, c.artist.and_then(cell), duration))
            }
            // Без заголовка: один столбец это название; два и больше: автор, название.
            None if row.len() >= 2 => ImportEntry::clean(&row[1], Some(&row[0]), None),
            None => cell(0).and_then(|title| ImportEntry::clean(title, None, None)),
        };
        list.push(entry);
    }
    list
}

/// Находит столбцы по заголовку; `None`, если столбца с названием нет (значит, заголовка нет).
fn find_columns(header: &[String]) -> Option<Columns> {
    let names: Vec<String> = header.iter().map(|h| h.trim().trim_start_matches('\u{feff}').to_lowercase()).collect();
    let find = |wanted: &[&str]| wanted.iter().find_map(|w| names.iter().position(|n| n == w));
    let title = find(&TITLE_HEADERS)?;
    let duration = find(&DURATION_HEADERS);
    let duration_ms = duration.is_some_and(|i| names[i].contains("ms") || names[i].contains("мс"));
    Some(Columns { title, artist: find(&ARTIST_HEADERS), duration, duration_ms })
}

/// Длительность из ячейки: `3:45`, `1:02:03`, секунды или миллисекунды. Без заголовка с «ms» число больше 36000
/// (десяти часов в секундах) тоже считается миллисекундами.
fn parse_duration(cell: &str, millis: bool) -> Option<u32> {
    let cell = cell.trim();
    if cell.contains(':') {
        let parts: Option<Vec<u32>> = cell.split(':').map(|p| p.trim().parse().ok()).collect();
        return parts.filter(|p| (2..=3).contains(&p.len()))?.into_iter().try_fold(0u32, |total, part| {
            total.checked_mul(60)?.checked_add(part)
        });
    }
    let value: f64 = cell.replace(',', ".").parse().ok().filter(|v: &f64| v.is_finite() && *v > 0.0)?;
    let seconds = if millis || value > 36_000.0 { value / 1000.0 } else { value };
    (seconds < f64::from(u32::MAX)).then_some(seconds.round() as u32)
}

/// Разделитель по первой непустой строке: чаще всего встречающийся вне кавычек из `,` `;` табуляции.
fn detect_delimiter(text: &str) -> char {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut counts = [(',', 0usize), (';', 0), ('\t', 0)];
    let mut quoted = false;
    for c in first.chars() {
        match c {
            '"' => quoted = !quoted,
            _ if !quoted => counts.iter_mut().filter(|(d, _)| *d == c).for_each(|(_, n)| *n += 1),
            _ => {}
        }
    }
    // `max_by_key` при равенстве берёт последний: порядок обратный, чтобы при равенстве выигрывала запятая.
    counts.iter().rev().max_by_key(|(_, n)| *n).filter(|(_, n)| *n > 0).map_or(',', |(d, _)| *d)
}

/// Разбор CSV по правилам RFC 4180: поля в кавычках, `""` внутри кавычек это одна кавычка, перевод строки
/// внутри кавычек остаётся в поле. Полностью пустые строки пропускаются.
fn records(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let (mut row, mut field, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    let mut finish_row = |row: &mut Vec<String>, field: &mut String| {
        row.push(std::mem::take(field));
        let record = std::mem::take(row);
        if record.iter().any(|f| !f.trim().is_empty()) {
            rows.push(record);
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            _ if quoted => field.push(c),
            _ if c == delimiter => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => finish_row(&mut row, &mut field),
            _ => field.push(c),
        }
    }
    finish_row(&mut row, &mut field);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, artist: Option<&str>, duration: Option<u32>) -> ImportEntry {
        ImportEntry { title: title.into(), artist: artist.map(Into::into), duration_secs: duration }
    }

    #[test]
    fn m3u_reads_extinf_with_artist_title_and_duration() {
        let text = "#EXTM3U\n#EXTINF:215,Artist - Song\nC:\\Music\\x.mp3\n#EXTINF:-1,Только название\nhttp://e.com/s\n";
        let list = parse_m3u(text);
        assert_eq!(list.entries, [entry("Song", Some("Artist"), Some(215)), entry("Только название", None, None)]);
    }

    #[test]
    fn import_never_searches_for_url_query_and_handles_bad_duration() {
        assert_eq!(from_path("https://example.org/song.mp3?key=fake#x").unwrap().title, "song");
        assert_eq!(parse_duration("4294967295:00", false), None);
    }

    #[test]
    fn m3u_without_extinf_uses_the_file_name() {
        let text = "/home/u/Music/01. Кино - Группа крови.flac\nC:\\M\\Artist%20X - Title%20Y.mp3\n7 Rings.mp3\n";
        let list = parse_m3u(text);
        assert_eq!(
            list.entries,
            [entry("Группа крови", Some("Кино"), None), entry("Title Y", Some("Artist X"), None), entry("7 Rings", None, None)]
        );
    }

    #[test]
    fn m3u_extinf_without_a_path_is_not_lost() {
        let list = parse_m3u("#EXTM3U\n#EXTINF:100,A - B\n#EXTINF:200,C - D\n#EXTINF:300,E - F");
        let titles: Vec<_> = list.entries.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["B", "D", "F"]);
    }

    #[test]
    fn csv_spotify_export_with_quotes_and_milliseconds() {
        let text = "Track URI,Track Name,Artist Name(s),Album Name,Duration (ms)\n\
                    spotify:track:1,\"Hello, World\",\"A;B\",Alb,215000\n\
                    spotify:track:2,Plain,C,Alb,60500\n";
        let list = parse_csv(text);
        assert_eq!(list.entries, [entry("Hello, World", Some("A;B"), Some(215)), entry("Plain", Some("C"), Some(61))]);
    }

    #[test]
    fn csv_export_with_playlist_columns_uses_track_and_artist() {
        for artist in ["Artist name", "Track Artist"] {
            let text = format!("Track name,{artist},Album,Playlist name,Type,ISRC\nFirst,Example,Demo,Set,track,\n");
            assert_eq!(parse_csv(&text).entries, [entry("First", Some("Example"), None)]);
        }
    }

    #[test]
    fn csv_semicolons_and_russian_headers() {
        let text = "Исполнитель;Название;Длительность\nКино;Звезда по имени Солнце;3:45\nЗемфира;Искала;\n";
        let list = parse_csv(text);
        assert_eq!(list.entries, [entry("Звезда по имени Солнце", Some("Кино"), Some(225)), entry("Искала", Some("Земфира"), None)]);
    }

    #[test]
    fn csv_without_header_is_artist_then_title_or_just_title() {
        assert_eq!(parse_csv("Кино,Группа крови\nQueen,Bohemian Rhapsody\n").entries[1], entry("Bohemian Rhapsody", Some("Queen"), None));
        assert_eq!(parse_csv("Один\nДва\n").entries, [entry("Один", None, None), entry("Два", None, None)]);
    }

    #[test]
    fn csv_quoted_newline_and_doubled_quote_stay_in_the_field() {
        let list = parse_csv("title,artist\n\"Строка\nдве \"\"в кавычках\"\"\",A\n");
        assert_eq!(list.entries, [entry("Строка две \"в кавычках\"", Some("A"), None)]);
    }

    #[test]
    fn csv_empty_titles_are_counted_as_skipped() {
        let list = parse_csv("title,artist\n,A\nX,B\n \n");
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.skipped, 1);
    }

    #[test]
    fn the_list_is_cut_at_the_limit() {
        let text = (0..IMPORT_MAX_ENTRIES + 3).map(|i| format!("t{i}\n")).collect::<String>();
        let list = parse_csv(&text);
        assert_eq!(list.entries.len(), IMPORT_MAX_ENTRIES);
        assert!(list.truncated);
    }

    #[test]
    fn durations_in_several_notations() {
        assert_eq!(parse_duration("3:45", false), Some(225));
        assert_eq!(parse_duration("1:02:03", false), Some(3723));
        assert_eq!(parse_duration("215", false), Some(215));
        assert_eq!(parse_duration("215000", false), Some(215));
        assert_eq!(parse_duration("215,5", false), Some(216));
        assert_eq!(parse_duration("0", false), None);
        assert_eq!(parse_duration("abc", false), None);
        assert_eq!(parse_duration("1:xx", false), None);
    }

    #[test]
    fn format_is_detected_by_name_then_by_content() {
        assert_eq!(ListFormat::detect("a.M3U8", ""), Some(ListFormat::M3u));
        assert_eq!(ListFormat::detect("a.csv", "x"), Some(ListFormat::Csv));
        assert_eq!(ListFormat::detect("a.txt", "#EXTM3U\n"), Some(ListFormat::M3u));
        assert_eq!(ListFormat::detect("a.bin", "#EXTM3U"), Some(ListFormat::M3u));
        assert_eq!(ListFormat::detect("a.bin", "x"), None);
    }

    #[test]
    fn text_is_decoded_from_utf8_utf16_and_windows_1251() {
        assert_eq!(decode_text("\u{feff}Кино".as_bytes()), "Кино");
        let utf16le: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Кино".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode_text(&utf16le), "Кино");
        let utf16be: Vec<u8> = [0xFE, 0xFF].into_iter().chain("Кино".encode_utf16().flat_map(u16::to_be_bytes)).collect();
        assert_eq!(decode_text(&utf16be), "Кино");
        // «Кино ёЁ» в Windows-1251.
        assert_eq!(decode_text(&[0xCA, 0xE8, 0xED, 0xEE, 0x20, 0xB8, 0xA8]), "Кино ёЁ");
    }
}
