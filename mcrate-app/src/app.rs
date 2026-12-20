//! Главный тип приложения и раскладка окна.
//!
//! Раскладка (как в проводнике Windows 11): слева навигация, справа основная область
//! со скруглёнными углами, снизу плавающая панель плеера.

use std::cell::Cell;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use eframe::egui::{self, Frame, Margin, Rect, Sense, UiBuilder};
use mcrate_audio::{PlaybackSettings, Volume};
use mcrate_core::Track;
use mcrate_providers::SearchScope;

use crate::ui::pager::Pager;
use crate::ui::side_extra::NowKey;
use crate::ui::side_panel::{SidePage, SideTab};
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
use crate::ui::settings::SoonKind;
use crate::ui::transition::ViewTransition;
use crate::ui::tray_menu::OpenTrayMenu;
use crate::ui::window_layout::{
    EDGE, GLASS_PAGE_PAD, M3_CONTENT_INSET, PANE_HALF_GAP, RAIL_COMPACT_BELOW, bottom_inset, content_pane_rect, glass_page_rect,
    glass_rail_rect, mini_bar_rect, rail_target, side_panel_rect, side_panel_target,
};
use crate::{fonts, platform};

/// Какой экран открыт.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Home,
    /// Раздел «Библиотека»: главный экран и подэкраны.
    Collection,
    CollectionLiked,
    /// Подписки на авторов (между «Понравившиеся» и «Плейлисты»).
    CollectionSubscriptions,
    CollectionPlaylists,
    /// Один плейлист (какой именно, хранит `McrateApp::open_playlist`).
    CollectionPlaylist,
    CollectionDownloaded,
    /// Экран автора (какой именно, хранит `McrateApp::open_artist`).
    Artist,
    /// Альбом или плейлист сервиса, из которого трек (какой именно, хранит `McrateApp::open_album`).
    TrackCollection,
    /// «Локальная коллекция»: свои файлы (подэкран раздела «Библиотека»).
    Library,
    NowPlaying,
    Settings,
    SettingsAppearance,
    SettingsWindow,
    SettingsAbout,
    // Подэкраны настроек Material 3 (шаг 1: пока заглушки, их по очереди заменяют настоящие экраны).
    SettingsProfile,
    SettingsLanguage,
    SettingsPlayback,
    SettingsPrivacy,
    SettingsIntegrations,
    SettingsStorage,
    SettingsAiMemory,
    SettingsSessions,
    SettingsSubscription,
    SettingsFamily,
    SettingsSupport,
    SettingsPerformance,
}

impl View {
    /// Относится ли экран к настройкам (для подсветки пункта «Настройки» в меню).
    pub fn is_settings(self) -> bool {
        matches!(
            self,
            View::Settings
                | View::SettingsAppearance
                | View::SettingsWindow
                | View::SettingsAbout
                | View::SettingsProfile
                | View::SettingsLanguage
                | View::SettingsPlayback
                | View::SettingsPrivacy
                | View::SettingsIntegrations
                | View::SettingsStorage
                | View::SettingsAiMemory
                | View::SettingsSessions
                | View::SettingsSubscription
                | View::SettingsFamily
                | View::SettingsSupport
                | View::SettingsPerformance
        )
    }

    /// Относится ли экран к разделу «Библиотека» (для подсветки пункта в меню).
    pub fn is_collection(self) -> bool {
        matches!(
            self,
            View::Collection
                | View::CollectionLiked
                | View::CollectionSubscriptions
                | View::CollectionPlaylists
                | View::CollectionPlaylist
                | View::CollectionDownloaded
                | View::TrackCollection
                | View::Library
        )
    }

