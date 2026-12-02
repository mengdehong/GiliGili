use async_channel::Receiver;
use gpui_kit::{App, Task, Window};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};

use super::{Command, Playback, Snapshot, Source};
use crate::{APP_ID, APP_NAME};
use media_core::playback::SEEK_SECONDS;

pub(super) fn start(
    shared: impl Source,
    changes: Receiver<()>,
    window: &Window,
    cx: &App,
) -> Task<()> {
    #[cfg(target_os = "windows")]
    let hwnd = {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        HasWindowHandle::window_handle(window)
            .ok()
            .and_then(|handle| match handle.as_raw() {
                RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                _ => None,
            })
    };
    #[cfg(target_os = "macos")]
    let hwnd = {
        let _ = window;
        None
    };
    cx.spawn(async move |_| {
        #[cfg(target_os = "windows")]
        if hwnd.is_none() {
            return;
        }
        if let Err(error) = setup(shared, changes, hwnd).await {
            eprintln!("无法使用系统媒体控件：{error}");
        }
    })
}

async fn setup(
    shared: impl Source,
    changes: Receiver<()>,
    hwnd: Option<isize>,
) -> Result<(), souvlaki::Error> {
    let mut controls = MediaControls::new(PlatformConfig {
        dbus_name: APP_ID,
        display_name: APP_NAME,
        hwnd: hwnd.map(|handle| handle as *mut _),
    })?;
    controls.attach({
        let shared = shared.clone();
        move |event| {
            let command = match event {
                MediaControlEvent::Play => Command::Play,
                MediaControlEvent::Pause => Command::Pause,
                MediaControlEvent::Toggle => Command::Toggle,
                MediaControlEvent::Next | MediaControlEvent::Seek(SeekDirection::Forward) => {
                    Command::SeekBy(f64::from(SEEK_SECONDS))
                }
                MediaControlEvent::Previous | MediaControlEvent::Seek(SeekDirection::Backward) => {
                    Command::SeekBy(-f64::from(SEEK_SECONDS))
                }
                MediaControlEvent::SeekBy(direction, duration) => Command::SeekBy(
                    duration.as_secs_f64()
                        * if direction == SeekDirection::Forward {
                            1.
                        } else {
                            -1.
                        },
                ),
                MediaControlEvent::SetPosition(position) => {
                    Command::SeekTo(position.0.as_secs_f64())
                }
                _ => return,
            };
            shared.dispatch(command, |_| true);
        }
    })?;

    let mut previous: Option<Snapshot> = None;
    while changes.recv().await.is_ok() {
        let next = shared.snapshot();
        if previous
            .as_ref()
            .map(|snapshot| (snapshot.id, snapshot.duration))
            != next
                .as_ref()
                .map(|snapshot| (snapshot.id, snapshot.duration))
        {
            controls.set_metadata(MediaMetadata {
                title: Some(next.as_ref().map_or("", |snapshot| snapshot.title.as_ref())),
                duration: next.as_ref().and_then(|snapshot| snapshot.duration),
                ..MediaMetadata::default()
            })?;
        }
        let playback = |snapshot: Option<&Snapshot>| {
            let Some(snapshot) = snapshot else {
                return MediaPlayback::Stopped;
            };
            let progress = snapshot.duration.map(|_| MediaPosition(snapshot.position));
            match snapshot.playback {
                Playback::Playing => MediaPlayback::Playing { progress },
                Playback::Paused => MediaPlayback::Paused { progress },
                Playback::Ended => MediaPlayback::Stopped,
            }
        };
        let state = |snapshot: &Snapshot| {
            (
                snapshot.playback,
                snapshot.position.as_secs(),
                snapshot.seek_revision,
            )
        };
        if previous.as_ref().map(state) != next.as_ref().map(state) {
            controls.set_playback(playback(next.as_ref()))?;
        }
        previous = next;
    }
    Ok(())
}
