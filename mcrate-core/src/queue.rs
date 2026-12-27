//! Очередь воспроизведения: что играть дальше, повтор, перемешивание.
//! Чистая логика без звука, поэтому тестируется без звуковой карты.

use std::time::{SystemTime, UNIX_EPOCH};

/// Режим повтора.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off, // играть до конца очереди и остановиться
    All, // после последнего трека идти к первому
    One, // повторять один и тот же трек
}

impl RepeatMode {
    /// Переключение по кругу: Off -> All -> One -> Off.
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// Полное состояние очереди для записи на диск и восстановления: элементы, порядок проигрывания, позиция и режимы.
#[derive(Debug, Clone)]
pub struct QueueSnapshot<T> {
    pub items: Vec<T>,
    /// Порядок проигрывания: номера элементов из `items`, каждый ровно один раз.
    pub order: Vec<usize>,
    pub pos: usize,
    pub repeat: RepeatMode,
    pub shuffle: bool,
}

/// Очередь элементов типа T (T может быть путём к файлу, треком и т.д.).
pub struct PlayQueue<T> {
    items: Vec<T>,     // сами элементы, порядок добавления не меняется
    order: Vec<usize>, // порядок проигрывания: номера элементов из items
    pos: usize,        // где мы сейчас внутри order
    repeat: RepeatMode,
    shuffle: bool,
    /// Направление последнего перехода, независимо от переходов через конец очереди.
    moved_back: bool,
    rng_state: u64, // состояние генератора случайных чисел
    revision: u64,  // растёт при любом изменении очереди: по нему движок понимает, что пора сохранить
}

impl<T> PlayQueue<T> {
    /// Новая очередь; генератор засеивается текущим временем.
    pub fn new() -> Self {
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Self::with_seed(seed)
    }

    /// Очередь с заданным «зерном» случайности (нужно тестам: результат повторяется).
    pub fn with_seed(seed: u64) -> Self {
        Self {
            items: Vec::new(),
            order: Vec::new(),
            pos: 0,
            repeat: RepeatMode::Off,
            shuffle: false,
            moved_back: false,
            rng_state: seed | 1, // `| 1` гарантирует, что состояние не равно нулю
            revision: 0,
        }
    }

    /// Номер изменения очереди (элементы, порядок, позиция или режимы). Новая очередь имеет 0; значение только растёт.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Состояние очереди целиком.
    pub fn snapshot(&self) -> QueueSnapshot<T>
    where
        T: Clone,
    {
        QueueSnapshot { items: self.items.clone(), order: self.order.clone(), pos: self.pos, repeat: self.repeat, shuffle: self.shuffle }
    }

    /// Возвращает очередь в записанное состояние (вместе с порядком перемешивания). `false`, если части не согласованы
    /// (порядок не перестановка, позиция вне очереди, очередь пуста): тогда очередь не меняется.
    pub fn restore(&mut self, snap: QueueSnapshot<T>) -> bool {
        let n = snap.items.len();
        let mut seen = vec![false; n];
        let is_permutation = snap.order.len() == n && snap.order.iter().all(|&i| i < n && !std::mem::replace(&mut seen[i], true));
        if n == 0 || !is_permutation || snap.pos >= n {
            return false;
        }
        self.items = snap.items;
        self.order = snap.order;
        self.pos = snap.pos;
        self.moved_back = false;
        self.repeat = snap.repeat;
        self.shuffle = snap.shuffle;
        self.revision += 1;
        true
    }

