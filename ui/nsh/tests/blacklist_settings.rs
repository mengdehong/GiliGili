mod common;
use common::*;

#[test]
fn tablet_scopes_author_filters_and_confirms_each_change() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    expect(&mut ui, "id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-content")?;
    ui.press("id:settings-content")?;
    ui.press("id:settings-blacklist")?;
    ui.wait_for("id:blacklist-settings")?;
    ui.press("id:settings-search-block-add")?;
    let input = "id:settings-block-uid";
    ui.type_text(input, "0")?;
    ui.submit(input)?;
    ui.wait_for("text:请输入有效的数字 UID。")?;
    ui.clear(input)?;
    ui.type_text(input, "4512")?;
    ui.submit(input)?;
    ui.wait_for("id:settings-confirm-block")?;
    key(&mut ui, "ok")?;
    ui.press("id:settings-search-blocks")?;
    ui.wait_for("text:名单为空")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:feed-settings").is_err());
    ui.press("id:settings-search-block-add")?;
    ui.clear(input)?;
    ui.type_text(input, "4512")?;
    ui.submit(input)?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:已加入名单")?;
    ui.press("id:settings-hidden")?;
    ui.wait_for("text:名单为空")?;
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    ui.press("id:settings-blacklist")?;
    ui.press("id:settings-search-blocks")?;
    ui.wait_for("text:UID 4512")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:解除搜索屏蔽")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:UID 4512")?;
    key(&mut ui, "ok")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    ui.wait_for("text:名单为空")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-platform-blocks >> text:登录主账号")?;
    ui.press("id:settings-platform-blocks")?;
    ui.wait_for("id:account-back")?;
    Ok(())
}
