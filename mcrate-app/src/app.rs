//! Главный тип приложения и раскладка окна.
//!
//! Раскладка (как в проводнике Windows 11): слева навигация, справа основная область
//! со скруглёнными углами, снизу плавающая панель плеера.

use std::cell::Cell;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use eframe::egui::{self, Frame, Margin, Rect, Sense, UiBuilder};
use mcrate_audio::{PlaybackSettings, Volume};
use mcrate_core::Track;
use mcrate_providers::SearchScope;

use crate::controller::Controller;
use crate::icons;
use crate::media_keys::MediaKeys;
use crate::occlusion::OcclusionWatch;
use crate::settings::{Design, GraphicsSettings, PREFS_KEY, PaneFill, Preferences, STORAGE_KEY, ThemePreset, WindowBackdrop};
use crate::single_instance::SingleInstance;
use crate::theme::{Surface, Theme, glass, with_alpha};
use crate::tray::Tray;
use crate::ui::autoscroll::AutoScroll;
use crate::ui::column_resize;
use crate::ui::layout::Bleed;
use crate::ui::nav_history::{NavHistory, Place};
use crate::ui::now_playing::NowPlayingState;
use crate::ui::pager::Pager;
use crate::ui::side_extra::NowKey;
use crate::ui::side_panel::{SidePage, SideTab};
use crate::ui::transition::ViewTransition;
use crate::ui::tray_menu::OpenTrayMenu;
use crate::ui::window_layout::{
    EDGE, GLASS_PAGE_PAD, M3_CONTENT_INSET, PANE_HALF_GAP, RAIL_COMPACT_BELOW, TOP_BAR_H, bottom_inset, content_pane_rect, glass_page_rect,
    glass_rail_rect, mini_bar_rect, rail_target, side_panel_rect, side_panel_target,
};
use crate::{fonts, platform};

/// Какой экран открыт.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Home,
    /// «Понравившиеся». Свои списки (этот, «Скачанные», плейлисты, «Локальная коллекция») открываются из левой панели.
    CollectionLiked,
    /// Один плейлист (какой именно, хранит `McrateApp::open_playlist`).
    CollectionPlaylist,
    CollectionDownloaded,
    /// Подборка или микс с главной (какой именно, хранит `McrateApp::open_mix`).
    CollectionMix,
    /// Экран автора (какой именно, хранит `McrateApp::open_artist`).
    Artist,
    /// Альбом или плейлист сервиса, из которого трек (какой именно, хранит `McrateApp::open_album`).
    TrackCollection,
    /// «Локальная коллекция»: свои файлы (подэкран раздела «Библиотека»).
    Library,
    NowPlaying,
}

impl View {
    /// Порядок экранов в меню сверху вниз. От него зависит направление анимации перехода
    /// (см. ui/transition.rs): к большему номеру экран выезжает справа, к меньшему слева.
    /// Новые экраны вставляем сюда в том порядке, в каком они стоят в меню.
    pub fn order(self) -> u8 {
        match self {
            View::Home => 0,
            // Свои списки идут сразу за главной: «внутрь» = вправо, «назад» = влево.
            View::CollectionLiked => 2,
            View::CollectionPlaylist => 5,
            View::CollectionMix => 8,
            View::CollectionDownloaded => 6,
            View::Library => 7,
            // Альбом и автор открываются из любого места, поэтому стоят после раздела: «вглубь» = вправо.
            View::TrackCollection => 9,
            View::Artist => 10,
            View::NowPlaying => 11,
        }
    }
}

/// Ширины боковых колонок окна в этом кадре: рейка слева и правая панель справа (обе анимируются).
#[derive(Clone, Copy)]
struct ShellWidths {
    /// Ширина левой рейки (вместе с отступами).
    rail: f32,
    /// Рейка узкая: пункты только с иконками.
    compact: bool,
    /// Ширина правой колонки (вместе с отступами); 0, когда панели нет.
    side: f32,
}

pub struct McrateApp {
    pub settings: GraphicsSettings,
    /// Общие настройки (язык, уведомления, качество звука...). Не влияют на тему.
    pub prefs: Preferences,
    applied: Option<GraphicsSettings>,          // какие настройки уже применены к egui
    applied_playback: Option<PlaybackSettings>, // какие настройки воспроизведения уже отправлены движку
    pub theme: Theme,
    glass: egui_glass::GlassContext, // стекло: обои + живой фон (преломляет то, что лежит под панелями)
    wallpaper_key: Option<(ThemePreset, [u8; 3], bool)>, // для какой темы уже загружены обои
    wallpaper_tex: Option<egui::TextureId>, // текстура обоев (нужна странице живого фона)
    test_backdrop: bool,             // вместо страницы показан тестовый фон (см. `glass::test_background`)
    /// Сколько пикселей снизу закрыто плавающей панелью плеера (0 вне Liquid Glass).
    /// Экраны добавляют столько пустого места в конец прокручиваемого содержимого.
    pub bottom_inset: f32,
    /// Что показывает правая панель: играющий трек или список (очередь, недавно прослушанное).
    pub(crate) side_mode: crate::ui::side_panel::SidePanelMode,
    /// Листание правой панели между «Сейчас играет» и списками.
    pub(crate) side_page: Pager<SidePage>,
    /// Листание вкладок списков («Очередь» и «Недавно прослушано»).
    pub(crate) side_tab: Pager<SideTab>,
    /// Листание играющего трека в очереди. `None`, пока вкладка очереди не открыта.
    pub(crate) side_now: Option<Pager<NowKey>>,
    /// Открыто ли окно «Об исполнителе» из правой панели.
    pub(crate) side_artist_dialog: bool,
    /// Сколько отступа лежит между страницей и краями панели с каждой стороны (см. `Bleed`).
    /// Экраны растягивают прокрутку на это значение (`pane_scroll`), чтобы содержимое и полоса
    /// прокрутки доходили до краёв панели.
    pub bleed: Bleed,
    /// Размытый фон за окном настроек.
    pub(crate) blur: crate::ui::backdrop_blur::BackdropBlur,
    pub backdrop_error: Option<String>,
    /// Какой графический API (DX12, Vulkan...) реально работает. Показывается в настройках:
    /// для Mica/Acrylic нужен Dx12.
    pub gpu_backend: String,