    /// Маленький генератор случайных чисел (xorshift).
    fn next_random(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13; // ^ = XOR, << и >> = битовые сдвиги
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    /// Пересобрать порядок проигрывания.
    /// `current_item` = номер элемента в items, который играет сейчас.
    fn rebuild_order(&mut self, current_item: Option<usize>) {
        let n = self.items.len();
        self.order = (0..n).collect(); // 0, 1, 2, ... n-1

        if self.shuffle && n > 1 {
            // Тасование Фишера-Йетса: с конца меняем каждый элемент со случайным из оставшихся
            for i in (1..n).rev() {
                let j = (self.next_random() % (i as u64 + 1)) as usize;
                self.order.swap(i, j);
            }
            // Играющий трек ставим первым, чтобы включение shuffle не прерывало его
            if let Some(cur) = current_item
                && let Some(p) = self.order.iter().position(|&x| x == cur)
            {
                self.order.swap(0, p);
            }
            self.pos = 0;
        } else {
            self.pos = current_item.unwrap_or(0);
        }
    }

    /// Заменить очередь целиком; `start` = с какого элемента начать.
    pub fn set(&mut self, items: Vec<T>, start: usize) {
        self.moved_back = false;
        self.items = items;
        let start = start.min(self.items.len().saturating_sub(1)); // не выходим за границы
        let current = if self.items.is_empty() { None } else { Some(start) };
        self.rebuild_order(current);
        self.revision += 1;
    }

    /// Добавить в конец очереди.
    pub fn push(&mut self, item: T) {
        self.items.push(item);
        self.order.push(self.items.len() - 1);
        self.revision += 1;
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
        self.pos = 0;
        self.revision += 1;
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
    /// Направление последнего перехода для анимации смены трека.
    pub fn moved_back(&self) -> bool {
        self.moved_back
    }
    pub fn index(&self) -> usize {
        self.pos
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Что играет сейчас.
    pub fn current(&self) -> Option<&T> {
        // `&i` в замыкании сразу берёт число из ссылки
        self.order.get(self.pos).and_then(|&i| self.items.get(i))
    }

    /// Пользователь нажал «следующий». В конце очереди при повторе Off возвращает None.
    // Это не `Iterator::next`: метод двигает позицию очереди, а не отдаёт элементы по одному.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<&T> {
        if self.order.is_empty() {
            return None;
        }
        if self.pos + 1 < self.order.len() {
            self.pos += 1;
        } else if self.repeat == RepeatMode::All {
            self.pos = 0;
        } else {
            return None; // конец очереди, остаёмся на последнем
        }
        self.moved_back = false;
        self.revision += 1;
        self.current()
    }

    /// Пользователь нажал «предыдущий». В начале очереди остаёмся на первом
    /// (плеер просто перезапустит его).
    pub fn prev(&mut self) -> Option<&T> {
        if self.order.is_empty() {
            return None;
        }
        if self.pos > 0 {
            self.pos -= 1;
        } else if self.repeat == RepeatMode::All {
            self.pos = self.order.len() - 1;
        }
        self.moved_back = true;
        self.revision += 1;
        self.current()
    }

    /// Трек доиграл сам. При повторе One играем его снова, иначе идём дальше.
    pub fn track_finished(&mut self) -> Option<&T> {
        if self.repeat == RepeatMode::One { self.current() } else { self.next() }
    }

    /// Ближайшие `limit` элементов после текущего в порядке проигрывания (с учётом перемешивания), не двигая очередь.
    /// Без перехода по кругу: при повторе All список кончается на последнем элементе. Нужен интерфейсу для списка «Очередь».
    pub fn upcoming(&self, limit: usize) -> Vec<&T> {
        self.order.iter().skip(self.pos + 1).take(limit).filter_map(|&i| self.items.get(i)).collect()
    }

    /// Перейти к `offset`-му элементу из `upcoming` (0 = следующий) и сделать его текущим. `None`, если такого нет:
    /// очередь остаётся как была.
    pub fn jump_to_upcoming(&mut self, offset: usize) -> Option<&T> {
        let target = self.pos.checked_add(1)?.checked_add(offset)?;
        if target >= self.order.len() {
            return None;
        }
        self.moved_back = false;
        self.pos = target;
        self.revision += 1;
        self.current()
    }

    /// Что сыграет ПОСЛЕ естественного конца текущего трека, не двигая очередь.
    /// Это ровно то, что вернул бы `track_finished()`: при повторе One тот же трек,
    /// иначе следующий; в конце очереди при повторе Off `None`.
    /// Нужен для предзагрузки: движок готовит следующий трек заранее.
    /// (`&self` = только смотрим, очередь не меняется.)
    pub fn peek_next(&self) -> Option<&T> {
        if self.order.is_empty() {
            return None;
        }
        if self.repeat == RepeatMode::One {
            return self.current();
        }
        let next_pos = if self.pos + 1 < self.order.len() {
            self.pos + 1
        } else if self.repeat == RepeatMode::All {
            0
        } else {
            return None; // конец очереди
        };
        self.order.get(next_pos).and_then(|&i| self.items.get(i))
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }
    pub fn set_repeat(&mut self, mode: RepeatMode) {
        if mode != self.repeat {
            self.repeat = mode;
            self.revision += 1;
        }
    }
    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    /// Включить или выключить перемешивание. Играющий сейчас трек не меняется.
    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        let current = self.order.get(self.pos).copied(); // номер текущего элемента в items
        self.shuffle = on;
        self.rebuild_order(current);
        self.revision += 1;
    }
}

impl<T> Default for PlayQueue<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Очередь из чисел 1..=n, стартуем с первого
    fn queue_of(n: i32) -> PlayQueue<i32> {
        let mut q = PlayQueue::with_seed(42);
        q.set((1..=n).collect(), 0);
        q
    }

