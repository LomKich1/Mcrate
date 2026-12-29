//! Поиск по совокупности полей, независимо от порядка слов в запросе.
use crate::Track;

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().replace('ё', "е").split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// Одно исправление, в том числе перестановка соседних букв. Короткие слова не исправляем.
fn near(a: &str, b: &str) -> bool {
    if a.len().abs_diff(b.len()) > 4 || a.len() > 128 || b.len() > 128 {
        return false;
    }
    let (a, b) = (a.chars().collect::<Vec<_>>(), b.chars().collect::<Vec<_>>());
    if a.len().min(b.len()) < 5 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let i = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if a.len() > b.len() {
        return a[i + 1..] == b[i..];
    }
    if b.len() > a.len() {
        return b[i + 1..] == a[i..];
    }
    i == a.len() || a[i + 1..] == b[i + 1..] || (i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..])
}

pub struct TrackQuery {
    pub primary: String,
    terms: Vec<String>,
    split: Option<usize>,
}

impl TrackQuery {
    pub fn new(input: &str) -> Self {
        let mut split = None;
        let mut parts = Vec::new();
        let separated = input.replace(['—', '–', '|'], " — ");
        for part in separated.split_whitespace() {
            if matches!(part, "-" | "—" | "/") && !parts.is_empty() {
                split.get_or_insert(parts.len());
                continue;
            }
            let mut word = part;
            if let Some((tag, value)) = part.split_once(':')
                && matches!(tag.to_ascii_lowercase().as_str(), "artist" | "track" | "album" | "исполнитель" | "трек")
            {
                if !parts.is_empty() {
                    split.get_or_insert(parts.len());
                }
                word = value;
            }
            let word = word.trim_matches(['«', '»', '“', '”', '"', '„']);
            if !word.is_empty() {
                parts.push(word);
            }
        }
        let primary = if parts.is_empty() { input.trim().to_owned() } else { parts.join(" ") };
        Self { terms: words(&primary), primary, split }
    }

    /// Вторая попытка нужна только при слабой выдаче. Меняем блоки местами, не переворачиваем название.
    pub fn alternatives(&self) -> Vec<String> {
        let parts: Vec<_> = self.primary.split_whitespace().collect();
        if !(2..=14).contains(&parts.len()) || self.primary.contains("://") {
            return vec![];
        }
        let n = parts.len();
        let mut out = vec![];
        if let Some(i) = parts.iter().position(|p| p.eq_ignore_ascii_case("by") || *p == "от")
            && i > 0
            && i + 1 < n
        {
            return vec![format!("{} {}", parts[i + 1..].join(" "), parts[..i].join(" "))];
        }
        for cut in [self.split.unwrap_or(n - 1), n.saturating_sub(2)] {
            if cut == 0 || cut >= n {
                continue;
            }
            let rotated = format!("{} {}", parts[cut..].join(" "), parts[..cut].join(" "));
            if rotated != self.primary && !out.contains(&rotated) {
                out.push(rotated);
            }
            if self.split.is_some() {
                break;
            }
        }
        out
    }

    pub fn matches(&self, track: &Track) -> bool {
        self.primary.is_empty() || self.score(track) > 0
    }

    /// Ноль — неполное совпадение. Онлайн такие результаты не отбрасываем: сервис мог найти трек по тексту.
    pub fn score(&self, track: &Track) -> u32 {
        if self.terms.is_empty() {
            return u32::from(track.title.contains(&self.primary) || track.artists.iter().any(|a| a.contains(&self.primary)));
        }
        let title = words(&track.title);
        let artist = words(&track.artists.join(" "));
        let album = track.album.as_ref().map(|a| words(&a.title)).unwrap_or_default();
        let mut score = 0;
        for q in &self.terms {
            let quality = |s: &String| {
                if s == q {
                    8
                } else if s.contains(q) {
                    5
                } else if near(q, s) {
                    2
                } else {
                    0
                }
            };
            let best = title.iter().chain(&artist).map(quality).max().unwrap_or(0);
            let best = best.max(album.iter().map(quality).max().unwrap_or(0) / 2);
            if best == 0 && self.terms.len() >= 3 && matches!(q.as_str(), "by" | "от" | "feat" | "ft") {
                continue;
            }
            if best == 0 {
                return 0;
            }
            score += best;
        }
        if title == self.terms {
            score += 12;
        }
        if !artist.is_empty()
            && !title.is_empty()
            && (self.terms.iter().eq(artist.iter().chain(&title)) || self.terms.iter().eq(title.iter().chain(&artist)))
        {
            score += 20;
        }
        score
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn songs_accept_reordered_fields_punctuation_and_one_typo() {
        let track = Track { title: "Into Dust".into(), artists: vec!["Mazzy Starr".into()], ..Default::default() };
        for text in
            ["into dust — mazzy starr", "Starr into MAZZY", "track:\"Into Dust\" artist:Mazzy", "mazzy sta into", "Mazzy Strar dust"]
        {
            assert!(TrackQuery::new(text).matches(&track), "{text}");
        }
        assert!(!TrackQuery::new("Into Dust live").matches(&track));
        for text in ["Into Dust — Mazzy Starr", "Into Dust—Mazzy Starr", "Into Dust by Mazzy Starr"] {
            let query = TrackQuery::new(text);
            assert_eq!(query.alternatives(), ["Mazzy Starr Into Dust"]);
            assert!(query.matches(&track));
        }
        assert_eq!(TrackQuery::new("Беги от меня").primary, "Беги от меня");
        assert_eq!(TrackQuery::new("Into Dust Mazzy Starr").alternatives()[1], "Mazzy Starr Into Dust");
        let rus = Track { title: "Прыгай, дура!".into(), artists: vec!["CUPSIZE".into()], ..Default::default() };
        assert!(TrackQuery::new("прыгай дура cupsize").matches(&rus));
        assert!(TrackQuery::new("полёт").matches(&Track { title: "Полет".into(), ..Default::default() }));
    }
}
