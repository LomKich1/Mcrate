//! Окно подтверждения опасного действия (удаление, очистка): затемнение, карточка с заголовком,
//! пояснением и двумя кнопками. Само ничего не удаляет: возвращает выбор, действие делает вызывающий.

use crate::theme::glass;
use crate::theme::{ShapeRole, TextRole, Theme};
use crate::ui::widgets::{ButtonKind, dialog_button};
use egui::{Align, Color32, Context, Frame, Layout, Margin, Modal, Popup, RichText, Sense, Shape, Ui, UiBuilder};

/// Ширина карточки диалога. Material 3 допускает 280-560 px; 340 хватает для двух строк пояснения.
const DIALOG_WIDTH: f32 = 340.0;
/// Внутренний отступ карточки по спецификации M3 (24 px со всех сторон).
const DIALOG_PADDING: i8 = 24;
/// Затемнение фона (scrim) Material 3: чёрный с прозрачностью 32 % (0.32 * 255 ≈ 82).
const SCRIM_ALPHA: u8 = 82;

/// Что показать в окне подтверждения.
pub(crate) struct ConfirmDialog<'a> {
    /// Ключ окна: у разных окон он разный, чтобы их состояние не смешивалось.
    pub key: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    /// Подпись кнопки, которая выполняет действие («Очистить»).
    pub confirm_label: &'a str,
}

/// Выбор пользователя в окне подтверждения.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DialogChoice {
    Confirm,
    Cancel,
}

/// Результат показа модального окна за один кадр.
pub(crate) struct ModalOutcome<R> {
    /// Что вернуло содержимое окна (`None`, пока ничего не выбрано).
    pub inner: Option<R>,
    /// Окно просят закрыть: клик по затемнению или Esc.
    pub dismissed: bool,
}

/// Карточка модального окна поверх всего приложения: затемнение, рамка по теме (Material 3 или Liquid Glass) и
/// ширина `width`. Все окна приложения (подтверждение, ввод названия, выбор плейлиста) строятся на ней, чтобы выглядеть
/// одинаково. `key` отличает окна друг от друга.
pub(crate) fn modal_card<R>(
    ctx: &Context,
    theme: &Theme,
    (key, width): (&str, f32),
    add: impl FnOnce(&mut Ui) -> Option<R>,
) -> ModalOutcome<R> {
    let frame = if theme.glass_active() { glass_frame() } else { m3_frame(theme) };
    let id = egui::Id::unique(("modal_card", key));
    let modal = Modal::new(id).frame(frame).backdrop_color(Color32::from_black_alpha(SCRIM_ALPHA)).show(ctx, |ui| {
        let slot = ui.painter().add(Shape::Noop);
        ui.set_width(width);
        let chosen = add(ui);
        if theme.glass_active() {
            let rect = ui.min_rect().expand(f32::from(DIALOG_PADDING));
            glass::paint_floating(ui, theme, slot, rect, glass::DIALOG_RADIUS);
        }
        chosen
    });
    let dismissed = modal.should_close();
    ModalOutcome { inner: modal.inner, dismissed }
}

/// Как `modal_card`, но прозрачностью окна (затемнение, карточка и содержимое сразу) управляет вызывающий: `fade` от 0 до 1.
/// У `egui::Modal` есть только быстрое проявление при показе, а погасить окно при закрытии он не умеет: оно пропадает
/// разом. Здесь окно не проявляется само (`fade_in(false)`), так что вызывающий ведёт `fade` в обе стороны и звать
/// функцию нужно, пока `fade` больше нуля. Остальное повторяет `Modal::show`: окно блокирует всё под собой, а закрыть
/// его просят щелчком по затемнению или Esc (`ModalOutcome::dismissed`).
pub(crate) fn fading_modal_card<R>(
    ctx: &Context,
    theme: &Theme,
    (key, width): (&str, f32),
    fade: f32,
    add: impl FnOnce(&mut Ui) -> Option<R>,
) -> ModalOutcome<R> {
    let frame = if theme.glass_active() { glass_frame() } else { m3_frame(theme) };
    fading_modal_frame(ctx, (key, fade), (frame, SCRIM_ALPHA), |ui| {
        let slot = ui.painter().add(Shape::Noop);
        ui.set_width(width);
        let chosen = add(ui);
        if theme.glass_active() {
            let rect = ui.min_rect().expand(f32::from(DIALOG_PADDING));
            glass::paint_floating(ui, theme, slot, rect, glass::DIALOG_RADIUS);
        }
        chosen
    })
}

