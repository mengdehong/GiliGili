use std::time::Duration;

use async_channel::Receiver;
use gpui_kit::{App, Task, Window};
use mpris_server::{Metadata, PlaybackStatus, Player, Time, TrackId, zbus};

use super::{Command, Playback, Snapshot, Source};
use crate::{APP_ID, APP_NAME};

pub(super) fn start(shared: impl Source, changes: Receiver<()>, _: &Window, cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        while changes.recv().await.is_ok() {
            let Some(snapshot) = shared.snapshot() else {
                continue;
            };
            if let Err(error) = setup(&shared, &changes, snapshot, cx).await {
                eprintln!("无法使用系统媒体控件：{error}");
                break;
            }
        }
    })
}

async fn setup(
    shared: &impl Source,
    changes: &Receiver<()>,
    mut snapshot: Snapshot,
    cx: &gpui_kit::AsyncApp,
) -> zbus::Result<()> {
    let player = Player::builder(APP_ID)
        .identity(APP_NAME)
        .desktop_entry(APP_ID)
        .can_control(true)
        .can_play(false)
        .can_pause(false)
        .can_seek(false)
        .can_go_next(false)
        .can_go_previous(false)
        .build()
        .await?;
    player.connect_play({
        let shared = shared.clone();
        move |_| shared.dispatch(Command::Play, |_| true)
    });
    player.connect_pause({
        let shared = shared.clone();
        move |_| shared.dispatch(Command::Pause, |_| true)
    });
    player.connect_play_pause({
        let shared = shared.clone();
        move |_| shared.dispatch(Command::Toggle, |_| true)
    });
    player.connect_next({
        let shared = shared.clone();
        move |_| shared.dispatch(Command::Next, |_| true)
    });
    player.connect_previous({
        let shared = shared.clone();
        move |_| shared.dispatch(Command::Previous, |_| true)
    });
    player.connect_seek({
        let shared = shared.clone();
        move |_, offset| shared.dispatch(Command::SeekBy(seconds(offset)), |_| true)
    });
    player.connect_set_position({
        let shared = shared.clone();
        move |_, track, position| {
            if !position.is_negative() {
                shared.dispatch(Command::SeekTo(seconds(position)), |id| {
                    track_id(id) == *track
                });
            }
        }
    });
    let _requests = cx.spawn({
        let requests = player.run();
        async move |_| requests.await
    });

    let mut previous = None;
    loop {
        publish(&player, previous.as_ref(), &snapshot).await?;
        previous = Some(snapshot);
        if changes.recv().await.is_err() {
            break;
        }
        let Some(next) = shared.snapshot() else {
            break;
        };
        snapshot = next;
    }
    Ok(())
}

async fn publish(
    player: &Player,
    previous: Option<&Snapshot>,
    next: &Snapshot,
) -> zbus::Result<()> {
    let position = time(next.position);
    player.set_position(position);
    player.set_minimum_rate(next.speed.min(1.)).await?;
    player.set_maximum_rate(next.speed.max(1.)).await?;
    player.set_rate(next.speed).await?;
    if previous.is_none_or(|previous| {
        previous.id != next.id
            || previous.duration != next.duration
            || previous.metadata != next.metadata
    }) {
        let mut metadata = Metadata::builder()
            .trackid(track_id(next.id))
            .title(next.metadata.title.as_ref());
        if let Some(artist) = &next.metadata.artist {
            metadata = metadata.artist([artist.as_ref()]);
        }
        if let Some(cover_url) = &next.metadata.cover_url {
            metadata = metadata.art_url(cover_url.as_ref());
        }
        if let Some(duration) = next.duration {
            metadata = metadata.length(time(duration));
        }
        player.set_metadata(metadata.build()).await?;
    }
    player.set_can_play(next.controllable).await?;
    player.set_can_pause(next.can_pause()).await?;
    player.set_can_seek(next.can_seek()).await?;
    player.set_can_go_next(next.can_next).await?;
    player.set_can_go_previous(next.can_previous).await?;
    player
        .set_playback_status(match next.playback {
            Playback::Playing => PlaybackStatus::Playing,
            Playback::Paused => PlaybackStatus::Paused,
            Playback::Ended => PlaybackStatus::Stopped,
        })
        .await?;
    if let Some(previous) = previous
        && previous.id == next.id
        && previous.seek_revision != next.seek_revision
    {
        player.seeked(position).await?;
    }
    Ok(())
}

fn track_id(id: u64) -> TrackId {
    TrackId::try_from(format!("/org/mpris/MediaPlayer2/Track/{id}")).unwrap()
}

fn seconds(time: Time) -> f64 {
    time.as_micros() as f64 / 1_000_000.
}

fn time(duration: Duration) -> Time {
    Time::from_micros(i64::try_from(duration.as_micros()).unwrap_or(i64::MAX))
}
