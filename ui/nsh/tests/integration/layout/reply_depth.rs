use crate::common::*;
use mobile_client::preferences::Preferences;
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
            !panel.hidden
                && !panel.clipped
                && panel.bounds.origin.x > row.bounds.origin.x + row.bounds.size.width * 0.5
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
    ui.wait_for("id:setting-choice-1 >> text:1 层")?;
    ui.press("id:setting-choice-1")?;
    ui.wait_for("text:已保存")?;
    let saved = Preferences::load().map_err(|_| "preferences")?;
    assert_eq!(saved.comments.fold_depth, 1);
    assert_eq!(saved.comments.fold_lines, 6);
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.wait_for("id:settings-fold-depth >> text:1 层")?;
    ui.press("id:settings-fold-depth")?;
    ui.wait_for("id:setting-choice-0 >> text:不折叠")?;
    key(&mut ui, "up")?;
    wait_anchored(&mut ui)?;
    key(&mut ui, "back")?;
    wait_selected(&mut ui, "id:settings-fold-depth")?;
    key(&mut ui, "ok")?;
    ui.press("id:setting-choice-0")?;
    ui.wait_for("id:settings-fold-depth >> text:不折叠")?;
    assert_eq!(
        Preferences::load()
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
            }
        }
    }
    Ok(())
}
