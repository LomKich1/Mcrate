//! Импорт на ПК. Разделяем чтение, поиск и запись: до подтверждения можно
//! поменять каталог или закрыть окно без изменений в медиатеке.

use egui::{Align, Context, Id, Label, Layout, RichText, ScrollArea, TextEdit, Ui};
use mcrate_core::import::{CONFIDENT_SCORE, IMPORT_MAX_ENTRIES, ImportEntry, ImportStop};
use mcrate_core::{Playlists, ProviderKind, Track};
use mcrate_providers::import::{CatalogLink, FILE_EXTENSIONS, from_track};

use crate::app::{McrateApp, View};
use crate::controller::import::{Job, Source, Summary};
use crate::controller::provider_label;
use crate::icons::Icon;
use crate::theme::{TextRole, Theme};
use crate::ui::components::{NAME_MAX_CHARS, modal_card};
use crate::ui::settings::controls::{hint_text, segmented_choice};
use crate::ui::widgets::{ButtonKind, dialog_button, error_banner, loading_indicator};

/// Максимальная ширина карточки и место под внешние отступы окна.
const WIDTH: f32 = 520.0;
const MARGIN: f32 = 64.0;
/// Интервал между разделами карточки.
const GAP: f32 = 12.0;
/// Размер индикатора в строке прогресса.
const SPINNER: f32 = 24.0;
/// Ограничение высоты отчёта; снизу остаётся место для выбора плейлиста и подтверждения.
const REPORT_HEIGHT: f32 = 240.0;
const REPORT_CONTROLS: f32 = 340.0;
/// Полноценные каталоги и поиск среди файлов, уже добавленных в Mcrate.
const TARGETS: [ProviderKind; 3] = [ProviderKind::YoutubeMusic, ProviderKind::SoundCloud, ProviderKind::Local];

/// Модальное окно с независимым заданием поиска. Закрытие отменяет и сетевой запрос.
#[derive(Default)]
pub(crate) struct ImportDialog {
    source: Option<Source>,
    link: String,
    target: usize,
    job: Option<Job>,
    review: Option<Review>,
    error: Option<&'static str>,
    name: String,
    playlist: Option<u64>,
}

struct Review {
    summary: Summary,
    selected: Vec<bool>,
}

enum Action {
    File,
    Search,
    Back,
    Save,
    Close,
}

impl McrateApp {
    /// Обрабатываем нажатия только в основном проходе, после модального окна настроек.
    pub(crate) fn show_import_dialog(&mut self, ctx: &Context, theme: &Theme) {
        let Some(mut dialog) = self.import_dialog.take() else { return };
        dialog.poll();
        let width = WIDTH.min(ctx.content_rect().width() - MARGIN);
        let out = modal_card(ctx, theme, ("import_tracks", width), |ui| dialog.body(ui, theme, &self.ctl.playlists));
        if out.dismissed {
            return;
        }
        match out.inner {
            Some(Action::Close) => return,
            Some(Action::File) => dialog.choose_file(),
            Some(Action::Back) => {
                dialog.job = None;
                dialog.review = None;
                dialog.error = None;
            }
            Some(Action::Search) => {
                let job = dialog.input().and_then(|s| self.ctl.start_import(s, TARGETS[dialog.target]));
                match job {
                    Ok(job) => {
                        dialog.job = Some(job);
                        dialog.error = None;
                    }
                    Err(err) => dialog.error = Some(err),
                }
            }
            Some(Action::Save) => {
                if let Some((id, added)) = dialog.save(&mut self.ctl.playlists) {
                    self.close_home_search();
                    self.settings_menu = None;
                    self.open_playlist = Some(id);
                    self.view = View::CollectionPlaylist;
                    self.ctl.status = Some(format!("Добавлено треков: {added}"));
                    return;
                }
                dialog.error = Some("Не удалось добавить треки. Проверьте плейлист");
            }
            None => {}
        }
        self.import_dialog = Some(dialog);
    }
}

