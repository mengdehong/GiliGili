mod common;
use common::*;
use mobile_client::preferences::Preferences;

#[test]
fn cloud_sync_waits_for_consent_and_guest_actions_open_account_selection() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-search")?;
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "云端屏蔽规则")?;
    ui.wait_for("id:find-settings-cloud")?;
    ui.press("id:find-settings-cloud")?;
    ui.press("id:settings-cloud")?;
    ui.wait_for("id:cloud-settings")?;
    ui.press("id:settings-cloud-upload")?;
    ui.wait_for("text:请先开启同步")?;
    assert!(
        !Preferences::load()
            .map_err(|_| "load")?
            .danmaku
            .sync_rules()
    );
    ui.press("id:settings-cloud-enabled")?;
    ui.wait_for("id:settings-cloud-refresh >> text:请登录主账号")?;
    assert!(
        Preferences::load()
            .map_err(|_| "enabled")?
            .danmaku
            .sync_rules()
    );
    ui.press("id:settings-cloud-copy")?;
    ui.wait_for("id:account-back")?;
    ui.press("id:account-back")?;
    ui.wait_for("id:cloud-settings")?;
    ui.press("id:settings-cloud-enabled")?;
    ui.wait_for("id:settings-cloud-refresh >> text:未开启")?;
    assert!(
        !Preferences::load()
            .map_err(|_| "disabled")?
            .danmaku
            .sync_rules()
    );
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-cloud >> text:未开启")?;
    Ok(())
}
