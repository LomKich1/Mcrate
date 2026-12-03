//! Теги-фильтры для коллекций треков (T-15, движок, без сети и без интерфейса).
//!
//! Тег это заготовленное условие, которое включают нажатием: жанр, сервис или источник трека. Правила выбора:
//! теги одной группы работают как «или» (жанр «рок» или жанр «джаз»), теги разных групп как «и» (жанр «рок»
//! и сервис SoundCloud). Ничего не выбрано значит «показать всё».
//!
//! «Источник» отвечает на вопрос «чем ещё является этот трек»: понравившийся, скачанный или свой файл. Так
//! в «Понравившихся» можно оставить только скачанные, а в плейлисте только понравившиеся.
//!
//! Модуль только считает: какие теги есть в наборе треков (`available_tags`) и какие треки проходят выбранные
//! (`filter_tracks`). Названия сервисов для показа даёт интерфейс (`provider_label` в приложении), поэтому у
//! тега-сервиса здесь нет подписи.

use std::collections::{HashMap, HashSet};

use crate::genres::{GenreCache, genre_key};
use crate::{ProviderKind, Track};

/// Чем ещё является трек, кроме принадлежности к текущей коллекции.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// Стоит сердечко.
    Liked,
    /// Есть сохранённая копия для прослушивания без сети.
    Downloaded,
    /// Свой файл с диска (сервис `Local`).
    LocalFile,
}

impl SourceKind {
    /// Все источники в порядке показа.
    pub const ALL: [SourceKind; 3] = [Self::Liked, Self::Downloaded, Self::LocalFile];

    /// Подпись для чипа.
    pub fn label(self) -> &'static str {
        match self {
            Self::Liked => "Понравившиеся",
            Self::Downloaded => "Скачанные",
            Self::LocalFile => "Свои файлы",
        }
    }
}

/// В какую группу входит тег. Внутри группы «или», между группами «и».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TagGroup {
    Genre,
    Service,
    Source,
}

/// Одно условие фильтра.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tag {
    /// Жанр, записанный через `genre_key` (без учёта регистра и лишних пробелов).
    Genre(String),
    /// Жанр у трека неизвестен (нет в тегах и в кэше).
    NoGenre,
    /// Трек этого сервиса.
    Service(ProviderKind),
    /// Трек с этим источником.
    Source(SourceKind),
}

impl Tag {
    /// Группа тега.
    pub fn group(&self) -> TagGroup {
        match self {
            Self::Genre(_) | Self::NoGenre => TagGroup::Genre,
            Self::Service(_) => TagGroup::Service,
            Self::Source(_) => TagGroup::Source,
        }
    }
}

/// Тег, который можно показать: сколько треков набора он выбирает и как подписать.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagInfo {
    pub tag: Tag,
    /// Сколько треков набора подходят под этот тег (сам по себе, без других выбранных).
    pub count: usize,
    /// Подпись. У сервиса `None`: его называет интерфейс.
    pub label: Option<String>,
}

/// Подпись тега «жанр неизвестен».
pub const NO_GENRE_LABEL: &str = "Без жанра";

/// Данные, по которым определяется жанр и источник трека. Множества строятся один раз на расчёт, чтобы
/// проверка трека не перебирала весь список лайков и загрузок.
pub struct FilterContext<'a> {
    genres: &'a GenreCache,
    liked: HashSet<(ProviderKind, &'a str)>,
    downloaded: HashSet<(ProviderKind, &'a str)>,
}

impl<'a> FilterContext<'a> {
    /// `liked` и `downloaded` это списки треков (`Likes::items`, список скачанных контроллера).
    pub fn new(genres: &'a GenreCache, liked: &'a [Track], downloaded: &'a [Track]) -> Self {
        let keys = |items: &'a [Track]| items.iter().map(|t| (t.provider, t.id.as_str())).collect();
        Self { genres, liked: keys(liked), downloaded: keys(downloaded) }
    }

    /// Есть ли у трека этот источник.
    fn has_source(&self, track: &Track, source: SourceKind) -> bool {
        let key = (track.provider, track.id.as_str());
        match source {
            SourceKind::Liked => self.liked.contains(&key),
            SourceKind::Downloaded => self.downloaded.contains(&key),
            SourceKind::LocalFile => track.provider == ProviderKind::Local,
        }
    }

    /// Подходит ли трек под один тег.
    fn matches(&self, track: &Track, tag: &Tag) -> bool {
        match tag {
            Tag::Genre(key) => self.genres.genres_of(track).iter().any(|g| &genre_key(g) == key),
            Tag::NoGenre => self.genres.genres_of(track).is_empty(),
            Tag::Service(kind) => track.provider == *kind,
            Tag::Source(source) => self.has_source(track, *source),
        }
    }
}

/// Выбранные теги.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagSelection {
    tags: Vec<Tag>,
}

