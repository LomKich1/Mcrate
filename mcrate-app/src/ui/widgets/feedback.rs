//! Обратная связь пользователю: баннер ошибки и индикатор загрузки.

use super::loading_indicator::M3ELoadingIndicator;
use crate::theme::{ShapeRole, TextRole, Theme};
use egui::{Align2, CornerRadius, FontId, Frame, Margin, Response, Sense, Ui, vec2};

/// Ошибка в контейнере семантического цвета. В Liquid Glass остаётся прежний тихий текстовый стиль.
pub(crate) fn error_banner(ui: &mut Ui, theme: &Theme, message: &str) {
    let p = &theme.palette;
    if theme.glass_active() {
        ui.label(egui::RichText::new(message).size(13.0).color(p.error));
        return;
    }

    Frame::new()
        .fill(p.error_container)
        .corner_radius(CornerRadius::same(theme.shape_radius(ShapeRole::Medium)))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (badge, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                ui.painter().circle_filled(badge.center(), 9.0, p.error);
                ui.painter().text(badge.center(), Align2::CENTER_CENTER, "!", FontId::proportional(13.0), p.on_error);
                ui.add(
                    egui::Label::new(egui::RichText::new(message).size(theme.text_size(TextRole::BodySmall)).color(p.on_error_container))
                        .wrap(),
                );
            });
        });
}

/// Индикатор загрузки Material 3 Expressive (морфирующая последовательность из семи фигур), без подписей.
/// Тонкая обёртка над `M3ELoadingIndicator` (`widgets/loading_indicator/`): цвет `primary`, в обеих темах
/// одинаково; при «Уменьшить анимацию» фигура неподвижна. Сам просит перерисовку, пока виден.
pub(crate) fn loading_indicator(ui: &mut Ui, theme: &Theme, size: f32) -> Response {
    ui.add(M3ELoadingIndicator::new().size(size).color(theme.palette.primary).reduce_motion(theme.settings.reduce_motion))
}
