use crate::common::*;
use nsh_core::prelude::{Size, px};

fn wait_anchored(ui: &mut nsh_testing::Headless) -> Result<(), String> {
    ui.wait_until(
        "picker follows the depth row",
        std::time::Duration::from_secs(3),
        |screen| {
            let Some(panel) = screen.layout("id:settings-picker").ok().flatten() else {
                return false;
            };
            let Some(row) = screen.layout("id:settings-fold-depth").ok().flatten() else {
                return false;
            };
            let trigger = row.bounds.right() - px(52.);
            !panel.hidden
                && !panel.clipped
                && panel.bounds.origin.x <= trigger
                && panel.bounds.right() >= trigger
                && (panel.bounds.bottom() <= row.bounds.center().y
                    || panel.bounds.origin.y >= row.bounds.center().y)
        },
    )
}

#[test]
fn tablet_reply_depth_survives_resizing_and_reopening() -> Result<(), String> {
    let (root, mut ui) = guest_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-search")?;
    ui.press("id:settings-search")?;
    ui.type_text("id:settings-query", "回复折叠")?;
    ui.press("id:find-settings-fold-depth")?;
    ui.wait_for("id:settings-fold-depth >> text:3 层")?;
    let lines = ui
        .screen()
        .layout("id:settings-fold-lines")?
        .ok_or("lines")?;
    let depth = ui
        .screen()
        .layout("id:settings-fold-depth")?
        .ok_or("depth")?;
    assert_eq!(lines.bounds.origin.y, depth.bounds.origin.y);
    assert!(lines.bounds.origin.x + lines.bounds.size.width <= depth.bounds.origin.x);
    assert_eq!(lines.bounds.size, depth.bounds.size);
    ui.press("id:settings-fold-depth")?;
    ui.wait_for("id:choice-panel")?;
    for (width, height) in [(800., 1280.), (1280., 800.), (800., 1280.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        wait_anchored(&mut ui)?;
    }
    ui.set_viewport(Size {
        width: px(390.),
        height: px(860.),
    })?;
    ui.wait_for("id:setting-choice-0 >> text:1 层")?;
    ui.wait_for("id:setting-choice-3 >> text:不折叠")?;
    assert!(ui.screen().id("id:setting-choice-4").is_err());
    ui.press("id:setting-choice-0")?;
    ui.wait_for("text:已保存")?;
    let saved = mobile_client::load_preferences().map_err(|_| "preferences")?;
    assert_eq!(saved.comments.fold_depth, 1);
    assert_eq!(saved.comments.fold_lines, 6);
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.wait_for("id:settings-fold-depth >> text:1 层")?;
    ui.press("id:settings-fold-depth")?;
    ui.wait_for("id:setting-choice-3 >> text:不折叠")?;
    key(&mut ui, "up")?;
    wait_anchored(&mut ui)?;
    key(&mut ui, "back")?;
    wait_selected(&mut ui, "id:settings-fold-depth")?;
    key(&mut ui, "ok")?;
    ui.press("id:setting-choice-3")?;
    ui.wait_for("id:settings-fold-depth >> text:不折叠")?;
    assert_eq!(
        mobile_client::load_preferences()
            .map_err(|_| "preferences")?
            .comments
            .fold_depth,
        0
    );
    drop(ui);

    for (tv, width) in [(false, 800), (false, 390), (true, 1280)] {
        let mut ui = guest_in(root.path(), tv, false, true, false, Some(width))?;
        if width >= 600 {
            expect(&mut ui, "id:rail-settings")?;
            ui.press("id:rail-settings")?;
        } else {
            ui.set_viewport(Size {
                width: px(390.),
                height: px(860.),
            })?;
            expect(&mut ui, "id:nav-mine")?;
            ui.press("id:nav-mine")?;
            ui.press("id:mine-settings")?;
        }
        ui.wait_for("id:settings-search")?;
        ui.press("id:settings-search")?;
        ui.type_text("id:settings-query", "折叠")?;
        if tv {
            ui.wait_for("text:没有匹配的设置")?;
            assert!(ui.screen().id("id:find-settings-fold-lines").is_err());
            assert!(ui.screen().id("id:find-settings-fold-depth").is_err());
        } else {
            ui.wait_for("id:find-settings-fold-lines")?;
            if width == 800 {
                ui.press("id:find-settings-fold-depth")?;
                ui.wait_for("id:settings-fold-depth >> text:不折叠")?;
            } else {
                assert!(ui.screen().id("id:find-settings-fold-depth").is_err());
                ui.press("id:find-settings-fold-lines")?;
                ui.wait_for("id:settings-fold-lines >> text:6 行")?;
                ui.press("id:settings-fold-lines")?;
                for (index, label) in ["3 行", "6 行", "10 行", "不折叠"].iter().enumerate() {
                    ui.wait_for(&format!("id:setting-choice-{index} >> text:{label}"))?;
                }
                assert!(ui.screen().id("id:setting-choice-4").is_err());
                ui.press("id:setting-choice-2")?;
                ui.wait_for("id:settings-fold-lines >> text:10 行")?;
                let saved = mobile_client::load_preferences().map_err(|_| "preferences")?;
                assert_eq!(saved.comments.fold_lines, 10);
                assert_eq!(saved.comments.fold_depth, 0);
            }
        }
    }
    Ok(())
}
