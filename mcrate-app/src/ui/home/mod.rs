//! Главная. Сверху поиск и «Моя волна» с анимированной волной из точек.
//! Пока в поле поиска есть текст, вместо волны и полок показаны результаты (`search_results.rs`).
//! Material 3: сверху горизонтальная полка исполнителей, ниже «Быстрый выбор» слева и «Мои треки» справа.
//! Liquid Glass сохраняет прежние горизонтальные полки со стрелками и список ниже.
//!
//! Блоков «Для вас», «Новые релизы» и настоящего чарта здесь нет: у ядра пока нет подборок, обложек и истории.
//! Когда они появятся, это ещё одна полка через `shelf`.
//! В настройках волну можно заменить «звуковой топографией» (`ui/topography.rs`): линии высот на всём фоне главной.
//! Волна (`wave_block.rs`, расчёт в `ui/wave.rs`) живёт всегда (в паузе медленно дрейфует), реагирует на воспроизведение,
//! смену трека, прогресс, курсор и клики. В настройках доступно уменьшение движения. Высота, яркость и скорость лент
//! следуют за настоящим спектром из аудиодвижка (`Controller::visualizer`, 128 полос); на паузе спектр игнорируется.

mod dashboard;
mod media_card;
mod search_results;
mod search_swap;
mod shelf;
mod shelves;
mod wave_block;

use crate::app::{McrateApp, View};
use crate::icons::Icon;
use crate::settings::HomeVisual;
use crate::theme::{TextRole, Theme};
use crate::ui::components::screen_title;
use crate::ui::layout::{TRACK_LIST_MAX_WIDTH, pane_scroll, scroll_end_padding};
use crate::ui::widgets::{ButtonKind, pill_button, search_bar_fixed};
use egui::{FontId, Key, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder, vec2};

use search_swap::{Body, Frame, Pose};

pub(crate) use search_swap::SearchSwap;

/// Заголовок и подпись обычной главной. По их ширине держится колонка заголовка и во время поиска.
const WAVE_TITLE: (&str, &str) = ("Моя волна", "Ваша музыка вперемешку");
/// Заголовок и подпись, пока показаны результаты поиска.
const SEARCH_TITLE: (&str, &str) = ("Поиск", "Свои файлы и сервисы");

impl McrateApp {
    pub(crate) fn home_view(&mut self, ui: &mut Ui, theme: &Theme) {
        let bleed = self.bleed;
        // «Звуковая топография» вместо волны: линии на всей области страницы, под содержимым.
        let topography = theme.settings.home_visual == HomeVisual::Topography;
        if topography {
            let pane = bleed.expand(ui.available_rect_before_wrap());
            self.home_topography(ui, theme, pane);
        }
        // Прокрутка растянута до краёв панели: полоса прокрутки лежит на самом краю, а карточки
        // и заголовки уходят под край, а не режутся в отступе от него (см. `pane_scroll`).
        pane_scroll(ui, bleed, ScrollArea::vertical().auto_shrink([false, false]), |area, ui| {
            area.show(ui, |ui| {
                self.home_header(ui, theme);
                ui.add_space(18.0);
                self.home_body(ui, theme);
                scroll_end_padding(ui, self.bottom_inset);
            })
        });
    }

    /// Всё под шапкой: главная или результаты поиска. Между ними смена с анимацией (`search_swap.rs`):
    /// уходящий слой растворяется и опускается, приходящий проявляется и поднимается снизу.
    fn home_body(&mut self, ui: &mut Ui, theme: &Theme) {
        // Решает запрос движка, а не поля: в пределах кадра заголовок и список согласованы.
        let want = if self.ctl.find.query().is_empty() { Body::Home } else { Body::Search };
        let frame = self.search_swap.step(want, self.frame_time, !theme.settings.reduce_motion);
        let rect = ui.available_rect_before_wrap();

        // Слоёв ВСЕГДА два слота (нижний: уходящий или пустой; верхний: текущий или приходящий), как в `transition::host`:
        // от числа созданных слоёв зависят автоматические id виджетов, и они не должны прыгать при смене.
        let height = match frame {
            Frame::Still(body) => {
                ui.skip_ahead_auto_ids(1);
                self.home_body_layer(ui, theme, rect, body, Pose::REST)
            }
            Frame::Swapping { out, inc } => {
                ui.ctx().request_repaint(); // пока идёт смена, перерисовываем каждый кадр
                let out_height = self.home_body_layer(ui, theme, rect, out.0, out.1);
                // «Щит» поверх уходящего слоя: клики достаются ему, а не кнопкам под ним.
                let shield = Rect::from_min_size(rect.min, vec2(rect.width(), out_height));
                ui.interact(shield, ui.scope_id().with("search_swap_shield"), Sense::click_and_drag());
                let inc_height = self.home_body_layer(ui, theme, rect, inc.0, inc.1);
                // Пока слои перекрываются, места отводим по большему: прокрутка не дёргается посередине смены.
                out_height.max(inc_height)
            }
        };
        ui.advance_cursor_after_rect(Rect::from_min_size(rect.min, vec2(rect.width(), height)));
    }

