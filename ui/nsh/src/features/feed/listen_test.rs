//! An actual guest queue with a known interactive entry between two
//! ordinary uploads. Only the player status and key events are injected.
use super::*;
use mobile_client::playlist::{Entries, Start};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, Screen, windowed_root};
use serde_json::json;
use std::time::Duration;

#[component]
fn ListeningQueue() -> impl IntoElement {
    crate::with_shell(|shell| {
        let nav = detail::Navigation::new();
        let cards = ["BV1vYsL6AEu2", "BV11t411n7EH", "BV1B7411m7LV"].map(|id| {
            let mut card = tests::sample_page(1).items.remove(0);
            card.target = Target::Online(catalog::direct(id).expect("valid test id"));
            card
        });
        let entries = Entries::capture(cards.iter(), None);
        shell.load(
            Task::new(),
            Priority::Interactive,
            move |app| entries.start(app, Start::Audio, false, false),
            move |result| nav.start_queue(result.expect("valid queue")),
        );
        view()
            .size_full()
            .child(dynamic(move || match nav.route.get() {
                detail::DetailRoute::Closed => None,
                route @ (detail::DetailRoute::Open { .. }
                | detail::DetailRoute::Restoring { .. }) => Some(untracked(|| {
                    detail::page(shell, route, nav, |_, _| {}, None)
                })),
            }))
    })
}

fn source(s: &Screen) -> Option<Value> {
    let view = s.native_component("id:native-player").ok()??;
    let src = view.props.get("source")?;
    src.is_object().then(|| src.clone())
}

#[track_caller]
fn next(ui: &mut Headless, after: i64, listen: bool) -> Result<i64, &'static str> {
    let line = std::panic::Location::caller().line();
    ui.wait_until("media", Duration::from_secs(20), |s| {
        source(s).is_some_and(|value| value["id"].as_i64().is_some_and(|id| id > after))
    })
    .map_err(|_| {
        eprintln!("missing media source at line {line}, audio only={listen}");
        "waiting for source"
    })?;
    let data = source(ui.screen()).ok_or("media source")?;
    let video = data["video"].as_array().ok_or("video candidates")?;
    let audio = data["audio"].as_array().ok_or("audio candidates")?;
    assert_eq!(video.is_empty(), listen);
    assert_eq!(data["audioOnly"].as_bool(), Some(listen));
    if listen {
        assert!(
            !audio.is_empty()
                && audio
                    .iter()
                    .all(|a| a.as_str().is_some_and(|v| v.starts_with("https://")))
        );
        assert!(ui.screen().id("id:player-audio").is_ok());
        assert!(ui.screen().id("id:player-captions").is_err());
        assert!(ui.screen().id("id:player-danmaku").is_err());
    }
    data["id"].as_i64().ok_or("id")
}

fn report(ui: &mut Headless, id: i64, position: u64, playing: bool) -> Result<(), &'static str> {
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id, "phase":"ready","audioReady":true, "playing":playing, "requested":playing,
            "positionMs":position,"durationMs":1200000, "foreground":true
        }),
    )
    .map_err(|_| "media status")
}

#[test]
#[ignore = "three public guest video catalogs, run in a separate process"]
fn unsupported_entry_only_switches_to_video_after_explicit_play() -> Result<(), &'static str> {
    let private = tempfile::tempdir().map_err(|_| "temporary storage")?;
    let root = windowed_root::<ListeningQueue>()
        .app_id("io.github.giligili.listening")
        .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen"]}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    let dir = private.path();
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    let start = json!({"tv":true,"online_audio":true,"secure_storage":false,"files":dir.join("files"),"cache":dir.join("cache")});
    cfg.host
        .send("giligili.environment", start)
        .map_err(|_| "launch environment")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    cfg.host
        .handle("giligili.fullscreen", |call| call.resolve(Value::Null));
    let mut ui = Headless::start(cfg).map_err(|_| "headless start")?;
    ui.first_render().map_err(|_| "first render")?;
    let key = |ui: &mut Headless, button| {
        ui.send_host_event("giligili.key", json!(button))
            .map_err(|_| "key")
    };
    let blocked = |ui: &mut Headless| {
        ui.wait_for_within("text:播放视频", Duration::from_secs(15))
            .map_err(|_| "expected explicit choice")?;
        assert!(source(ui.screen()).is_none());
        Ok::<_, &'static str>(())
    };
    let first = next(&mut ui, 0, true)?;
    report(&mut ui, first, 52341, true)?;
    key(&mut ui, "next")?;
    blocked(&mut ui)?;
    key(&mut ui, "next")?;
    let third = next(&mut ui, first, true)?;
    assert_eq!(
        source(ui.screen()).ok_or("third audio")?["playing"].as_bool(),
        Some(true)
    );
    report(&mut ui, third, 27104, false)?;
    ui.send_host_event("giligili.shortcut", json!("a"))
        .map_err(|_| "restore video")?;
    let video = next(&mut ui, third, false)?;
    let state = source(ui.screen()).ok_or("no video source")?;
    assert_eq!(state["positionMs"].as_u64(), Some(27104));
    assert_eq!(state["playing"].as_bool(), Some(false));
    report(&mut ui, third, 0, false)?;
    key(&mut ui, "menu")?;
    key(&mut ui, "down")?;
    assert!(
        ui.screen()
            .accessibility_state("id:more-audio-only")
            .is_ok_and(|s| s.selected)
    );
    key(&mut ui, "ok")?;
    let listening = next(&mut ui, video, true)?;
    assert_eq!(
        source(ui.screen()).ok_or("no sound")?["positionMs"].as_u64(),
        Some(27104)
    );
    key(&mut ui, "previous")?;
    blocked(&mut ui)?;
    key(&mut ui, "previous")?;
    let previous = next(&mut ui, listening, true)?;
    assert_eq!(
        source(ui.screen()).ok_or("first audio")?["playing"].as_bool(),
        Some(false)
    );
    key(&mut ui, "next")?;
    blocked(&mut ui)?;
    key(&mut ui, "ok")?;
    next(&mut ui, previous, false)?;
    assert_eq!(
        source(ui.screen()).ok_or("explicit play")?["playing"].as_bool(),
        Some(true)
    );
    Ok(())
}
