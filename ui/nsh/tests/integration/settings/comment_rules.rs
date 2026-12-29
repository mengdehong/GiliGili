use crate::common::*;
use nsh_testing::Headless;

fn rules(ui: &mut Headless) -> Result<(), &'static str> {
    expect(ui, "id:rail-settings")?;
    ui.press("id:rail-settings").map_err(|_| "settings")?;
    open_setting(ui, "id:settings-comment-rules")?;
    expect(ui, "id:rule-input")
}

fn submit(ui: &mut Headless, text: &str) -> Result<(), &'static str> {
    ui.clear("id:rule-input").map_err(|_| "clear")?;
    ui.type_text("id:rule-input", text).map_err(|_| "type")?;
    ui.submit("id:rule-input").map_err(|_| "save")
}

#[test]
fn user_rules_require_a_positive_uid_and_round_trip_in_the_editor() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    rules(&mut ui)?;
    ui.press("id:rule-mode")?;
    ui.press("id:rule-mode")?;
    ui.wait_for("id:rule-mode >> text:UID")?;
    for value in ["0", "1a", "18446744073709551616"] {
        submit(&mut ui, value)?;
        ui.wait_for("text:请输入有效的用户 UID。")?;
        assert!(ui.screen().id("id:rule-0").is_err());
    }
    submit(&mut ui, "100100")?;
    ui.wait_for("id:rule-0 >> text:100100")?;
    ui.press("id:rule-0")?;
    ui.wait_for("id:rule-mode >> text:UID")?;
    submit(&mut ui, "200200")?;
    ui.wait_for("id:rule-0 >> text:200200")?;
    let prefs = mobile_client::preferences::Preferences::load().map_err(|_| "load")?;
    assert!(
        matches!(prefs.danmaku.rules(), [mobile_client::comments::Rule::User(id)] if id.get()==200200)
    );
    submit(&mut ui, "Alpha")?;
    ui.wait_for("id:rule-1 >> text:Alpha")?;
    ui.press("id:rule-mode")?;
    submit(&mut ui, "^alpha")?;
    ui.wait_for("id:rule-2 >> text:^alpha")?;
    ui.type_text("id:rule-search", "ALPH")?;
    ui.wait_for("id:rule-0 >> text:Alpha")?;
    assert!(ui.screen().id("id:rule-2").is_err());
    ui.press("id:rule-filter-2")?;
    ui.wait_for("id:rule-0 >> text:^alpha")?;
    ui.press("id:rule-0")?;
    ui.wait_for("id:rule-mode >> text:正则")?;
    submit(&mut ui, "^alpha$")?;
    ui.wait_for("id:rule-0 >> text:^alpha$")?;
    ui.press("id:rule-filter-3")?;
    ui.wait_for("text:没有匹配的规则")?;
    ui.clear("id:rule-search")?;
    ui.wait_for("id:rule-0 >> text:200200")?;
    ui.press("id:rule-filter-1")?;
    ui.wait_for("id:rule-0 >> text:Alpha")?;
    ui.press("id:rule-erase-0")?;
    ui.wait_for("id:rule-confirm")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已删除")?;
    ui.wait_for("text:没有匹配的规则")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:rule-1 >> text:^alpha$")?;
    let prefs = mobile_client::preferences::Preferences::load().map_err(|_| "load")?;
    use mobile_client::comments::Rule;
    assert!(
        matches!(prefs.danmaku.rules(), [Rule::User(uid), Rule::Regex(regex)]
        if uid.get() == 200200 && regex == "^alpha$")
    );
    Ok(())
}
