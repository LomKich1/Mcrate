//! Дизайн Material 3 (Expressive): плотные тональные поверхности, крупные скругления,
//! роли цвета surface_container_* вместо теней-«высот».

use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Ui};

use super::{Surface, Theme, with_alpha};

pub fn paint_background(theme: &Theme, ui: &mut Ui, rect: egui::Rect) {
    if let Some(style) = &theme.settings.background {
        ui.painter().rect_filled(rect, 0.0, theme.palette.surface);
        crate::app_background::paint_published(ui.ctx(), ui.painter(), rect, style);
        return;
    }
    // Если включён Mica/Acrylic, фон не закрашиваем: системный материал виден сквозь окно.
    if theme.window_backdrop_active() {
        return;
    }
    ui.painter().rect_filled(rect, 0.0, theme.palette.surface);
}

/// Контейнер в стиле M3. Используется и как запасной вариант для Liquid Glass,
/// когда блюр выключен («уменьшить прозрачность»).
pub fn surface<R>(theme: &Theme, ui: &mut Ui, role: Surface, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = &theme.palette;
    let radius = CornerRadius::same(theme.pane_radius());

    let (fill, margin, stroke) = match role {
        // Навигация сливается с фоном (как в проводнике Windows 11); правая панель стоит на таком же фоне.
        // Поля по бокам тонкие: левая панель «Моя медиатека» занимает всю ширину рейки, отступ от края окна даёт `EDGE`.
        Surface::Rail => (Color32::TRANSPARENT, Margin::symmetric(2, 8), Stroke::NONE),
        // Без нижнего поля: у панели нет своей подложки, и поле выглядело бы так, будто она кончается выше контентной.
        Surface::SidePanel => (Color32::TRANSPARENT, Margin { left: 12, right: 12, top: 14, bottom: 0 }, Stroke::NONE),
        Surface::Content => {
            let fill = theme.pane_color(p.surface_container_low, p.surface_container_low);
            (fill, Margin::same(20), Stroke::NONE)
        }
        Surface::PlayerBar => (p.surface_container_high, Margin::symmetric(22, 12), Stroke::NONE),
        // «Сейчас играет»: одна карточка на всю контентную панель (углы те же, что у панели).
        // Тональная, но слегка просвечивает, чтобы фоновая аудиоволна была видна и в Material 3.
        // Отступы внутри задаёт экран сам, контура и тени нет: карточка и есть панель.
        Surface::Dialog => (with_alpha(p.surface_container_high, 224), Margin::ZERO, Stroke::NONE),
    };

    let mut frame = Frame::new().fill(fill).corner_radius(radius).inner_margin(margin).stroke(stroke);
    // Мягкую тень получает мини-плеер Material 3.
    let shadow = match role {
        // Тень выходит за плеер примерно на 12 px в стороны и 14 px вниз. Это меньше отступов (16 px) до краёв
        // контентной панели, поэтому на край панели она не ложится.
        Surface::PlayerBar if !theme.glass_active() => {
            Some(egui::Shadow { offset: [0, 2], blur: 24, spread: 0, color: Color32::from_black_alpha(if p.dark { 90 } else { 36 }) })
        }
        _ => None,
    };
    if let Some(shadow) = shadow {
        frame = frame.shadow(shadow);
    }

    frame
        .show(ui, |ui| {
            match role {
                // Рейка, правая панель и основная область занимают всё выделенное место.
                Surface::Rail | Surface::SidePanel | Surface::Content => ui.set_min_size(ui.available_size()),
                Surface::PlayerBar => ui.set_min_width(ui.available_width()),
                Surface::Dialog => {}
            }
            add(ui)
        })
        .inner
}
