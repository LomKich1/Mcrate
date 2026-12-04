//! Очередь воспроизведения на диске: после перезапуска плеер получает прежнюю очередь, и по ней можно листать
//! вперёд и назад, а не заново выбирать трек в списке.
//!
//! Файл `queue.txt`: первая строка `queue`, версия, позиция в порядке проигрывания, режим повтора (`0` выкл., `1` все,
//! `2` один) и перемешивание (`0` или `1`), через табуляцию. Вторая строка `order` и номера треков через запятую в
//! порядке проигрывания (при перемешивании он не равен порядку списка). Дальше одна строка на трек (формат
//! строки в `track_codec`), в порядке списка.
//!
//! Нечитаемая строка трека делает нечитаемой всю очередь: пропуск одной строки сдвинул бы номера в `order`,
//! и играли бы не те треки. Очередь без пары выбранного трека в этом случае не восстанавливается, и приложение
//! возвращается к последнему треку из истории.

use std::path::PathBuf;

use crate::Track;
use crate::track_codec::{decode_track, encode_track, save_or_log};

/// Версия формата. Файл другой версии не читается: лучше пустая очередь, чем неверно понятая.
const VERSION: u32 = 1;
/// Метка первой строки файла.
const HEAD: &str = "queue";
/// Метка второй строки файла.
const ORDER: &str = "order";

/// Очередь в виде, пригодном для записи. Режим повтора это число (см. описание файла): сам `RepeatMode`
/// живёт в `mcrate-audio`, а он зависит от этого крейта.
#[derive(Debug, Clone)]
pub struct SavedQueue {
    /// Треки в порядке списка.
    pub tracks: Vec<Track>,
    /// Порядок проигрывания: номера треков из `tracks`, каждый ровно один раз.
    pub order: Vec<usize>,
    /// Где сейчас внутри `order`.
    pub pos: usize,
    /// Режим повтора: 0 выкл., 1 все, 2 один.
    pub repeat: u8,
    pub shuffle: bool,
}

impl SavedQueue {
    /// Трек, который стоит в очереди «сейчас».
    pub fn current(&self) -> Option<&Track> {
        self.order.get(self.pos).and_then(|&i| self.tracks.get(i))
    }

    /// Согласованы ли части: порядок это перестановка номеров треков, позиция внутри, режим известен.
    fn is_valid(&self) -> bool {
        let n = self.tracks.len();
        if n == 0 || self.order.len() != n || self.pos >= n || self.repeat > 2 {
            return false;
        }
        let mut seen = vec![false; n];
        self.order.iter().all(|&i| i < n && !std::mem::replace(&mut seen[i], true))
    }
}

/// Файл очереди. Копируется (путь), чтобы им мог пользоваться поток движка.
#[derive(Debug, Clone)]
pub struct QueueStore {
    /// Куда сохранять; `None` = сохранение выключено (нет папки приложения, или тест).
    path: Option<PathBuf>,
}

impl QueueStore {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self { path }
    }

    /// Читает очередь. `None`: файла нет, он испорчен или очередь в нём пуста.
    pub fn load(&self) -> Option<SavedQueue> {
        let text = std::fs::read_to_string(self.path.as_ref()?).ok()?;
        parse(&text)
    }

    /// Записывает очередь целиком (временный файл и переименование: сбой не оставит половину).
    /// Ошибку только печатает: очередь в памяти из-за неё не теряется.
    pub fn save(&self, queue: &SavedQueue) {
        save_or_log(&self.path, "очередь воспроизведения", &serialize(queue));
    }
}

fn serialize(queue: &SavedQueue) -> String {
    let order: Vec<String> = queue.order.iter().map(usize::to_string).collect();
    let mut out = format!("{HEAD}\t{VERSION}\t{}\t{}\t{}\n{ORDER}\t{}\n", queue.pos, queue.repeat, u8::from(queue.shuffle), order.join(","));
    for track in &queue.tracks {
        out.push_str(&encode_track(track));
        out.push('\n');
    }
    out
}

