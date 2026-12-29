//! Real, guest-accessible official episode. Inject only playhead events so
//! timing, stale reports and menu interactions are deterministic.
mod common;
use common::*;
use nsh_core::Command;
use nsh_testing::{DialogAnswer, Headless};
use serde_json::{Value, json};
use std::time::Duration;

fn episode(ui: &mut Headless) -> Result<i64, &'static str> {
    let count = ui.screen().dialogs().len();
    ui.send_url_scheme("https://www.bilibili.com/bangumi/play/ep826497");
    ui.wait_until("confirmation", Duration::from_secs(5), |s| {
        s.dialogs().len() > count
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "open")?;
    wait_media(ui, 0)
}

fn status(ui: &mut Headless, id: i64, position: u64, extra: Value) -> Result<(), &'static str> {
    let mut state = json!({"id":id,"firstFrame":true,"phase":"ready","playing":true,
        "foreground":true,"durationMs":2938000,"positionMs":position});
    state
        .as_object_mut()
        .ok_or("status fields")?
        .extend(extra.as_object().ok_or("overrides")?.clone());
    ui.native_event("id:native-player", "status", state)
        .map_err(|_| "status")
}

fn native_commands(ui: &Headless, expected: &str) -> Vec<Value> {
    ui.screen()
        .commands()
        .iter()
        .filter_map(|(_, cmd)| match cmd {
            Command::Native { name, args } if name.as_ref() == expected => Some(args.clone()),
            _ => None,
        })
        .collect()
}

fn seeks(ui: &Headless) -> Vec<u64> {
    native_commands(ui, "seek")
        .into_iter()
        .filter_map(|args| args.as_u64())
        .collect()
}

#[test]
#[ignore = "official episode and guest streams with ending at 43:55 to 47:58"]
fn manual_then_skip_once_allows_user_replay() -> Result<(), &'static str> {
    let (_dir, mut ui) = guest_live_platform(false, true, false)?;
    expect(&mut ui, "id:video-card-0")?;
    ui.answer_dialogs_myself();
    let id = episode(&mut ui)?;
    ui.clear_commands();
    status(&mut ui, id, 2634999, json!({"playing":false}))?;
    expect(&mut ui, "id:credit-ending")?;
    assert!(ui.screen().id("id:skip-credits").is_err());
    status(&mut ui, id, 2635000, json!({"playing":false}))?;
    expect(&mut ui, "id:skip-credits")?;
    assert!(seeks(&ui).is_empty());
    ui.press("id:skip-credits").map_err(|_| "manual")?;
    assert_eq!(seeks(&ui), vec![2878000]);
    status(&mut ui, id, 2878000, json!({"playing":false}))?;
    assert!(ui.screen().id("id:skip-credits").is_err());
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:rail-settings").map_err(|_| "settings")?;
    open_setting(&mut ui, "id:settings-ending")?;
    expect(&mut ui, "id:settings-picker")?;
    key(&mut ui, "up")?;
    key(&mut ui, "ok")?;
    ui.wait_until("saved", Duration::from_secs(4), |s| {
        s.id("id:settings-picker").is_err() && s.id("text:已保存").is_ok()
    })
    .map_err(|_| "save")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    let new = episode(&mut ui)?;
    assert_ne!(id, new);
    ui.clear_commands();
    status(&mut ui, id, 2640000, json!({}))?;
    for extra in [
        json!({"playing":false}),
        json!({"phase":"buffering"}),
        json!({"foreground":false}),
        json!({"firstFrame":false}),
    ] {
        status(&mut ui, new, 2640000, extra)?;
    }
    ui.send_host_event("giligili.pipMode", json!(true))
        .map_err(|_| "pip")?;
    status(&mut ui, new, 2640000, json!({}))?;
    ui.send_host_event("giligili.pipMode", json!(false))
        .map_err(|_| "pip return")?;
    assert!(seeks(&ui).is_empty());
    status(&mut ui, new, 2640001, json!({}))?;
    assert_eq!(seeks(&ui), vec![2878000]);
    status(&mut ui, new, 2640002, json!({}))?;
    status(&mut ui, new, 2878000, json!({}))?;
    ui.send_host_event("giligili.shortcut", json!("9"))
        .map_err(|_| "keyboard")?;
    status(&mut ui, new, 2644200, json!({}))?;
    status(&mut ui, new, 2644300, json!({"externalSeekRevision":1}))?;
    assert_eq!(seeks(&ui), vec![2878000, 2644200]);
    assert!(ui.screen().id("id:skip-credits").is_err());
    Ok(())
}

#[test]
#[ignore = "official episode and guest streams with ending at 43:55 to 47:58"]
fn tv_confirm_and_up_skip_overlay_preserve_normal_ok() -> Result<(), &'static str> {
    let (_dir, mut ui) = guest_live_platform(true, false, false)?;
    expect(&mut ui, "id:video-card-0")?;
    ui.answer_dialogs_myself();
    let id = episode(&mut ui)?;
    ui.clear_commands();

    status(&mut ui, id, 2634999, json!({"playing":true}))?;
    expect(&mut ui, "id:credit-ending")?;
    assert!(ui.screen().id("id:skip-credits").is_err());
    key(&mut ui, "ok")?;
    assert!(seeks(&ui).is_empty());
    assert_eq!(native_commands(&ui, "toggle").len(), 1);

    ui.clear_commands();
    status(&mut ui, id, 2635000, json!({"playing":true}))?;
    expect(&mut ui, "id:skip-credits")?;
    assert!(ui.shows("按确认  跳过片尾"));
    key(&mut ui, "ok")?;
    assert_eq!(seeks(&ui), vec![2878000]);
    assert!(native_commands(&ui, "toggle").is_empty());
    assert!(ui.screen().id("id:skip-credits").is_err());

    status(&mut ui, id, 2878000, json!({"playing":true}))?;
    ui.clear_commands();
    key(&mut ui, "ok")?;
    assert!(seeks(&ui).is_empty());
    assert_eq!(native_commands(&ui, "toggle").len(), 1);

    status(&mut ui, id, 2635000, json!({"playing":true}))?;
    expect(&mut ui, "id:skip-credits")?;
    ui.clear_commands();
    key(&mut ui, "down")?;
    assert!(ui.screen().id("id:skip-credits").is_err());
    key(&mut ui, "ok")?;
    assert!(seeks(&ui).is_empty());
    assert_eq!(native_commands(&ui, "toggle").len(), 1);

    key(&mut ui, "down")?;
    expect(&mut ui, "id:skip-credits")?;
    ui.clear_commands();
    key(&mut ui, "up")?;
    assert_eq!(seeks(&ui), vec![2878000]);
    assert!(native_commands(&ui, "toggle").is_empty());

    status(&mut ui, id, 2635000, json!({"playing":true}))?;
    expect(&mut ui, "id:skip-credits")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:tv-inline-fullscreen-hint")?;
    assert!(ui.screen().id("id:skip-credits").is_err());
    ui.clear_commands();
    key(&mut ui, "ok")?;
    assert!(seeks(&ui).is_empty());
    expect(&mut ui, "id:skip-credits")?;
    Ok(())
}
