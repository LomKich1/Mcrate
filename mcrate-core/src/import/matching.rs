//! Подбор трека сервиса под запись из файла (T-32, движок, без сети): сравнение названий, авторов и длительности.
//!
//! Названия сравниваются «по сути»: без регистра, знаков препинания, «ё», служебных пометок в скобках («Official Video»,
//! «Remastered», «feat. ...»). Версии трека (`Live`, `Remix`) пометками не считаются: это другой трек.
//!
//! Оценка от 0 до 1 складывается из названия (вес 0,6), автора (0,3) и длительности (бонус или штраф до 0,1 и 0,2).
//! Автор считается совпавшим и тогда, когда его имя есть в названии трека: на SoundCloud часто «Автор - Название»,
//! а загрузил трек кто-то другой. Если файл не называет автора, это нейтрально (половина веса), а не промах.

use crate::Track;

/// Минимальная оценка, с которой трек принимается. Выбрана так, чтобы название без совпавшего автора не проходило,
/// даже если длительность совпала (0,6 + 0,1 меньше порога).
pub const MATCH_MIN_SCORE: f32 = 0.72;
/// С такой оценкой дальше можно не искать (название и автор совпали точно).
pub const CONFIDENT_SCORE: f32 = 0.89;

/// Вес названия в оценке.
const TITLE_WEIGHT: f32 = 0.6;
/// Вес автора в оценке.
const ARTIST_WEIGHT: f32 = 0.3;
/// Оценка автора, когда судить не по чему (файл не называет автора или у трека его нет).
const ARTIST_NEUTRAL: f32 = 0.5;
/// Длительности отличаются не больше чем на столько секунд: считаем, что это тот же трек.
const DURATION_CLOSE_SECS: u32 = 5;
/// Бонус за близкую длительность.
const DURATION_BONUS: f32 = 0.1;
/// Штраф за сильно отличающуюся длительность (другая версия).
const DURATION_PENALTY: f32 = 0.2;
/// Длительности отличаются сильнее, чем на столько секунд и столько же долей, считаются разными.
const DURATION_FAR_SECS: u32 = 30;
/// Доля длительности, начиная с которой различие считается сильным.
const DURATION_FAR_RATIO: f32 = 0.25;
/// Самое короткое название (в символах), которое засчитывается «вхождением» в другое: «а» входит во всё подряд.
const MIN_CONTAINED_CHARS: usize = 4;

/// Слова, из-за которых скобочная пометка считается служебной и отбрасывается.
const NOISE_WORDS: [&str; 18] = [
    "official", "video", "audio", "lyric", "lyrics", "remaster", "remastered", "hd", "hq", "4k", "explicit", "clean", "visualizer",
    "клип", "премьера", "feat", "ft", "prod",
];
/// Слова, которые отбрасываются, если стоят в конце названия («Song - Official Video»).
const TRAILING_NOISE: [&str; 10] = ["official", "video", "audio", "lyrics", "lyric", "hd", "hq", "4k", "visualizer", "клип"];
/// Слова, с которых начинается перечень гостей: всё после них не часть названия.
const FEATURING: [&str; 3] = ["feat", "ft", "featuring"];

/// Пробелы по краям убраны, подряд идущие схлопнуты в один.
pub(super) fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Слова текста: в нижнем регистре, «ё» как «е», всё кроме букв и цифр это разделитель.
fn words(text: &str) -> Vec<String> {
    let lowered: String = text
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ё' { 'е' } else if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    lowered.split_whitespace().map(str::to_owned).collect()
}

