use crate::common::*;

#[test]
fn cdn_target_validation_retains_only_the_video_and_part_for_this_page() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    open_cdn(&mut ui)?;
    let input = "id:settings-cdn-input";
    ui.press("id:settings-cdn-start")?;
    ui.wait_for(input)?;
    ui.type_text(input, "https://example.org/")?;
    ui.submit(input)?;
    ui.wait_for("text:请输入有效的视频链接或 BV 号。")?;
    ui.clear(input)?;
    ui.type_text(
        input,
        "https://www.bilibili.com/video/BV1vYsL6AEu2?p=3&t=8&spm_id_from=share",
    )?;
    ui.submit(input)?;
    ui.wait_for("id:settings-cdn-video >> text:BV1vYsL6AEu2 · P3")?;
    ui.press("id:settings-cdn-video")?;
    let text = ui.screen().input_text(input)?.ok_or("link")?;
    assert!(text.ends_with("?p=3"));
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    ui.press("id:settings-diagnostics")?;
    ui.wait_for("id:settings-cdn-video >> text:未设置")?;
    assert!(ui.screen().id("id:cdn-report").is_err());
    Ok(())
}
