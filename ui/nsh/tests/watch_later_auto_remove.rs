mod common;
use common::*;
use mobile_client::preferences::Preferences;
use nsh_core::Checked;
use std::time::Duration;

#[test]
fn watch_later_auto_remove_settings_require_tv_and_secure_storage() -> Result<(), String> {
    let private = mobile_client::IsolatedProcessGuard::new().map_err(|_| "tempdir")?;
    let root = private.path();

    {
        let mut ui = guest_in(root, true, false, false, true, None)?;
        ui.wait_for("id:rail-settings")?;
        ui.press("id:rail-settings")?;
        ui.wait_for("id:settings-autoplay")?;

        ui.press("id:settings-search")?;
        ui.wait_for("id:settings-query")?;
        ui.type_text("id:settings-query", "自动移出")?;
        ui.wait_for("id:find-settings-watch-later-auto-remove")?;
        ui.press("id:find-settings-watch-later-auto-remove")?;

        let setting = "id:settings-watch-later-auto-remove";
        ui.wait_for(setting)?;
        assert_eq!(
            ui.screen().accessibility_state(setting)?.checked,
            Some(Checked::False)
        );
        assert!(ui.screen().accessibility_state(setting)?.selected);

        key(&mut ui, "ok")?;
        ui.wait_until(
            "watch later auto remove enabled",
            Duration::from_secs(4),
            |s| {
                s.accessibility_state(setting)
                    .is_ok_and(|a| a.checked == Some(Checked::True))
            },
        )?;
        assert!(
            Preferences::load()
                .map_err(|_| "load enabled")?
                .watch_later_auto_remove
        );

        key(&mut ui, "ok")?;
        ui.wait_until(
            "watch later auto remove disabled",
            Duration::from_secs(4),
            |s| {
                s.accessibility_state(setting)
                    .is_ok_and(|a| a.checked == Some(Checked::False))
            },
        )?;
        assert!(
            !Preferences::load()
                .map_err(|_| "load disabled")?
                .watch_later_auto_remove
        );

        key(&mut ui, "back")?;
        ui.wait_for("id:side-rail")?;
    }

    for (tv, secure, width) in [
        (false, true, Some(412)),
        (false, true, Some(800)),
        (true, false, None),
    ] {
        let mut ui = guest_in(root, tv, false, false, secure, width)?;
        if width == Some(412) {
            ui.wait_for("id:nav-mine")?;
            ui.press("id:nav-mine")?;
            ui.press("id:mine-settings")?;
        } else {
            ui.wait_for("id:rail-settings")?;
            ui.press("id:rail-settings")?;
        }
        ui.wait_for("id:settings")?;
        ui.press("id:settings-search")?;
        ui.wait_for("id:settings-query")?;
        ui.type_text("id:settings-query", "自动移出")?;
        ui.wait_for("text:没有匹配的设置")?;
        assert!(
            ui.screen()
                .id("id:find-settings-watch-later-auto-remove")
                .is_err()
        );
    }

    {
        let mut tablet_ui = guest_in(root, false, false, false, true, Some(800))?;
        tablet_ui.wait_for("id:rail-account")?;
        tablet_ui.press("id:rail-account")?;
        tablet_ui.wait_for("id:mine-later")?;
        tablet_ui.press("id:mine-later")?;
        tablet_ui.wait_for("id:watch-later-0")?;
        assert!(tablet_ui.screen().id("id:watch-later-auto-remove").is_err());
    }
    Ok(())
}