/// Скобки (круглые, квадратные, фигурные) со служебной пометкой внутри заменяются пробелом, остальные остаются.
fn strip_noise_brackets(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let close = match chars[i] {
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            _ => None,
        };
        let length = close.and_then(|c| chars[i + 1..].iter().position(|x| *x == c));
        match length {
            Some(len) if words(&chars[i + 1..i + 1 + len].iter().collect::<String>()).iter().any(|w| NOISE_WORDS.contains(&w.as_str())) => {
                out.push(' ');
                i += len + 2;
            }
            _ => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

/// Название «по сути»: слова через пробел, без служебных пометок и без гостей.
pub fn title_core(title: &str) -> String {
    let mut tokens = words(&strip_noise_brackets(title));
    if let Some(at) = tokens.iter().position(|t| FEATURING.contains(&t.as_str())).filter(|at| *at > 0) {
        tokens.truncate(at);
    }
    while tokens.len() > 1 && tokens.last().is_some_and(|t| TRAILING_NOISE.contains(&t.as_str())) {
        tokens.pop();
    }
    tokens.join(" ")
}

/// Имена авторов из строки «А, Б; В & Г feat. Д» (слова каждого имени через пробел, без регистра).
pub fn artist_names(raw: &str) -> Vec<String> {
    let spaced = raw.replace([',', ';', '&', '/', '+'], "\n");
    let mut names = Vec::new();
    for part in spaced.lines() {
        // «А feat. Б» и «А x Б»: гости тоже авторы.
        let mut current: Vec<String> = Vec::new();
        for word in words(part) {
            // Слово-связка разделяет имена, только если перед ним уже есть имя: автор «X» остаётся автором.
            let joiner = FEATURING.contains(&word.as_str()) || word == "x" || word == "и" || word == "and";
            if joiner && !current.is_empty() {
                names.push(std::mem::take(&mut current).join(" "));
            } else {
                current.push(word);
            }
        }
        names.push(current.join(" "));
    }
    names.retain(|n| !n.is_empty());
    names.dedup();
    names
}

/// Входит ли `needle` в `haystack` как последовательность целых слов (и достаточно ли она длинная).
fn contains_words(haystack: &str, needle: &str) -> bool {
    let long_enough = needle.chars().count() >= MIN_CONTAINED_CHARS || needle.contains(' ');
    long_enough && format!(" {haystack} ").contains(&format!(" {needle} "))
}

/// Насколько название трека похоже на искомое, от 0 до 1: точное совпадение 1, вхождение 0,75, иначе доля общих слов.
fn title_similarity(wanted: &str, candidate: &str) -> f32 {
    if wanted.is_empty() || candidate.is_empty() {
        return 0.0;
    }
    if wanted == candidate {
        return 1.0;
    }
    if contains_words(candidate, wanted) || contains_words(wanted, candidate) {
        return 0.75;
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (wanted.split(' ').collect(), candidate.split(' ').collect());
    let common = a.iter().filter(|w| b.contains(w)).count() as f32;
    let jaccard = common / ((a.len() + b.len()) as f32 - common); // доля общих слов среди всех слов обоих названий
    if jaccard >= 0.6 { jaccard.min(1.0) * 0.7 } else { 0.0 }
}

/// Названия трека, с которыми сравниваем: целиком и часть после «Автор - » (на SoundCloud автор часто в названии).
fn candidate_titles(track: &Track) -> Vec<String> {
    let mut titles = vec![title_core(&track.title)];
    for dash in [" - ", " – ", " — "] {
        if let Some((_, rest)) = track.title.split_once(dash) {
            titles.push(title_core(rest));
            break;
        }
    }
    titles
}

/// Совпал ли автор: имя одного из искомых совпало с именем автора трека (точно или как вхождение слов) или есть в названии трека.
fn artist_matches(wanted: &[String], track: &Track) -> bool {
    let mut have: Vec<String> = track.artists.iter().flat_map(|a| artist_names(a)).collect();
    have.extend(track.artist_refs.iter().flat_map(|a| artist_names(&a.name)));
    let full_title = words(&track.title).join(" ");
    wanted.iter().any(|w| {
        have.iter().any(|h| h == w || contains_words(h, w) || contains_words(w, h)) || contains_words(&full_title, w)
    })
}

/// Вклад длительности: бонус, если близка, штраф, если сильно отличается, иначе ноль (или неизвестна у одной из сторон).
fn duration_adjustment(wanted: Option<u32>, track: &Track) -> f32 {
    let (Some(wanted), have) = (wanted, track.duration_secs) else { return 0.0 };
    if have == 0 {
        return 0.0;
    }
    let diff = wanted.abs_diff(have);
    if diff <= DURATION_CLOSE_SECS {
        DURATION_BONUS
    } else if diff > DURATION_FAR_SECS && diff as f32 > wanted as f32 * DURATION_FAR_RATIO {
        -DURATION_PENALTY
    } else {
        0.0
    }
}

/// Оценка соответствия трека записи, от 0 до 1.
pub fn score(entry: &super::ImportEntry, track: &Track) -> f32 {
    let wanted_title = title_core(&entry.title);
    let title = candidate_titles(track).iter().map(|c| title_similarity(&wanted_title, c)).fold(0.0, f32::max);
    let wanted_artists = entry.artist.as_deref().map(artist_names).unwrap_or_default();
    let has_artist_info = !track.artists.is_empty() || !track.artist_refs.is_empty() || track.title.contains(" - ");
    let artist = match (wanted_artists.is_empty(), has_artist_info) {
        (true, _) | (_, false) => ARTIST_NEUTRAL,
        (false, true) => f32::from(u8::from(artist_matches(&wanted_artists, track))),
    };
    (TITLE_WEIGHT * title + ARTIST_WEIGHT * artist + duration_adjustment(entry.duration_secs, track)).clamp(0.0, 1.0)
}

/// Лучший из кандидатов с оценкой не ниже `MATCH_MIN_SCORE`: его номер и оценка. При равенстве первый (выше в выдаче сервиса).
pub fn best_match(entry: &super::ImportEntry, candidates: &[Track]) -> Option<(usize, f32)> {
    let mut best: Option<(usize, f32)> = None;
    for (i, track) in candidates.iter().enumerate() {
        let s = score(entry, track);
        if s >= MATCH_MIN_SCORE && best.is_none_or(|(_, b)| s > b) {
            best = Some((i, s));
        }
    }
    best
}

/// Поисковые запросы для записи, от точного к общему: «автор название», затем просто «название».
/// Второй нужен сервисам, которые ищут только по полю (свои файлы), и когда автор в файле записан иначе.
pub fn search_queries(entry: &super::ImportEntry) -> Vec<String> {
    let title = collapse_spaces(&entry.title);
    let mut queries = Vec::new();
    if let Some(artist) = entry.artist.as_deref() {
        let first = artist.split([',', ';', '&']).next().map(collapse_spaces).unwrap_or_default();
        if !first.is_empty() {
            queries.push(format!("{first} {title}"));
        }
    }
    queries.push(title);
    queries
}

#[cfg(test)]
mod tests {
    use super::super::ImportEntry;
    use super::*;
    use crate::ProviderKind;

    fn wanted(title: &str, artist: Option<&str>, duration: Option<u32>) -> ImportEntry {
        ImportEntry { title: title.into(), artist: artist.map(Into::into), duration_secs: duration }
    }

    fn track(title: &str, artists: &[&str], duration: u32) -> Track {
        Track {
            id: title.into(),
            provider: ProviderKind::SoundCloud,
            title: title.into(),
            artists: artists.iter().map(|a| a.to_string()).collect(),
            duration_secs: duration,
            ..Track::default()
        }
    }

    #[test]
    fn title_core_drops_noise_but_keeps_versions() {
        assert_eq!(title_core("Звезда (Official Video) [HD]"), "звезда");
        assert_eq!(title_core("Song feat. Someone"), "song");
        assert_eq!(title_core("Song (feat. Someone)"), "song");
        assert_eq!(title_core("Song - Official Audio"), "song");
        assert_eq!(title_core("Ёлка, Ёлка!"), "елка елка");
        assert_eq!(title_core("Song (Live at Wembley)"), "song live at wembley");
        assert_eq!(title_core("Song (Remix)"), "song remix");
        assert_eq!(title_core("Video"), "video", "название из одного служебного слова не стирается");
    }

    #[test]
    fn artist_names_split_on_separators_and_featuring() {
        assert_eq!(artist_names("A, B; C & D"), ["a", "b", "c", "d"]);
        assert_eq!(artist_names("A feat. B"), ["a", "b"]);
        assert_eq!(artist_names("Земфира"), ["земфира"]);
        assert_eq!(artist_names("X"), ["x"], "автор по имени «X» не пропадает");
        assert_eq!(artist_names("A x B"), ["a", "b"]);
        assert!(artist_names("  ").is_empty());
    }

    #[test]
    fn exact_title_and_artist_is_confident() {
        let s = score(&wanted("Группа крови", Some("Кино"), Some(285)), &track("Группа крови", &["Кино"], 284));
        assert!(s >= CONFIDENT_SCORE, "{s}");
    }

    #[test]
    fn same_title_by_another_artist_is_rejected_even_with_close_duration() {
        let s = score(&wanted("Hello", Some("Adele"), Some(295)), &track("Hello", &["Lionel Richie"], 295));
        assert!(s < MATCH_MIN_SCORE, "{s}");
    }

    #[test]
    fn artist_in_the_track_title_counts_for_uploads_by_third_parties() {
        let t = track("Кино - Группа крови (official)", &["Some Uploader"], 0);
        let s = score(&wanted("Группа крови", Some("Кино"), None), &t);
        assert!(s >= MATCH_MIN_SCORE, "{s}");
    }

    #[test]
    fn missing_artist_in_the_file_is_neutral_not_a_miss() {
        assert!(score(&wanted("Группа крови", None, None), &track("Группа крови", &["Кино"], 285)) >= MATCH_MIN_SCORE);
        // Но неполное совпадение названия без автора уже не проходит.
        assert!(score(&wanted("Группа", None, None), &track("Группа крови", &["Кино"], 285)) < MATCH_MIN_SCORE);
    }

    #[test]
    fn very_different_duration_means_another_version() {
        let live = track("Song (Live)", &["Band"], 600);
        let studio = track("Song", &["Band"], 200);
        let entry = wanted("Song", Some("Band"), Some(200));
        assert!(score(&entry, &studio) > score(&entry, &live));
        let (index, _) = best_match(&entry, &[live, studio]).unwrap();
        assert_eq!(index, 1);
    }

    #[test]
    fn short_titles_are_not_matched_by_containment() {
        // «A» входит в «A Day In The Life» как слово, но слишком короткое, чтобы это считалось совпадением.
        assert!(score(&wanted("A", Some("Beatles"), None), &track("A Day In The Life", &["Beatles"], 0)) < MATCH_MIN_SCORE);
    }

    #[test]
    fn best_match_prefers_the_higher_score_and_the_first_on_ties() {
        let entry = wanted("Song", Some("Band"), None);
        let list = [track("Other", &["Band"], 0), track("Song", &["Band"], 0), track("Song", &["Band"], 0)];
        assert_eq!(best_match(&entry, &list).map(|(i, _)| i), Some(1));
        assert_eq!(best_match(&entry, &list[..1]), None);
        assert_eq!(best_match(&entry, &[]), None);
    }

    #[test]
    fn queries_go_from_specific_to_general() {
        assert_eq!(search_queries(&wanted("Song", Some("A, B"), None)), ["A Song", "Song"]);
        assert_eq!(search_queries(&wanted("Song", None, None)), ["Song"]);
    }
}
