//! История переходов между экранами: «вперёд» как в браузере, а «назад» поднимается на уровень выше.
//!
//! Это чистая логика без egui: история хранит места (`Place`), а `McrateApp` (ui/shortcuts.rs) каждый кадр
//! сообщает ей, где пользователь сейчас, и применяет результат `go_up`/`forward` к `view`. Благодаря этому
//! не нужно трогать десятки мест, где экраны переключаются присваиванием `self.view = ...`: любой переход
//! (клик по меню, кнопка «назад» в заголовке, перетаскивание файлов) попадает в историю сам.
//!
//! Новый переход стирает «вперёд», повтор того же места историю не растит, длина ограничена. Шаг «назад»
//! (`go_up`) не листает путь по одному экрану, а поднимается по вложенности: из подэкрана настроек в настройки,
//! из плейлиста в «Плейлисты», из «Плейлистов» в «Библиотеку», из любого раздела на главный. Покинутое место
//! кладётся в «вперёд»: так «вперёд» возвращает пользователя туда, откуда он ушёл.

use crate::app::View;

/// Сколько мест «назад» помним. Больше смысла нет: так глубоко по кнопке «назад» не ходят.
const MAX_BACK: usize = 64;

/// Место в приложении: экран и, для экрана плейлиста, какой именно плейлист открыт.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub view: View,
    /// Номер плейлиста. Только у `View::CollectionPlaylist`, у остальных экранов всегда `None`.
    pub playlist: Option<u64>,
}

impl Place {
    /// Собирает место из текущего экрана и открытого плейлиста. Номер плейлиста нужен только его экрану:
    /// иначе один и тот же экран «Библиотека» считался бы разными местами из-за забытого номера.
    pub(crate) fn new(view: View, open_playlist: Option<u64>) -> Self {
        Self { view, playlist: if view == View::CollectionPlaylist { open_playlist } else { None } }
    }
}

impl Place {
    /// Место на уровень выше: туда ведёт стрелка «назад» в шапке этого экрана и кнопка мыши «назад».
    /// Подэкран настроек поднимается в настройки, подэкран библиотеки в «Библиотеку», плейлист в «Плейлисты»,
    /// раздел верхнего уровня на главный. У главного и «Сейчас играет» родителя нет: первый выше некуда, второй
    /// закрывается на экран под ним (`NavHistory::go_up`).
    pub(crate) fn parent(self) -> Option<Place> {
        let view = match self.view {
            View::Home | View::NowPlaying => return None,
            View::Collection | View::Settings => View::Home,
            View::CollectionLiked | View::CollectionPlaylists | View::CollectionDownloaded | View::CollectionHistory | View::Library => View::Collection,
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
        Some(Place::new(view, None))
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
        self.back.push(self.current);
        if self.back.len() > MAX_BACK {
            self.back.remove(0);
        }
        self.forward.clear();
        self.current = place;
    }

    /// Шаг «назад»: на уровень выше (`Place::parent`), а из «Сейчас играет» на экран под ним, если он ещё есть
    /// (`is_alive`). Покинутое место уходит в «вперёд», поэтому Alt+→ возвращает туда, откуда ушли. `None`, если
    /// пользователь уже на главном и идти некуда.
    pub(crate) fn go_up(&mut self, is_alive: impl Fn(Place) -> bool) -> Option<Place> {
        let home = Place::new(View::Home, None);
        let target = match self.current.parent() {
            Some(parent) => parent,
            None if self.current == home => return None,
            // «Сейчас играет»: закрывается на экран, с которого его открыли, как кнопка закрытия.
            None => self.back.last().copied().filter(|place| is_alive(*place)).unwrap_or(home),
        };
        // Если родитель стоит в истории последним, это обычный шаг назад: убираем его оттуда, чтобы не копились повторы.
        if self.back.last() == Some(&target) {
            self.back.pop();
        }
        self.forward.push(self.current);
        self.current = target;
        Some(target)
    }

    /// Шаг «вперёд»: на место, которое покинули шагом «назад». `is_alive` отбрасывает места, которых больше нет
    /// (удалённый плейлист): они пропускаются, а не открываются пустыми. `None`, если идти некуда.
    pub(crate) fn forward(&mut self, is_alive: impl Fn(Place) -> bool) -> Option<Place> {
        let target = Self::pop_alive(&mut self.forward, &is_alive)?;
        self.back.push(self.current);
        self.current = target;
        Some(target)
    }

    /// Место, с которого пользователь пришёл на текущее (без перехода). Нужно «Сейчас играет»: пока он открыт,
    /// в меню подсвечен экран под ним.
    pub(crate) fn previous(&self) -> Option<Place> {
        self.back.last().copied()
    }

    /// Достаёт из стопки ближайшее живое место, выкидывая мёртвые по пути.
    fn pop_alive(stack: &mut Vec<Place>, is_alive: &impl Fn(Place) -> bool) -> Option<Place> {
        while let Some(place) = stack.pop() {
            if is_alive(place) {
                return Some(place);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(view: View) -> Place {
        Place::new(view, None)
    }

    fn playlist(id: u64) -> Place {
        Place::new(View::CollectionPlaylist, Some(id))
    }

    fn alive(_: Place) -> bool {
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
        for view in [View::CollectionLiked, View::CollectionPlaylists, View::CollectionDownloaded, View::CollectionHistory, View::Library] {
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
        let not_seven = |p: Place| p.playlist != Some(7);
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
        let not_seven = |p: Place| p.playlist != Some(7);
        assert!(h.forward(not_seven).is_some(), "живые места остаются доступны");
        assert!(h.forward(not_seven).is_some());
        assert!(h.forward(not_seven).is_none(), "удалённый плейлист пропущен, а не открыт пустым");
    }

    #[test]
    fn playlist_number_matters_only_on_playlist_screen() {
        assert!(Place::new(View::Library, Some(3)) == at(View::Library));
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
}