impl ImportDialog {
    /// У трека из выдачи уже есть имя и автор — повторно запрашивать их у сервиса не нужно.
    pub(super) fn for_track(track: &Track) -> Self {
        Self { source: Some(Source::Entry(from_track(track))), name: "Импорт".into(), ..Default::default() }
    }

    fn choose_file(&mut self) {
        if let Some(path) = rfd::FileDialog::new().add_filter("Списки треков", FILE_EXTENSIONS).pick_file() {
            self.name = path.file_stem().unwrap_or_default().to_string_lossy().chars().take(NAME_MAX_CHARS).collect();
            self.source = Some(Source::File(path));
            self.link.clear();
            self.error = None;
        }
    }

    fn input(&mut self) -> Result<Source, &'static str> {
        if let Some(source) = &self.source {
            return Ok(source.clone());
        }
        let link = CatalogLink::parse(&self.link).ok_or("Проверьте ссылку: нужен полный адрес с https://. Для Spotify выберите файл")?;
        self.name = format!("Импорт · {}", provider_label(link.kind()));
        Ok(Source::Link(link))
    }

    fn poll(&mut self) {
        let Some(outcome) = self.job.as_mut().and_then(Job::poll) else { return };
        self.job = None;
        match outcome {
            Ok(summary) => {
                let selected = summary.report.matches.iter().map(|m| m.score >= CONFIDENT_SCORE).collect();
                self.review = Some(Review { summary, selected });
            }
            Err(message) => self.error = Some(message),
        }
    }

    fn save(&self, playlists: &mut Playlists) -> Option<(u64, usize)> {
        let review = self.review.as_ref()?;
        let tracks: Vec<_> = review
            .summary
            .report
            .matches
            .iter()
            .zip(&review.selected)
            .filter(|(_, selected)| **selected)
            .map(|(m, _)| m.track.clone())
            .collect();
        if tracks.is_empty() {
            return None;
        }
        if let Some(id) = self.playlist {
            Some((id, playlists.append_tracks(id, &tracks)?))
        } else {
            Some((playlists.create_with(&self.name, &tracks)?, tracks.len()))
        }
    }

    fn body(&mut self, ui: &mut Ui, theme: &Theme, playlists: &Playlists) -> Option<Action> {
        ui.label(RichText::new("Импорт треков").size(theme.text_size(TextRole::HeadlineSmall)).color(theme.palette.on_surface));
        ui.add_space(GAP);
        if let Some(error) = self.error {
            error_banner(ui, theme, error);
        }
        if let Some(job) = &self.job {
            // При выключенной анимации индикатор статичен, но сообщения задачи всё равно нужно забирать.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            ui.horizontal(|ui| {
                loading_indicator(ui, theme, SPINNER);
                let message = job.progress.map_or_else(
                    || "Читаем список…".to_string(),
                    |p| format!("{}: {} из {} · найдено {}", provider_label(TARGETS[self.target]), p.done, p.total, p.found),
                );
                ui.label(message);
            });
            return dialog_button(ui, theme, "Остановить", None, ButtonKind::Plain).clicked().then_some(Action::Back);
        }
        if let Some(review) = &mut self.review {
            review.show(ui, theme);
            let count = review.selected.iter().filter(|b| **b).count();
            if !review.selected.is_empty() {
                destination(ui, playlists, &mut self.playlist, &mut self.name);
            }
            let enabled = count > 0 && (self.playlist.is_some() || !self.name.trim().is_empty());
            return footer(ui, theme, &format!("Добавить ({count})"), enabled, Action::Save);
        }
        self.setup(ui, theme)
    }

    fn setup(&mut self, ui: &mut Ui, theme: &Theme) -> Option<Action> {
        if let Some(source) = &self.source {
            let description = match source {
                Source::File(path) => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                Source::Entry(entry) => entry_label(entry),
                Source::Link(link) => provider_label(link.kind()).to_owned(),
            };
            ui.add(Label::new(description).truncate());
            if dialog_button(ui, theme, "Другой источник", None, ButtonKind::Plain).clicked() {
                self.source = None;
                self.error = None;
            }
        } else {
            hint_text(ui, theme, "Трек или плейлист Яндекс Музыки и Deezer либо трек VK. Для Яндекса и VK нужен токен в «Интеграциях».");
            ui.add(TextEdit::singleline(&mut self.link).hint_text("https://…").desired_width(f32::INFINITY));
            if dialog_button(ui, theme, "Выбрать файл", Some(Icon::Folder), ButtonKind::Tonal).clicked() {
                return Some(Action::File);
            }
            hint_text(ui, theme, "CSV, TSV, TXT, M3U, M3U8 или JSON Spotify. Плейлисты из одного файла объединятся в один список.");
        }
        ui.add_space(GAP);
        ui.label("Где искать совпадения");
        segmented_choice(ui, theme, Id::unique("import_catalog"), ui.available_width(), &TARGETS.map(provider_label), &mut self.target);
        if TARGETS[self.target] != ProviderKind::Local {
            hint_text(ui, theme, "Выбранный сервис получит названия треков и имена исполнителей для поиска.");
        }
        footer(ui, theme, "Найти", self.source.is_some() || !self.link.trim().is_empty(), Action::Search)
    }
}

