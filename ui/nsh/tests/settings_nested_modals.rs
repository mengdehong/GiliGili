mod common;
use common::*;

#[test]
fn settings_nested_search_navigation_and_rules_modals_dismiss_in_strict_order() -> Result<(), String>
{
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-search")?;

    ui.press("id:settings-search")?;
    ui.wait_for("id:settings-query")?;
    ui.type_text("id:settings-query", "代理")?;
    ui.wait_for("id:find-settings-proxy")?;
    ui.press("id:find-settings-proxy")?;
    assert!(ui.screen().id("id:settings-query").is_err());
    ui.wait_for("id:network-settings")?;
    ui.press("id:settings-proxy")?;
    ui.wait_for("id:choice-panel")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:choice-panel").is_err());
    assert!(ui.screen().id("id:settings-query").is_err());
    ui.wait_for("id:network-settings")?;

    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-navigation")?;
    ui.press("id:settings-navigation")?;
    ui.wait_for("id:navigation-settings")?;
    ui.press("id:settings-home-tabs")?;
    ui.wait_for("id:navigation-picker")?;
    ui.press("text:恢复默认")?;
    ui.wait_for("text:恢复默认首页栏目？")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("text:恢复默认首页栏目？").is_err());
    ui.wait_for("id:navigation-picker")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:navigation-picker").is_err());
    ui.wait_for("id:navigation-settings")?;

    ui.press("id:settings-viewing")?;
    ui.press("id:settings-cat-2")?;
    ui.wait_for("id:settings-comment-rules")?;
    ui.press("id:settings-comment-rules")?;
    ui.wait_for("id:comment-rules")?;
    ui.type_text("id:rule-input", "测试屏蔽词")?;
    ui.press("id:rule-save")?;
    ui.wait_for("id:rule-0")?;
    ui.press("id:rule-erase-0")?;
    ui.wait_for("id:rule-confirm")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:rule-confirm").is_err());
    ui.wait_for("id:comment-rules")?;
    ui.press("id:rule-0")?;
    ui.wait_for("text:编辑屏蔽规则")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("text:编辑屏蔽规则").is_err());
    ui.wait_for("id:comment-rules")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:comment-rules").is_err());
    ui.wait_for("id:settings-comment-rules")?;

    Ok(())
}
