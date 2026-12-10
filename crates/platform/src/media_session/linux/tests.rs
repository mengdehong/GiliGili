use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

use async_channel::Sender;
use futures_util::{
    StreamExt,
    future::{AbortHandle, Abortable},
};
use mpris_server::{Time, zbus};
use zbus::{Connection, OwnedVariant, Proxy, fdo::DBusProxy};

use super::{APP_ID, run};
use crate::{
    APP_NAME,
    media_session::{Command, Metadata, Playback, Snapshot, Source},
};

#[derive(Clone)]
struct TestSource {
    phase: Arc<AtomicU8>,
    commands: Sender<Command>,
}

impl Source for TestSource {
    fn snapshot(&self) -> Option<Snapshot> {
        let phase = self.phase.load(Ordering::Relaxed);
        (phase != 0).then(|| Snapshot {
            id: 1,
            metadata: Metadata {
                title: "Test track".into(),
                artist: None,
                cover_url: None,
            },
            playback: if phase == 1 {
                Playback::Playing
            } else {
                Playback::Paused
            },
            position: Duration::from_secs(u64::from(phase - 1)),
            duration: Some(Duration::from_secs(60)),
            seek_revision: u64::from(phase - 1),
            controllable: true,
            seekable: true,
            can_previous: false,
            can_next: false,
            live: false,
            speed: 1.0,
        })
    }

    fn dispatch(&self, command: Command, matches_track: impl FnOnce(u64) -> bool) {
        if self.snapshot().is_some_and(|snapshot| matches_track(snapshot.id)) {
            let _ = self.commands.try_send(command);
        }
    }
}

#[tokio::test]
#[ignore = "run on an isolated session bus with dbus-run-session"]
async fn linux_media_session_serves_requests_and_can_reopen() -> Result<(), Box<dyn std::error::Error>> {
    let phase = Arc::new(AtomicU8::new(0));
    let (commands, received) = async_channel::unbounded();
    let (changed, changes) = async_channel::bounded(1);
    let (abort, registration) = AbortHandle::new_pair();
    let source = TestSource { phase: phase.clone(), commands };
    let client = Connection::session().await?;
    let bus = DBusProxy::new(&client).await?;
    let service = format!("org.mpris.MediaPlayer2.{APP_ID}");
    let root_interface = "org.mpris.MediaPlayer2";
    let player_interface = "org.mpris.MediaPlayer2.Player";
    let path = "/org/mpris/MediaPlayer2";
    let mut owners = bus.receive_name_owner_changed_with_args(&[(0, &service)]).await?;

    tokio::time::timeout(Duration::from_secs(10), async {
        futures_util::try_join!(
            async {
                if let Ok(result) = Abortable::new(run(source, changes), registration).await {
                    result?;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            },
            async move {
                for cancel in [false, true] {
                    phase.store(1, Ordering::Relaxed);
                    changed.send(()).await?;
                    let registered = owners.next().await.ok_or("missing MPRIS registration")?;
                    let args = registered.args()?;
                    let owner = args.new_owner().as_ref().ok_or("missing MPRIS bus owner")?;
                    let root = Proxy::new(&client, owner.as_str(), path, root_interface).await?;
                    let player = Proxy::new(&client, owner.as_str(), path, player_interface).await?;
                    assert_eq!(root.get_property::<String>("Identity").await?, APP_NAME);
                    assert_eq!(player.get_property::<String>("PlaybackStatus").await?, "Playing");
                    let metadata: HashMap<String, OwnedVariant> =
                        player.get_property("Metadata").await?;
                    let title = metadata.get("xesam:title").ok_or("missing track title")?;
                    assert_eq!(<&str>::try_from(title)?, "Test track");
                    player.call::<_, _, ()>("PlayPause", &()).await?;
                    assert!(matches!(received.recv().await?, Command::Toggle));

                    let props =
                        Proxy::new(&client, owner.as_str(), path, "org.freedesktop.DBus.Properties")
                            .await?;
                    let mut properties = props.receive_signal("PropertiesChanged").await?;
                    let mut seeked = player.receive_signal("Seeked").await?;
                    phase.store(2, Ordering::Relaxed);
                    changed.send(()).await?;
                    let updated = properties.next().await.ok_or("missing MPRIS property signal")?;
                    let (interface, values, _): (String, HashMap<String, OwnedVariant>, Vec<String>) =
                        updated.body().deserialize()?;
                    assert_eq!(interface, player_interface);
                    let status = values.get("PlaybackStatus").ok_or("missing playback update")?;
                    assert_eq!(<&str>::try_from(status)?, "Paused");
                    let seeked = seeked.next().await.ok_or("missing MPRIS seek signal")?;
                    assert_eq!(seeked.body().deserialize::<Time>()?, Time::from_micros(1_000_000));

                    futures_util::try_join!(
                        async {
                            for _ in 0..8 {
                                props.call_noreply("GetAll", &(root_interface,)).await?;
                                props.call_noreply("GetAll", &(player_interface,)).await?;
                            }
                            Ok::<_, Box<dyn std::error::Error>>(())
                        },
                        async {
                            if cancel {
                                abort.abort();
                            } else {
                                phase.store(0, Ordering::Relaxed);
                                changed.send(()).await?;
                            }
                            let released = owners.next().await.ok_or("missing MPRIS deregistration")?;
                            assert!(released.args()?.new_owner().as_ref().is_none());
                            Ok::<_, Box<dyn std::error::Error>>(())
                        },
                    )?;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            }
        )
    })
    .await??;
    Ok(())
}
