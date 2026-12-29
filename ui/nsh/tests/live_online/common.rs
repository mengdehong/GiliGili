use std::time::Duration;

use nsh_core::prelude::*;
use nsh_testing::Headless;

pub use crate::shared::{
    card_widths, expect, key, media_controls, navigation, open_cdn, open_setting, wait_selected,
};

pub fn media_id(screen: &nsh_testing::Screen) -> Option<i64> {
    let view = screen.native_component("id:native-player").ok()??;
    view.props.get("source")?.get("id")?.as_i64()
}

pub fn wait_media(ui: &mut Headless, after: i64) -> Result<i64, &'static str> {
    ui.wait_until("media source", Duration::from_secs(20), |screen| {
        media_id(screen).is_some_and(|id| id > after)
    })
    .map_err(|_| "media did not resolve")?;
    media_id(ui.screen()).ok_or("media identity")
}

pub fn guest_live() -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_live_with_pip(false)
}

pub fn guest_live_with_pip(
    pip: bool,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_live_platform(true, pip, false)
}

pub fn guest_live_platform(
    tv: bool,
    pip: bool,
    offline: bool,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    guest_live_with_device(tv, pip, offline, false, None)
}

pub fn guest_live_with_device(
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), &'static str> {
    crate::shared::guest_with_mode(tv, pip, offline, secure_storage, smallest_width_dp, false)
}

pub fn guest_live_in(
    dir: &std::path::Path,
    tv: bool,
    pip: bool,
    offline: bool,
    secure_storage: bool,
    smallest_width_dp: Option<u16>,
) -> Result<Headless, &'static str> {
    crate::shared::guest_in_with_mode(
        dir,
        tv,
        pip,
        offline,
        secure_storage,
        smallest_width_dp,
        false,
    )
}

pub fn open_upload(ui: &mut Headless, url: &str) -> Result<i64, &'static str> {
    ui.answer_dialogs_myself();
    ui.send_url_scheme(url);
    ui.wait_until("offer", Duration::from_secs(5), |s| !s.dialogs().is_empty())
        .map_err(|_| "link")?;
    ui.answer_dialog(nsh_testing::DialogAnswer::Press("打开".into()))
        .map_err(|_| "accept")?;
    wait_media(ui, 0)
}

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

pub fn stage_size(ui: &Headless) -> Result<Size<Points>, &'static str> {
    ui.screen()
        .layout("id:native-player")
        .ok()
        .flatten()
        .map(|l| l.bounds.size)
        .ok_or("stage")
}
