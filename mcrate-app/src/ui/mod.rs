//! Экраны и общие виджеты.
//!
//! Каждый файл ниже добавляет свои методы к `McrateApp` (`home_view`, `rail_view`,
//! `player_bar`, `view_host` и остальные). Тип приложения и раскладка окна — в `app.rs`.
//! Цвета, стекло и Material 3 живут в `crate::theme`, не здесь.

mod anim;
pub(crate) mod artist;
pub(crate) mod artist_swap;
pub(crate) mod autoscroll;
mod axis_lock;
mod background_editor;
pub(crate) use background_editor::BackgroundEditor;
mod playlist_page;
mod share;
pub(crate) use share::Share;
pub(crate) mod backdrop_blur;
pub(crate) mod collection;
pub(crate) mod column_resize;
pub(crate) mod components;
pub(crate) mod format;
pub(crate) mod home;
pub(crate) mod import;
pub(crate) mod layout;
pub(crate) mod library;
pub(crate) mod library_entries;
pub(crate) mod library_panel;
pub(crate) mod like_reveal;
mod liquid_selector;
mod metrics;
pub(crate) mod nav_history;
pub(crate) mod now_playing;
pub(crate) mod pager; // плавное листание страниц (правая панель)
pub(crate) mod panel_reveal;
pub(crate) mod player_bar;
pub(crate) mod playlists;
pub(crate) mod ripple;
pub(crate) mod rounded_clip;
pub(crate) mod scroll_visits;
mod search_filters;
pub(crate) mod search_menu;
mod search_source;
mod search_overlay;
pub(crate) mod settings;
pub(crate) mod shortcuts;
pub(crate) mod side_extra; // очередь и подписки правой панели
mod lyrics_scroll; // анимированный синхронный текст
pub(crate) mod side_panel;
pub(crate) mod thanos;
pub(crate) mod toast;
pub(crate) mod tooltip;
pub(crate) mod top_bar;
pub(crate) mod topography;
pub(crate) mod track_menu;
pub(crate) mod transition;
pub(crate) mod tray_menu;
pub(crate) mod wave;
mod wheel_ease;
pub(crate) mod widgets;
pub(crate) mod window_layout;
