use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_channel::Receiver;
use gpui_kit::{App, Task, Window};
use media_core::playback::SEEK_SECONDS;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
        SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    },
    Storage::Streams::RandomAccessStreamReference,
    Win32::{Foundation::HWND, System::WinRT::ISystemMediaTransportControlsInterop},
    core::{HSTRING, Ref, Result, factory},
};

use super::{Command, Metadata, Playback, Snapshot, Source};

const TICKS_PER_SECOND: u32 = 10_000_000;

pub(super) fn start(
    source: impl Source,
    changes: Receiver<()>,
    window: &Window,
    cx: &App,
) -> Task<()> {
    let hwnd = HasWindowHandle::window_handle(window)
        .ok()
        .and_then(|handle| match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
            _ => None,
        });
    cx.spawn(async move |_| {
        if let Some(hwnd) = hwnd
            && let Err(error) = run(source, changes, hwnd).await
        {
            eprintln!("无法使用 Windows 系统媒体控件：{error}");
        }
    })
}

async fn run(source: impl Source, changes: Receiver<()>, hwnd: HWND) -> Result<()> {
    let mut session = None;
    loop {
        if let Some(snapshot) = source.snapshot() {
            let session = match &mut session {
                Some(session) => session,
                slot @ None => slot.insert(Session::new(hwnd, source.clone())?),
            };
            session.publish(snapshot)?;
        } else {
            session = None;
        }
        if changes.recv().await.is_err() {
            return Ok(());
        }
    }
}

struct Session<S> {
    controls: SystemMediaTransportControls,
    commands: Arc<Mutex<Commands<S>>>,
    button: Option<i64>,
    position: Option<i64>,
    previous: Option<Snapshot>,
}

struct Commands<S> {
    source: S,
    track: Option<u64>,
}

impl<S: Source> Commands<S> {
    fn dispatch(&self, command: Command) {
        if let Some(track) = self.track {
            self.source.dispatch(command, |id| id == track);
        }
    }
}

