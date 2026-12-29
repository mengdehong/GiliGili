//! A real guest queue, with playback time supplied at the native boundary.
mod common;
use common::*;
use nsh_core::Command;
use nsh_testing::Headless;
use serde_json::json;
use std::time::Duration;

fn status(ui: &mut Headless, id: i64, phase: &str) -> Result<(), &'static str> {
    ui.native_event("id:native-player", "status", json!({
        "id":id,"phase":phase,"foreground":true,"requested":true,"firstFrame":true,
        "playing":phase=="ready","durationMs":90000,"positionMs":if phase=="ended" {90000} else {12000}
    })).map_err(|_| "status")
}

fn menu(ui: &mut Headless) -> Result<(), &'static str> {
    ui.press("id:player-timer").map_err(|_| "timer")?;
    expect(ui, "text:定时暂停")
}

fn custom(ui: &mut Headless, duration: &str) -> Result<(), &'static str> {
    ui.press("text:自定义时长").map_err(|_| "custom")?;
    let field = "id:sleep-duration";
    expect(ui, field)?;
    ui.type_text(field, duration).map_err(|_| "type")?;
    ui.submit(field).map_err(|_| "submit")
}

fn pauses(ui: &Headless) -> usize {
    ui.screen()
        .commands()
        .iter()
        .filter(|(_, cmd)| matches!(cmd,Command::Native {name,..} if name.as_ref()=="pause"))
        .count()
}

#[test]
#[ignore = "fetches a real guest playlist"]
fn alarm_cancellation_pip_and_wait_for_end_before_queue_handoff() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_with_pip(true)?;
    expect(&mut ui, "id:card-more-0")?;
    ui.press("id:card-more-0").map_err(|_| "more")?;
    ui.press("text:播放列表").map_err(|_| "playlist")?;
    ui.press("text:从这里连播").map_err(|_| "start")?;
    let id = wait_media(&mut ui, 0)?;
    status(&mut ui, id, "ready")?;
    menu(&mut ui)?;
    custom(&mut ui, "25:00:00")?;
    expect(&mut ui, "text:时长无效，请输入 1 秒到 24 小时之间的时长")?;
    key(&mut ui, "back")?;
    custom(&mut ui, "00:00:01")?;
    expect(&mut ui, "id:sleep-badge")?;
    menu(&mut ui)?;
    ui.press("text:取消定时").map_err(|_| "cancel")?;
    ui.clear_commands();
    ui.wait(Duration::from_millis(1250))
        .map_err(|_| "cancel wait")?;
    assert_eq!(pauses(&ui), 0);
    assert!(ui.screen().id("id:sleep-badge").is_err());
    menu(&mut ui)?;
    custom(&mut ui, "0:00:01")?;
    ui.clear_commands();
    ui.send_host_event("giligili.pipMode", json!(true))
        .map_err(|_| "pip")?;
    ui.wait_until("pip timer pause", Duration::from_secs(3), |s| {
        s.commands()
            .iter()
            .filter(
                |(_, cmd)| matches!(cmd, Command::Native { name, .. } if name.as_ref() == "pause"),
            )
            .count()
            == 1
    })
    .map_err(|_| "pip wait")?;
    assert_eq!(pauses(&ui), 1);
    ui.send_host_event("giligili.pipMode", json!(false))
        .map_err(|_| "leave pip")?;
    status(&mut ui, id, "ready")?;
    menu(&mut ui)?;
    ui.press("text:倒计时结束后").map_err(|_| "wait")?;
    custom(&mut ui, "0:00:01")?;
    ui.clear_commands();
    expect(&mut ui, "text:本集后")?;
    assert_eq!(pauses(&ui), 0);
    status(&mut ui, id, "ended")?;
    status(&mut ui, id, "ended")?;
    ui.wait(Duration::from_millis(120))
        .map_err(|_| "finished")?;
    assert_eq!(media_id(ui.screen()), Some(id));
    assert!(ui.screen().id("id:sleep-badge").is_err());
    assert_eq!(pauses(&ui), 0);
    status(&mut ui, id, "ready")?;
    status(&mut ui, id, "ended")?;
    let next = wait_media(&mut ui, id)?;
    assert_ne!(next, id);
    Ok(())
}
