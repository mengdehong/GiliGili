use crate::common::*;
use mobile_client::comments::Control;
use nsh_core::prelude::{Size, px};

#[test]
fn tablet_previews_custom_danmaku_and_separate_caption_sizes() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.press("id:settings-viewing")?;
    ui.press("id:settings-cat-3")?;
    ui.wait_for("id:caption-preview")?;
    assert!(
        !mobile_client::load_preferences()
            .map_err(|_| "subtitles")?
            .drag_captions
    );
    ui.press("id:settings-drag-captions")?;
    ui.wait_for("text:已保存")?;
    assert!(
        mobile_client::load_preferences()
            .map_err(|_| "subtitles")?
            .drag_captions
    );
    ui.press("id:settings-caption-fullscreen-scale")?;
    ui.press("id:setting-choice-3")?;
    ui.wait_for("id:settings-caption-fullscreen-scale >> text:120%")?;
    let saved = mobile_client::load_preferences()
        .map_err(|_| "subtitles")?
        .caption_scales();
    assert_eq!(saved.current(false), 100);
    assert_eq!(saved.current(true), 120);
    assert!(ui.screen().id("id:settings-caption-weight").is_err());
    ui.press("id:settings-typography")?;
    ui.wait_for("id:settings-caption-weight")?;
    ui.press("id:settings-typography")?;
    ui.press("id:settings-search")?;
    ui.wait_for("id:settings-query")?;
    ui.type_text("id:settings-query", "字幕字重")?;
    ui.press("id:find-settings-caption-weight")?;
    ui.wait_for("id:settings-caption-weight")?;
    ui.press("id:settings-cat-2")?;
    assert!(ui.screen().id("id:settings-dm-duration").is_err());
    assert!(ui.screen().id("id:settings-dm-convert").is_err());
    ui.press("id:settings-danmaku-motion")?;
    ui.wait_for("id:settings-dm-duration")?;
    ui.wait_for("id:settings-dm-convert >> text:顶/底类弹幕转滚动")?;
    key(&mut ui, "back")?;
    ui.press("id:settings-search")?;
    ui.wait_for("id:settings-query")?;
    ui.type_text("id:settings-query", "固定转滚动")?;
    ui.press("id:find-settings-dm-convert")?;
    ui.wait_for("id:motion-settings")?;
    ui.press("id:settings-dm-convert")?;
    ui.wait_until(
        "convert fixed comments",
        std::time::Duration::from_secs(10),
        |s| {
            !s.shows("正在处理…")
                && mobile_client::load_preferences()
                    .is_ok_and(|prefs| Control::Convert.selected(&prefs.danmaku) == 1)
        },
    )?;
    key(&mut ui, "back")?;
    ui.press("id:settings-danmaku-style")?;
    ui.wait_for("id:danmaku-preview")?;
    ui.press("id:settings-dm-font-weight")?;
    ui.press("id:setting-choice-6")?;
    ui.wait_for("id:settings-dm-font-weight >> text:700")?;
    let saved = mobile_client::load_preferences().map_err(|_| "danmaku")?;
    assert_eq!(Control::Style.value(&saved.danmaku), "自定义");
    assert_eq!(
        mobile_client::overlay::Style::new(&saved.danmaku, true).weight,
        700
    );
    for width in [390., 320., 840.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(650.),
        })?;
        let sample = ui.screen().layout("id:danmaku-preview")?.ok_or("sample")?;
        assert!(!sample.clipped && !sample.hidden);
    }
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-dm-style >> text:自定义")?;
    ui.press("id:settings-dm-advanced")?;
    ui.wait_until(
        "advanced blocked",
        std::time::Duration::from_secs(10),
        |s| {
            !s.shows("正在处理…")
                && mobile_client::load_preferences()
                    .is_ok_and(|prefs| Control::Advanced.selected(&prefs.danmaku) == 1)
        },
    )?;
    Ok(())
}