    #[test]
    fn next_walks_forward_then_stops() {
        let mut q = queue_of(3);
        assert_eq!(q.current(), Some(&1));
        assert_eq!(q.next(), Some(&2));
        assert_eq!(q.next(), Some(&3));
        assert_eq!(q.next(), None); // конец очереди
        assert_eq!(q.current(), Some(&3)); // остались на последнем
    }

    #[test]
    fn repeat_all_wraps_around() {
        let mut q = queue_of(2);
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.next(), Some(&2));
        assert_eq!(q.next(), Some(&1)); // по кругу
        assert_eq!(q.prev(), Some(&2)); // и назад по кругу
        assert!(q.moved_back);
        q.track_finished();
        assert!(!q.moved_back);
    }

    #[test]
    fn repeat_one_only_affects_auto_advance() {
        let mut q = queue_of(3);
        q.set_repeat(RepeatMode::One);
        assert_eq!(q.track_finished(), Some(&1)); // доиграл: снова первый
        assert_eq!(q.next(), Some(&2)); // кнопка «следующий» работает
    }

    #[test]
    fn snapshot_restores_shuffled_order_so_prev_and_next_still_work() {
        let mut q = queue_of(8);
        q.set_shuffle(true);
        q.set_repeat(RepeatMode::All);
        q.next();
        q.next();
        let (before, snap) = (q.current().copied(), q.snapshot());
        let walk_forward: Vec<i32> = (0..3).filter_map(|_| q.next().copied()).collect();

        // «Новый запуск»: пустая очередь получает записанное состояние.
        let mut fresh = PlayQueue::with_seed(1);
        assert!(fresh.restore(snap));
        assert_eq!(fresh.current().copied(), before, "играет тот же трек");
        assert!(fresh.shuffle() && fresh.repeat() == RepeatMode::All, "режимы вернулись");
        let again: Vec<i32> = (0..3).filter_map(|_| fresh.next().copied()).collect();
        assert_eq!(again, walk_forward, "порядок перемешивания сохранился");
        assert!(fresh.prev().is_some(), "назад листать можно");
    }

    #[test]
    fn restore_rejects_inconsistent_snapshots_and_keeps_the_queue() {
        let mut q = queue_of(3);
        let good = q.snapshot();
        for bad in [
            QueueSnapshot { order: vec![0, 0, 1], ..good.clone() },
            QueueSnapshot { order: vec![0, 1], ..good.clone() },
            QueueSnapshot { order: vec![0, 1, 3], ..good.clone() },
            QueueSnapshot { pos: 3, ..good.clone() },
            QueueSnapshot { items: vec![], order: vec![], pos: 0, ..good.clone() },
        ] {
            assert!(!q.restore(bad));
            assert_eq!(q.len(), 3);
            assert_eq!(q.current(), Some(&1), "очередь не тронута");
        }
    }

    #[test]
    fn revision_grows_on_every_change_and_only_then() {
        let mut q = queue_of(3);
        let mut last = q.revision();
        let mut changed = |q: &PlayQueue<i32>, what: &str| {
            assert!(q.revision() > last, "{what}: ревизия должна вырасти");
            last = q.revision();
        };
        q.next();
        changed(&q, "next");
        q.prev();
        changed(&q, "prev");
        q.push(9);
        changed(&q, "push");
        q.set_shuffle(true);
        changed(&q, "shuffle");
        q.set_repeat(RepeatMode::One);
        changed(&q, "repeat");
        q.set(vec![1, 2], 0);
        changed(&q, "set");
        // Ничего не изменилось: нечего сохранять.
        q.set_repeat(RepeatMode::One);
        q.set_shuffle(true);
        q.peek_next();
        assert_eq!(q.revision(), last);
        // Конец очереди: `next` остаётся на месте и не считается изменением.
        let mut end = queue_of(1);
        let rev = end.revision();
        assert!(end.next().is_none());
        assert_eq!(end.revision(), rev);
    }

    #[test]
    fn prev_at_start_stays_on_first() {
        let mut q = queue_of(3);
        assert_eq!(q.prev(), Some(&1));
    }

