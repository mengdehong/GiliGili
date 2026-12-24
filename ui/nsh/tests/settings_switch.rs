mod common;
use common::*;
use mobile_client::preferences::Preferences;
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
    assert!(!Preferences::load().map_err(|_| "load autoplay")?.autoplay);
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    ui.wait_until("saved mute", Duration::from_secs(4), |s| {
        s.accessibility_state(muted)
            .is_ok_and(|a| a.checked == Some(Checked::True))
    })?;
    assert!(Preferences::load().map_err(|_| "load mute")?.muted);
    key(&mut ui, "back")?;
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
    key(&mut ui, "down")?;
    open_setting(&mut ui, "id:settings-feed")?;
    let keep = "label:刷新时保留推荐";
    expect(&mut ui, keep)?;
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
    let prefs = Preferences::load().map_err(|_| "load recommendations")?;
    assert_eq!(prefs.feed.keep_on_refresh, before == Checked::False);
    key(&mut ui, "back")?;
    let target = "id:settings-dm-colored";
    for _ in 0..40 {
        if ui
            .screen()
            .accessibility_state(target)
            .is_ok_and(|a| a.selected)
        {
            break;
        }
        key(&mut ui, "down")?;
    }
    ui.wait_until(
        "keyboard reaches last switch",
        Duration::from_secs(2),
        |s| {
            s.accessibility_state(target).is_ok_and(|a| a.selected)
                && s.layout(target)
                    .ok()
                    .flatten()
                    .is_some_and(|l| !l.clipped && !l.hidden)
        },
    )?;
    key(&mut ui, "back")?;
    ui.press("id:mine-settings")?;
    key(&mut ui, "down")?;
    open_setting(&mut ui, "id:settings-navigation")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    let popular = "id:nav-tab-1";
    expect(&mut ui, popular)?;
    assert_eq!(
        ui.screen().accessibility_state(popular)?.checked,
        Some(Checked::True)
    );
    ui.press(popular)?;
    ui.wait_until("hide popular", Duration::from_secs(4), |s| {
        s.accessibility_state(popular)
            .is_ok_and(|a| a.checked == Some(Checked::False))
    })?;
    let prefs = Preferences::load().map_err(|_| "load home tabs")?;
    assert!(
        !prefs
            .navigation
            .tabs()
            .any(|tab| tab == mobile_client::catalog::Home::Popular)
    );
    Ok(())
}
