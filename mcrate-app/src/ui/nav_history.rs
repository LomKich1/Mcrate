//! История переходов между экранами: «вперёд» как в браузере, а «назад» поднимается на уровень выше.
//!
//! Это чистая логика без egui: история хранит места (`Place`), а `McrateApp` (ui/shortcuts.rs) каждый кадр
//! сообщает ей, где пользователь сейчас, и применяет результат `go_up`/`forward` к `view`. Благодаря этому
//! не нужно трогать десятки мест, где экраны переключаются присваиванием `self.view = ...`: любой переход
//! (клик по меню, кнопка «назад» в заголовке, перетаскивание файлов) попадает в историю сам.
//!
//! Новый переход стирает «вперёд», повтор того же места историю не растит, длина ограничена. Шаг «назад»
//! (`go_up`) не листает путь по одному экрану, а поднимается по вложенности: из подэкрана настроек в настройки,
//! из плейлиста в «Плейлисты», из «Плейлистов» в «Библиотеку», из любого раздела на главный; из автора, альбома и
//! «Сейчас играет» туда, откуда пришли. Покинутое место
//! кладётся в «вперёд»: так «вперёд» возвращает пользователя туда, откуда он ушёл.

use crate::app::View;
use mcrate_core::{AlbumRef, ArtistRef};

/// Сколько мест «назад» помним. Больше смысла нет: так глубоко по кнопке «назад» не ходят.
const MAX_BACK: usize = 64;

/// Что именно открыто на экране, если одного `View` мало: какой плейлист, какой автор, какой альбом.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Detail {
    /// У экрана нет «содержимого»: он один и тот же всегда.
    None,
    /// Номер плейлиста пользователя (`View::CollectionPlaylist`).
    Playlist(u64),
    /// Автор на сервисе (`View::Artist`). Сравнивается целиком: тот же автор с другим id считается другим местом.
    Artist(ArtistRef),
    /// Альбом или плейлист сервиса, из которого трек (`View::TrackCollection`).
    Album(AlbumRef),
}

/// Место в приложении: экран и, если их несколько, что именно на нём открыто. Не `Copy`: автор и альбом хранят строки.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub view: View,
    /// Всегда `Detail::None`, кроме экранов, которым нужно содержимое (см. `Place::new`).
    pub detail: Detail,
}

/// Куда ведёт «назад» с экрана.
pub(crate) enum Up {
    /// Строго на это место (подэкран настроек в настройки, раздел на главный).
    To(Place),
    /// Туда, откуда пришли (экран автора, альбом, «Сейчас играет»); если оттуда прийти нельзя (места уже нет или
    /// история пуста), на запасное место.
    CameFrom(Place),
    /// Выше некуда (главный экран).
    Nowhere,
}

impl Place {
    /// Собирает место из экрана и содержимого. Содержимое остаётся только у того экрана, которому оно нужно:
    /// иначе один и тот же экран «Библиотека» считался бы разными местами из-за забытого номера плейлиста.
    pub(crate) fn new(view: View, detail: Detail) -> Self {
        let keep = matches!(
            (view, &detail),
            (View::CollectionPlaylist, Detail::Playlist(_)) | (View::Artist, Detail::Artist(_)) | (View::TrackCollection, Detail::Album(_))
        );
        Self { view, detail: if keep { detail } else { Detail::None } }
    }

    /// Место без содержимого: экран, который всегда один и тот же.
    pub(crate) fn at(view: View) -> Self {
        Self::new(view, Detail::None)
    }

    /// Куда ведёт стрелка «назад» в шапке этого экрана и кнопка мыши «назад».
    /// Подэкран настроек поднимается в настройки, подэкран библиотеки в «Библиотеку», плейлист в «Плейлисты»,
    /// раздел верхнего уровня на главный. Автор, альбом и «Сейчас играет» открываются откуда угодно, поэтому
    /// возвращают туда, откуда пришли (`NavHistory::go_up`), а при пустой истории: автор на главный, альбом в
    /// «Библиотеку» (там он и живёт), «Сейчас играет» на главный.
    pub(crate) fn up(&self) -> Up {
        let view = match self.view {
            View::Home => return Up::Nowhere,
            View::NowPlaying | View::Artist => return Up::CameFrom(Place::at(View::Home)),
            View::TrackCollection => return Up::CameFrom(Place::at(View::Collection)),
            View::Collection | View::Settings => View::Home,
            View::CollectionLiked | View::CollectionSubscriptions | View::CollectionPlaylists | View::CollectionDownloaded | View::CollectionHistory | View::Library => View::Collection,
            View::CollectionPlaylist => View::CollectionPlaylists,
            View::SettingsAppearance
            | View::SettingsWindow
            | View::SettingsAbout
            | View::SettingsProfile
            | View::SettingsLanguage
            | View::SettingsPlayback
            | View::SettingsPrivacy
            | View::SettingsIntegrations
            | View::SettingsStorage
            | View::SettingsAiMemory
            | View::SettingsSessions
            | View::SettingsSubscription
            | View::SettingsFamily
            | View::SettingsSupport
            | View::SettingsPerformance => View::Settings,
        };
        Up::To(Place::at(view))
    }

