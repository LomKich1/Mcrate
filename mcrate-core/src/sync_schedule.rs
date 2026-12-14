//! Расписание повторных сверок с аккаунтами сервисов (лайки, плейлисты). Чистая логика без сети и часов:
//! время приходит параметром, поэтому всё проверяется тестами.
//!
//! Раньше сверка шла один раз после входа, и всё, что менялось на сайте за время работы приложения, до следующего
//! запуска не доходило. Теперь она повторяется, а после неудачи пробует снова всё реже: сервис, который отказывает
//! (капча, сеть), не получает град запросов, ведь каждая сверка читает весь список лайков.

use std::time::{Duration, Instant};

/// Как часто сверять, пока всё в порядке. Не чаще: сверка читает лайки целиком, у людей их тысячи (десятки запросов).
pub const SYNC_INTERVAL: Duration = Duration::from_secs(10 * 60);
/// Первая пауза после неудачи; каждая следующая вдвое дольше, но не дольше `SYNC_INTERVAL`.
pub const RETRY_BASE: Duration = Duration::from_secs(60);

/// Когда сверять в следующий раз.
#[derive(Debug, Default, Clone)]
pub struct SyncSchedule {
    /// `None`: ничего не назначено (нет входа, или сверка идёт и сама назначит следующую).
    next_at: Option<Instant>,
    /// Сколько сверок подряд закончились неудачей.
    failures: u32,
}

impl SyncSchedule {
    /// Сверка закончилась в момент `now`: `ok` назначает следующую через `SYNC_INTERVAL`, неудача через нарастающую паузу.
    pub fn finished(&mut self, now: Instant, ok: bool) {
        if ok {
            self.failures = 0;
        } else {
            self.failures = self.failures.saturating_add(1);
        }
        self.next_at = Some(now + self.delay());
    }

    /// Пора ли сверять. Если пора, назначение снимается: следующее поставит `finished`, когда эта сверка закончится.
    pub fn take_due(&mut self, now: Instant) -> bool {
        let due = self.next_at.is_some_and(|at| now >= at);
        if due {
            self.next_at = None;
        }
        due
    }

    /// Через сколько проснуться, чтобы не пропустить назначенную сверку (`None`: ничего не назначено).
    pub fn wake_in(&self, now: Instant) -> Option<Duration> {
        self.next_at.map(|at| at.saturating_duration_since(now))
    }

    /// Вышли из всех аккаунтов: назначенное теряет смысл, а счёт неудач начинается заново.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Сколько ждать до следующей сверки при нынешнем счёте неудач.
    fn delay(&self) -> Duration {
        match self.failures {
            0 => SYNC_INTERVAL,
            n => RETRY_BASE.saturating_mul(1u32 << (n - 1).min(16)).min(SYNC_INTERVAL),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_due_until_a_sync_has_finished() {
        let mut s = SyncSchedule::default();
        let t = Instant::now();
        assert!(!s.take_due(t) && s.wake_in(t).is_none());
    }

    #[test]
    fn success_repeats_after_the_interval_and_due_is_taken_once() {
        let mut s = SyncSchedule::default();
        let t = Instant::now();
        s.finished(t, true);
        assert!(!s.take_due(t + SYNC_INTERVAL - Duration::from_secs(1)));
        assert_eq!(s.wake_in(t), Some(SYNC_INTERVAL));
        assert!(s.take_due(t + SYNC_INTERVAL));
        assert!(!s.take_due(t + SYNC_INTERVAL), "назначение снято: следующее поставит конец сверки");
    }

    #[test]
    fn failures_back_off_up_to_the_interval_and_success_resets_the_count() {
        let mut s = SyncSchedule::default();
        let t = Instant::now();
        let mut waits = Vec::new();
        for _ in 0..6 {
            s.finished(t, false);
            waits.push(s.wake_in(t).unwrap().as_secs());
        }
        assert_eq!(waits, [60, 120, 240, 480, 600, 600]);
        s.finished(t, true);
        s.finished(t, false);
        assert_eq!(s.wake_in(t).unwrap().as_secs(), 60, "после успеха счёт неудач начинается заново");
    }

    #[test]
    fn reset_forgets_everything() {
        let mut s = SyncSchedule::default();
        let t = Instant::now();
        s.finished(t, false);
        s.reset();
        assert!(s.wake_in(t).is_none());
        s.finished(t, false);
        assert_eq!(s.wake_in(t).unwrap().as_secs(), 60);
    }
}