fn destination(ui: &mut Ui, playlists: &Playlists, id: &mut Option<u64>, name: &mut String) {
    ui.add_space(GAP);
    let selected = id.and_then(|id| playlists.get(id)).map_or("Новый плейлист", |p| p.name.as_str());
    egui::ComboBox::from_id_salt("import_playlist").width(ui.available_width()).selected_text(selected).show_ui(ui, |ui| {
        ui.selectable_value(id, None, "Новый плейлист");
        for playlist in playlists.list().iter().filter(|p| p.remote.is_none()) {
            ui.selectable_value(id, Some(playlist.id), &playlist.name);
        }
    });
    if id.is_none() {
        ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY).hint_text("Название плейлиста").char_limit(NAME_MAX_CHARS));
    }
}

fn footer(ui: &mut Ui, theme: &Theme, label: &str, enabled: bool, action: Action) -> Option<Action> {
    ui.add_space(GAP);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui.add_enabled_ui(enabled, |ui| dialog_button(ui, theme, label, None, ButtonKind::Filled).clicked()).inner {
            return Some(action);
        }
        if matches!(action, Action::Save) && dialog_button(ui, theme, "Назад", None, ButtonKind::Plain).clicked() {
            return Some(Action::Back);
        }
        dialog_button(ui, theme, "Отмена", None, ButtonKind::Plain).clicked().then_some(Action::Close)
    })
    .inner
}

fn entry_label(e: &ImportEntry) -> String {
    e.artist.as_ref().map_or_else(|| e.title.clone(), |a| format!("{a} — {}", e.title))
}

impl Review {
    fn show(&mut self, ui: &mut Ui, theme: &Theme) {
        let r = &self.summary.report;
        ui.label(format!(
            "Найдено: {} · Не найдено: {} · Повторы: {} · Ошибки: {}",
            r.matches.len(),
            r.not_found.len(),
            r.duplicates,
            r.failed.len()
        ));
        if self.summary.truncated {
            ui.label(format!("Взяты первые {IMPORT_MAX_ENTRIES} записей"));
        }
        if self.summary.skipped > 0 {
            ui.label(format!("Пропущено при чтении: {}", self.summary.skipped));
        }
        if let Some(stop) = r.stopped {
            let why = match stop {
                ImportStop::NotAuthorized => "Требуется вход в сервис поиска",
                ImportStop::Unavailable => "Поиск недоступен",
                ImportStop::TooManyFailures => "Поиск остановлен после нескольких ошибок",
                ImportStop::Cancelled => "Поиск остановлен",
            };
            error_banner(ui, theme, &format!("{why}. Осталось: {}", r.remaining.len()));
        }
        if !self.selected.is_empty() {
            ui.horizontal(|ui| {
                let mut all = self.selected.iter().all(|v| *v);
                if ui.checkbox(&mut all, "Выбрать все").changed() {
                    self.selected.fill(all);
                }
                ui.label(RichText::new("? — проверьте совпадение").color(theme.palette.on_surface_variant));
            });
        }
        self.comparisons(ui);
    }