    /// Фиксированный родитель, если он есть (`Up::To`). У экранов «откуда пришли» и у главного его нет.
    #[cfg(test)]
    pub(crate) fn parent(&self) -> Option<Place> {
        match self.up() {
            Up::To(place) => Some(place),
            Up::CameFrom(_) | Up::Nowhere => None,
        }
    }
}

/// Стопки «назад» и «вперёд» вокруг текущего места.
pub(crate) struct NavHistory {
    back: Vec<Place>,
    forward: Vec<Place>,
    current: Place,
}

impl NavHistory {
    /// История, в которой пользователь уже стоит на `start`.
    pub(crate) fn new(start: Place) -> Self {
        Self { back: Vec::new(), forward: Vec::new(), current: start }
    }

    /// Сообщает, где пользователь сейчас. Если место новое, прежнее уходит в «назад», а «вперёд» стирается.
    /// Вызывать каждый кадр: одинаковое место ничего не меняет.
    pub(crate) fn observe(&mut self, place: Place) {
        if place == self.current {
            return;
        }
        self.back.push(std::mem::replace(&mut self.current, place));
        if self.back.len() > MAX_BACK {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// Шаг «назад»: на уровень выше (`Place::up`), а из «Сейчас играет», автора и альбома на экран, откуда их открыли,
    /// если он ещё есть (`is_alive`). Покинутое место уходит в «вперёд», поэтому Alt+→ возвращает туда, откуда ушли. `None`, если
    /// пользователь уже на главном и идти некуда.
    pub(crate) fn go_up(&mut self, is_alive: impl Fn(&Place) -> bool) -> Option<Place> {
        let target = match self.current.up() {
            Up::To(parent) => parent,
            Up::Nowhere => return None,
            // «Сейчас играет», автор, альбом: на экран, с которого их открыли (как кнопка закрытия), иначе на запасной.
            Up::CameFrom(fallback) => self.back.last().filter(|place| is_alive(place)).cloned().unwrap_or(fallback),
        };
        // Если родитель стоит в истории последним, это обычный шаг назад: убираем его оттуда, чтобы не копились повторы.
        if self.back.last() == Some(&target) {
            self.back.pop();
        }
        self.forward.push(std::mem::replace(&mut self.current, target.clone()));
        Some(target)
    }

    /// Шаг «вперёд»: на место, которое покинули шагом «назад». `is_alive` отбрасывает места, которых больше нет
    /// (удалённый плейлист): они пропускаются, а не открываются пустыми. `None`, если идти некуда.
    pub(crate) fn forward(&mut self, is_alive: impl Fn(&Place) -> bool) -> Option<Place> {
        let target = Self::pop_alive(&mut self.forward, &is_alive)?;
        self.back.push(std::mem::replace(&mut self.current, target.clone()));
        Some(target)
    }

    /// Место, с которого пользователь пришёл на текущее (без перехода). Нужно «Сейчас играет»: пока он открыт,
    /// в меню подсвечен экран под ним.
    pub(crate) fn previous(&self) -> Option<Place> {
        self.back.last().cloned()
    }

    /// Достаёт из стопки ближайшее живое место, выкидывая мёртвые по пути.
    fn pop_alive(stack: &mut Vec<Place>, is_alive: &impl Fn(&Place) -> bool) -> Option<Place> {
        while let Some(place) = stack.pop() {
            if is_alive(&place) {
                return Some(place);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcrate_core::{AlbumKind, ProviderKind};

    fn at(view: View) -> Place {
        Place::at(view)
    }

    fn playlist(id: u64) -> Place {
        Place::new(View::CollectionPlaylist, Detail::Playlist(id))
    }

    fn artist(id: &str) -> Place {
        Place::new(View::Artist, Detail::Artist(ArtistRef::new("Имя", ProviderKind::SoundCloud, Some(id.into()))))
    }

    fn album(id: &str) -> Place {
        let album = AlbumRef { provider: ProviderKind::SoundCloud, id: id.into(), title: "Название".into(), kind: AlbumKind::Album };
        Place::new(View::TrackCollection, Detail::Album(album))
    }

    fn alive(_: &Place) -> bool {
        true
    }

    #[test]
    fn empty_history_has_nowhere_to_go() {
        let mut h = NavHistory::new(at(View::Home));
        assert!(h.go_up(alive).is_none());
        assert!(h.forward(alive).is_none());
        assert!(h.previous().is_none());
    }

    #[test]
    fn settings_subpage_goes_up_to_settings_then_home() {
        // Заход «Настройки → Производительность»: «назад» возвращает в настройки, а не на главную.
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Settings));
        h.observe(at(View::SettingsPerformance));
        assert!(h.go_up(alive) == Some(at(View::Settings)));
        assert!(h.go_up(alive) == Some(at(View::Home)));
        assert!(h.go_up(alive).is_none(), "с главного идти некуда");
    }

    #[test]
    fn every_settings_subpage_goes_to_settings() {
        for view in [
            View::SettingsAppearance,
            View::SettingsWindow,
            View::SettingsAbout,
            View::SettingsProfile,
            View::SettingsLanguage,
            View::SettingsPlayback,
            View::SettingsPrivacy,
            View::SettingsIntegrations,
            View::SettingsStorage,
            View::SettingsAiMemory,
            View::SettingsSessions,
            View::SettingsSubscription,
            View::SettingsFamily,
            View::SettingsSupport,
            View::SettingsPerformance,
        ] {
            assert!(at(view).parent() == Some(at(View::Settings)), "родитель подэкрана настроек");
        }
    }

    #[test]
    fn library_subscreens_go_up_to_collection() {
        for view in [View::CollectionLiked, View::CollectionSubscriptions, View::CollectionPlaylists, View::CollectionDownloaded, View::CollectionHistory, View::Library] {
            assert!(at(view).parent() == Some(at(View::Collection)));
        }
        assert!(at(View::Collection).parent() == Some(at(View::Home)));
    }

    #[test]
    fn playlist_goes_up_to_playlists_then_collection_then_home() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Collection));
        h.observe(at(View::CollectionPlaylists));
        h.observe(playlist(3));
        assert!(h.go_up(alive) == Some(at(View::CollectionPlaylists)), "номер плейлиста не тянется выше");
        assert!(h.go_up(alive) == Some(at(View::Collection)));
        assert!(h.go_up(alive) == Some(at(View::Home)));
    }