impl TagSelection {
    /// Пустой выбор (показать всё).
    pub fn new() -> Self {
        Self::default()
    }

    /// Выбран ли тег.
    pub fn contains(&self, tag: &Tag) -> bool {
        self.tags.contains(tag)
    }

    /// Включает тег, если он выключен, и выключает, если включён. Возвращает, включён ли теперь.
    pub fn toggle(&mut self, tag: Tag) -> bool {
        match self.tags.iter().position(|t| *t == tag) {
            Some(index) => {
                self.tags.remove(index);
                false
            }
            None => {
                self.tags.push(tag);
                true
            }
        }
    }

    /// Снимает все теги.
    pub fn clear(&mut self) {
        self.tags.clear();
    }

    /// Ничего не выбрано.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }

    /// Выбранные теги в порядке выбора.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// Убирает выбранные теги, которых нет среди доступных (например, после смены коллекции или удаления
    /// последнего трека жанра): иначе пользователь видел бы пустой список без причины. Возвращает, менялся ли выбор.
    pub fn retain_available(&mut self, available: &[TagInfo]) -> bool {
        let before = self.tags.len();
        self.tags.retain(|tag| available.iter().any(|info| &info.tag == tag));
        self.tags.len() != before
    }

    /// Проходит ли трек: в каждой затронутой группе подходит хотя бы один выбранный тег.
    fn accepts(&self, track: &Track, ctx: &FilterContext) -> bool {
        [TagGroup::Genre, TagGroup::Service, TagGroup::Source].into_iter().all(|group| {
            let mut in_group = self.tags.iter().filter(|t| t.group() == group).peekable();
            in_group.peek().is_none() || in_group.any(|tag| ctx.matches(track, tag))
        })
    }
}

/// Оставляет треки, прошедшие выбранные теги. Порядок сохраняется. Пустой выбор возвращает всё.
pub fn filter_tracks(tracks: &[Track], selection: &TagSelection, ctx: &FilterContext) -> Vec<Track> {
    tracks.iter().filter(|track| selection.accepts(track, ctx)).cloned().collect()
}

/// Теги, которые имеет смысл показать для набора треков: жанры (частые первыми), «Без жанра», сервисы, источники.
///
/// Тег, под который подходят все треки набора, пропускается: он ничего не отфильтрует (в «Скачанных» тег
/// «Скачанные» бесполезен). Исключение: уже выбранный тег остаётся, чтобы его можно было снять.
/// Счёт каждого тега считается по всему набору, независимо от других выбранных тегов.
pub fn available_tags(tracks: &[Track], selection: &TagSelection, ctx: &FilterContext) -> Vec<TagInfo> {
    let total = tracks.len();
    let mut out = genre_tags(tracks, ctx);
    out.extend(service_tags(tracks));
    out.extend(source_tags(tracks, ctx));
    out.retain(|info| info.count < total || selection.contains(&info.tag));
    out
}

/// Жанры набора: по убыванию числа треков, при равенстве по подписи; затем «Без жанра», если такие треки есть.
fn genre_tags(tracks: &[Track], ctx: &FilterContext) -> Vec<TagInfo> {
    // ключ жанра -> (первая встреченная запись для показа, число треков)
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    let mut without = 0;
    for track in tracks {
        let genres = ctx.genres.genres_of(track);
        if genres.is_empty() {
            without += 1;
        }
        // Один трек считается один раз на жанр, даже если жанр записан дважды разным регистром.
        let mut seen: HashSet<String> = HashSet::new();
        for genre in genres {
            let key = genre_key(&genre);
            if !key.is_empty() && seen.insert(key.clone()) {
                counts.entry(key).or_insert((genre, 0)).1 += 1;
            }
        }
    }
    let mut genres: Vec<TagInfo> = counts
        .into_iter()
        .map(|(key, (label, count))| TagInfo { tag: Tag::Genre(key), count, label: Some(label) })
        .collect();
    genres.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
    if without > 0 {
        genres.push(TagInfo { tag: Tag::NoGenre, count: without, label: Some(NO_GENRE_LABEL.to_owned()) });
    }
    genres
}

