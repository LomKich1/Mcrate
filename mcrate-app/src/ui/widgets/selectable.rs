//! Выделение мышью текста, который нарисован готовой раскладкой (`Galley`), а не виджетом `Label`.
//!
//! Обычные `Label` egui делает выделяемыми сам: двойной щелчок выбирает слово, тройной строку, протяжка мышью
//! диапазон, Ctrl+C копирует (меню «Копировать» не нужно). Текст, который мы рисуем через `painter`, этого не умеет,
//! потому что у него нет области, реагирующей на мышь. Эта функция даёт её: кладёт под текст невидимую область
//! и отдаёт его в то же состояние выделения, что и `Label`, поэтому выделение идёт и через границы разных текстов.
//!
//! Делать выделяемым стоит только пассивный текст (сведения, название играющего трека). Подписи кнопок, строк-переходов,
//! карточек и строк треков выделять нельзя: протяжка по ним стала бы спорить с нажатием.

use egui::text_selection::LabelSelectionState;
use egui::{Color32, Galley, Id, Pos2, Rect, Response, Sense, Stroke, Ui, UiBuilder};
use std::sync::Arc;

/// Где и как показать выделяемый текст.
pub(crate) struct SelectableText {
    /// Постоянный номер текста (`Id::unique`): по нему egui помнит, что выделено. Свой у каждого текста на экране.
    pub id: Id,
    /// Левый верхний угол раскладки.
    pub pos: Pos2,
    pub color: Color32,
    /// Куда обрезать текст и область выделения (края плашки). Без обрезки: `ui.clip_rect()`.
    pub clip: Rect,
}

/// Рисует `galley` и делает его выделяемым. Возвращает ответ области под текстом.
pub(crate) fn selectable_galley(ui: &mut Ui, spec: SelectableText, galley: Arc<Galley>) -> Response {
    let clip = spec.clip.intersect(ui.clip_rect());
    // Дочерний `Ui` нужен только ради обрезки: ничего не занимает в родителе, не сдвигает его курсор.
    let mut child = ui.new_child(UiBuilder::new().max_rect(clip));
    child.set_clip_rect(clip);
    let rect = Rect::from_min_size(spec.pos, galley.size()).intersect(clip);
    // Как у `Label`: тянуть можно, на Tab фокус не берём.
    let sense = Sense::click_and_drag() - Sense::FOCUSABLE;
    let response = child.interact(rect, spec.id, sense);
    LabelSelectionState::label_text_selection(&child, &response, spec.pos, galley, spec.color, Stroke::NONE);
    response
}