    pub ctl: Controller,
    pub view: View,
    /// Открытый раздел меню настроек (`None`: меню закрыто). Меню это окно поверх приложения, а не экран.
    pub settings_menu: Option<crate::ui::settings::SettingsSection>,
    /// Экран, который показан (или к которому идёт переход). Сравнивается с `view`,
    /// чтобы заметить смену экрана и запустить анимацию (см. ui/transition.rs).
    pub shown_view: View,
    /// Экран, с которого открыли «Сейчас играет» стрелкой в мини-плеере (туда же возвращает закрытие).
    pub view_before_np: View,
    pub transition: Option<ViewTransition>,
    /// Время кадра основного контекста (секунды). Страница живого фона рисуется ещё раз в закадровом
    /// контексте со своими часами; чтобы переход экранов шёл в такт и там, время берём отсюда.
    pub frame_time: f64,
    pub(crate) search_menu: crate::ui::search_menu::SearchMenu,
    /// Смена разделов на экране артиста (слайд под вкладками, см. `ui/artist_swap.rs`).
    pub(crate) artist_swap: crate::ui::artist_swap::ArtistSwap,
    /// Номера посещений экранов: по ним прокрутка каждый раз начинается сверху (см. `ui/scroll_visits.rs`).
    pub(crate) scroll_visits: crate::ui::scroll_visits::ScrollVisits,
    /// Состояние левой панели «Моя медиатека»: плашка-фильтр, поиск, порядок списка.
    pub(crate) library: crate::ui::library_entries::PanelState,
    pub filtered: Vec<Track>,
    /// Какой сервис выбран вкладкой на экране «Понравившиеся» (`All` = все лайки).
    pub(crate) liked_scope: SearchScope,
    /// Вкладка, по которой щёлкнули в этом кадре. Отрисовка читает приложение через `&self`, поэтому клик кладётся сюда,
    /// а применяет его `refresh_filter` в начале следующего кадра.
    pub(crate) liked_scope_pick: Cell<Option<SearchScope>>,
    pub(crate) filter_key: Option<(usize, View)>,
    pub(crate) seek_preview: crate::ui::player_bar::SeekPreview,
    pub(crate) player_slide: crate::ui::player_bar::TrackSlide,
    /// Переключение обложки и текста на экране «Сейчас играет».
    pub np: NowPlayingState,
    /// Всплывающее сообщение над мини-плеером (`ui/toast.rs`).
    pub(crate) toast: crate::ui::toast::ToastState,
    /// Окно ручного восстановления авторизации SoundCloud.
    pub(crate) robot_token_dialog: bool,
    /// Нажали «Синхронизировать»: страницы стекла рисуются дважды за кадр, поэтому кнопка лишь ставит отметку, а действие выполняет `ui`.
    pub(crate) sync_requested: std::cell::Cell<bool>,
    /// Временный ввод секрета; очищается после входа или отмены.
    pub(crate) robot_token_text: String,
    /// Закрывать окно только после успешного входа, инициированного из этого окна.
    pub(crate) robot_token_sign_in_pending: bool,
    /// Открытое меню действий трека («три точки» в строке списка), см. `ui/track_menu.rs`.
    pub track_menu: Option<crate::ui::track_menu::OpenTrackMenu>,
    /// Открытое окно плейлистов (выбор плейлиста для трека, создание, переименование, удаление), см. `ui/playlists.rs`.
    pub playlist_dialog: Option<crate::ui::playlists::PlaylistDialog>,
    /// Импорт открывается поверх настроек или поиска, не внутри двойного прохода стекла.
    pub import_dialog: Option<crate::ui::import::ImportDialog>,
    /// Какой плейлист открыт на экране `View::CollectionPlaylist`.
    pub open_playlist: Option<u64>,
    /// Копия открытой подборки: пересчёт ленты не меняет список под курсором.
    pub(crate) open_mix: Option<mcrate_core::Mix>,
    /// Своя картинка фона и окно её настройки.
    pub(crate) background: crate::app_background::AppBackground,
    /// Открытое «Поделиться» или ожидание ссылки.
    pub(crate) share: Option<crate::ui::Share>,
    /// Какой автор открыт на экране `View::Artist`.
    pub open_artist: Option<mcrate_core::ArtistRef>,
    /// Выбранная вкладка страницы автора (состояние представления, не данные движка).
    pub(crate) artist_section: crate::ui::artist::ArtistSection,
    /// Какой альбом или плейлист сервиса открыт на экране `View::TrackCollection`.
    pub open_album: Option<mcrate_core::AlbumRef>,
    /// История экранов для кнопок мыши «Назад»/«Вперёд», Alt+стрелок и Esc (см. `ui/nav_history.rs`, `ui/shortcuts.rs`).
    pub nav: NavHistory,
    #[cfg(windows)]
    smtc: Option<crate::smtc::Smtc>,
    /// Глобальные медиаклавиши на случай, если системная панель воспроизведения недоступна.
    pub media_keys: Option<MediaKeys>,
    /// Было ли в конце прошлого кадра в фокусе текстовое поле (нужно Esc: egui снимает фокус до нашего кода).
    pub text_focused_last_frame: bool,
    /// Прокрутка зажатием средней кнопки мыши (`ui/autoscroll.rs`).
    pub autoscroll: AutoScroll,
    /// Иконка в трее (`None`: не Windows или Windows не дала её создать). См. `background.rs`.
    pub tray: Option<Tray>,
    /// Открытое меню иконки в трее (`ui/tray_menu.rs`).
    pub tray_menu: Option<OpenTrayMenu>,
    /// Окно сейчас скрыто в трей (интерфейс не рисуется, работает только `App::logic`).
    pub hidden_to_tray: bool,
    /// При полном перекрытии ограничиваем частоту обновления, сохраняя содержимое для DWM.
    pub occlusion: OcclusionWatch,
    /// Пользователь выбрал «Выход» в меню иконки: закрытие окна больше не прячет его в трей.
    pub quitting: bool,
    /// Повторные запуски приложения и их пути (`single_instance.rs`; `None`: не Windows).
    pub relaunches: Option<Receiver<Vec<std::path::PathBuf>>>,
}