/// Сервисы, которые есть в наборе, в порядке `ProviderKind::ALL`.
fn service_tags(tracks: &[Track]) -> Vec<TagInfo> {
    ProviderKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let count = tracks.iter().filter(|t| t.provider == kind).count();
            (count > 0).then_some(TagInfo { tag: Tag::Service(kind), count, label: None })
        })
        .collect()
}

/// Источники, под которые подходит хотя бы один трек набора.
fn source_tags(tracks: &[Track], ctx: &FilterContext) -> Vec<TagInfo> {
    SourceKind::ALL
        .into_iter()
        .filter_map(|source| {
            let count = tracks.iter().filter(|t| ctx.has_source(t, source)).count();
            (count > 0).then(|| TagInfo { tag: Tag::Source(source), count, label: Some(source.label().to_owned()) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(provider: ProviderKind, id: &str, genres: &[&str]) -> Track {
        Track { id: id.into(), provider, genres: genres.iter().map(|g| g.to_string()).collect(), ..Track::default() }
    }

    fn ids(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|t| t.id.as_str()).collect()
    }

    fn sample() -> Vec<Track> {
        vec![
            track(ProviderKind::SoundCloud, "a", &["Rock"]),
            track(ProviderKind::SoundCloud, "b", &["rock", "Jazz"]),
            track(ProviderKind::Local, "c", &["Jazz"]),
            track(ProviderKind::Local, "d", &[]),
        ]
    }

    #[test]
    fn empty_selection_keeps_everything() {
        let cache = GenreCache::open(None);
        let ctx = FilterContext::new(&cache, &[], &[]);
        let all = sample();
        assert_eq!(ids(&filter_tracks(&all, &TagSelection::new(), &ctx)), ["a", "b", "c", "d"]);
    }

    #[test]
    fn same_group_is_or_and_case_is_ignored() {
        let cache = GenreCache::open(None);
        let ctx = FilterContext::new(&cache, &[], &[]);
        let mut sel = TagSelection::new();
        sel.toggle(Tag::Genre(genre_key("ROCK")));
        assert_eq!(ids(&filter_tracks(&sample(), &sel, &ctx)), ["a", "b"]);
        sel.toggle(Tag::Genre(genre_key("jazz")));
        assert_eq!(ids(&filter_tracks(&sample(), &sel, &ctx)), ["a", "b", "c"]);
    }

    #[test]
    fn different_groups_are_and() {
        let cache = GenreCache::open(None);
        let ctx = FilterContext::new(&cache, &[], &[]);
        let mut sel = TagSelection::new();
        sel.toggle(Tag::Genre(genre_key("jazz")));
        sel.toggle(Tag::Service(ProviderKind::Local));
        assert_eq!(ids(&filter_tracks(&sample(), &sel, &ctx)), ["c"]);
    }

    #[test]
    fn no_genre_tag_selects_tracks_without_genre() {
        let cache = GenreCache::open(None);
        let ctx = FilterContext::new(&cache, &[], &[]);
        let mut sel = TagSelection::new();
        sel.toggle(Tag::NoGenre);
        assert_eq!(ids(&filter_tracks(&sample(), &sel, &ctx)), ["d"]);
    }

    #[test]
    fn cached_genre_counts_for_tracks_without_own_tags() {
        let mut cache = GenreCache::open(None);
        let all = sample();
        cache.record(&all[3], &["Rock".to_owned()], 1);
        let ctx = FilterContext::new(&cache, &[], &[]);
        let mut sel = TagSelection::new();
        sel.toggle(Tag::Genre(genre_key("rock")));
        assert_eq!(ids(&filter_tracks(&all, &sel, &ctx)), ["a", "b", "d"]);
    }

    #[test]
    fn source_tags_use_liked_and_downloaded_lists() {
        let cache = GenreCache::open(None);
        let all = sample();
        let liked = vec![all[0].clone(), all[2].clone()];
        let downloaded = vec![all[2].clone()];
        let ctx = FilterContext::new(&cache, &liked, &downloaded);
        let mut sel = TagSelection::new();
        sel.toggle(Tag::Source(SourceKind::Liked));
        assert_eq!(ids(&filter_tracks(&all, &sel, &ctx)), ["a", "c"]);
        sel.toggle(Tag::Source(SourceKind::Downloaded));
        assert_eq!(ids(&filter_tracks(&all, &sel, &ctx)), ["a", "c"], "та же группа: или");
        sel.clear();
        sel.toggle(Tag::Source(SourceKind::LocalFile));
        assert_eq!(ids(&filter_tracks(&all, &sel, &ctx)), ["c", "d"]);
    }

    #[test]
    fn same_id_in_other_service_is_not_liked() {
        let cache = GenreCache::open(None);
        let liked = vec![track(ProviderKind::SoundCloud, "x", &[])];
        let all = vec![track(ProviderKind::Local, "x", &[])];
        let ctx = FilterContext::new(&cache, &liked, &[]);
        let mut sel = TagSelection::new();
        sel.toggle(Tag::Source(SourceKind::Liked));
        assert!(filter_tracks(&all, &sel, &ctx).is_empty());
    }

    #[test]
    fn available_tags_are_sorted_counted_and_skip_useless_ones() {
        let cache = GenreCache::open(None);
        let ctx = FilterContext::new(&cache, &[], &[]);
        let tags = available_tags(&sample(), &TagSelection::new(), &ctx);
        let genres: Vec<_> = tags.iter().filter(|t| t.tag.group() == TagGroup::Genre).collect();
        // «rock» встречается 2 раза, «jazz» 2 раза: при равенстве по подписи, «Jazz» раньше «Rock».
        assert_eq!(genres[0].label.as_deref(), Some("Jazz"));
        assert_eq!(genres[1].label.as_deref(), Some("Rock"));
        assert_eq!(genres[2].tag, Tag::NoGenre);
        assert!(genres.iter().all(|g| g.count == 2 || g.count == 1));
        // Оба сервиса есть, но ни один не покрывает все треки.
        assert!(tags.contains(&TagInfo { tag: Tag::Service(ProviderKind::Local), count: 2, label: None }));
        // Лайков и загрузок нет, этих источников в списке нет; «Свои файлы» есть.
        assert!(tags.iter().any(|t| t.tag == Tag::Source(SourceKind::LocalFile)));
        assert!(!tags.iter().any(|t| t.tag == Tag::Source(SourceKind::Liked)));
    }

    #[test]
    fn tag_covering_every_track_is_hidden_unless_selected() {
        let cache = GenreCache::open(None);
        let ctx = FilterContext::new(&cache, &[], &[]);
        let all = vec![track(ProviderKind::Local, "a", &["Rock"]), track(ProviderKind::Local, "b", &["Rock"])];
        let tags = available_tags(&all, &TagSelection::new(), &ctx);
        assert!(tags.is_empty(), "все треки рок и свои файлы: теги ничего не отфильтруют");
        let mut sel = TagSelection::new();
        sel.toggle(Tag::Genre("rock".into()));
        assert_eq!(available_tags(&all, &sel, &ctx).len(), 1);
    }

    #[test]
    fn retain_available_drops_vanished_tags() {
        let mut sel = TagSelection::new();
        sel.toggle(Tag::Genre("rock".into()));
        sel.toggle(Tag::Service(ProviderKind::Local));
        let available = vec![TagInfo { tag: Tag::Service(ProviderKind::Local), count: 1, label: None }];
        assert!(sel.retain_available(&available));
        assert_eq!(sel.tags(), [Tag::Service(ProviderKind::Local)]);
        assert!(!sel.retain_available(&available));
    }

    #[test]
    fn toggle_flips_and_reports_state() {
        let mut sel = TagSelection::new();
        assert!(sel.toggle(Tag::NoGenre));
        assert!(sel.contains(&Tag::NoGenre));
        assert!(!sel.toggle(Tag::NoGenre));
        assert!(sel.is_empty());
    }
}
