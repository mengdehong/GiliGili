use crate::common::*;
use app_core::segments::{Category, Policy};

#[test]
fn tablet_segment_rules_are_scoped_by_action_and_service_is_opt_in() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-search")?;
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "SponsorBlock")?;
    ui.wait_for("id:find-settings-sponsor")?;
    ui.press("id:find-settings-sponsor")?;
    ui.press("id:settings-sponsor")?;
    ui.wait_for("id:sponsor-settings")?;
    assert!(
        !mobile_client::load_preferences()
            .map_err(|_| "load")?
            .sponsor
            .enabled()
    );
    ui.press("id:settings-segment-exclusive")?;
    ui.wait_for("id:setting-choice-0 >> text:仅标记")?;
    assert!(ui.screen().id("id:setting-choice-2").is_err());
    ui.press("id:setting-choice-1")?;
    ui.wait_for("id:settings-segment-exclusive >> text:关闭")?;
    ui.press("id:settings-segment-jumpscare")?;
    ui.wait_for("id:setting-choice-2 >> text:手动静音")?;
    ui.press("id:setting-choice-2")?;
    ui.wait_for("id:settings-segment-jumpscare >> text:手动静音")?;
    ui.press("id:settings-sponsor-minimum")?;
    let input = "id:settings-sponsor-minimum-input";
    ui.clear(input)?;
    ui.type_text(input, "-3")?;
    ui.submit(input)?;
    ui.wait_for("text:请输入有效的非负时长。")?;
    ui.clear(input)?;
    ui.type_text(input, "2.5")?;
    ui.submit(input)?;
    ui.wait_for("id:settings-sponsor-minimum >> text:2.5 秒")?;
    ui.press("id:settings-sponsor-address")?;
    let input = "id:settings-sponsor-address-input";
    ui.clear(input)?;
    ui.type_text(input, "http://example.org")?;
    ui.submit(input)?;
    ui.wait_for("text:请输入不含账号、查询参数或片段的 HTTPS 服务器地址。")?;
    let url = format!("https://example.org/{}", "service".repeat(40));
    ui.clear(input)?;
    ui.type_text(input, &url)?;
    ui.submit(input)?;
    ui.wait_for("text:已保存")?;
    for width in [320., 390., 840.] {
        use nsh_core::prelude::{Size, px};
        ui.set_viewport(Size {
            width: px(width),
            height: px(1280.),
        })?;
        let address = ui
            .screen()
            .layout("id:settings-sponsor-address")?
            .ok_or("server address")?;
        assert!(!address.clipped && address.bounds.size.width.0 < width);
    }
    ui.press("id:settings-sponsor-enabled")?;
    ui.wait_for("text:已保存")?;
    let saved = mobile_client::load_preferences().map_err(|_| "load")?;
    let prefs = saved.segments();
    assert!(prefs.enabled);
    assert_eq!(prefs.server, url);
    assert_eq!(prefs.min_duration, 2.5);
    assert_eq!(prefs.for_category(Category::Jumpscare), Policy::Manual);
    assert_eq!(
        prefs.for_category(Category::ExclusiveAccess),
        Policy::Disabled
    );
    assert_eq!(prefs.opening, Policy::Manual);
    Ok(())
}