impl McrateApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open_paths: Vec<std::path::PathBuf>, instance: SingleInstance) -> Self {
        // Сохранённые настройки (если есть) или значения по умолчанию.
        let mut settings: GraphicsSettings = cc.storage.and_then(|s| eframe::get_value(s, STORAGE_KEY)).unwrap_or_default();

        let prefs: Preferences = cc.storage.and_then(|s| eframe::get_value(s, PREFS_KEY)).unwrap_or_default();

        // Зажатая кнопка, пункт или трек срабатывает при отпускании, сколько бы её ни держали (по умолчанию egui
        // считает кликом только нажатие короче 0,8 с). Если курсор ушёл с элемента, клика по-прежнему нет.
        cc.egui_ctx.options_mut(|o| o.input_options.max_click_duration = f64::INFINITY);

        let render_state = cc.wgpu_render_state.clone().expect("нужен рендерер wgpu (Renderer::Wgpu)");
        let gpu_backend = format!("{:?}", render_state.adapter.get_info().backend);
        // Регистрируем отдельный GPU-проход Thanos в том же egui-wgpu renderer.
        crate::ui::thanos::init_gpu(&render_state);
        // GlassContext = egui_glass::init + LiveBackdrop одним вызовом (1 = без MSAA, как у eframe).
        let glass = egui_glass::GlassContext::new(&cc.egui_ctx, &render_state, 1).expect("не удалось запустить egui_glass");

        let blur = crate::ui::backdrop_blur::BackdropBlur::new(&render_state);
        if let Some(font) = &mut settings.custom_font {
            font.load();
        }
        Self::install_fonts(&glass, &blur, &settings);

        let mut ctl = Controller::new();
        // Обложки: окно перерисуется, когда картинка догрузится (без этого она появилась бы только после движения мыши).
        if let Some(hub) = ctl.covers() {
            let ctx = cc.egui_ctx.clone();
            hub.set_repaint(move || ctx.request_repaint());
            crate::ui::widgets::install_cover_hub(hub);
        }
        ctl.restore_volume(Volume::restore(prefs.volume, prefs.volume_before_mute));
        if !open_paths.is_empty() {
            ctl.add_paths(&open_paths); // файлы/папки из командной строки («Открыть с помощью»)
        }

        // RegisterHotKey перехватывает медиаклавиши у SMTC: слушаем только один источник.
        #[cfg(windows)]
        let smtc = crate::smtc::Smtc::new(cc);
        #[cfg(windows)]
        let media_keys = if smtc.is_none() { MediaKeys::new(&cc.egui_ctx) } else { None };
        #[cfg(not(windows))]
        let media_keys = MediaKeys::new(&cc.egui_ctx);