    #[test]
    fn shuffle_keeps_current_and_plays_every_track_once() {
        let mut q = queue_of(10);
        q.next();
        q.next(); // сейчас играет 3
        q.set_shuffle(true);
        assert_eq!(q.current(), Some(&3)); // текущий не сменился

        let mut seen = vec![*q.current().unwrap()];
        while let Some(&x) = q.next() {
            seen.push(x);
        }
        seen.sort();
        assert_eq!(seen, (1..=10).collect::<Vec<_>>()); // каждый ровно по разу
    }

    #[test]
    fn unshuffle_restores_natural_order_at_current_track() {
        let mut q = queue_of(5);
        q.set_shuffle(true);
        let cur = *q.current().unwrap();
        q.set_shuffle(false);
        assert_eq!(q.current(), Some(&cur));
        assert_eq!(q.next(), (cur < 5).then_some(&(cur + 1))); // следом идёт соседний по номеру
    }

    #[test]
    fn upcoming_lists_what_next_would_play_without_moving() {
        for shuffle in [false, true] {
            let mut queue = PlayQueue::with_seed(7);
            queue.set((0..6).collect(), 2);
            queue.set_shuffle(shuffle);
            let (index, revision) = (queue.index(), queue.revision());
            let listed: Vec<i32> = queue.upcoming(10).into_iter().copied().collect();
            assert_eq!((queue.index(), queue.revision()), (index, revision), "список очередь не двигает");
            assert_eq!(listed.len(), 5 - index);
            let walked: Vec<i32> = std::iter::from_fn(|| queue.next().copied()).collect();
            assert_eq!(listed, walked, "shuffle {shuffle}: список совпадает с тем, что сыграет «следующий»");
        }
        let mut queue = queue_of(5);
        assert_eq!(queue.upcoming(2).len(), 2, "список обрезается по `limit`");
        queue.set(Vec::new(), 0);
        assert!(queue.upcoming(5).is_empty());
    }

    #[test]
    fn jump_to_upcoming_makes_that_item_current() {
        let mut queue = queue_of(5); // 1 2 3 4 5, играет 1
        assert_eq!(queue.jump_to_upcoming(2).copied(), Some(4));
        assert_eq!(queue.current().copied(), Some(4));
        assert_eq!(queue.upcoming(5).into_iter().copied().collect::<Vec<_>>(), [5]);
        let revision = queue.revision();
        assert!(queue.jump_to_upcoming(1).is_none(), "за концом очереди перехода нет");
        assert_eq!((queue.current().copied(), queue.revision()), (Some(4), revision), "неудачный переход ничего не меняет");
        assert!(PlayQueue::<i32>::new().jump_to_upcoming(0).is_none());
    }

    #[test]
    fn peek_next_matches_track_finished_without_moving() {
        for repeat in [RepeatMode::Off, RepeatMode::All, RepeatMode::One] {
            for shuffle in [false, true] {
                let mut q = queue_of(4);
                q.set_repeat(repeat);
                q.set_shuffle(shuffle);
                // Идём по всей очереди (и по кругу): подсказка всегда совпадает с тем,
                // что реально сыграет следующим, а сам просмотр очередь не двигает.
                for _ in 0..10 {
                    let current = q.current().copied();
                    let index = q.index();
                    let peeked = q.peek_next().copied();
                    assert_eq!(q.current().copied(), current);
                    assert_eq!(q.index(), index);
                    assert_eq!(q.track_finished().copied(), peeked, "{repeat:?} shuffle={shuffle}");
                    if peeked.is_none() {
                        break; // конец очереди при повторе Off
                    }
                }
            }
        }
    }

    #[test]
    fn peek_next_at_queue_end() {
        let mut q = queue_of(2);
        q.next(); // играет последний
        assert_eq!(q.peek_next(), None); // повтор Off: дальше ничего
        q.set_repeat(RepeatMode::All);
        assert_eq!(q.peek_next(), Some(&1)); // по кругу
        q.set_repeat(RepeatMode::One);
        assert_eq!(q.peek_next(), Some(&2)); // тот же трек
    }

    #[test]
    fn peek_next_on_empty_queue_is_none() {
        let q: PlayQueue<i32> = PlayQueue::with_seed(1);
        assert_eq!(q.peek_next(), None);
    }

    #[test]
    fn empty_queue_is_safe() {
        let mut q: PlayQueue<i32> = PlayQueue::with_seed(1);
        assert_eq!(q.current(), None);
        assert_eq!(q.next(), None);
        assert_eq!(q.prev(), None);
        assert_eq!(q.track_finished(), None);
    }
}
