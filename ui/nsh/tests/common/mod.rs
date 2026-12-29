//! Drives the real Rust root and guest services. Headless observes native
//! components being mounted, it cannot validate a platform decoder.
use std::time::Duration;

use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::{Value, json};

pub fn key(ui: &mut Headless, key: &'static str) -> Result<(), &'static str> {
    ui.send_host_event("giligili.key", json!(key))
        .map_err(|_| "key rejected")?;
    if matches!(key, "right" | "ok") {
        ui.send_host_event("giligili.keyUp", json!(key))
            .map_err(|_| "key up rejected")?;
    }
    Ok(())
}

/// Follow the same virtualized list a remote uses without depending on the
/// number of preceding settings.
#[allow(dead_code)]
pub fn open_setting(ui: &mut Headless, id: &'static str) -> Result<(), &'static str> {
    expect(ui, "id:settings")?;
    if ui
        .screen()
        .accessibility_state("id:settings-account")
        .is_ok_and(|s| s.selected)
    {
        ui.press("id:settings-viewing")
            .map_err(|_| "viewing settings")?;
    }
    if ui.screen().id("id:settings-viewing").is_ok() && ui.screen().id(id).is_err() {
        let route: &[&str] = match id {
            "id:settings-navigation" | "id:settings-density" => &["left", "left", "ok"],
            "id:settings-feed" => &["left", "right", "ok"],
            "id:settings-remember" => &["left", "right", "right", "ok"],
            "id:settings-comment-rules" => &["left", "down", "right", "ok"],
            "id:settings-subtitles" => &["left", "down", "right", "right", "ok"],
            _ => &[],
        };
        for action in route {
            key(ui, action)?;
        }
    }
    for _ in 0..40 {
        if ui
            .screen()
            .accessibility_state(id)
            .is_ok_and(|a| a.selected)
        {
            return key(ui, "ok");
        }
        key(ui, "down")?;
    }
    Err(id)
}

#[allow(dead_code)]
pub fn wait_selected(ui: &mut Headless, id: &'static str) -> Result<(), String> {
    ui.wait_until(id, Duration::from_secs(4), |s| {
        s.accessibility_state(id).is_ok_and(|a| a.selected)
    })
}

#[track_caller]
pub fn expect(ui: &mut Headless, id: &'static str) -> Result<(), &'static str> {
    let line = std::panic::Location::caller().line();
    ui.wait_for_within(id, Duration::from_secs(15))
        .map_err(|_| {
            // The same selector occurs at several navigation steps. Never
            // include the full accessibility tree or remote data on failure.
            eprintln!(
                "check line={line} empty={} card={} restricted={}",
                ui.screen().id("id:grid-empty").is_ok(),
                ui.screen().id("id:video-card-1").is_ok(),
                ui.screen().id("id:library-sign-in").is_ok(),
            );
            id
        })
}

#[allow(dead_code)]
pub fn media_id(screen: &nsh_testing::Screen) -> Option<i64> {
    let view = screen.native_component("id:native-player").ok()??;
    view.props.get("source")?.get("id")?.as_i64()
}

#[allow(dead_code)]
pub fn wait_media(ui: &mut Headless, after: i64) -> Result<i64, &'static str> {
    ui.wait_until("media source", Duration::from_secs(20), |screen| {
        media_id(screen).is_some_and(|id| id > after)
    })
    .map_err(|_| "media did not resolve")?;
    media_id(ui.screen()).ok_or("media identity")
}

#[allow(dead_code)]
pub fn guest() -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_with_pip(false)
}

#[allow(dead_code)]
pub fn guest_with_pip(
    pip: bool,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_platform(true, pip, false)
}

#[allow(dead_code)]
pub fn guest_platform(
    tv: bool,
    pip: bool,
    offline: bool,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_with_device(tv, pip, offline, false, None)
}

#[allow(dead_code)]
pub fn guest_with_device(
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_with_mode(tv, pip, offline, secure_storage, smallest_width_dp, true)
}

#[allow(dead_code)]
pub fn guest_live() -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_live_with_pip(false)
}

#[allow(dead_code)]
pub fn guest_live_with_pip(
    pip: bool,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_live_platform(true, pip, false)
}

#[allow(dead_code)]
pub fn guest_live_platform(
    tv: bool,
    pip: bool,
    offline: bool,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_live_with_device(tv, pip, offline, false, None)
}

#[allow(dead_code)]
pub fn guest_live_with_device(
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_with_mode(tv, pip, offline, secure_storage, smallest_width_dp, false)
}