    /// Порядок экранов в меню сверху вниз. От него зависит направление анимации перехода
    /// (см. ui/transition.rs): к большему номеру экран выезжает справа, к меньшему слева.
    /// Новые экраны вставляем сюда в том порядке, в каком они стоят в меню.
    pub fn order(self) -> u8 {
        match self {
            View::Home => 0,
            View::Collection => 1,
            // Подэкраны раздела идут сразу за его главным экраном: «внутрь» = вправо, «назад» = влево.
            View::CollectionLiked => 2,
            View::CollectionSubscriptions => 3,
            View::CollectionPlaylists => 4,
            View::CollectionPlaylist => 5,
            View::CollectionDownloaded => 6,
            View::Library => 7,
            // Альбом и автор открываются из любого места, поэтому стоят после раздела: «вглубь» = вправо.
            View::TrackCollection => 9,
            View::Artist => 10,
            View::NowPlaying => 11,
            View::Settings => 12,
            View::SettingsAppearance => 13,
            View::SettingsWindow => 14,
            View::SettingsAbout => 15,
            View::SettingsProfile => 16,
            View::SettingsLanguage => 17,
            View::SettingsPlayback => 18,
            View::SettingsPrivacy => 19,
            View::SettingsIntegrations => 20,
            View::SettingsStorage => 21,
            View::SettingsAiMemory => 22,
            View::SettingsSessions => 23,
            View::SettingsSubscription => 24,
            View::SettingsFamily => 25,
            View::SettingsSupport => 26,
            View::SettingsPerformance => 27,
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
    test_backdrop: bool,                    // вместо страницы показан тестовый фон (см. `glass::test_background`)
    /// Сколько пикселей снизу закрыто плавающей панелью плеера (0 вне Liquid Glass).
    /// Экраны добавляют столько пустого места в конец прокручиваемого содержимого.
    pub bottom_inset: f32,
    /// Развёрнута ли карточка текста в правой панели («Предпросмотр трека» или «Текст»). Живёт только в интерфейсе.
    pub(crate) side_lyrics_open: bool,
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
    /// Открыто ли окно «Сведения» из правой панели.
    pub(crate) side_credits_dialog: bool,
    /// Сколько отступа лежит между страницей и краями панели с каждой стороны (см. `Bleed`).
    /// Экраны растягивают прокрутку на это значение (`pane_scroll`), чтобы содержимое и полоса
    /// прокрутки доходили до краёв панели.
    pub bleed: Bleed,
    pub backdrop_error: Option<String>,
    /// Какой графический API (DX12, Vulkan...) реально работает. Показывается в настройках:
    /// для Mica/Acrylic нужен Dx12.
    pub gpu_backend: String,

    pub ctl: Controller,
    pub view: View,
    /// Экран, который показан (или к которому идёт переход). Сравнивается с `view`,
    /// чтобы заметить смену экрана и запустить анимацию (см. ui/transition.rs).
    pub shown_view: View,
    /// Экран, с которого открыли «Сейчас играет» стрелкой в мини-плеере (туда же возвращает закрытие).
    pub view_before_np: View,
    pub transition: Option<ViewTransition>,
    /// Время кадра основного контекста (секунды). Страница живого фона рисуется ещё раз в закадровом
    /// контексте со своими часами; чтобы переход экранов шёл в такт и там, время берём отсюда.
    pub frame_time: f64,
    /// Смена главной и результатов поиска (анимация под шапкой, см. `ui/home/search_swap.rs`).
    pub search_swap: crate::ui::home::SearchSwap,
    /// Смена разделов на экране артиста (слайд под вкладками, см. `ui/artist_swap.rs`).
    pub(crate) artist_swap: crate::ui::artist_swap::ArtistSwap,
    /// Номера посещений экранов: по ним прокрутка каждый раз начинается сверху (см. `ui/scroll_visits.rs`).
    pub(crate) scroll_visits: crate::ui::scroll_visits::ScrollVisits,
    /// Поле фильтра на экранах «Локальная коллекция» и «Скачанные».
    pub search: String,
    /// Поле поиска главной: по своим файлам и сервисам сразу.
    pub home_query: String,
    pub filtered: Vec<Track>,
    /// Какой сервис выбран вкладкой на экране «Понравившиеся» (`All` = все лайки).
    pub(crate) liked_scope: SearchScope,
    /// Вкладка, по которой щёлкнули в этом кадре. Отрисовка читает приложение через `&self`, поэтому клик кладётся сюда,
    /// а применяет его `refresh_filter` в начале следующего кадра.
    pub(crate) liked_scope_pick: Cell<Option<SearchScope>>,
    filter_key: Option<(String, usize, View)>,
    pub seek_drag: Option<f32>,
    /// Состояние экрана «Сейчас играет»: панель текста, её анимация, раскладка карточек.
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
    /// Какой плейлист открыт на экране `View::CollectionPlaylist`.
    pub open_playlist: Option<u64>,
    /// Какой автор открыт на экране `View::Artist`.
    pub open_artist: Option<mcrate_core::ArtistRef>,
    /// Выбранная вкладка страницы автора (состояние представления, не данные движка).
    pub(crate) artist_section: crate::ui::artist::ArtistSection,
    /// Какой альбом или плейлист сервиса открыт на экране `View::TrackCollection`.
    pub open_album: Option<mcrate_core::AlbumRef>,
    /// История экранов для кнопок мыши «Назад»/«Вперёд», Alt+стрелок и Esc (см. `ui/nav_history.rs`, `ui/shortcuts.rs`).
    pub nav: NavHistory,
    /// Глобальные медиаклавиши (`None`: не Windows или клавиши заняты другой программой).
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
    /// Окно перекрыто другим окном целиком: интерфейс не строится, как у окна в трее (см. `occlusion.rs`).
    pub occlusion: OcclusionWatch,
    /// Пользователь выбрал «Выход» в меню иконки: закрытие окна больше не прячет его в трей.
    pub quitting: bool,
    /// Повторные запуски приложения и их пути (`single_instance.rs`; `None`: не Windows).
    pub relaunches: Option<Receiver<Vec<std::path::PathBuf>>>,
}

impl McrateApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open_paths: Vec<std::path::PathBuf>, instance: SingleInstance) -> Self {
        // Сохранённые настройки (если есть) или значения по умолчанию.
        let settings: GraphicsSettings = cc.storage.and_then(|s| eframe::get_value(s, STORAGE_KEY)).unwrap_or_default();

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