    #[test]
    fn up_works_even_if_the_parent_is_not_in_history() {
        // Приложение могло стартовать не с главной, а подэкран мог открыться «с потолка» (перетаскивание файлов).
        let mut h = NavHistory::new(at(View::SettingsPerformance));
        assert!(h.go_up(alive) == Some(at(View::Settings)));
        let mut h = NavHistory::new(at(View::Library));
        assert!(h.go_up(alive) == Some(at(View::Collection)));
    }

    #[test]
    fn forward_returns_to_where_we_left() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Settings));
        h.observe(at(View::SettingsPerformance));
        h.go_up(alive);
        assert!(h.forward(alive) == Some(at(View::SettingsPerformance)));
        assert!(h.forward(alive).is_none());
        // После «вперёд» настройки снова позади: «назад» вернёт в них.
        assert!(h.go_up(alive) == Some(at(View::Settings)));
    }

    #[test]
    fn forward_walks_back_down_the_whole_way() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Settings));
        h.observe(at(View::SettingsPerformance));
        h.go_up(alive);
        h.go_up(alive);
        assert!(h.forward(alive) == Some(at(View::Settings)));
        assert!(h.forward(alive) == Some(at(View::SettingsPerformance)));
        assert!(h.forward(alive).is_none());
    }

    #[test]
    fn same_place_is_not_recorded_twice() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Home));
        h.observe(at(View::Home));
        assert!(h.previous().is_none());
        assert!(h.go_up(alive).is_none());
    }

    #[test]
    fn new_navigation_clears_forward() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Collection));
        h.go_up(alive);
        h.observe(at(View::Settings));
        assert!(h.forward(alive).is_none());
    }

    #[test]
    fn going_up_is_not_recorded_as_new_navigation() {
        // После `go_up` приложение ставит `view` на родителя, и следующий `observe` видит то же место.
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Settings));
        h.observe(at(View::SettingsPerformance));
        let target = h.go_up(alive).unwrap();
        h.observe(target);
        assert!(h.forward(alive) == Some(at(View::SettingsPerformance)), "«вперёд» не должен пропасть");
    }

    #[test]
    fn now_playing_closes_to_the_screen_under_it() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Settings));
        h.observe(at(View::NowPlaying));
        assert!(h.go_up(alive) == Some(at(View::Settings)));
        assert!(h.forward(alive) == Some(at(View::NowPlaying)), "«вперёд» открывает его снова");
    }

    #[test]
    fn now_playing_over_a_deleted_playlist_goes_home() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(playlist(7));
        h.observe(at(View::NowPlaying));
        let not_seven = |p: &Place| p.detail != Detail::Playlist(7);
        assert!(h.go_up(not_seven) == Some(at(View::Home)));
    }

    #[test]
    fn now_playing_without_history_goes_home() {
        let mut h = NavHistory::new(at(View::NowPlaying));
        assert!(h.go_up(alive) == Some(at(View::Home)));
    }

    #[test]
    fn dead_places_are_skipped_on_forward() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::Collection));
        h.observe(at(View::CollectionPlaylists));
        h.observe(playlist(7));
        h.go_up(alive);
        h.go_up(alive);
        h.go_up(alive);
        let not_seven = |p: &Place| p.detail != Detail::Playlist(7);
        assert!(h.forward(not_seven).is_some(), "живые места остаются доступны");
        assert!(h.forward(not_seven).is_some());
        assert!(h.forward(not_seven).is_none(), "удалённый плейлист пропущен, а не открыт пустым");
    }

    #[test]
    fn playlist_number_matters_only_on_playlist_screen() {
        assert!(Place::new(View::Library, Detail::Playlist(3)) == at(View::Library));
        assert!(playlist(1) != playlist(2));
    }

    #[test]
    fn previous_shows_where_we_came_from() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::NowPlaying));
        assert!(h.previous() == Some(at(View::Home)));
    }

    #[test]
    fn back_stack_is_bounded() {
        let mut h = NavHistory::new(at(View::Home));
        for i in 0..(MAX_BACK as u64 * 2) {
            h.observe(playlist(i));
        }
        assert_eq!(h.back.len(), MAX_BACK);
    }

    #[test]
    fn artist_goes_back_to_where_we_came_from() {
        // Автор открыт из «Сейчас играет»: «назад» ведёт туда, а не на главный.
        let mut h = NavHistory::new(at(View::Home));
        h.observe(at(View::NowPlaying));
        h.observe(artist("1"));
        assert!(h.go_up(alive) == Some(at(View::NowPlaying)));
        assert!(h.forward(alive) == Some(artist("1")), "«вперёд» возвращает к автору");
    }

    #[test]
    fn artist_without_history_goes_home_and_album_goes_to_collection() {
        let mut h = NavHistory::new(artist("1"));
        assert!(h.go_up(alive) == Some(at(View::Home)));
        let mut h = NavHistory::new(album("a"));
        assert!(h.go_up(alive) == Some(at(View::Collection)));
    }

    #[test]
    fn artist_to_artist_goes_back_one_step_at_a_time() {
        let mut h = NavHistory::new(at(View::Home));
        h.observe(artist("1"));
        h.observe(artist("2"));
        assert!(h.go_up(alive) == Some(artist("1")));
        assert!(h.go_up(alive) == Some(at(View::Home)));
    }

    #[test]
    fn dead_origin_falls_back() {
        let mut h = NavHistory::new(at(View::Collection));
        h.observe(playlist(5));
        h.observe(artist("1"));
        let no_playlists = |p: &Place| p.view != View::CollectionPlaylist;
        assert!(h.go_up(no_playlists) == Some(at(View::Home)), "удалённый плейлист не открывается, идём на запасное место");
    }

    #[test]
    fn detail_matters_only_where_it_belongs() {
        assert!(artist("1") != artist("2"));
        assert!(album("a") != album("b"));
        // Чужое содержимое у экрана отбрасывается: автор у экрана «Библиотека» ничего не меняет.
        let foreign = match artist("1").detail {
            Detail::Artist(a) => Place::new(View::Library, Detail::Artist(a)),
            _ => unreachable!(),
        };
        assert!(foreign == at(View::Library));
        // Экрану автора нужен именно автор.
        assert!(Place::new(View::Artist, Detail::Playlist(1)) == at(View::Artist));
    }

    #[test]
    fn artist_and_album_have_no_fixed_parent() {
        assert!(artist("1").parent().is_none() && album("a").parent().is_none());
    }
}
