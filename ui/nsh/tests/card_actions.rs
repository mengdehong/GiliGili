//! Drive the actual guest feed and local stores. Never print the content,
//! labels, account ids or responses from the public service.
mod common;
use common::*;
use nsh_testing::Headless;
use serde_json::json;
use std::time::Duration;

// Recycled NSH cells keep their mount-time test id. Inspect the selected
// content and require exactly one active card across a removal or reinsertion.
fn selected(ui: &Headless) -> Option<String> {
    let grid = ui.screen().accessibility(Some("id:videos")).ok()??;
    let mut cards = grid.children.into_iter().filter(|c| c.selected);
    let label = cards.next()?.label?;
    cards.next().is_none().then_some(label)
}

fn begin(ui: &mut Headless) -> Result<(), &'static str> {
    ui.send_host_event("giligili.key", json!("ok"))
        .map_err(|_| "select down")
}

fn release(ui: &mut Headless, cancel: bool) -> Result<(), &'static str> {
    ui.send_host_event(
        "giligili.keyUp",
        json!(if cancel { "cancel" } else { "ok" }),
    )
    .map_err(|_| "select up")
}

#[test]
#[ignore = "loads guest recommendations and uses a private block list"]
fn remote_and_touch_card_menu_without_playback() -> Result<(), &'static str> {
    let (_dir, mut ui) = guest_live()?;
    expect(&mut ui, "id:video-card-0")?;
    assert!(ui.screen().id("id:card-more-0").is_ok());
    assert!(ui.screen().id("id:card-more-1").is_err());
    let previous = selected(&ui).ok_or("accessible title")?;
    begin(&mut ui)?;
    key(&mut ui, "right")?;
    release(&mut ui, false)?;
    assert!(ui.screen().id("id:card-more-0").is_err());
    assert!(ui.screen().id("id:card-more-1").is_ok());
    assert!(
        ui.screen()
            .accessibility_state("id:video-card-1")
            .is_ok_and(|v| v.selected)
    );
    key(&mut ui, "left")?;
    begin(&mut ui)?;
    release(&mut ui, true)?;
    ui.wait(Duration::from_millis(540))
        .map_err(|_| "cancelled")?;
    assert!(ui.screen().id("id:card-actions").is_err());
    assert!(ui.screen().id("id:detail").is_err());
    begin(&mut ui)?;
    expect(&mut ui, "text:播放列表")?;
    release(&mut ui, false)?;
    assert!(ui.screen().id("id:card-actions").is_ok());
    assert!(!ui.shows("复制链接") && !ui.shows("复制 BV 号"));
    assert!(ui.screen().id("id:detail").is_err());
    key(&mut ui, "back")?;
    key(&mut ui, "menu")?;
    expect(&mut ui, "text:播放列表")?;
    ui.press("text:播放列表").map_err(|_| "queue")?;
    expect(&mut ui, "text:从这里连播")?;
    key(&mut ui, "back")?;
    ui.long_press("id:video-card-0").map_err(|_| "hold")?;
    expect(&mut ui, "text:屏蔽与过滤")?;
    ui.press("text:屏蔽与过滤").map_err(|_| "filter")?;
    expect(&mut ui, "text:屏蔽这位 UP 主")?;
    ui.press("text:屏蔽这位 UP 主").map_err(|_| "hide")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "text:屏蔽这位 UP 主")?;
    ui.press("text:屏蔽这位 UP 主").map_err(|_| "hide again")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "text:已屏蔽，可在设置的用户黑名单中恢复")?;
    assert!(selected(&ui).is_some_and(|v| v != previous));
    assert!(media_id(ui.screen()).is_none());

    for id in [
        "id:rail-settings",
        "id:settings-content",
        "id:settings-blacklist",
        "id:settings-hidden",
    ] {
        expect(&mut ui, id)?;
        ui.press(id).map_err(|_| id)?;
    }
    for step in ["ok", "down", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "text:名单为空")?;
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    assert!(selected(&ui).is_some());
    assert!(
        ui.screen()
            .accessibility_state("id:video-card-0")
            .is_ok_and(|v| v.selected)
    );
    assert!(media_id(ui.screen()).is_none());
    Ok(())
}

#[test]
fn empty_tablet_history_has_no_card_share_target() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, false, false, false, Some(800))?;
    ui.wait_for("id:rail-account")?;
    ui.press("id:rail-account")?;
    ui.wait_for("id:mine-history")?;
    ui.press("id:mine-history")?;
    ui.wait_for("id:grid-empty")?;
    ui.set_clipboard(Some("unchanged".into()));
    key(&mut ui, "menu")?;
    assert!(ui.screen().id("id:card-actions").is_err());
    assert_eq!(ui.screen().clipboard(), Some("unchanged"));
    Ok(())
}
