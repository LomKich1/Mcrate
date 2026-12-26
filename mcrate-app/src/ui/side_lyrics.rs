//! Содержимое карточки текста в правой панели.

use egui::{Id, RichText, Sense, Ui, vec2};
use mcrate_lyrics::{Lyrics, LyricsTextKind, TimedLyricLine};

use super::lyrics_scroll::{LyricsScroll, lyrics_scroll};
use crate::controller::LyricsStatus;
use crate::theme::Theme;

/// Сколько строк обычного текста видно в свёрнутой карточке.
const PREVIEW_LINES: usize = 3;
/// Высота области синхронного текста: свёрнутая и развёрнутая карточка.
const SYNCED_PREVIEW_H: f32 = 150.0;
const SYNCED_OPEN_H: f32 = 400.0;
/// Размер активной строки синхронного текста.
const SYNCED_SIZE: f32 = 20.0;
/// Отступ текущей фразы от верха области: место под её увеличение.
const SYNCED_ANCHOR: f32 = 14.0;
/// Размер строки текста.
const LINE_SIZE: f32 = 15.0;
/// Размер служебного сообщения.
const NOTE_SIZE: f32 = 13.0;

/// Вид строки карточки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LineKind {
    Text,
    /// Сообщение о состоянии, а не слова песни.
    Note,
}

/// Одна строка карточки.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct CardLine<'a> {
    pub(super) text: &'a str,
    pub(super) kind: LineKind,
}

/// Всё, из чего складывается содержимое карточки.
pub(super) struct CardInput<'a> {
    pub(super) status: &'a LyricsStatus,
    pub(super) lyrics: Option<&'a Lyrics>,
    pub(super) timed: &'a [TimedLyricLine],
    pub(super) position_ms: u64,
    /// Различает треки, чтобы прокрутка не переезжала с одного на другой.
    pub(super) track_id: &'a str,
}

/// Содержимое карточки.
pub(super) enum CardBody<'a> {
    Lines(Vec<CardLine<'a>>),
    /// Синхронный текст с анимацией.
    Synced(LyricsScroll<'a>),
}

fn note(text: &str) -> CardBody<'_> {
    CardBody::Lines(vec![CardLine { text, kind: LineKind::Note }])
}

/// Что показать; `open`: развёрнута ли карточка.
pub(super) fn card_body<'a>(source: &CardInput<'a>, open: bool) -> CardBody<'a> {
    match source.status {
        LyricsStatus::Idle | LyricsStatus::Loading => return note("Ищем текст…"),
        LyricsStatus::NotFound => return note("Текст не найден"),
        LyricsStatus::MissingMetadata => return note("Для поиска нужны название и исполнитель"),
        LyricsStatus::Unavailable => return note("Нет доступных источников текстов"),
        LyricsStatus::Error(_) => return note("Не удалось загрузить текст"),
        LyricsStatus::Loaded => {}
    }
    let Some(lyrics) = source.lyrics else { return note("Текст не получен") };
    if lyrics.instrumental {
        return note("Инструментальная композиция");
    }
    if !source.timed.is_empty() {
        return CardBody::Synced(LyricsScroll {
            id: Id::unique(("side_lyrics_scroll", source.track_id)),
            lines: source.timed,
            position_ms: source.position_ms,
            font_size: SYNCED_SIZE,
            anchor: SYNCED_ANCHOR,
        });
    }
    let limit = if open { usize::MAX } else { PREVIEW_LINES };
    let text = lyrics.text(LyricsTextKind::Plain).unwrap_or_default();
    let lines: Vec<_> = text
        .lines()
        .filter(|line| open || !line.trim().is_empty())
        .take(limit)
        .map(|text| CardLine { text, kind: LineKind::Text })
        .collect();
    if lines.is_empty() { note("Источник вернул пустой текст") } else { CardBody::Lines(lines) }
}

/// `grown`: доля разворота карточки 0..=1.
pub(super) fn paint_card_body(ui: &mut Ui, theme: &Theme, body: CardBody<'_>, grown: f32) {
    let lines = match body {
        CardBody::Synced(view) => {
            let height = SYNCED_PREVIEW_H + (SYNCED_OPEN_H - SYNCED_PREVIEW_H) * grown;
            let size = vec2(ui.available_width(), height);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            lyrics_scroll(ui, theme, rect, view);
            return;
        }
        CardBody::Lines(lines) => lines,
    };
    let p = &theme.palette;
    for line in lines {
        let text = RichText::new(line.text);
        ui.label(match line.kind {
            LineKind::Text => text.size(LINE_SIZE).color(p.on_surface_variant),
            LineKind::Note => text.size(NOTE_SIZE).color(p.on_surface_variant),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_text_is_reported_as_a_note() {
        let source = CardInput {
            status: &LyricsStatus::NotFound,
            lyrics: None,
            timed: &[],
            position_ms: 0,
            track_id: "1",
        };
        let body = card_body(&source, false);
        assert!(matches!(body, CardBody::Lines(l) if l[0].kind == LineKind::Note));
    }
}
