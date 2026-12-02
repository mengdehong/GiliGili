use std::time::Duration;

use async_channel::Receiver;
use gpui_kit::{App, Task, Window};
use mpris_server::{Metadata, PlaybackStatus, Player, Time, TrackId, zbus};

use super::{Command, Playback, Snapshot, Source};
use crate::{APP_ID, APP_NAME};
use media_core::playback::SEEK_SECONDS;

pub(super) fn start(shared: impl Source, changes: Receiver<()>, _: &Window, cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        if let Err(error) = setup(shared, changes, cx).await {
            eprintln!("无法使用系统媒体控件：{error}");
        }
    })
}

async fn setup(
    shared: impl Source,
    changes: Receiver<()>,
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
        move |_| shared.dispatch(Command::SeekBy(f64::from(SEEK_SECONDS)), |_| true)
    });
    player.connect_previous({
        let shared = shared.clone();
        move |_| shared.dispatch(Command::SeekBy(-f64::from(SEEK_SECONDS)), |_| true)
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
    while changes.recv().await.is_ok() {
        let next = shared.snapshot();
        publish(&player, previous.as_ref(), next.as_ref()).await?;
        previous = next;
    }
    Ok(())
}

async fn publish(
    player: &Player,
    previous: Option<&Snapshot>,
    next: Option<&Snapshot>,
) -> zbus::Result<()> {
    let position = time(next.map_or(Duration::ZERO, |snapshot| snapshot.position));
    player.set_position(position);
    let speed = next.map_or(1., |snapshot| snapshot.speed);
    player.set_minimum_rate(speed.min(1.)).await?;
    player.set_maximum_rate(speed.max(1.)).await?;
    player.set_rate(speed).await?;
    if previous.map(|snapshot| (snapshot.id, snapshot.duration))
        != next.map(|snapshot| (snapshot.id, snapshot.duration))
    {
        let metadata = match next {
            Some(snapshot) => {
                let mut metadata = Metadata::builder()
                    .trackid(track_id(snapshot.id))
                    .title(snapshot.title.as_ref());
                if let Some(duration) = snapshot.duration {
                    metadata = metadata.length(time(duration));
                }
                metadata.build()
            }
            None => Metadata::new(),
        };
        player.set_metadata(metadata).await?;
    }
    player
        .set_can_play(next.is_some_and(|snapshot| snapshot.controllable))
        .await?;
    player
        .set_can_pause(next.is_some_and(Snapshot::can_pause))
        .await?;
    let seekable = next.is_some_and(Snapshot::can_seek);
    player.set_can_seek(seekable).await?;
    player.set_can_go_next(seekable).await?;
    player.set_can_go_previous(seekable).await?;
    player
        .set_playback_status(match next.map(|snapshot| snapshot.playback) {
            Some(Playback::Playing) => PlaybackStatus::Playing,
            Some(Playback::Paused) => PlaybackStatus::Paused,
            Some(Playback::Ended) | None => PlaybackStatus::Stopped,
        })
        .await?;
    if let Some((previous, next)) = previous.zip(next)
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
