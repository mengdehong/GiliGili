use crate::common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;

#[test]
fn phone_mine_opens_messages_and_returns() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(600.),
    })?;
    expect(&mut ui, "id:nav-mine")?;
    ui.press("id:nav-mine")?;
    ui.wait_for("id:mine-messages")?;
    ui.press("id:mine-messages")?;
    ui.wait_for("id:notifications-login")?;
    let toolbar = [
        "id:notifications-back",
        "id:notifications-inbox",
        "id:notifications-tab-0",
        "id:notifications-tab-1",
        "id:notifications-tab-2",
        "id:notifications-tab-3",
        "id:notifications-refresh",
    ];
    check_toolbar(&ui, toolbar)?;
    for id in [
        "notifications-tab-0",
        "notifications-tab-3",
        "notifications-inbox",
    ] {
        let id = format!("id:{id}");
        ui.press(&id)?;
        ui.wait_for("id:notifications-login")?;
        assert!(ui.screen().accessibility_state(&id)?.selected);
    }
    for (dx, id) in [
        (-135., "id:notifications-tab-0"),
        (-135., "id:notifications-tab-1"),
        (-135., "id:notifications-tab-2"),
        (-135., "id:notifications-tab-3"),
        (-135., "id:notifications-tab-3"),
        (135., "id:notifications-tab-2"),
    ] {
        ui.drag(
            "id:notifications-content",
            point(px(dx), px(4.)),
            DragOptions::default(),
        )?;
        assert!(ui.screen().accessibility_state(id)?.selected);
    }
    ui.press("id:notifications-back")?;
    ui.wait_for("id:mine-messages")?;
    assert!(ui.screen().id("id:notifications").is_err());

    ui.wait_for("id:mine-downloads")?;
    ui.press("id:mine-downloads")?;
    ui.wait_for("id:download-content")?;
    assert!(ui.screen().accessibility_state("label:全部")?.selected);
    for (dx, target) in [
        (-135., "label:下载中"),
        (-135., "label:已完成"),
        (-135., "label:失败"),
        (-135., "label:失败"),
        (135., "label:已完成"),
        (135., "label:下载中"),
        (135., "label:全部"),
        (135., "label:全部"),
    ] {
        ui.drag(
            "id:download-content",
            point(px(dx), px(4.)),
            DragOptions::default(),
        )?;
        assert!(ui.screen().accessibility_state(target)?.selected);
    }
    ui.back()?;
    ui.wait_for("id:mine-downloads")?;
    Ok(())
}