        Self {
            theme: Theme::new(&settings),
            settings,
            prefs,
            applied: None,
            applied_playback: None,
            glass,
            wallpaper_key: None,
            wallpaper_tex: None,
            test_backdrop: false,
            bottom_inset: 0.0,
            side_mode: Default::default(),
            side_page: Pager::new(SidePage::NowPlaying),
            side_tab: Pager::new(SideTab::Queue),
            side_now: None,
            side_artist_dialog: false,
            bleed: Bleed::default(),
            blur,
            backdrop_error: None,
            gpu_backend,
            ctl,
            view: View::Home,
            shown_view: View::Home,
            view_before_np: View::Home,
            transition: None,
            frame_time: 0.0,
            search_menu: Default::default(),
            artist_swap: Default::default(),
            scroll_visits: Default::default(),
            library: Default::default(),
            filtered: Vec::new(),
            liked_scope: SearchScope::All,
            liked_scope_pick: Cell::new(None),
            filter_key: None,
            seek_preview: Default::default(),
            player_slide: Default::default(),
            np: NowPlayingState::default(),
            toast: Default::default(),
            robot_token_dialog: false,
            sync_requested: std::cell::Cell::new(false),
            robot_token_text: String::new(),
            robot_token_sign_in_pending: false,
            track_menu: None,
            playlist_dialog: None,
            import_dialog: None,
            open_playlist: None,
            open_mix: None,
            background: Default::default(),
            share: None,
            open_artist: None,
            artist_section: crate::ui::artist::ArtistSection::default(),
            open_album: None,
            nav: NavHistory::new(Place::at(View::Home)),
            #[cfg(windows)]
            smtc,
            media_keys,
            text_focused_last_frame: false,
            autoscroll: AutoScroll::default(),
            tray: Tray::new(&cc.egui_ctx),
            tray_menu: None,
            hidden_to_tray: false,
            occlusion: OcclusionWatch::new(),
            quitting: false,
            relaunches: instance.listen(&cc.egui_ctx),
            settings_menu: None,
        }
    }

    /// Рисует один экран. Единственное место, где экраны сопоставлены с `View`:
    /// им пользуется `view_host` (ui/transition.rs), в том числе во время анимации перехода.
    pub fn draw_view(&mut self, ui: &mut egui::Ui, theme: &Theme, view: View) {
        // Области прокрутки экрана сверяют с этим номером, открыт ли он заново (тогда встают наверх).
        crate::ui::scroll_visits::set_scope(ui.ctx(), self.scroll_visits.epoch(view));
        match view {
            View::Home => self.home_view(ui, theme),
            View::CollectionLiked => self.collection_liked_view(ui, theme),
            View::CollectionPlaylist => self.collection_playlist_view(ui, theme),
            View::CollectionDownloaded => self.collection_downloaded_view(ui, theme),
            View::CollectionMix => self.collection_mix_view(ui, theme),
            View::Library => self.library_view(ui, theme),
            View::Artist => self.artist_view(ui, theme),
            View::TrackCollection => self.album_view(ui, theme),
            View::NowPlaying => self.now_playing_view(ui, theme),
        }
    }

    /// Текст и иконки должны совпадать в окне, за стеклом и под размытием меню.
    fn install_fonts(glass: &egui_glass::GlassContext, blur: &crate::ui::backdrop_blur::BackdropBlur, settings: &GraphicsSettings) {
        let mut font_defs = fonts::definitions(settings.custom_font.as_ref());
        icons::add_to_definitions(&mut font_defs);
        blur.set_fonts(font_defs.clone());
        glass.set_fonts(font_defs);
    }

    /// Если настройки изменились, пересобираем тему и применяем побочные эффекты.
    fn sync_theme(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let revision = self.background.revision;
        if !self.background.update(ctx, self.settings.background.as_ref()) {
            self.settings.background = None;
        }
        if revision != self.background.revision {
            self.wallpaper_key = None;
        }
        if self.applied.as_ref() == Some(&self.settings) {
            return;
        }
        // У обеих тем общие шрифты. При первом применении они уже установлены в `new`.
        if self.applied.as_ref().is_some_and(|a| a.custom_font != self.settings.custom_font) {
            Self::install_fonts(&self.glass, &self.blur, &self.settings);
        }
        self.theme = Theme::new(&self.settings);
        self.theme.apply(ctx);

        // Обои для стекла зависят от палитры и своей картинки.
        let key = self.settings.palette_key();
        if self.settings.design == Design::LiquidGlass && self.wallpaper_key != Some(key) {
            let test = glass::test_background(); // только для скриншотов в отладочной сборке
            self.test_backdrop = test.is_some();
            let own = self.settings.background.and_then(|style| self.background.glass_image(&style));
            let img = test.or(own).unwrap_or_else(|| glass::wallpaper(&self.theme.palette));
            // Старая текстура освобождается сама; новый id рисуем со следующего кадра.
            self.wallpaper_tex = self.glass.set_backdrop(&img).ok();
            self.wallpaper_key = Some(key);
        }

        let backdrop_changed = self.applied.as_ref().map(|a| a.window_backdrop) != Some(self.settings.window_backdrop);
        if backdrop_changed {
            self.backdrop_error = platform::apply_window_backdrop(frame, self.settings.window_backdrop).err();
        }

        // Заголовок окна в цвет темы (поверх системной тёмной/светлой темы ниже).
        let pal = &self.theme.palette;
        let _ = platform::apply_title_bar(
            frame,
            [pal.surface.r(), pal.surface.g(), pal.surface.b()],
            [pal.on_surface.r(), pal.on_surface.g(), pal.on_surface.b()],
            self.settings.window_backdrop != WindowBackdrop::Off,
        );

        // Тёмный/светлый заголовок окна.
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if self.settings.is_dark() {
            egui::SystemTheme::Dark
        } else {
            egui::SystemTheme::Light
        }));

        self.applied = Some(self.settings.clone());
    }

    /// Плотная раскладка Material 3 (и Liquid Glass с выключенным стеклом). Контентная
    /// поверхность занимает центральную область, а мини-плеер рисуется поверх неё отдельной
    /// плавающей карточкой — с той же геометрией, что и в Liquid Glass.
    fn panel_layout(&mut self, ui: &mut egui::Ui, theme: &Theme, (window, full): (Rect, Rect), shell: ShellWidths) {
        theme.paint_background(ui, window);
        let ShellWidths { rail: rail_width, compact, side } = shell;

        // Центральная поверхность заканчивается на том же нижнем inset, что и в Liquid Glass;
        // плеер лежит поверх неё отдельной карточкой.
        let content_pane = content_pane_rect(full, rail_width, side);
        let bar = mini_bar_rect(content_pane, full.bottom());
        // Мини-плеер лежит поверх контентной поверхности, а не обрезает её.
        // Поэтому viewport продолжается до нижнего края Surface::Content (где меняется фон),
        // а прокручиваемые экраны получают нижний отступ на высоту перекрытия плеером.
        // Так последний элемент можно прокрутить выше плеера, не обрывая область экрана на его верхней границе.
        self.bottom_inset = bottom_inset(content_pane, bar);

        // Порядок важен: сначала верхняя панель, затем боковая навигация и контентная поверхность.
        egui::Panel::top("top_bar").frame(Frame::NONE).resizable(false).show_separator_line(false).exact_size(TOP_BAR_H).show(ui, |ui| {
            let bar = ui.max_rect();
            self.top_bar(ui, theme, bar);
        });
        egui::Panel::left("rail")
            .frame(Frame::NONE.inner_margin(Margin { left: EDGE as i8, right: PANE_HALF_GAP as i8, top: EDGE as i8, bottom: EDGE as i8 }))
            .resizable(false)
            .show_separator_line(false)
            .exact_size(rail_width)
            .show(ui, |ui| {
                theme.surface(ui, Surface::Rail, |ui| self.rail_view(ui, theme, compact));
            });

        // Правая колонка: пустая панель-распорка отодвигает центральную поверхность на ширину `side`. Отступ `Margin`
        // здесь не годится (он i8, до 127 px), а сама правая панель рисуется ниже в своём прямоугольнике, как стеклянная.
        if side > 0.0 {
            egui::Panel::right("side_spacer")
                .frame(Frame::NONE)
                .resizable(false)
                .show_separator_line(false)
                .exact_size(side)
                .show(ui, |_| {});
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE.inner_margin(Margin { left: PANE_HALF_GAP as i8, right: EDGE as i8, top: EDGE as i8, bottom: EDGE as i8 }))
            .show(ui, |ui| {
                let Some(photo) = theme.settings.background.as_ref() else {
                    theme.surface(ui, Surface::Content, |ui| self.screen(ui, theme));
                    return;
                };
                if !theme.page_blur_active() {
                    // Для плавного перехода к фотографии не нужен второй проход отрисовки.
                    theme.surface(ui, Surface::Content, |ui| self.screen(ui, theme));
                    crate::app_background::fade_photo_edges(ui, content_pane, window, photo, false);
                    return;
                }
                // В снимок попадает только центральная панель с фотографией, без плеера и навигации.
                let live = self.glass.live_backdrop().clone();
                let main = ui.ctx().clone();
                let style = ui.style().clone();
                live.run_with_quality(ui, theme.palette.surface, glass::lib_quality(theme.settings.glass_quality), |page| {
                    if page.ctx() != &main {
                        page.set_style(style.clone());
                        self.background.paint_live(page.painter(), window, photo);
                    }
                    theme.surface(page, Surface::Content, |ui| self.screen(ui, theme));
                });
                crate::app_background::fade_photo_edges(ui, content_pane, window, photo, true);
            });

        self.side_panel(ui, theme, side_panel_rect(full, side));
        self.column_handles(ui, full, (rail_width, side));
        self.floating_player_bar(ui, theme, bar, "bar_shield_m3");
    }

    /// Плавающая карточка мини-плеера (одинаковая в обеих раскладках; геометрия в `window_layout`).
    /// Прозрачный «щит» идёт до содержимого плеера: без него клики и прокрутка проваливались бы сквозь
    /// карточку в список под ней, а кнопки плеера лежат выше щита. Id щита у раскладок разные, как и раньше.
    fn floating_player_bar(&mut self, ui: &mut egui::Ui, theme: &Theme, bar: Rect, shield_id: &'static str) {
        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
            ui.interact(bar, egui::Id::unique(shield_id), Sense::click_and_drag());
            theme.surface(ui, Surface::PlayerBar, |ui| self.player_bar(ui, theme));
        });
    }

    /// Раскладка Liquid Glass. Слева рейка и справа панель «Сейчас играет» плавают над обоями, между ними содержимое
    /// без подложки, а нижняя панель плеера преломляет содержимое под собой.
    ///
    /// LiveBackdrop рисует страницу (обои + контент) за кадром. Поверх неё отдельно
    /// размещаются стеклянные контролы. Между рейкой и контентом оставлен просвет,
    /// чтобы поверхности не сливались в одну большую плиту.
    fn glass_layout(&mut self, ui: &mut egui::Ui, theme: &Theme, (window, full): (Rect, Rect), shell: ShellWidths) {
        // Три колонки лежат на общем фоне. Стекло оставляем только плавающим контролам.
        // Плеер плавает только внутри центральной области: не заходит под рейку и по центру совпадает с центром контента.
        let ShellWidths { rail: rail_width, compact, side } = shell;
        let rail = glass_rail_rect(full, rail_width);
        let content_pane = content_pane_rect(full, rail_width, side);
        let bar = mini_bar_rect(content_pane, full.bottom());
        let inner = glass_page_rect(content_pane);
        // Снизу отступа нет: страница доходит до низа панели, а над ней лежит плеер.
        self.bleed = Bleed { left: GLASS_PAGE_PAD, top: GLASS_PAGE_PAD, right: GLASS_PAGE_PAD, bottom: 0.0 };
        // Плеер лежит над панелью: закрытая им часть считается от низа ПАНЕЛИ, а не окна.
        self.bottom_inset = bottom_inset(content_pane, bar);

        self.clear_tab_glass_slots(ui);

        let live = self.glass.live_backdrop().clone(); // дёшево: клоны делят один закадровый контекст
        let style = ui.style().clone(); // закадровый контекст не знает нашу тему: стиль передаём сами
        let tex = self.wallpaper_tex;
        let translucent = theme.window_backdrop_active() && theme.settings.background.is_none();
        let quality = glass::lib_quality(theme.settings.glass_quality);
        let test_backdrop = self.test_backdrop;
        let main = ui.ctx().clone();

        // Внутри замыкания нет побочных эффектов, кроме обычной отрисовки: во втором (закадровом)
        // проходе нет событий мыши и клавиатуры, поэтому клики не повторяются.
        live.run_with_quality(ui, theme.palette.surface, quality, |page| {
            page.set_style(style.clone());
            if test_backdrop {
                glass::paint_wallpaper(page.painter(), window, tex, theme.palette.surface, false);
                return;
            }
            // Фон панели ослаблен или убран: обои тоже не рисуем, иначе они заслонят материал окна.
            if theme.pane_fill() == PaneFill::Solid {
                glass::paint_wallpaper(page.painter(), window, tex, theme.palette.surface, translucent);
            }
            page.scope_builder(UiBuilder::new().max_rect(inner), |ui| self.screen(ui, theme));
            if page.ctx() == &main {
                page.scope_builder(UiBuilder::new().max_rect(rail), |ui| {
                    ui.interact(rail, egui::Id::unique("rail_shield"), Sense::click_and_drag());
                    theme.surface(ui, Surface::Rail, |ui| self.rail_view(ui, theme, compact));
                });
            } else {
                self.rail_backdrop(page, theme);
            }
        });

        // Растворяем всю страницу после размытия, но до плавающих элементов и вне снимка стекла.
        if !test_backdrop {
            let image = tex.filter(|_| theme.pane_fill() == PaneFill::Solid).map(|id| (id, glass::wallpaper_uv(window)));
            let tint = match (image.is_some(), translucent) {
                (true, false) => egui::Color32::WHITE,
                (true, true) => egui::Color32::from_white_alpha(110),
                (false, true) => egui::Color32::TRANSPARENT,
                (false, false) => theme.palette.surface,
            };
            crate::ui::components::fade_to_wallpaper(ui, content_pane, window, image, tint, true);
        }

        // Общая верхняя панель лежит над страницей.
        let top_bar = Rect::from_min_max(window.min, egui::pos2(window.right(), full.top()));
        self.top_bar(ui, theme, top_bar);

        self.tab_glass_overlays(ui, theme);

        if test_backdrop {
            ui.scope_builder(UiBuilder::new().max_rect(rail), |ui| {
                theme.surface(ui, Surface::Rail, |ui| self.rail_view(ui, theme, compact));
            });
        }
        self.side_panel(ui, theme, side_panel_rect(full, side));
        self.column_handles(ui, full, (rail_width, side));
        self.floating_player_bar(ui, theme, bar, "bar_shield");
    }

    /// Ширина правой колонки одинакова на всех экранах и плавно следует за размером окна.
    /// `rail_target`: целевая ширина рейки, от неё зависит, сколько места остаётся панели.
    fn side_panel_width(&self, ctx: &egui::Context, window_width: f32, rail_target: f32) -> f32 {
        let target = side_panel_target(window_width, rail_target, self.prefs.side_panel_width);
        column_resize::follow(ctx, "side_panel_width", target, self.theme.settings.reduce_motion)
    }

    /// Текущий экран (или два экрана во время анимации перехода, см. ui/transition.rs).
    fn screen(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        self.view_host(ui, theme);
    }

    /// Файлы, брошенные в окно, и клавиатура с кнопками мыши (пауза, треки, «назад»/«вперёд», Esc: `ui/shortcuts.rs`).
    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.ctl.add_paths(&dropped);
            self.view = View::Library;
        }
        self.handle_shortcuts(ctx);
    }

    /// Отправляет движку настройки воспроизведения при первом кадре (старт приложения) и каждый
    /// раз, когда они изменились на экране настроек. Одинаковые значения повторно не шлём.
    fn sync_playback_settings(&mut self) {
        let wanted = self.prefs.playback_settings();
        if self.applied_playback != Some(wanted) {
            self.ctl.set_playback_settings(wanted);
            self.applied_playback = Some(wanted);
        }
    }

    /// Пересчитываем список только при изменении источника, вкладки сервиса или числа треков.
    fn refresh_filter(&mut self) {
        // Клик по вкладке сервиса на «Понравившихся» из прошлого кадра: меняем область и пересчитываем список.
        if let Some(scope) = self.liked_scope_pick.take()
            && scope != self.liked_scope
        {
            self.liked_scope = scope;
            self.filter_key = None;
        }
        if self.view == View::CollectionDownloaded && !self.filter_key.as_ref().is_some_and(|(_, view)| *view == View::CollectionDownloaded)
        {
            self.ctl.refresh_downloads();
        }
        // Страницу альбома открываем здесь, до подсчёта: иначе в первый кадр показался бы список прошлого экрана.
        // Другой альбом: ключ ниже мог совпасть по числу треков с прежним, поэтому сбрасываем его.
        if self.view == View::TrackCollection
            && let Some(album) = self.open_album.clone()
            && self.ctl.open_album_page(&album)
        {
            self.filter_key = None;
        }
        let count = match self.view {
            View::Library => self.ctl.library.len(),
            View::CollectionDownloaded => self.ctl.downloaded.len(),
            View::CollectionMix => self.open_mix.as_ref().map_or(0, |mix| mix.tracks.len()),
            View::CollectionLiked => self.ctl.likes.items().len(),
            View::TrackCollection => self.ctl.album_tracks().len(),
            _ => {
                self.filter_key = None;
                return;
            }
        };
        let key = (count, self.view);
        if self.filter_key.as_ref() == Some(&key) {
            return;
        }
        self.filtered = match self.view {
            View::Library => self.ctl.library.clone(),
            View::CollectionDownloaded => self.ctl.downloaded.clone(),
            View::CollectionMix => self.open_mix.as_ref().map(|mix| mix.tracks.clone()).unwrap_or_default(),
            View::CollectionLiked => scoped_likes(self.ctl.likes.items(), self.liked_scope),
            View::TrackCollection => self.ctl.album_tracks().to_vec(),
            _ => Vec::new(),
        };
        self.filter_key = Some(key);
    }

    fn paint_drop_overlay(&self, ctx: &egui::Context) {
        if !ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            return;
        }
        let p = &self.theme.palette;
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop_overlay")));
        let r = ctx.content_rect();
        painter.rect_filled(r, 0.0, with_alpha(p.primary, 80));
        painter.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            "Отпустите файлы или папку, чтобы добавить в библиотеку",
            egui::FontId::proportional(22.0),
            p.on_primary_container,
        );
    }
}