    /// Сравнение исходной записи и результата — не список воспроизведения. Разворачиваем только видимые строки.
    fn comparisons(&mut self, ui: &mut Ui) {
        let r = &self.summary.report;
        let height = (ui.ctx().content_rect().height() - REPORT_CONTROLS).clamp(SPINNER, REPORT_HEIGHT);
        let rows = r.matches.len() + r.not_found.len() + r.failed.len();
        let row_h = ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().button_padding.y * 2.0);
        ScrollArea::vertical().max_height(height).show_rows(ui, row_h, rows, |ui, range| {
            for i in range {
                ui.allocate_ui(egui::vec2(ui.available_width(), row_h), |ui| {
                    if let Some(m) = r.matches.get(i) {
                        let flag = if m.score < CONFIDENT_SCORE { "? " } else { "" };
                        let text = format!("{flag}{} → {} — {}", entry_label(&m.entry), m.track.artists.join(", "), m.track.title);
                        ui.scope(|ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            ui.checkbox(&mut self.selected[i], &text).on_hover_text(text);
                        });
                    } else if let Some(e) = r.not_found.get(i - r.matches.len()) {
                        ui.add(Label::new(format!("Не найдено: {}", entry_label(e))).truncate());
                    } else {
                        let failure = &r.failed[i - r.matches.len() - r.not_found.len()];
                        ui.add(Label::new(format!("Ошибка поиска: {}", entry_label(&failure.entry))).truncate());
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Design, GraphicsSettings};
    use mcrate_core::import::{ImportMatch, ImportReport};

    fn review() -> Review {
        let matches = ["a", "b", "c"]
            .into_iter()
            .map(|id| {
                let track = Track { id: id.into(), title: id.into(), artists: vec!["Исполнитель".into()], ..Default::default() };
                ImportMatch { entry: from_track(&track), track, score: 1.0 }
            })
            .collect();
        let report = ImportReport { matches, ..Default::default() };
        Review { summary: Summary { report, skipped: 0, truncated: false }, selected: vec![true, false, true] }
    }

    #[test]
    fn import_saves_only_checked_matches_and_existing_playlist_is_idempotent() {
        let mut playlists = Playlists::open(None);
        let mut dialog = ImportDialog { name: "Список".into(), review: Some(review()), ..Default::default() };
        let (id, added) = dialog.save(&mut playlists).unwrap();
        assert_eq!(added, 2);
        assert_eq!(playlists.get(id).unwrap().tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        dialog.playlist = Some(id);
        assert_eq!(dialog.save(&mut playlists), Some((id, 0)));
        dialog.playlist = None;
        dialog.review.as_mut().unwrap().selected.fill(false);
        assert!(dialog.save(&mut playlists).is_none());
        assert_eq!(playlists.list().len(), 1);
    }

    #[test]
    fn import_setup_and_review_render_in_both_themes_without_committing() {
        for design in [Design::Material3, Design::LiquidGlass] {
            let theme = Theme::new(&GraphicsSettings { design, ..Default::default() });
            let ctx = Context::default();
            let playlists = Playlists::open(None);
            let mut dialog = ImportDialog::default();
            for review in [None, Some(review())] {
                dialog.review = review;
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    ui.set_width(WIDTH);
                    assert!(dialog.body(ui, &theme, &playlists).is_none());
                });
                output.textures_delta.clear();
            }
            assert!(playlists.list().is_empty());
        }
    }
}