/// Очередь из текста файла; `None`, если что-то не сошлось (см. описание модуля).
fn parse(text: &str) -> Option<SavedQueue> {
    let mut lines = text.lines();
    let mut head = lines.next()?.split('\t');
    if head.next()? != HEAD || head.next()?.parse::<u32>().ok()? != VERSION {
        return None;
    }
    let pos = head.next()?.parse().ok()?;
    let repeat = head.next()?.parse().ok()?;
    let shuffle = match head.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let order_line = lines.next()?.strip_prefix(ORDER)?.strip_prefix('\t')?;
    let order = order_line.split(',').map(|n| n.parse().ok()).collect::<Option<Vec<usize>>>()?;
    let tracks = lines.filter(|line| !line.is_empty()).map(decode_track).collect::<Option<Vec<Track>>>()?;
    let queue = SavedQueue { tracks, order, pos, repeat, shuffle };
    queue.is_valid().then_some(queue)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderKind;
    use crate::track_codec::tests::{cleanup, temp_file, track};

    fn sample() -> SavedQueue {
        SavedQueue {
            tracks: vec![track("a", ProviderKind::Local), track("b", ProviderKind::SoundCloud), track("c", ProviderKind::Local)],
            order: vec![2, 0, 1],
            pos: 1,
            repeat: 1,
            shuffle: true,
        }
    }

    #[test]
    fn queue_survives_a_restart_with_order_position_and_modes() {
        let path = temp_file("queue", "roundtrip");
        let store = QueueStore::new(Some(path.clone()));
        store.save(&sample());
        let loaded = QueueStore::new(Some(path.clone())).load().expect("очередь читается");
        // `Track` не сравнивается напрямую, поэтому сверяем записанный вид.
        assert_eq!(serialize(&loaded), serialize(&sample()));
        assert_eq!((loaded.order.clone(), loaded.pos, loaded.repeat, loaded.shuffle), (vec![2, 0, 1], 1, 1, true));
        assert_eq!(loaded.current().map(|t| t.id.as_str()), Some("a"), "позиция 1 в порядке [2, 0, 1] это трек 0");
        cleanup(&path);
    }

    #[test]
    fn special_characters_in_tracks_roundtrip() {
        let mut queue = sample();
        queue.tracks[0].title = "Строка\nс\tтабом и запятой, да".into();
        let loaded = parse(&serialize(&queue)).expect("читается");
        assert_eq!(loaded.tracks[0].title, queue.tracks[0].title);
    }

    #[test]
    fn missing_file_or_memory_only_store_gives_nothing() {
        assert!(QueueStore::new(None).load().is_none());
        assert!(QueueStore::new(Some(temp_file("queue", "missing"))).load().is_none());
        QueueStore::new(None).save(&sample()); // без пути молча ничего не пишет
    }

    #[test]
    fn broken_track_line_rejects_the_whole_queue() {
        let text = serialize(&sample()).replace("soundcloud", "неизвестный-сервис");
        assert!(parse(&text).is_none(), "пропуск строки сдвинул бы номера порядка");
    }

    #[test]
    fn inconsistent_files_are_rejected() {
        let good = serialize(&sample());
        assert!(parse(&good).is_some());
        assert!(parse(&good.replacen("queue\t1\t1\t", "queue\t1\t3\t", 1)).is_none(), "позиция за пределами");
        assert!(parse(&good.replacen("2,0,1", "2,2,1", 1)).is_none(), "повтор номера в порядке");
        assert!(parse(&good.replacen("2,0,1", "2,0,7", 1)).is_none(), "номер вне списка");
        assert!(parse(&good.replacen("queue\t1\t", "queue\t2\t", 1)).is_none(), "чужая версия");
        assert!(parse(&good.replacen("\t1\t1\n", "\t9\t1\n", 1)).is_none(), "неизвестный режим повтора");
        assert!(parse("").is_none());
        assert!(parse("queue\t1\t0\t0\t0\norder\t\n").is_none(), "пустая очередь не восстанавливается");
    }
}