fn guest_with_mode(
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
    offline_replay: bool,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|_| "temporary root")?;
    let ui = guest_in_with_mode(
        private.path(),
        tv,
        pip,
        offline,
        secure_storage,
        smallest_width_dp,
        offline_replay,
    )?;
    Ok((private, ui))
}

#[allow(dead_code)]
pub fn guest_in(
    dir: &std::path::Path,
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
) -> Result<Headless, &'static str> {
    guest_in_with_mode(
        dir,
        tv,
        pip,
        offline,
        secure_storage,
        smallest_width_dp,
        true,
    )
}

#[allow(dead_code)]
pub fn guest_live_in(
    dir: &std::path::Path,
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
) -> Result<Headless, &'static str> {
    guest_in_with_mode(
        dir,
        tv,
        pip,
        offline,
        secure_storage,
        smallest_width_dp,
        false,
    )
}

fn guest_in_with_mode(
    dir: &std::path::Path,
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
    offline_replay: bool,
) -> Result<Headless, &'static str> {
    let root = windowed_root::<ui_nsh::App>()
        .app_id("io.github.giligili.test")
        .links(ui_nsh::incoming_links())
        .capabilities_json(r#"{"clipboard":true,"picker":true,"host":["giligili.secure","giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.clearAppData","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"],"network":{"hosts":["hdslb.com","*.hdslb.com"]}}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    let launch = json!({"tv":tv, "smallest_width_dp":smallest_width_dp, "can_rotate":false, "online_audio":true, "system_media":true, "audio_disconnect":true,"playback_tuning":true,"caption_drag":true, "background_audio":!tv, "pip":pip, "secure_storage":secure_storage, "system_menu":true, "offline":offline, "incoming":true,"clipboard":true,
        "offline_replay":offline_replay, "files":dir.join("files"),"cache":dir.join("cache")});
    cfg.host
        .send("giligili.environment", launch)
        .map_err(|_| "launch environment")?;
    cfg.host.handle("giligili.secure", move |call| {
        call.resolve(json!(secure_storage))
    });
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    cfg.host
        .handle("giligili.rotate", |call| call.resolve(json!(false)));
    cfg.host
        .handle("giligili.clearAppData", |call| call.resolve(json!(true)));
    let mut ui = Headless::start(cfg).map_err(|_| "headless start")?;
    ui.first_render().map_err(|_| "initial render")?;
    Ok(ui)
}

#[allow(dead_code)]
pub fn open_upload(ui: &mut Headless, url: &str) -> Result<i64, &'static str> {
    ui.answer_dialogs_myself();
    ui.send_url_scheme(url);
    ui.wait_until("offer", Duration::from_secs(5), |s| !s.dialogs().is_empty())
        .map_err(|_| "link")?;
    ui.answer_dialog(nsh_testing::DialogAnswer::Press("打开".into()))
        .map_err(|_| "accept")?;
    wait_media(ui, 0)
}

#[allow(dead_code)]
pub fn check_double_tap_playback(ui: &mut Headless, fraction: f32) -> Result<(), String> {
    let size = stage_size(ui)?;
    let at = point(size.width * fraction, size.height * 0.5);
    ui.clear_commands();
    let playing = ui.screen().id("id:player-pause").is_ok();
    ui.press_at("id:player-stage", at)?;
    if playing {
        assert!(ui.screen().id("id:player-bottom-bar").is_err());
    }
    ui.press_at("id:player-stage", at)?;
    let actions = ui
        .screen()
        .commands()
        .iter()
        .filter_map(|(_, cmd)| match cmd {
            nsh_core::Command::Native { name, .. }
                if matches!(name.as_ref(), "toggle" | "seek") =>
            {
                Some(name.as_ref())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(actions, ["toggle"]);
    assert_eq!(stage_size(ui)?, size);
    Ok(())
}

#[allow(dead_code)]
pub fn stage_size(ui: &Headless) -> Result<Size<Points>, &'static str> {
    ui.screen()
        .layout("id:native-player")
        .ok()
        .flatten()
        .map(|l| l.bounds.size)
        .ok_or("stage")
}

#[allow(dead_code)]
pub fn open_cdn(ui: &mut Headless) -> Result<(), String> {
    expect(ui, "id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-4")?;
    ui.press("id:settings-cat-4")?;
    ui.press("id:settings-diagnostics")?;
    ui.wait_for("id:settings-cdn-start")?;
    Ok(())
}
