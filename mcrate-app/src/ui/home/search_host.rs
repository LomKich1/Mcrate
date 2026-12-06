//! Слой под шапкой главной: обычная главная или результаты поиска, смена между ними и сброс поиска.
//! Сами результаты рисует `search_results.rs`, анимацию смены ведёт `search_swap.rs`.

use egui::{Rect, Sense, Ui, UiBuilder, vec2};

use super::search_swap::{Body, Frame, Pose};
use crate::app::{McrateApp, View};
use crate::theme::Theme;

impl McrateApp {
    /// Двигает смену главной и результатов поиска и говорит, что рисовать в этом кадре.
    pub(super) fn home_swap_step(&mut self, theme: &Theme) -> Frame {
        // Решает запрос движка, а не поля: в пределах кадра заголовок и список согласованы.
        let want = if self.ctl.find.query().is_empty() { Body::Home } else { Body::Search };
        self.search_swap.step(want, self.frame_time, !theme.settings.reduce_motion)
    }

    /// Всё под шапкой: главная или результаты поиска. Между ними смена с анимацией (`search_swap.rs`):
    /// уходящий слой растворяется и опускается, приходящий проявляется и поднимается снизу.
    pub(super) fn home_body(&mut self, ui: &mut Ui, theme: &Theme, frame: Frame) {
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

    /// Полностью сбрасывает поиск главной: поле, запрос движка и анимацию смены слоёв. Вызывается, когда пользователь ушёл
    /// с главной на другой экран: вернувшись, он видит обычную главную, а не старые результаты. Состояние смены сбрасываем
    /// тоже, иначе при возврате главная «въезжала» бы анимацией из результатов.
    pub(crate) fn reset_home_search(&mut self) {
        self.home_query.clear();
        self.ctl.find.submit("");
        self.search_swap = Default::default();
    }

    /// Нужно ли сбросить поиск: главная уже не на экране (ни текущая, ни уходящая во время перехода), а поиск остался.
    /// «Сейчас играет» не в счёт: это панель поверх экрана, из неё возвращаются туда же, где были.
    pub(crate) fn home_search_is_stale(&self) -> bool {
        let left_home = self.view != View::Home && self.view != View::NowPlaying;
        let settled = self.transition.is_none() && self.shown_view == self.view;
        let has_search = !self.home_query.is_empty() || !self.ctl.find.query().is_empty();
        left_home && settled && has_search
    }
}
