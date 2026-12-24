mod common;
use common::*;
use std::time::Duration;

#[test]
#[ignore = "reads guest recommendations and edits a temporary local profile"]
fn remote_filters_reject_invalid_input_and_continue_after_an_empty_page() -> Result<(), &'static str>
{
    let (_dir, mut ui) = guest()?;
    expect(&mut ui, "id:video-card-0")?;
    for step in ["up", "menu", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "text:跟随推荐账号")?;
    for step in ["down", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "text:刷新时保留推荐")?;
    expect(&mut ui, "text:App 端")?;
    for step in ["down", "down", "down", "down", "ok"] {
        key(&mut ui, step)?;
    }
    let field = "id:feed-input";
    expect(&mut ui, field)?;
    ui.type_text(field, "[").map_err(|_| "invalid input")?;
    ui.submit(field).map_err(|_| "submit invalid")?;
    expect(&mut ui, "text:正则表达式无效，请修改后再试")?;
    assert!(ui.screen().id(field).is_ok());
    key(&mut ui, "back")?;
    key(&mut ui, "ok")?;
    ui.type_text(field, ".*").map_err(|_| "rule")?;
    ui.submit(field).map_err(|_| "save rule")?;
    ui.wait_until("close field", Duration::from_secs(3), |screen| {
        screen.id(field).is_err()
    })
    .map_err(|_| "saving")?;
    expect(&mut ui, "text:已设置")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:feed-continue")?;
    assert!(ui.screen().id("id:video-card-0").is_err());
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:feed-continue")?;
    ui.press("id:home-tab-1").map_err(|_| "popular")?;
    expect(&mut ui, "id:feed-continue")?;
    ui.press("id:rail-settings").map_err(|_| "settings")?;
    open_setting(&mut ui, "id:settings-feed")?;
    expect(&mut ui, "id:feed-settings")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:feed-settings").is_err());
    assert!(ui.screen().id("id:settings").is_ok());
    key(&mut ui, "back")?;
    expect(&mut ui, "id:feed-continue")?;
    Ok(())
}
