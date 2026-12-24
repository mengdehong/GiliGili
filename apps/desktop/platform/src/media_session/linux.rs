#[path = "linux/player.rs"]
mod player;

#[cfg(test)]
#[path = "linux/tests.rs"]
mod tests;

use async_channel::Receiver;
use gpui_kit::{App, Task, Window};
use mpris_server::{Property, Server, Signal, zbus};

use self::player::{Player, maximum_rate, metadata, minimum_rate, playback_status, time};
use super::{Snapshot, Source};
use crate::APP_ID;

pub(super) fn start(shared: impl Source, changes: Receiver<()>, _: &Window, cx: &App) -> Task<()> {
    cx.spawn(async move |_| {
        if let Err(error) = run(shared, changes).await {
            eprintln!("无法使用系统媒体控件：{error}");
        }
    })
}

async fn run(shared: impl Source, changes: Receiver<()>) -> zbus::Result<()> {
    while changes.recv().await.is_ok() {
        if let Some(snapshot) = shared.snapshot() {
            setup(&shared, &changes, snapshot).await?;
        }
    }
    Ok(())
}

async fn setup<S: Source>(
    shared: &S,
    changes: &Receiver<()>,
    mut previous: Snapshot,
) -> zbus::Result<()> {
    let server = Server::new(APP_ID, Player(shared.clone())).await?;
    while changes.recv().await.is_ok() {
        let Some(next) = shared.snapshot() else {
            break;
        };
        publish(&server, &previous, &next).await?;
        previous = next;
    }
    server.release_bus_name().await?;
    Ok(())
}

async fn publish(
    server: &Server<Player<impl Source>>,
    previous: &Snapshot,
    next: &Snapshot,
) -> zbus::Result<()> {
    let metadata = (previous.id != next.id
        || previous.duration != next.duration
        || previous.metadata != next.metadata)
        .then(|| metadata(next).map(Property::Metadata))
        .transpose()?;
    let changes = [
        metadata,
        changed(playback_status(previous), playback_status(next), Property::PlaybackStatus),
        changed(previous.speed, next.speed, Property::Rate),
        changed(minimum_rate(previous), minimum_rate(next), Property::MinimumRate),
        changed(maximum_rate(previous), maximum_rate(next), Property::MaximumRate),
        changed(previous.controllable, next.controllable, Property::CanPlay),
        changed(previous.can_pause(), next.can_pause(), Property::CanPause),
        changed(previous.can_seek(), next.can_seek(), Property::CanSeek),
        changed(previous.can_next, next.can_next, Property::CanGoNext),
        changed(previous.can_previous, next.can_previous, Property::CanGoPrevious),
    ];
    server.properties_changed(changes.into_iter().flatten()).await?;
    if previous.id == next.id && previous.seek_revision != next.seek_revision {
        server.emit(Signal::Seeked { position: time(next.position) }).await?;
    }
    Ok(())
}

fn changed<T: PartialEq>(before: T, after: T, property: impl FnOnce(T) -> Property) -> Option<Property> {
    (before != after).then(|| property(after))
}