        // Один набор шрифтов (текст дизайна + иконки) отдаём и основному контексту, и закадровому
        // контексту стекла: set_fonts делает оба сразу.
        Self::install_fonts(&glass, settings.design);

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
            side_lyrics_open: false,
            side_mode: Default::default(),
            side_page: Pager::new(SidePage::NowPlaying),
            side_tab: Pager::new(SideTab::Queue),
            side_now: None,
            side_artist_dialog: false,
            side_credits_dialog: false,
            bleed: Bleed::default(),
            backdrop_error: None,
            gpu_backend,
            ctl,
            view: View::Home,
            shown_view: View::Home,
            view_before_np: View::Home,
            transition: None,
            frame_time: 0.0,
            search_swap: Default::default(),
            artist_swap: Default::default(),
            scroll_visits: Default::default(),
            search: String::new(),
            home_query: String::new(),
            filtered: Vec::new(),
            liked_scope: SearchScope::All,
            liked_scope_pick: Cell::new(None),
            filter_key: None,
            seek_drag: None,
            np: NowPlayingState::default(),
            toast: Default::default(),
            robot_token_dialog: false,
            sync_requested: std::cell::Cell::new(false),
            robot_token_text: String::new(),
            robot_token_sign_in_pending: false,
            track_menu: None,
            playlist_dialog: None,
            open_playlist: None,
            open_artist: None,
            artist_section: crate::ui::artist::ArtistSection::default(),
            open_album: None,
            nav: NavHistory::new(Place::at(View::Home)),
            media_keys: MediaKeys::new(&cc.egui_ctx),
            text_focused_last_frame: false,
            autoscroll: AutoScroll::default(),
            tray: Tray::new(&cc.egui_ctx),
            tray_menu: None,
            hidden_to_tray: false,
            occlusion: OcclusionWatch::new(),
            quitting: false,
            relaunches: instance.listen(&cc.egui_ctx),
        }
    }

    /// Рисует один экран. Единственное место, где экраны сопоставлены с `View`:
    /// им пользуется `view_host` (ui/transition.rs), в том числе во время анимации перехода.
    pub fn draw_view(&mut self, ui: &mut egui::Ui, theme: &Theme, view: View) {
        // Области прокрутки экрана сверяют с этим номером, открыт ли он заново (тогда встают наверх).
        crate::ui::scroll_visits::set_scope(ui.ctx(), self.scroll_visits.epoch(view));
        match view {
            View::Home => self.home_view(ui, theme),
            View::Collection => self.collection_view(ui, theme),
            View::CollectionLiked => self.collection_liked_view(ui, theme),
            View::CollectionSubscriptions => self.collection_subscriptions_view(ui, theme),
            View::CollectionPlaylists => self.collection_playlists_view(ui, theme),
            View::CollectionPlaylist => self.collection_playlist_view(ui, theme),
            View::CollectionDownloaded => self.collection_downloaded_view(ui, theme),
            View::Library => self.library_view(ui, theme),
            View::Artist => self.artist_view(ui, theme),
            View::TrackCollection => self.album_view(ui, theme),
            View::NowPlaying => self.now_playing_view(ui, theme),
            View::Settings => self.settings_view(ui, theme),
            View::SettingsAppearance => self.settings_appearance_view(ui, theme),
            View::SettingsWindow => self.settings_window_view(ui, theme),
            View::SettingsAbout => self.settings_about_view(ui, theme),
            View::SettingsProfile => self.settings_profile_view(ui, theme),
            View::SettingsLanguage => self.settings_language_view(ui, theme),
            View::SettingsPlayback => self.settings_playback_view(ui, theme),
            View::SettingsPrivacy => self.settings_privacy_view(ui, theme),
            View::SettingsIntegrations => self.settings_integrations_view(ui, theme),
            View::SettingsStorage => self.settings_storage_view(ui, theme),
            View::SettingsAiMemory => self.settings_soon_view(ui, theme, "Музыкальная AI-память", SoonKind::AiMemory),
            View::SettingsSessions => self.settings_soon_view(ui, theme, "Сессии", SoonKind::Sessions),
            View::SettingsSubscription => self.settings_soon_view(ui, theme, "Подписка", SoonKind::Subscription),
            View::SettingsFamily => self.settings_soon_view(ui, theme, "Управление семьёй", SoonKind::Family),
            View::SettingsSupport => self.settings_support_view(ui, theme),
            View::SettingsPerformance => self.settings_performance_view(ui, theme),
        }
    }

    /// Ставит шрифты дизайна (Open Sans для Material 3, Segoe UI для стекла) и иконки в оба контекста.
    fn install_fonts(glass: &egui_glass::GlassContext, design: Design) {
        let mut font_defs = fonts::definitions(design);
        icons::add_to_definitions(&mut font_defs);
        glass.set_fonts(font_defs);
    }

    /// Если настройки изменились, пересобираем тему и применяем побочные эффекты.
    fn sync_theme(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.applied.as_ref() == Some(&self.settings) {
            return;
        }
        // Шрифт зависит от дизайна. При первом применении (applied == None) он уже поставлен в `new`.
        if self.applied.as_ref().is_some_and(|a| a.design != self.settings.design) {
            Self::install_fonts(&self.glass, self.settings.design);
        }
        self.theme = Theme::new(&self.settings);
        self.theme.apply(ctx);

        // Обои для стекла зависят только от палитры.
        let key = self.settings.palette_key();
        if self.settings.design == Design::LiquidGlass && self.wallpaper_key != Some(key) {
            let test = glass::test_background(); // только для скриншотов в отладочной сборке
            self.test_backdrop = test.is_some();
            let img = test.unwrap_or_else(|| glass::wallpaper(&self.theme.palette));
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
    fn panel_layout(&mut self, ui: &mut egui::Ui, theme: &Theme, full: Rect, shell: ShellWidths) {
        theme.paint_background(ui, full);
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

        // Порядок важен: сначала боковая навигация, затем контентная поверхность.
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
            egui::Panel::right("side_spacer").frame(Frame::NONE).resizable(false).show_separator_line(false).exact_size(side).show(ui, |_| {});
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE.inner_margin(Margin { left: PANE_HALF_GAP as i8, right: EDGE as i8, top: EDGE as i8, bottom: EDGE as i8 }))
            .show(ui, |ui| {
                theme.surface(ui, Surface::Content, |ui| self.screen(ui, theme));
            });

        self.side_panel(ui, theme, side_panel_rect(full, side));
        self.column_handles(ui, theme, full, (rail_width, side));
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
    fn glass_layout(&mut self, ui: &mut egui::Ui, theme: &Theme, full: Rect, shell: ShellWidths) {
        // Стеклянные только рейка слева и правая панель; содержимое между ними лежит прямо на обоях, без подложки.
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

        // Раскладку карточек «Сейчас играет» заново пишет страница ниже (в обоих её проходах).
        self.np.layout = None;
        // Поля поиска страница заказывает заново (в обоих проходах), поля прошлого кадра не нужны.
        self.clear_search_glass_slots(ui);

        let live = self.glass.live_backdrop().clone(); // дёшево: клоны делят один закадровый контекст
        let style = ui.style().clone(); // закадровый контекст не знает нашу тему: стиль передаём сами
        let tex = self.wallpaper_tex;
        let translucent = theme.window_backdrop_active();
        let quality = glass::lib_quality(theme.settings.glass_quality);
        let test_backdrop = self.test_backdrop;

        // Внутри замыкания нет побочных эффектов, кроме обычной отрисовки: во втором (закадровом)
        // проходе нет событий мыши и клавиатуры, поэтому клики не повторяются.
        live.run_with_quality(ui, theme.palette.surface, quality, |page| {
            page.set_style(style.clone());
            if test_backdrop {
                glass::paint_wallpaper(page.painter(), full, tex, theme.palette.surface, false);
                return;
            }
            // Фон панели ослаблен или убран: обои тоже не рисуем, иначе они заслонят материал окна.
            if theme.pane_fill() == PaneFill::Solid {
                glass::paint_wallpaper(page.painter(), full, tex, theme.palette.surface, translucent);
            }
            page.scope_builder(UiBuilder::new().max_rect(inner), |ui| self.screen(ui, theme));
        });

        // Карточки «Сейчас играет» (трек и текст) тоже стеклянные: лежат над страницей, как рейка и плеер.
        // Рисуются до рейки и плеера, чтобы те оставались поверх.
        self.now_playing_glass_cards(ui, theme);

        // Поля поиска тоже стеклянные и лежат над страницей: стекло преломляет уходящие под него треки. Страница сама
        // стекло не получает (она не может преломлять себя), поэтому поля рисуются здесь, до рейки и плеера.
        self.search_glass_overlays(ui, theme);
        self.tab_glass_overlays(ui, theme);

        // Стекло. Прозрачный «щит» (Sense::click_and_drag) идёт до содержимого и не даёт кликам
        // и прокрутке проваливаться в список, который лежит под панелью.
        ui.scope_builder(UiBuilder::new().max_rect(rail), |ui| {
            ui.interact(rail, egui::Id::unique("rail_shield"), Sense::click_and_drag());
            theme.surface(ui, Surface::Rail, |ui| self.rail_view(ui, theme, compact));
        });
        self.side_panel(ui, theme, side_panel_rect(full, side));
        self.column_handles(ui, theme, full, (rail_width, side));
        self.floating_player_bar(ui, theme, bar, "bar_shield");
    }

    /// Ширина правой колонки в этом кадре. Цель даёт `side_panel_target` (панель есть в окне любой ширины), а на экране «Сейчас
    /// играет» она всегда 0: там то же самое уже занимает всю страницу. К цели колонка едет так же, как рейка
    /// (`column_resize::follow`); при «уменьшить анимацию» и пока колонку тянут мышью встаёт на место сразу.
    /// `rail_target`: целевая ширина рейки, от неё зависит, сколько места остаётся панели.
    fn side_panel_width(&self, ctx: &egui::Context, window_width: f32, rail_target: f32) -> f32 {
        let target =
            if self.view == View::NowPlaying { 0.0 } else { side_panel_target(window_width, rail_target, self.prefs.side_panel_width) };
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

    /// Передаёт движку текст поиска главной. До отрисовки, а не внутри неё: страница Liquid Glass
    /// рисуется дважды за кадр. Тот же текст движок пропускает.
    fn sync_home_search(&mut self) {
        // Ушли с главной: поиск не должен ждать там открытым (см. `home_search_is_stale`).
        if self.home_search_is_stale() {
            self.reset_home_search();
        }
        self.ctl.find.set_query(&self.home_query, Instant::now());
    }

    /// Пересчитываем список только при изменении запроса, источника или числа треков.
    fn refresh_filter(&mut self) {
        // Клик по вкладке сервиса на «Понравившихся» из прошлого кадра: меняем область и пересчитываем список.
        if let Some(scope) = self.liked_scope_pick.take()
            && scope != self.liked_scope
        {
            self.liked_scope = scope;
            self.filter_key = None;
        }
        if self.view == View::CollectionDownloaded
            && !self.filter_key.as_ref().is_some_and(|(_, _, view)| *view == View::CollectionDownloaded)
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
            View::CollectionLiked => self.ctl.likes.items().len(),
            View::TrackCollection => self.ctl.album_tracks().len(),
            _ => {
                self.filter_key = None;
                return;
            }
        };
        let key = (self.search.clone(), count, self.view);
        if self.filter_key.as_ref() == Some(&key) {
            return;
        }
        self.filtered = match self.view {
            View::Library => self.ctl.search(&self.search),
            View::CollectionDownloaded => filter_tracks(&self.ctl.downloaded, &self.search),
            View::CollectionLiked => filter_tracks(&scoped_likes(self.ctl.likes.items(), self.liked_scope), &self.search),
            View::TrackCollection => filter_tracks(self.ctl.album_tracks(), &self.search),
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

/// Поиск по названию и исполнителю в готовом списке (загрузки, лайки). Загрузки движок уже отдал
/// только с существующими файлами.
fn filter_tracks(items: &[Track], query: &str) -> Vec<Track> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return items.to_vec();
    }
    items
        .iter()
        .filter(|track| {
            track.title.to_lowercase().contains(&query) || track.artists.iter().any(|artist| artist.to_lowercase().contains(&query))
        })
        .cloned()
        .collect()
}

impl eframe::App for McrateApp {
    /// Работа, которая нужна и при скрытом окне: закрытие, трей, медиаклавиши (см. `background.rs`).
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.background_logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Окно перекрыто другим окном целиком: интерфейса всё равно не видно. Ничего не строим и не просим
        // перерисовку; движок опрашивает и следующий проход заказывает `background_logic`. Исключение: открытое
        // меню трея, оно рисуется отсюда и иначе не появилось бы, пока окно закрыто другим окном.
        if self.occlusion.is_occluded() && !self.tray_menu_is_open() {
            return;
        }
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
        self.sync_row_state(&ctx);
        crate::ui::thanos::begin_frame(&ctx);
        crate::ui::like_reveal::begin_frame(&ctx, &self.ctl.liked_keys(), self.theme.settings.reduce_motion);
        self.refresh_filter();
        self.sync_home_search();
        self.update_transition(&ctx);
        self.step_now_playing(&ctx); // анимация панели текста: ровно один раз за кадр

        // Копия темы нужна, потому что внутри замыканий мы меняем self (borrow checker
        // не даст держать &self.theme и &mut self одновременно).
        let theme = self.theme.clone();

        let full = ui.max_rect();
        // Размерный класс окна определяет целевую ширину. Сам переход между ширинами
        // анимируется, чтобы навигация не сдвигала весь контент скачком при resize.
        // Без выбора пользователя ширину рейки задаёт размерный класс окна; иначе её тянут ручкой (`column_resize`).
        let rail_goal = rail_target(full.width(), self.prefs.rail_width);
        let rail_width = column_resize::follow(&ctx, "navigation_width", rail_goal, false);
        // Подписи проявляются ближе к окончанию раскрытия панели, когда для них уже есть место.
        let compact = rail_width < RAIL_COMPACT_BELOW;

        let side = self.side_panel_width(&ctx, full.width(), rail_goal);
        let shell = ShellWidths { rail: rail_width, compact, side };

        if theme.glass_active() {
            self.glass_layout(ui, &theme, full, shell);
        } else {
            // Рамка Surface::Content (material3.rs) даёт 20 px со всех сторон.
            self.bleed = Bleed::same(M3_CONTENT_INSET);
            self.panel_layout(ui, &theme, full, shell);
        }

        self.show_track_menu(&ctx, &theme);
        self.show_side_artist_dialog(&ctx, &theme);
        self.show_side_credits_dialog(&ctx, &theme);
        crate::ui::thanos::paint(&ctx, self.frame_time);
        self.finish_thanos_removals(&ctx, self.frame_time);
        let bar = mini_bar_rect(content_pane_rect(full, rail_width, side), full.bottom());
        self.show_toast(&ctx, &theme, bar);
        self.show_robot_token_dialog(&ctx, &theme);
        self.show_playlist_dialog(&ctx, &theme);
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
        // Поле поиска изменилось во время этой отрисовки: результаты покажет следующий кадр.
        if self.home_query.trim() != self.ctl.find.query() {
            ctx.request_repaint();
        }

        // На экране «Сейчас играет» не ограничиваем частоту перерисовки таймером:
        // egui обновляет волну с частотой рендеринга окна. В остальных состояниях
        // сохраняем редкий опрос движка, чтобы не тратить CPU впустую.
        if self.ctl.needs_repaint() {
            if self.view == View::NowPlaying && self.ctl.is_playing() && !self.ctl.is_loading() && !theme.settings.reduce_motion {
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

#[cfg(test)]
mod tests {
    use super::*;
    use mcrate_core::ProviderKind;

    fn track(title: &str, artist: &str) -> Track {
        Track {
            id: title.into(),
            provider: ProviderKind::SoundCloud,
            title: title.into(),
            artists: vec![artist.into()],
            duration_secs: 1,
            cover_url: None,
            ..Default::default()
        }
    }

    #[test]
    fn filter_tracks_matches_title_or_artist_ignoring_case_and_keeps_order() {
        let items = [track("Урод", "CUPSIZE"), track("Кислота", "Cupsize"), track("Автостопом", "цветы цветочки")];
        let names = |q: &str| filter_tracks(&items, q).into_iter().map(|t| t.title).collect::<Vec<_>>();
        assert_eq!(names("cupsize"), ["Урод", "Кислота"], "по исполнителю, порядок сохраняется");
        assert_eq!(names("  АВТО "), ["Автостопом"], "по названию, пробелы по краям не мешают");
        assert_eq!(names("").len(), 3, "пустой запрос не отсеивает");
        assert!(names("нет такого").is_empty());
    }
}