    /// Один слой тела главной, сдвинутый вниз на `pose.dy` и с прозрачностью `pose.alpha`. Возвращает его высоту.
    fn home_body_layer(&mut self, ui: &mut Ui, theme: &Theme, rect: Rect, body: Body, pose: Pose) -> f32 {
        // Слой прозрачнее одного шага 8-битного канала не виден: не тратим на него кадр (номер id занимаем).
        if pose.alpha < 1.0 / 255.0 {
            ui.skip_ahead_auto_ids(1);
            return 0.0;
        }
        let mut child = ui.new_child(
            UiBuilder::new().id_salt(("home_body", body as u8)).max_rect(rect.translate(vec2(0.0, pose.dy))).layout(*ui.layout()),
        );
        // `multiply_opacity`, не `set_opacity`: второй затирает прозрачность родителя, и fade перехода между экранами пропадал бы.
        child.multiply_opacity(pose.alpha);
        match body {
            Body::Home => self.home_content(&mut child, theme),
            Body::Search => self.home_search_results(&mut child, theme),
        }
        child.min_rect().height()
    }

    /// Заголовок и поиск в одной строке.
    fn home_header(&mut self, ui: &mut Ui, theme: &Theme) {
        let (title, subtitle) = if self.ctl.find.query().is_empty() { WAVE_TITLE } else { SEARCH_TITLE };
        let title_w = (ui.available_width() * 0.45).min(360.0);
        let min_w = text_pair_width(ui, theme, WAVE_TITLE).min(title_w);
        // Поле стоит ровно в колонке списка треков (её рисует `home_search_results` по тем же правилам).
        let avail = ui.available_rect_before_wrap();
        let column_w = avail.width().min(TRACK_LIST_MAX_WIDTH);
        let (column_left, column_right) = (avail.center().x - column_w / 2.0, avail.center().x + column_w / 2.0);
        let search = ui
            .horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_max_width(title_w);
                    // Не уже обычного заголовка: поле поиска не прыгает, когда подписи меняются.
                    ui.set_min_width(min_w);
                    screen_title(ui, theme, title, subtitle);
                });
                ui.add_space(16.0);
                // На узком окне колонка начинается левее конца заголовка: тогда поле идёт сразу за ним.
                let start = ui.cursor().left();
                let left = column_left.max(start);
                ui.add_space(left - start);
                search_bar_fixed(ui, theme, &mut self.home_query, "Поиск по названию и исполнителю", (column_right - left).max(160.0))
            })
            .inner;
        // Enter: не ждать паузы в наборе. Во втором проходе Liquid Glass нажатий клавиш нет.
        if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.ctl.find.submit(&self.home_query);
        }
        // Esc в поле: закрыть поиск, как в браузере. egui снимает фокус с поля по Esc сам, а `InputGuard`
        // (ui/shortcuts.rs) не даёт тому же Esc уйти ещё и «назад» по истории.
        if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.close_home_search();
        }
    }

    /// Закрывает поиск главной: чистит поле и запрос движка, на экране снова волна и полки.
    /// `true`, если поиск был открыт (тогда «назад» и Esc на этом закончились, см. `run_shortcut`).
    pub(crate) fn close_home_search(&mut self) -> bool {
        if self.view != View::Home || (self.home_query.is_empty() && self.ctl.find.query().is_empty()) {
            return false;
        }
        self.home_query.clear();
        self.ctl.find.submit("");
        true
    }

    /// Обычное содержимое главной: волна и полки.
    fn home_content(&mut self, ui: &mut Ui, theme: &Theme) {
        // При «звуковой топографии» волны нет: линии уже нарисованы фоном в `home_view`.
        if theme.settings.home_visual == HomeVisual::Wave {
            self.home_wave(ui, theme);
        }

        if self.ctl.library.is_empty() {
            ui.add_space(24.0);
            self.home_empty(ui, theme);
        } else {
            ui.add_space(28.0);
            if theme.glass_active() {
                // Liquid Glass сохраняет прежние горизонтальные полки и количество карточек.
                self.home_quick(ui, theme);
                ui.add_space(28.0);
                self.home_artists(ui, theme);
                ui.add_space(28.0);
                self.home_chart(ui, theme);
            } else {
                // Material 3: полка исполнителей стоит над двухколоночным блоком.
                self.home_artists(ui, theme);
                ui.add_space(28.0);
                // Полноширинные карточки «Быстрый выбор» и «Мои треки».
                self.home_m3_dashboard(ui, theme);
            }
        }
    }

    /// Пустая библиотека: подсказка вместо полок.
    fn home_empty(&mut self, ui: &mut Ui, theme: &Theme) {
        let p = &theme.palette;
        ui.label(RichText::new("Здесь пока пусто").size(theme.text_size(TextRole::TitleLarge)).strong());
        ui.add_space(4.0);
        ui.label(RichText::new("Перетащите файлы в окно или добавьте музыку в «Библиотека → Локальная коллекция».").color(p.on_surface_variant));
        ui.add_space(12.0);
        if pill_button(ui, theme, "Добавить музыку", Some(Icon::Plus), ButtonKind::Filled).clicked() {
            self.view = View::Library;
        }
    }
}

/// Ширина самой длинной строки из заголовка и подписи в том размере, в каком их рисует `screen_title`.
fn text_pair_width(ui: &Ui, theme: &Theme, (title, subtitle): (&str, &str)) -> f32 {
    let width = |text: &str, role| {
        let font = FontId::proportional(theme.text_size(role));
        ui.painter().layout_no_wrap(text.to_owned(), font, theme.palette.on_surface).size().x
    };
    width(title, TextRole::DisplaySmall).max(width(subtitle, TextRole::LabelLarge))
}