/// Основа `fading_modal_card` со своей рамкой и затемнением `scrim` (0..=255): для окон, которым не подходит карточка по
/// теме (меню настроек со своим размером и видом). Правила те же: `fade` ведёт вызывающий, звать, пока он больше нуля.
pub(crate) fn fading_modal_frame<R>(
    ctx: &Context,
    (key, fade): (&str, f32),
    (frame, scrim): (Frame, u8),
    add: impl FnOnce(&mut Ui) -> Option<R>,
) -> ModalOutcome<R> {
    let area = Modal::default_area(egui::Id::unique(("fading_modal_card", key))).fade_in(false);
    let layer = area.layer();
    let is_top = ctx.memory_mut(|mem| {
        mem.set_modal_layer(layer);
        mem.top_modal_layer() == Some(layer)
    });
    let any_popup = Popup::is_any_open(ctx);
    let shown = area.show(ctx, |ui| {
        ui.multiply_opacity(fade);
        let bg_rect = ui.ctx().content_rect();
        let mut backdrop = ui.new_child(UiBuilder::new().sense(Sense::CLICK | Sense::DRAG).max_rect(bg_rect));
        backdrop.set_min_size(bg_rect.size());
        // То, что окно просит положить под затемнение (размытие у настроек).
        if let Some(underlay) = ui.ctx().data(|d| d.get_temp::<egui::Shape>(egui::Id::unique(("modal_underlay", key)))) {
            ui.painter().add(underlay);
        }
        ui.painter().rect_filled(bg_rect, 0.0, Color32::from_black_alpha(scrim));
        let backdrop_response = backdrop.response();
        // Рамка сама нажатия не ловит: без этой области щелчок по карточке уходил бы в затемнение и закрывал окно.
        let chosen = ui.scope_builder(UiBuilder::new().sense(Sense::CLICK | Sense::DRAG), |ui| frame.show(ui, add).inner).inner;
        (chosen, backdrop_response)
    });
    let (inner, backdrop) = shown.inner;
    let escape = || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let dismissed = backdrop.clicked() || shown.response.should_close() || (is_top && !any_popup && escape());
    ModalOutcome { inner, dismissed }
}

/// Показывает окно поверх всего приложения. `None`, пока пользователь ничего не выбрал;
/// клик по затемнению и Esc считаются отменой.
pub(crate) fn confirm_dialog(ctx: &Context, theme: &Theme, spec: &ConfirmDialog) -> Option<DialogChoice> {
    let out = modal_card(ctx, theme, (spec.key, DIALOG_WIDTH), |ui| dialog_body(ui, theme, spec));
    match out.inner {
        Some(choice) => Some(choice),
        None if out.dismissed => Some(DialogChoice::Cancel),
        None => None,
    }
}

/// Карточка Material 3: тональная поверхность с крупным скруглением.
fn m3_frame(theme: &Theme) -> Frame {
    Frame::new()
        .fill(theme.palette.surface_container_high)
        .corner_radius(theme.shape_radius(ShapeRole::ExtraLarge))
        .inner_margin(Margin::same(DIALOG_PADDING))
}

/// Карточка Liquid Glass: только отступы, само стекло рисует `modal_card` под содержимым.
fn glass_frame() -> Frame {
    Frame::new().corner_radius(glass::DIALOG_RADIUS as u8).inner_margin(Margin::same(DIALOG_PADDING))
}

/// Заголовок, пояснение и кнопки «Отмена» / действие (справа).
fn dialog_body(ui: &mut Ui, theme: &Theme, spec: &ConfirmDialog) -> Option<DialogChoice> {
    let p = &theme.palette;
    ui.label(RichText::new(spec.title).size(theme.text_size(TextRole::HeadlineSmall)).color(p.on_surface));
    ui.add_space(16.0);
    ui.add(egui::Label::new(RichText::new(spec.text).size(theme.text_size(TextRole::BodyMedium)).color(p.on_surface_variant)).wrap());
    ui.add_space(24.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        // В right_to_left первой рисуется самая правая кнопка.
        if dialog_button(ui, theme, spec.confirm_label, None, ButtonKind::Tonal).clicked() {
            return Some(DialogChoice::Confirm);
        }
        if dialog_button(ui, theme, "Отмена", None, ButtonKind::Plain).clicked() {
            return Some(DialogChoice::Cancel);
        }
        None
    })
    .inner
}
