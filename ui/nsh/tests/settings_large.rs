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
    assert!(
        ui.screen()
            .accessibility_state("id:settings-account")?
            .selected
    );
    let sync = "id:settings-watch-sync";
    let help = "id:settings-watch-sync-help";
    let panel = "id:settings-help-popover";
    let checked = ui.screen().accessibility_state(sync)?.checked;
    let height = ui.screen().layout(sync)?.ok_or(sync)?.bounds.size.height.0;
    assert!((46.0..=50.0).contains(&height), "{height}");
    assert!(ui.screen().id("id:settings-manage-accounts-help").is_err());
    ui.press(help)?;
    ui.wait_for(panel)?;
    assert!(!ui.screen().layout(panel)?.ok_or(panel)?.clipped);
    ui.press(help)?;
    assert!(ui.screen().id(panel).is_err());
    ui.press(help)?;
    ui.press("id:settings-account")?;
    assert!(ui.screen().id(panel).is_err());
    assert_eq!(ui.screen().accessibility_state(sync)?.checked, checked);
    ui.press("id:settings-viewing")?;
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
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "找不到这个选项")?;
    ui.wait_for("text:没有匹配的设置")?;
    ui.clear("id:settings-query")?;
    ui.type_text("id:settings-query", "额外消耗流量")?;
    ui.wait_for("id:find-settings-dm-subjects")?;
    ui.clear("id:settings-query")?;
    ui.type_text("id:settings-query", "弹幕 彩色")?;
    ui.wait_for("id:find-settings-dm-colored")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    ui.wait_until(
        "reveal deep result",
        std::time::Duration::from_secs(2),
        |s| {
            s.accessibility_state("id:settings-dm-colored")
                .is_ok_and(|a| a.selected)
                && s.layout("id:settings-dm-colored")
                    .ok()
                    .flatten()
                    .is_some_and(|l| !l.clipped && !l.hidden)
        },
    )?;
    ui.press("id:settings-search")?;
    key(&mut ui, "down")?;
    key(&mut ui, "back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:settings-search")?
            .selected
    );
    key(&mut ui, "ok")?;
    ui.wait_for("id:settings-query")?;
    ui.type_text("id:settings-query", "标题正则")?;
    ui.press("id:find-settings-title-pattern")?;
    ui.wait_for("id:feed-settings")?;
    ui.press("id:settings-title-pattern")?;
    ui.type_text("id:feed-input", "[")?;
    ui.submit("id:feed-input")?;
    ui.wait_for("text:正则表达式无效，请修改后再试")?;
    ui.clear("id:feed-input")?;
    ui.type_text("id:feed-input", "^test")?;
    ui.submit("id:feed-input")?;
    ui.wait_for("text:已设置")?;
    key(&mut ui, "back")?;
    ui.wait_for("text:1 条规则")?;
    key(&mut ui, "ok")?;
    ui.wait_for("id:feed-settings")?;
    ui.press("id:settings-parent")?;
    ui.wait_for("id:settings-feed")?;
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-density")?;
    assert!(ui.screen().id("id:settings-feed").is_err());
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-density")?;
    ui.press("id:settings-account")?;
    ui.wait_for("id:settings-manage-accounts")?;
    ui.press("id:settings-manage-accounts")?;
    ui.wait_for("id:account-back")?;
    assert!(ui.screen().accessibility_state("id:rail-account")?.selected);
    key(&mut ui, "back")?;
    ui.wait_for("id:settings-manage-accounts")?;
    ui.press("id:rail-home")?;
    assert!(ui.screen().id("id:settings").is_err());
    assert!(ui.screen().accessibility_state("id:rail-home")?.selected);
    Ok(())
}
