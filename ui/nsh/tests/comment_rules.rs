//! Traverse the real NSH tree. Read only public guest data and retain no
//! response text, addresses, rule content or accessibility dumps on error.
mod common;
use common::*;
use nsh_testing::{DialogAnswer, Headless, Screen};
use serde_json::{Value, json};
use std::time::Duration;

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

fn overlay(screen: &Screen) -> Option<Value> {
    let v = screen.native_component("id:native-player").ok()??;
    serde_json::from_str(v.props.get("overlay")?.as_str()?).ok()
}

#[test]
#[ignore = "needs a public guest video with an accessible comment segment"]
fn private_rule_edits_and_session_overrides() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live()?;
    expect(&mut ui, "id:video-card-0")?;
    rules(&mut ui)?;
    ui.press("id:rule-mode").map_err(|_| "pattern mode")?;
    submit(&mut ui, "(")?;
    expect(&mut ui, "text:正则表达式无效或过于复杂")?;
    assert!(ui.screen().id("id:rule-0").is_err());
    submit(&mut ui, "example")?;
    expect(&mut ui, "id:rule-0")?;
    ui.press("id:rule-0").map_err(|_| "edit")?;
    submit(&mut ui, ".*")?;
    expect(&mut ui, "text:.*")?;
    expect(&mut ui, "text:1 / 100")?;
    ui.press("id:rule-erase-0").map_err(|_| "erase")?;
    expect(&mut ui, "id:rule-confirm")?;
    key(&mut ui, "ok")?;
    assert!(ui.screen().id("id:rule-confirm").is_err());
    expect(&mut ui, "id:rule-0")?;
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1B7411m7LV?t=12");
    ui.wait_until("preview", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let id = wait_media(&mut ui, 0)?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({"id":id,"phase":"ready","foreground":true,
        "positionMs":12000,"durationMs":589622,"playing":false,"firstFrame":true}),
    )
    .map_err(|_| "frame")?;
    ui.wait_until("window", Duration::from_secs(15), |s| overlay(s).is_some())
        .map_err(|_| "window")?;
    assert!(
        overlay(ui.screen()).is_some_and(|o| o["danmaku"].as_array().is_some_and(Vec::is_empty))
    );
    ui.long_press("id:player-danmaku")
        .map_err(|_| "open controls")?;
    expect(&mut ui, "id:player-options")?;
    for step in ["down", "down", "ok", "up", "ok"] {
        key(&mut ui, step)?;
    }
    ui.wait_until("style", Duration::from_secs(5), |s| {
        overlay(s).is_some_and(|o| o["style"]["opacity"] == 85)
    })
    .map_err(|_| "session style")?;
    for label in ["弹幕不透明度", "85%"] {
        assert!(
            ui.screen()
                .matches(&format!("id:player-choice-2 >> text:{label}"))
                .unwrap_or(false)
        );
    }
    for _ in 0..3 {
        key(&mut ui, "back")?;
    }
    rules(&mut ui)?;
    expect(&mut ui, "id:rule-0")?;
    for step in ["down", "right", "ok", "right", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "text:已删除")?;
    key(&mut ui, "back")?;
    key(&mut ui, "down")?;
    key(&mut ui, "down")?;
    expect(&mut ui, "text:100%")?;
    Ok(())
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
