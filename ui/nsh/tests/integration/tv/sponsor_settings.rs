use crate::common::*;
use app_core::segments::{Category, Policy};

#[test]
fn tv_exposes_only_sponsor_toggle_and_preserves_synced_config_until_webdav_restore()
-> Result<(), String> {
    let dir = mobile_client::IsolatedProcessGuard::new().map_err(|e| e.to_string())?;
    {
        let mut ui = guest_in(dir.path(), true, false, false, false, None)?;
        ui.wait_for("id:rail-settings")?;
        ui.press("id:rail-settings")?;
        ui.wait_for("id:settings-sponsor-enabled")?;
        assert!(ui.shows(
            "开启后使用默认社区服务器与跳过策略；细项策略与自定义服务器可通过 WebDAV 同步。"
        ));
        for hidden in [
            "id:settings-sponsor",
            "id:settings-sponsor-address",
            "id:settings-sponsor-minimum",
            "id:settings-sponsor-check",
            "id:settings-sponsor-user-id",
            "id:settings-segment-sponsor",
        ] {
            assert!(
                ui.screen().id(hidden).is_err(),
                "{hidden} should be hidden on TV"
            );
        }

        ui.press("id:settings-search")?;
        ui.wait_for("id:settings-query")?;
        ui.type_text("id:settings-query", "空降助手")?;
        ui.wait_for("id:find-settings-sponsor-enabled")?;
        for hidden in [
            "id:find-settings-sponsor",
            "id:find-settings-sponsor-address",
            "id:find-settings-sponsor-minimum",
            "id:find-settings-sponsor-check",
            "id:find-settings-sponsor-user-id",
            "id:find-settings-segment-sponsor",
        ] {
            assert!(
                ui.screen().id(hidden).is_err(),
                "{hidden} should not appear in TV search"
            );
        }
        key(&mut ui, "back")?;

        assert!(
            !mobile_client::load_preferences()
                .map_err(|_| "load")?
                .sponsor
                .enabled()
        );
        ui.press("id:settings-sponsor-enabled")?;
        ui.wait_for("text:已保存")?;
        let saved = mobile_client::load_preferences().map_err(|_| "load")?;
        let prefs = saved.segments();
        assert!(prefs.enabled);
        assert_eq!(
            prefs.server,
            app_core::segments::Preferences::DEFAULT_SERVER
        );
        assert_eq!(prefs.for_category(Category::Sponsor), Policy::default());
    }

    {
        let mut tablet = guest_in(dir.path(), false, false, false, false, Some(800))?;
        tablet.wait_for("id:rail-settings")?;
        tablet.press("id:rail-settings")?;
        tablet.wait_for("id:settings-sponsor")?;
        tablet.press("id:settings-sponsor")?;
        tablet.wait_for("id:sponsor-settings")?;
        tablet.press("id:settings-segment-sponsor")?;
        tablet.wait_for("id:setting-choice-2")?;
        tablet.press("id:setting-choice-2")?;
        tablet.wait_for("text:已保存")?;
        tablet.press("id:settings-sponsor-minimum")?;
        let min_input = "id:settings-sponsor-minimum-input";
        tablet.clear(min_input)?;
        tablet.type_text(min_input, "3.5")?;
        tablet.submit(min_input)?;
        tablet.wait_for("id:settings-sponsor-minimum >> text:3.5 秒")?;
        tablet.press("id:settings-sponsor-address")?;
        let addr_input = "id:settings-sponsor-address-input";
        tablet.clear(addr_input)?;
        tablet.type_text(addr_input, "https://custom-sponsor.example")?;
        tablet.submit(addr_input)?;
        tablet.wait_for("text:已保存")?;
    }

    {
        let mut ui = guest_in(dir.path(), true, false, false, false, None)?;
        ui.wait_for("id:rail-settings")?;
        ui.press("id:rail-settings")?;
        ui.wait_for("id:settings-sponsor-enabled")?;
        ui.press("id:settings-sponsor-enabled")?;
        ui.wait_for("text:已保存")?;
        let disabled = mobile_client::load_preferences().map_err(|_| "load")?;
        assert!(!disabled.sponsor.enabled());
        assert_eq!(disabled.sponsor.address(), "https://custom-sponsor.example");
        assert_eq!(disabled.sponsor.minimum(), 3.5);
        assert_eq!(
            disabled.segments().for_category(Category::Sponsor),
            Policy::Manual
        );

        ui.press("id:settings-sponsor-enabled")?;
        ui.wait_for("text:已保存")?;
        let reenabled = mobile_client::load_preferences().map_err(|_| "load")?;
        assert!(reenabled.sponsor.enabled());
        assert_eq!(
            reenabled.sponsor.address(),
            "https://custom-sponsor.example"
        );
        assert_eq!(reenabled.sponsor.minimum(), 3.5);
        assert_eq!(
            reenabled.segments().for_category(Category::Sponsor),
            Policy::Manual
        );
    }

    Ok(())
}