impl<S: Source> Session<S> {
    fn new(hwnd: HWND, source: S) -> Result<Self> {
        let interop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };
        let mut session = Self {
            controls,
            commands: Arc::new(Mutex::new(Commands {
                source,
                track: None,
            })),
            button: None,
            position: None,
            previous: None,
        };
        let commands = session.commands.clone();
        session.button = Some(session.controls.ButtonPressed(&TypedEventHandler::new(
            move |_, args: Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
                let command = match args.ok()?.Button()? {
                    Button::Play => Command::Play,
                    Button::Pause => Command::Pause,
                    Button::Next => Command::Next,
                    Button::Previous => Command::Previous,
                    Button::FastForward => Command::SeekBy(f64::from(SEEK_SECONDS)),
                    Button::Rewind => Command::SeekBy(-f64::from(SEEK_SECONDS)),
                    _ => return Ok(()),
                };
                if let Ok(commands) = commands.lock() {
                    commands.dispatch(command);
                }
                Ok(())
            },
        ))?);
        let commands = session.commands.clone();
        session.position = Some(session.controls.PlaybackPositionChangeRequested(
            &TypedEventHandler::new(
                move |_, args: Ref<'_, PlaybackPositionChangeRequestedEventArgs>| {
                    let ticks = args.ok()?.RequestedPlaybackPosition()?.Duration;
                    if ticks >= 0
                        && let Ok(commands) = commands.lock()
                    {
                        commands
                            .dispatch(Command::SeekTo(ticks as f64 / f64::from(TICKS_PER_SECOND)));
                    }
                    Ok(())
                },
            ),
        )?);
        Ok(session)
    }

    fn publish(&mut self, next: Snapshot) -> Result<()> {
        let previous = self.previous.as_ref();
        let new_track = previous.is_none_or(|snapshot| snapshot.id != next.id);
        if new_track && let Ok(mut commands) = self.commands.lock() {
            commands.track = None;
        }
        if new_track || previous.is_some_and(|snapshot| snapshot.metadata != next.metadata) {
            self.publish_metadata(&next.metadata)?;
        }

        let buttons = |snapshot: &Snapshot| {
            (
                snapshot.controllable,
                snapshot.can_pause(),
                snapshot.controllable && snapshot.can_previous,
                snapshot.controllable && snapshot.can_next,
                snapshot.can_seek(),
            )
        };
        let next_buttons = buttons(&next);
        if previous.map(buttons) != Some(next_buttons) {
            let (play, pause, previous, next, seek) = next_buttons;
            self.controls.SetIsPlayEnabled(play)?;
            self.controls.SetIsPauseEnabled(pause)?;
            self.controls.SetIsPreviousEnabled(previous)?;
            self.controls.SetIsNextEnabled(next)?;
            self.controls.SetIsFastForwardEnabled(seek)?;
            self.controls.SetIsRewindEnabled(seek)?;
        }

        if previous.map(|snapshot| snapshot.playback) != Some(next.playback) {
            self.controls.SetPlaybackStatus(match next.playback {
                Playback::Playing => MediaPlaybackStatus::Playing,
                Playback::Paused => MediaPlaybackStatus::Paused,
                Playback::Ended => MediaPlaybackStatus::Stopped,
            })?;
        }
        if next.speed.is_finite()
            && next.speed > 0.0
            && previous.map(|snapshot| snapshot.speed) != Some(next.speed)
        {
            self.controls.SetPlaybackRate(next.speed)?;
        }

        let timeline = |snapshot: &Snapshot| {
            (
                snapshot.duration,
                snapshot.can_seek(),
                snapshot.playback,
                snapshot
                    .duration
                    .map(|duration| snapshot.position.min(duration).as_secs()),
                snapshot.seek_revision,
            )
        };
        if new_track || previous.map(timeline) != Some(timeline(&next)) {
            self.publish_timeline(&next)?;
        }
        if new_track && let Ok(mut commands) = self.commands.lock() {
            commands.track = Some(next.id);
        }
        if previous.is_none() {
            self.controls.SetIsEnabled(true)?;
        }
        self.previous = Some(next);
        Ok(())
    }

    fn publish_metadata(&self, metadata: &Metadata) -> Result<()> {
        let updater = self.controls.DisplayUpdater()?;
        updater.ClearAll()?;
        updater.SetType(MediaPlaybackType::Music)?;
        let properties = updater.MusicProperties()?;
        properties.SetTitle(&HSTRING::from(metadata.title.as_ref()))?;
        if let Some(artist) = &metadata.artist {
            properties.SetArtist(&HSTRING::from(artist.as_ref()))?;
        }
        if let Some(cover) = &metadata.cover_url {
            let thumbnail = Uri::CreateUri(&HSTRING::from(cover.as_ref()))
                .and_then(|uri| RandomAccessStreamReference::CreateFromUri(&uri))
                .and_then(|stream| updater.SetThumbnail(&stream));
            if let Err(error) = thumbnail {
                eprintln!("无法设置 Windows 系统媒体封面：{}", error.code());
            }
        }
        updater.Update()
    }

    fn publish_timeline(&self, snapshot: &Snapshot) -> Result<()> {
        let properties = SystemMediaTransportControlsTimelineProperties::new()?;
        let duration = snapshot.duration.unwrap_or_default();
        let position = time(snapshot.position.min(duration));
        let end = time(duration);
        let seekable = snapshot.can_seek();
        properties.SetStartTime(TimeSpan::default())?;
        properties.SetEndTime(end)?;
        properties.SetMinSeekTime(if seekable {
            TimeSpan::default()
        } else {
            position
        })?;
        properties.SetMaxSeekTime(if seekable { end } else { position })?;
        properties.SetPosition(position)?;
        self.controls.UpdateTimelineProperties(&properties)
    }
}

impl<S> Drop for Session<S> {
    fn drop(&mut self) {
        if let Ok(mut commands) = self.commands.lock() {
            commands.track = None;
        }
        let _ = self.controls.SetIsEnabled(false);
        if let Some(token) = self.button.take() {
            let _ = self.controls.RemoveButtonPressed(token);
        }
        if let Some(token) = self.position.take() {
            let _ = self.controls.RemovePlaybackPositionChangeRequested(token);
        }
        let _ = self.controls.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        if let Ok(updater) = self.controls.DisplayUpdater() {
            let _ = updater.ClearAll();
            let _ = updater.Update();
        }
    }
}

fn time(duration: Duration) -> TimeSpan {
    TimeSpan {
        Duration: i64::try_from(duration.as_nanos() / u128::from(1_000_000_000 / TICKS_PER_SECOND))
            .unwrap_or(i64::MAX),
    }
}
