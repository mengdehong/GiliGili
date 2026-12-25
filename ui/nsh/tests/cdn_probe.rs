mod common;
use common::*;
use std::time::Duration;

#[test]
#[ignore = "uses a guest playback route and bounded CDN samples"]
fn cancelled_probe_cannot_replace_the_next_result() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    expect(&mut ui, "id:rail-settings")?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1vYsL6AEu2")?;
    ui.native_event(
        "id:native-player",
        "status",
        serde_json::json!({"id":id,"phase":"ready","foreground":true,
            "positionMs":40000,"durationMs":1228562,"firstFrame":true,"playing":false}),
    )?;
    key(&mut ui, "back")?;
    open_cdn(&mut ui)?;
    assert!(
        ui.screen()
            .texts()
            .iter()
            .any(|text| text.starts_with("最近 · "))
    );
    ui.press("id:settings-cdn-start")?;
    ui.wait_for("text:正在测试播放线路…")?;
    ui.press("id:settings-cdn-start")?;
    assert!(ui.screen().id("id:cdn-report").is_err());
    ui.press("id:settings-cdn-start")?;
    ui.wait_until("probe complete", Duration::from_secs(40), |s| {
        s.shows("重新测试")
    })
    .map_err(|_| "probe incomplete")?;
    let rows = ui.screen().texts();
    let measured = rows.iter().filter(|v| v.ends_with("MiB/s")).count();
    assert!((1..=4).contains(&measured));
    assert!(rows.iter().all(|v| !v.contains("://") && !v.contains('?')));
    key(&mut ui, "back")?;
    ui.press("id:settings-cdn")?;
    assert!(ui.screen().id("id:cdn-report").is_err());
    key(&mut ui, "back")?;
    ui.press("id:settings-general")?;
    ui.press("id:settings-remember")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("text:已保存")?;
    ui.press("id:settings-data")?;
    ui.press("id:settings-cdn")?;
    ui.wait_for("id:settings-cdn-video >> text:未设置")?;
    Ok(())
}