/// Лайки одного сервиса или все (`SearchScope::All`); порядок сохраняется (самый свежий первым).
fn scoped_likes(items: &[Track], scope: SearchScope) -> Vec<Track> {
    items.iter().filter(|track| scope.includes(track.provider)).cloned().collect()
}

impl eframe::App for McrateApp {
    /// Работа, которая нужна и при скрытом окне: закрытие, трей, медиаклавиши (см. `background.rs`).
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.background_logic(ctx, frame);
        #[cfg(windows)]
        if let Some(smtc) = &mut self.smtc {
            smtc.poll(&mut self.ctl, ctx);
            smtc.sync(&self.ctl);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Даже у перекрытого окна eframe публикует кадр. Пустой кадр стирал миниатюру Alt+Tab.
        let covered = self.occlusion.is_occluded() && !self.tray_menu_is_open();
        let ctx = ui.ctx().clone();
        self.sync_theme(&ctx, frame);
        // «Размер текста» из настроек: масштаб всего интерфейса. Ставим только при изменении.
        let zoom = self.prefs.text_size.zoom();
        if (ctx.zoom_factor() - zoom).abs() > f32::EPSILON {
            ctx.set_zoom_factor(zoom);
        }
        self.sync_playback_settings();
        self.handle_input(&ctx);
        if self.sync_requested.take() {
            self.ctl.sync_now();
        }
        self.ctl.tick();
        let visible = self.view == View::NowPlaying && self.shown_view == View::NowPlaying && self.np.lyrics_open
            && !self.hidden_to_tray && !self.occlusion.is_occluded() && ctx.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false));
        self.ctl.update_lyrics(&self.prefs, visible);
        #[cfg(windows)]
        if let Some(smtc) = &mut self.smtc {
            smtc.sync(&self.ctl);
        }
        self.sync_row_state(&ctx);
        crate::ui::thanos::begin_frame(&ctx);
        crate::ui::like_reveal::begin_frame(&ctx, &self.ctl.liked_keys(), self.theme.settings.reduce_motion);
        self.refresh_filter();
        self.update_transition(&ctx);
        self.step_now_playing(&ctx); // анимация панели текста: ровно один раз за кадр

        // Копия темы нужна, потому что внутри замыканий мы меняем self (borrow checker
        // не даст держать &self.theme и &mut self одновременно).
        let theme = self.theme.clone();

        // Окно целиком и его часть под верхней панелью: панели, содержимое и плеер лежат в `full`.
        let window = ui.max_rect();
        let full = Rect::from_min_max(egui::pos2(window.left(), window.top() + TOP_BAR_H), window.max);
        // Размерный класс окна определяет целевую ширину. Сам переход между ширинами
        // анимируется, чтобы навигация не сдвигала весь контент скачком при resize.
        // Без выбора пользователя ширину рейки задаёт размерный класс окна; иначе её тянут ручкой (`column_resize`).
        let rail_goal = rail_target(full.width(), self.prefs.rail_width);
        let rail_width = column_resize::follow(&ctx, "navigation_width", rail_goal, false);
        // Подписи проявляются ближе к окончанию раскрытия панели, когда для них уже есть место.
        let compact = rail_width < RAIL_COMPACT_BELOW;

        let side = self.side_panel_width(&ctx, full.width(), rail_goal);
        let shell = ShellWidths { rail: rail_width, compact, side };

        let search_fade = self.search_menu.advance(&ctx, theme.settings.reduce_motion);
        if theme.glass_active() {
            self.glass_layout(ui, &theme, (window, full), shell);
        } else {
            // Рамка Surface::Content (material3.rs) даёт 20 px со всех сторон.
            self.bleed = Bleed::same(M3_CONTENT_INSET);
            let origin = crate::ui::backdrop_blur::origin(ui);
            self.panel_layout(ui, &theme, (window, full), shell);
            // Проверяем после раскладки: настройки могли открыть щелчком в этом же кадре.
            if (self.settings_menu.is_some() || search_fade > 0.0) && !theme.window_backdrop_active() {
                let blur = self.blur.clone();
                blur.capture(&ctx, &theme, origin, |ui| self.panel_layout(ui, &theme, (window, full), shell));
                if search_fade > 0.0 && self.settings_menu.is_none() {
                    ui.painter().add(blur.shape(window, search_fade));
                }
            }
        }

        self.show_search_menu(&ctx, &theme);
        self.show_track_menu(&ctx, &theme);
        self.show_side_artist_dialog(&ctx, &theme);
        self.show_share(&ctx, &theme);
        crate::ui::thanos::paint(&ctx, self.frame_time);
        self.finish_thanos_removals(&ctx, self.frame_time);
        let bar = mini_bar_rect(content_pane_rect(full, rail_width, side), full.bottom());
        self.show_toast(&ctx, &theme, bar);
        self.show_robot_token_dialog(&ctx, &theme);
        self.show_playlist_dialog(&ctx, &theme);
        self.show_settings_menu(&ctx, &theme);
        self.show_import_dialog(&ctx, &theme);
        fonts::apply_selection(&ctx, &mut self.settings);
        // После настроек: окно открывают из них, и оно должно лежать сверху.
        self.show_background_editor(&ctx, &theme);
        self.show_tray_menu(&ctx, &theme);
        self.paint_drop_overlay(&ctx);
        self.paint_autoscroll_marker(&ctx, &theme);
        self.remember_typing(&ctx);

        // В раскладке стекла клик по меню случается ПОСЛЕ отрисовки экрана (рейка лежит над
        // страницей), и переход начнётся только в следующем кадре. Просим его сразу, а не ждём
        // следующего события мыши: иначе анимация стартует с задержкой.
        if self.view != self.shown_view {
            ctx.request_repaint();
        }

        // Пока музыка играет, рисуем каждый кадр монитора: ползунок прогресса идёт плавно. В остальное время
        // редкий опрос движка, чтобы не тратить CPU впустую.
        if covered {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else if self.ctl.needs_repaint() {
            if self.ctl.is_playing() && !self.ctl.is_loading() && !theme.settings.reduce_motion {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        // Назначенная сверка с аккаунтами: в простое кадры не идут, поэтому просим разбудить окно к её сроку.
        if let Some(wait) = self.ctl.sync_wake_in() {
            ctx.request_repaint_after(wait.max(Duration::from_secs(1)));
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.prefs.volume = self.ctl.volume.level();
        self.prefs.volume_before_mute = self.ctl.volume.before_mute();
        eframe::set_value(storage, STORAGE_KEY, &self.settings);
        eframe::set_value(storage, PREFS_KEY, &self.prefs);
    }

    /// Фон окна полностью прозрачный: всё закрашиваем сами, а при Mica/Acrylic виден материал ОС.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }
}
