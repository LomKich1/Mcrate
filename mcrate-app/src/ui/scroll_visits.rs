//! Счётчик «посещений» экранов: по нему прокрутка каждый раз начинается сверху.
//!
//! egui помнит смещение каждой области прокрутки по её id (и даже сохраняет его между запусками), поэтому раньше
//! вернувшийся на экран видел его пролистанным вниз. Здесь считается, когда экран открыт заново: у него меняется
//! номер посещения, а область прокрутки (`ui/layout.rs`), заметив новый номер, один раз ставит смещение 0.
//!
//! Новым посещением считается смена места (экран, открытый плейлист, автор, альбом) или вкладки внутри экрана
//! (разделы автора). Номер хранится у каждого экрана свой: уходящий экран во время перехода между экранами
//! рисуется со старым номером и под анимацией не «прыгает» наверх.

use egui::{Context, Id};

use crate::app::View;
use crate::ui::nav_history::Place;

/// Ключ в памяти egui: номер посещения экрана, который сейчас рисуется (его ставит `McrateApp::draw_view`).
const SCOPE_KEY: &str = "scroll_visit_scope";

/// Откуда область прокрутки узнаёт, что экран открыт заново.
#[derive(Clone, Default)]
pub(crate) struct ScrollVisits {
    /// Последнее увиденное место и вкладка внутри него.
    last: Option<(Place, u8)>,
    /// Сколько раз место менялось: каждый номер уникален.
    counter: u64,
    /// Номер текущего посещения каждого экрана. Экранов десяток, поэтому список, а не таблица.
    epochs: Vec<(View, u64)>,
}

impl ScrollVisits {
    /// Замечает смену места. `tab`: вкладка внутри экрана (у остальных экранов 0). `keep`: вернулись на экран из
    /// панели «Сейчас играет», которая лежит поверх него, поэтому экран не покидали и прокрутку не трогаем.
    /// Безопасно вызывать несколько раз за кадр.
    pub(crate) fn note(&mut self, place: Place, tab: u8, keep: bool) {
        let key = (place, tab);
        if self.last.as_ref() == Some(&key) {
            return;
        }
        self.counter += 1;
        if !keep {
            let view = key.0.view;
            match self.epochs.iter_mut().find(|(v, _)| *v == view) {
                Some(entry) => entry.1 = self.counter,
                None => self.epochs.push((view, self.counter)),
            }
        }
        self.last = Some(key);
    }

    /// Экран последнего увиденного места.
    pub(crate) fn last_view(&self) -> Option<View> {
        self.last.as_ref().map(|(place, _)| place.view)
    }

    /// Номер текущего посещения экрана `view`.
    pub(crate) fn epoch(&self, view: View) -> u64 {
        self.epochs.iter().find(|(v, _)| *v == view).map_or(0, |(_, e)| *e)
    }
}

/// Сообщает областям прокрутки номер посещения экрана, который сейчас рисуется.
pub(crate) fn set_scope(ctx: &Context, epoch: u64) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(SCOPE_KEY), epoch));
}

/// Нужно ли области `key` встать наверх: она ещё не видела номер текущего посещения. Запоминает номер, поэтому
/// ответ `true` один раз на посещение. Вне `draw_view` номера нет, и область ничего не сбрасывает.
pub(crate) fn needs_reset(ctx: &Context, key: Id) -> bool {
    let Some(epoch) = ctx.data(|d| d.get_temp::<u64>(Id::unique(SCOPE_KEY))) else { return false };
    let seen_id = key.with("scroll_visit_seen");
    let seen = ctx.data(|d| d.get_temp::<u64>(seen_id));
    if seen == Some(epoch) {
        return false;
    }
    ctx.data_mut(|d| d.insert_temp(seen_id, epoch));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::nav_history::Detail;

    fn place(view: View) -> Place {
        Place { view, detail: Detail::None }
    }

    #[test]
    fn same_place_keeps_its_epoch() {
        let mut v = ScrollVisits::default();
        v.note(place(View::Settings), 0, false);
        let first = v.epoch(View::Settings);
        v.note(place(View::Settings), 0, false);
        assert_eq!(v.epoch(View::Settings), first, "повторный вызов в том же кадре ничего не меняет");
    }

    #[test]
    fn coming_back_is_a_new_visit() {
        let mut v = ScrollVisits::default();
        v.note(place(View::Settings), 0, false);
        let first = v.epoch(View::Settings);
        v.note(place(View::Home), 0, false);
        v.note(place(View::Settings), 0, false);
        assert_ne!(v.epoch(View::Settings), first);
    }

    #[test]
    fn leaving_does_not_touch_the_outgoing_screen() {
        let mut v = ScrollVisits::default();
        v.note(place(View::Home), 0, false);
        let home = v.epoch(View::Home);
        v.note(place(View::Settings), 0, false);
        assert_eq!(v.epoch(View::Home), home, "уходящий экран не прыгает наверх во время перехода");
    }

    #[test]
    fn tab_change_is_a_new_visit() {
        let mut v = ScrollVisits::default();
        v.note(place(View::Artist), 1, false);
        let popular = v.epoch(View::Artist);
        v.note(place(View::Artist), 2, false);
        assert_ne!(v.epoch(View::Artist), popular);
    }

    #[test]
    fn returning_from_now_playing_keeps_scroll() {
        let mut v = ScrollVisits::default();
        v.note(place(View::CollectionLiked), 0, false);
        let before = v.epoch(View::CollectionLiked);
        v.note(place(View::NowPlaying), 0, false);
        v.note(place(View::CollectionLiked), 0, true);
        assert_eq!(v.epoch(View::CollectionLiked), before);
    }

    #[test]
    fn area_resets_once_per_visit() {
        let ctx = Context::default();
        let key = Id::unique("area");
        assert!(!needs_reset(&ctx, key), "вне экрана номера нет");
        set_scope(&ctx, 3);
        assert!(needs_reset(&ctx, key), "первое появление: наверх");
        assert!(!needs_reset(&ctx, key));
        set_scope(&ctx, 4);
        assert!(needs_reset(&ctx, key), "новое посещение: снова наверх");
    }
}
