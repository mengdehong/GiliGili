mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn split_tablet_keeps_categories_viewing_tabs_and_bounded_choice_panel() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-viewing")?;
    assert!(
        ui.screen()
            .accessibility_state("id:rail-settings")?
            .selected
    );
    for title in [
        "账号", "外观", "观看", "内容", "系统", "播放", "弹幕", "字幕",
    ] {
        assert!(ui.shows(title), "{title}");
    }
    ui.press("id:settings-cat-2")?;
    key(&mut ui, "up")?;
    assert!(ui.screen().id("id:settings-danmaku").is_ok());
    key(&mut ui, "right")?;
    key(&mut ui, "down")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-subtitles")?
            .selected
    );
    for key_name in ["left", "down", "up", "ok"] {
        key(&mut ui, key_name)?;
    }
    assert!(
        ui.screen()
            .accessibility_state("id:settings-subtitles")?
            .selected
    );
    for width in [960., 390., 320., 840.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(680.),
        })?;
        for id in [
            "id:settings-viewing",
            "id:rail-settings",
            "id:settings-cat-0",
            "id:settings-cat-2",
            "id:settings-cat-3",
        ] {
            let item = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!item.hidden && !item.clipped, "{id}");
        }
        ui.press("id:settings-cat-3")?;
        ui.wait_for("id:settings-caption-position")?;
        ui.press("id:settings-caption-position")?;
        let panel = ui.screen().layout("id:choice-panel")?.ok_or("panel")?;
        assert!(!panel.clipped && panel.bounds.size.width.0 < width);
        key(&mut ui, "back")?;
        ui.press("id:settings-cat-0")?;
    }
    ui.press("id:settings-content")?;
    ui.wait_for("id:settings-feed")?;
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-density")?;
    assert!(ui.screen().id("id:settings-feed").is_err());
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-density")?;
    ui.press("id:settings-account")?;
    ui.wait_for("id:account-back")?;
    assert!(ui.screen().accessibility_state("id:rail-account")?.selected);
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-density")?;
    ui.press("id:rail-home")?;
    assert!(ui.screen().id("id:settings").is_err());
    assert!(ui.screen().accessibility_state("id:rail-home")?.selected);
    Ok(())
}
