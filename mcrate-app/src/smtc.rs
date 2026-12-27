//! Системная панель воспроизведения Windows (SMTC). Обработчик WinRT только будит окно:
//! команды передаём контроллеру в `App::logic`, в том числе когда окно спрятано в трей.

use std::sync::mpsc::{self, Receiver};

use mcrate_core::{AlbumKind, Track};
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls,
    SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::{ISystemMediaTransportControlsInterop, RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
use windows::core::{HSTRING, Result, factory};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::controller::Controller;
use crate::ui::format::artists_text;

/// WinRT инициализируется и освобождается на одном потоке, даже если создание панели прервалось.
struct WinRt(std::marker::PhantomData<*mut ()>);

impl Drop for WinRt {
    fn drop(&mut self) {
        // SAFETY: охранный объект создаётся только после успешного RoInitialize и не переносится между потоками.
        unsafe { RoUninitialize() };
    }
}

/// Подписка привязана к главному окну. Снимок нужен, чтобы не вызывать WinRT на каждом кадре.
pub(crate) struct Smtc {
    controls: SystemMediaTransportControls,
    subscription: i64,
    buttons: Receiver<Button>,
    seek_subscription: Option<i64>,
    seeks: Receiver<i64>,
    position: Option<u64>,
    track: Option<Track>,
    status: MediaPlaybackStatus,
    // Поля освобождаются по порядку: WinRT должен пережить `controls`.
    _winrt: WinRt,
}

impl Smtc {
    /// Если SMTC недоступна, приложение по-прежнему может зарегистрировать глобальные клавиши.
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let handle = cc.window_handle().ok()?;
        let RawWindowHandle::Win32(window) = handle.as_raw() else { return None };
        let hwnd = HWND(window.hwnd.get() as *mut _);
        match Self::attach(hwnd, cc.egui_ctx.clone()) {
            Ok(smtc) => Some(smtc),
            Err(error) => {
                eprintln!("Не удалось подключить SMTC: {}", error.code());
                None
            }
        }
    }

    fn attach(hwnd: HWND, ctx: egui::Context) -> Result<Self> {
        // SAFETY: главный поток winit с циклом сообщений использует однопоточную модель COM.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
        let winrt = WinRt(std::marker::PhantomData);
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: дескриптор получен из живого главного окна в `CreationContext` на его потоке.
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };
        controls.SetIsEnabled(false)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        let (tx, buttons) = mpsc::channel();
        let seek_ctx = ctx.clone();
        let handler =
            TypedEventHandler::<SystemMediaTransportControls, SystemMediaTransportControlsButtonPressedEventArgs>::new(move |_, args| {
                if tx.send(args.ok()?.Button()?).is_ok() {
                    ctx.request_repaint();
                }
                Ok(())
            });
        let subscription = controls.ButtonPressed(&handler)?;
        let (tx, seeks) = mpsc::channel();
        let seek_handler =
            TypedEventHandler::<SystemMediaTransportControls, PlaybackPositionChangeRequestedEventArgs>::new(move |_, args| {
                if tx.send(args.ok()?.RequestedPlaybackPosition()?.Duration).is_ok() {
                    seek_ctx.request_repaint();
                }
                Ok(())
            });
        let seek_subscription = controls.PlaybackPositionChangeRequested(&seek_handler).ok();
        Ok(Self {
            controls,
            subscription,
            buttons,
            seek_subscription,
            seeks,
            position: None,
            track: None,
            status: MediaPlaybackStatus::Closed,
            _winrt: winrt,
        })
    }

    /// Движок принимает переключение, а Windows — отдельные Play и Pause. До следующего снимка
    /// учитываем уже отправленную команду, чтобы две одинаковые кнопки не отменили друг друга.
    pub(crate) fn poll(&self, ctl: &mut Controller, ctx: &egui::Context) {
        if let Some(ticks) = self.seeks.try_iter().last()
            && let Some(track) = &ctl.now
        {
            ctl.seek_to((ticks.max(0) as f32 / 10_000_000.0).min(track.duration_secs as f32));
            ctx.request_repaint();
        }
        let mut playing = ctl.is_playing();
        for button in self.buttons.try_iter() {
            match button {
                Button::Next => ctl.next(),
                Button::Previous => ctl.prev(),
                _ if should_toggle(button, playing) => {
                    ctl.toggle_pause();
                    playing = !playing;
                }
                _ => continue,
            }
            // При старте с паузы обычный опрос мог уже остановиться, а движок отвечает асинхронно.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Вызывается после опроса движка как в видимом окне, так и в фоне.
    pub(crate) fn sync(&mut self, ctl: &Controller) {
        let track = ctl.now.as_ref();
        let status = playback_status(track, ctl.is_playing());
        let position = track.map(|t| ctl.position().as_secs().min(u64::from(t.duration_secs)));
        if status == self.status && same_metadata(self.track.as_ref(), track) {
            if self.position != position {
                self.position = position;
                if let (Some(t), Some(pos)) = (track, position) {
                    let _ = self.timeline(t.duration_secs, pos);
                }
            }
            return;
        }
        if let Err(error) = self.publish(track, status) {
            eprintln!("Не удалось обновить SMTC: {}", error.code());
        }
        // Даже при ошибке ждём следующего изменения, иначе запросы и сообщения пойдут на каждом кадре.
        self.status = status;
        self.track = track.cloned();
        self.position = position;
        if let (Some(t), Some(pos)) = (track, position) {
            let _ = self.timeline(t.duration_secs, pos);
        }
    }

    fn timeline(&self, duration: u32, position: u64) -> Result<()> {
        let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
        let zero = TimeSpan { Duration: 0 };
        let end = TimeSpan { Duration: i64::from(duration) * 10_000_000 };
        timeline.SetStartTime(zero)?;
        timeline.SetEndTime(end)?;
        timeline.SetMinSeekTime(zero)?;
        timeline.SetMaxSeekTime(end)?;
        timeline.SetPosition(TimeSpan { Duration: position as i64 * 10_000_000 })?;
        self.controls.UpdateTimelineProperties(&timeline)
    }

    fn publish(&self, track: Option<&Track>, status: MediaPlaybackStatus) -> Result<()> {
        if !same_metadata(self.track.as_ref(), track) {
            let display = self.controls.DisplayUpdater()?;
            display.ClearAll()?;
            if let Some(track) = track {
                display.SetType(MediaPlaybackType::Music)?;
                let music = display.MusicProperties()?;
                music.SetTitle(&HSTRING::from(&track.title))?;
                music.SetArtist(&HSTRING::from(artists_text(track)))?;
                music.SetAlbumTitle(&HSTRING::from(album_title(track)))?;
                if let Some(url) = track.cover_url.as_deref().filter(|u| u.starts_with("https://"))
                    && let Ok(uri) = Uri::CreateUri(&HSTRING::from(url))
                    && let Ok(image) = RandomAccessStreamReference::CreateFromUri(&uri)
                {
                    let _ = display.SetThumbnail(&image);
                }
            }
            display.Update()?;
        }
        self.controls.SetPlaybackStatus(status)?;
        self.controls.SetIsEnabled(track.is_some())
    }
}

impl Drop for Smtc {
    fn drop(&mut self) {
        if let Some(token) = self.seek_subscription {
            let _ = self.controls.RemovePlaybackPositionChangeRequested(token);
        }
        if let Err(error) = self.controls.RemoveButtonPressed(self.subscription) {
            eprintln!("Не удалось снять подписку SMTC: {}", error.code());
        }
        if let Err(error) = self.controls.SetIsEnabled(false) {
            eprintln!("Не удалось отключить SMTC: {}", error.code());
        }
    }
}

fn should_toggle(button: Button, playing: bool) -> bool {
    match button {
        Button::Play => !playing,
        // Как у медиаклавиши Stop, оставляем позицию трека для продолжения.
        Button::Pause | Button::Stop => playing,
        _ => false,
    }
}

fn playback_status(track: Option<&Track>, playing: bool) -> MediaPlaybackStatus {
    match (track, playing) {
        (None, _) => MediaPlaybackStatus::Closed,
        (Some(_), true) => MediaPlaybackStatus::Playing,
        (Some(_), false) => MediaPlaybackStatus::Paused,
    }
}

fn album_title(track: &Track) -> &str {
    track.album.as_ref().filter(|album| album.kind == AlbumKind::Album).map_or("", |album| &album.title)
}

fn same_metadata(old: Option<&Track>, new: Option<&Track>) -> bool {
    match (old, new) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.provider == b.provider
                && a.id == b.id
                && a.duration_secs == b.duration_secs
                && a.cover_url == b.cover_url
                && a.title == b.title
                && a.artists == b.artists
                && album_title(a) == album_title(b)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_pause_and_stop_are_idempotent() {
        assert!(should_toggle(Button::Play, false));
        assert!(!should_toggle(Button::Play, true));
        for button in [Button::Pause, Button::Stop] {
            assert!(should_toggle(button, true));
            assert!(!should_toggle(button, false));
        }
        assert!(!should_toggle(Button::Next, true));
        assert!(!should_toggle(Button::Previous, false));
    }

    #[test]
    fn no_track_closes_the_session_instead_of_pausing() {
        let track = Track::default();
        assert_eq!(playback_status(None, false), MediaPlaybackStatus::Closed);
        assert_eq!(playback_status(Some(&track), false), MediaPlaybackStatus::Paused);
        assert_eq!(playback_status(Some(&track), true), MediaPlaybackStatus::Playing);
    }

    #[test]
    fn metadata_detects_artist_and_album_changes_on_the_same_track() {
        let track = Track { title: "Песня".into(), ..Default::default() };
        let mut changed = track.clone();
        assert!(same_metadata(Some(&track), Some(&changed)));
        changed.artists.push("Автор".into());
        assert!(!same_metadata(Some(&track), Some(&changed)));
        changed.artists.clear();
        changed.album =
            Some(mcrate_core::AlbumRef {
                provider: track.provider, id: "1".into(), title: "Сборник".into(), kind: AlbumKind::Album
            });
        assert!(!same_metadata(Some(&track), Some(&changed)));
        assert!(!same_metadata(Some(&changed), None));
    }
}
