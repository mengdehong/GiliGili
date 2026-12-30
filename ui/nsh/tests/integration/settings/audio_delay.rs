use crate::common::*;
use nsh_core::prelude::{Size, px};
use std::time::Duration;

#[test]
fn settings_audio_delay_persists_across_tv_tablet_and_phone() -> Result<(), String> {
    let dir = mobile_client::IsolatedProcessGuard::new().map_err(|e| e.to_string())?;
    {
        let mut ui = guest_in(dir.path(), true, false, false, false, None)?;
        ui.wait_for("id:rail-settings")?;
        ui.press("id:rail-settings")?;
        ui.wait_for("id:settings-audio-delay")?;
        assert!(ui.shows("0 ms（同步）"));

        ui.press("id:settings-search")?;
        ui.wait_for("id:settings-query")?;
        ui.type_text("id:settings-query", "回音壁")?;
        ui.wait_for("id:find-settings-audio-delay")?;
        key(&mut ui, "back")?;

        ui.press("id:settings-audio-delay")?;
        ui.wait_for("id:choice-panel")?;
        for _ in 0..4 {
            key(&mut ui, "up")?;
        }
        key(&mut ui, "ok")?;
        ui.wait_for("text:已保存")?;
        ui.wait_until("audio delay persisted", Duration::from_secs(3), |_| {
            mobile_client::load_preferences().is_ok_and(|p| p.audio_delay_ms == -100)
        })?;
        assert!(ui.shows("-100 ms"));
    }

    {
        let mut restarted = guest_in(dir.path(), true, false, false, false, None)?;
        restarted.wait_for("id:rail-settings")?;
        restarted.press("id:rail-settings")?;
        restarted.wait_for("id:settings-audio-delay")?;
        assert!(restarted.shows("-100 ms"));
        assert_eq!(
            mobile_client::load_preferences()
                .map_err(|_| "load")?
                .audio_delay_ms,
            -100
        );
    }

    {
        let mut tablet = guest_in(dir.path(), false, false, false, false, Some(800))?;
        tablet.wait_for("id:rail-settings")?;
        tablet.press("id:rail-settings")?;
        tablet.wait_for("id:settings-interaction")?;
        tablet.press("id:settings-interaction")?;
        tablet.wait_for("id:settings-audio-delay")?;
        assert!(tablet.shows("-100 ms"));
        tablet.press("id:settings-search")?;
        tablet.wait_for("id:settings-query")?;
        tablet.type_text("id:settings-query", "音画同步")?;
        tablet.wait_for("id:find-settings-audio-delay")?;
        key(&mut tablet, "back")?;

        tablet.press("id:settings-audio-delay")?;
        tablet.wait_for("id:choice-panel")?;
        for _ in 0..8 {
            key(&mut tablet, "down")?;
        }
        key(&mut tablet, "ok")?;
        tablet.wait_for("text:已保存")?;
        tablet.wait_until(
            "tablet audio delay persisted",
            Duration::from_secs(3),
            |_| mobile_client::load_preferences().is_ok_and(|p| p.audio_delay_ms == 100),
        )?;
        assert!(tablet.shows("+100 ms"));
    }

    {
        let mut phone = guest_in(dir.path(), false, false, false, false, Some(412))?;
        phone.set_viewport(Size {
            width: px(412.),
            height: px(800.),
        })?;
        phone.wait_for("id:nav-mine")?;
        phone.press("id:nav-mine")?;
        phone.wait_for("id:mine-settings")?;
        phone.press("id:mine-settings")?;
        phone.wait_for("id:settings-player")?;
        phone.press("id:settings-player")?;
        phone.wait_for("id:settings-audio-delay")?;
        assert!(phone.shows("+100 ms"));
        phone.press("id:settings-audio-delay-decrease")?;
        phone.wait_for("id:settings-audio-delay >> text:+75 ms")?;
        phone.press("id:settings-audio-delay-value")?;
        phone.wait_for("id:settings-audio-delay-input")?;
        phone.clear("id:settings-audio-delay-input")?;
        phone.type_text("id:settings-audio-delay-input", "-117")?;
        phone.submit("id:settings-audio-delay-input")?;
        phone.wait_for("id:settings-audio-delay >> text:-125 ms")?;
        assert_eq!(
            mobile_client::load_preferences()
                .map_err(|_| "load")?
                .audio_delay_ms,
            -125
        );
        phone.press("id:settings-audio-delay-reset")?;
        phone.wait_for("id:settings-audio-delay >> text:0 ms（同步）")?;
        assert_eq!(
            mobile_client::load_preferences()
                .map_err(|_| "load")?
                .audio_delay_ms,
            0
        );
    }

    Ok(())
}
