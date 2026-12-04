//! Перевод очереди между видом движка (`QueueSnapshot<Track>`) и видом для файла (`SavedQueue` из `mcrate-core`).
//! Режим повтора в файле это число: `RepeatMode` живёт здесь, а `mcrate-core` от этого крейта не зависит.

use mcrate_core::{SavedQueue, Track};

use crate::{QueueSnapshot, RepeatMode};

fn repeat_code(mode: RepeatMode) -> u8 {
    match mode {
        RepeatMode::Off => 0,
        RepeatMode::All => 1,
        RepeatMode::One => 2,
    }
}

/// Неизвестное число читается как «повтор выключен»: испорченный режим не должен ломать восстановление.
fn repeat_from_code(code: u8) -> RepeatMode {
    match code {
        1 => RepeatMode::All,
        2 => RepeatMode::One,
        _ => RepeatMode::Off,
    }
}

/// Очередь движка в вид для записи на диск.
pub(crate) fn to_saved(snap: QueueSnapshot<Track>) -> SavedQueue {
    SavedQueue { tracks: snap.items, order: snap.order, pos: snap.pos, repeat: repeat_code(snap.repeat), shuffle: snap.shuffle }
}

/// Прочитанную с диска очередь в вид для движка.
pub(crate) fn from_saved(saved: SavedQueue) -> QueueSnapshot<Track> {
    QueueSnapshot { items: saved.tracks, order: saved.order, pos: saved.pos, repeat: repeat_from_code(saved.repeat), shuffle: saved.shuffle }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlayQueue;

    fn track(id: &str) -> Track {
        Track { id: id.into(), title: id.into(), ..Default::default() }
    }

    #[test]
    fn every_repeat_mode_survives_the_conversion() {
        for mode in [RepeatMode::Off, RepeatMode::All, RepeatMode::One] {
            assert_eq!(repeat_from_code(repeat_code(mode)), mode);
        }
        assert_eq!(repeat_from_code(99), RepeatMode::Off);
    }

    #[test]
    fn queue_goes_to_disk_form_and_back_unchanged() {
        let mut queue = PlayQueue::with_seed(5);
        queue.set(vec![track("a"), track("b"), track("c"), track("d")], 1);
        queue.set_shuffle(true);
        queue.set_repeat(RepeatMode::One);
        queue.next();
        let expected = queue.current().map(|t| t.id.clone());

        let restored = from_saved(to_saved(queue.snapshot()));
        let mut fresh = PlayQueue::with_seed(1);
        assert!(fresh.restore(restored));
        assert_eq!(fresh.current().map(|t| t.id.clone()), expected);
        assert_eq!((fresh.shuffle(), fresh.repeat(), fresh.len()), (true, RepeatMode::One, 4));
    }
}
