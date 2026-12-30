use crate::common::*;
use nsh_core::{
    Checked,
    prelude::{Size, point, px},
};
use std::time::Duration;

#[test]
fn phone_settings_switch_commits_once_and_restores_saved_state() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(640.),
    })
    .map_err(|e| e.to_string())?;
    expect(&mut ui, "id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.press("id:mine-settings")?;
    let autoplay = "id:settings-autoplay";
    let muted = "id:settings-muted";
    expect(&mut ui, autoplay)?;
    assert_eq!(
        ui.screen().accessibility_state(autoplay)?.checked,
        Some(Checked::True)
    );
    assert_eq!(
        ui.screen().accessibility_state(muted)?.checked,
        Some(Checked::False)
    );
    assert_eq!(
        ui.screen().accessibility_state("id:settings-rate")?.checked,
        None
    );
    let row = ui.screen().layout(autoplay)?.ok_or("autoplay row")?;
    ui.press_at(autoplay, point(px(row.bounds.size.width.0 - 28.), px(24.)))?;
    ui.wait_until("saved autoplay", Duration::from_secs(4), |s| {
        s.accessibility_state(autoplay)
            .is_ok_and(|a| a.checked == Some(Checked::False))
    })?;
    assert!(
        !mobile_client::load_preferences()
            .map_err(|_| "load autoplay")?
            .autoplay
    );
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    assert_eq!(
        ui.screen().accessibility_state(muted)?.checked,
        Some(Checked::False)
    );
    ui.press(muted)?;
    ui.wait_until("saved mute", Duration::from_secs(4), |s| {
        s.accessibility_state(muted)
            .is_ok_and(|a| a.checked == Some(Checked::True))
    })?;
    assert!(
        mobile_client::load_preferences()
            .map_err(|_| "load mute")?
            .muted
    );
    ui.back()?;
    ui.press("id:mine-settings")?;
    expect(&mut ui, autoplay)?;
    assert_eq!(
        ui.screen().accessibility_state(autoplay)?.checked,
        Some(Checked::False)
    );
    assert_eq!(
        ui.screen().accessibility_state(muted)?.checked,
        Some(Checked::True)
    );
    ui.press("text:默认静音")?;
    ui.wait_until("mute disabled", Duration::from_secs(4), |s| {
        s.accessibility_state(muted)
            .is_ok_and(|a| a.checked == Some(Checked::False))
    })?;
    ui.press("id:settings-content")?;
    let keep = "id:settings-keep";
    expect(&mut ui, keep)?;
    for (index, label) in ["自动", "App", "Web", "桌面"].iter().enumerate() {
        assert!(ui.screen().matches(&format!(
            "id:settings-source-option-{index} >> text:{label}"
        ))?);
    }
    wait_selected(&mut ui, "id:settings-source-option-0")?;
    ui.press("id:settings-source-option-3")?;
    wait_selected(&mut ui, "id:settings-source-option-3")?;
    let before = ui
        .screen()
        .accessibility_state(keep)?
        .checked
        .ok_or("missing switch")?;
    ui.press(keep)?;
    ui.wait_until("recommendation switch", Duration::from_secs(4), |s| {
        s.accessibility_state(keep)
            .is_ok_and(|a| a.checked.is_some_and(|value| value != before))
    })?;
    let prefs = mobile_client::load_preferences().map_err(|_| "load recommendations")?;
    assert_eq!(prefs.feed.source, Some(app_core::feed::Source::Desktop));
    assert_eq!(prefs.feed.keep_on_refresh, before == Checked::False);
    ui.press("id:settings-feed")?;
    ui.wait_for("id:settings-title-pattern")?;
    assert!(ui.screen().id(keep).is_err());
    ui.back()?;
    ui.press("id:settings-cat-1")?;
    ui.press("id:settings-navigation")?;
    expect(&mut ui, "id:settings-home-start")?;
    expect(&mut ui, "id:settings-phone-bar")?;
    assert!(ui.screen().id("id:settings-home-tabs").is_err());
    ui.press("id:settings-home-start")?;
    expect(&mut ui, "text:启动时打开")?;
    assert!(ui.screen().id("id:nav-tab-1").is_err());
    ui.press("text:热门")?;
    ui.wait_until("save popular as startup", Duration::from_secs(4), |_| {
        mobile_client::load_preferences()
            .is_ok_and(|prefs| prefs.navigation.home_start == mobile_client::catalog::Home::Popular)
    })?;
    Ok(())
}
