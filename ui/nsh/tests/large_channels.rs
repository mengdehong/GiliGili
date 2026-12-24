mod common;
use common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;

#[test]
fn follows_stay_account_bound_under_the_active_catalog() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(880))?;
    ui.set_viewport(Size {
        width: px(1320.),
        height: px(820.),
    })?;
    for (home, label, index) in [
        ("id:rail-anime", "我的追番", "全部番剧"),
        ("id:rail-film", "我的追剧", "全部影视"),
    ] {
        ui.wait_for(home)?;
        ui.press(home)?;
        ui.wait_for("id:channel-option-1")?;
        assert!(ui.shows(label) && ui.shows(index) && ui.shows("精选"));
        if home == "id:rail-anime" {
            ui.wait_for("text:精选推荐")?;
            assert!(!ui.shows("继续追番"));
            ui.press("id:anime-index")?;
            assert!(
                ui.screen()
                    .accessibility_state("id:channel-option-3")?
                    .selected
            );
            ui.press("id:channel-option-0")?;
        } else {
            assert!(!ui.shows("精选推荐"));
        }
        assert!(ui.screen().id("id:channel-bar").is_err());
        assert!(ui.screen().id("id:home-tab-0").is_err());
        ui.drag(
            "id:videos",
            point(px(-135.), px(3.)),
            DragOptions::default(),
        )?;
        ui.wait_for("id:library-sign-in")?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-1")?
                .selected
        );
        assert!(ui.screen().accessibility_state(home)?.selected);
        ui.wait_for("id:channel-bar")?;
        ui.wait_for("text:在看")?;
        assert!(ui.shows("想看") && ui.shows("已看"));
        ui.press("text:在看")?;
        assert!(ui.screen().id("id:choices").is_err());
        ui.wait_for("id:library-sign-in")?;
        ui.press("id:channel-option-2")?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-2")?
                .selected
        );
        ui.press("id:workspace-back")?;
        ui.wait_for("id:library-sign-in")?;
        ui.press("id:workspace-forward")?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-2")?
                .selected
        );
        ui.press("id:channel-option-0")?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-0")?
                .selected
        );
    }
    ui.press("id:rail-home")?;
    ui.press("id:home-tab-2")?;
    ui.wait_for("id:rank-0")?;
    assert!(ui.screen().accessibility_state("id:rank-0")?.selected);
    ui.press("id:rank-8")?;
    assert!(ui.screen().accessibility_state("id:rank-8")?.selected);
    ui.press("id:workspace-back")?;
    assert!(ui.screen().accessibility_state("id:rank-0")?.selected);
    ui.press("id:workspace-forward")?;
    assert!(ui.screen().accessibility_state("id:rank-8")?.selected);
    ui.set_viewport(Size {
        width: px(390.),
        height: px(680.),
    })?;
    ui.press("id:rail-film")?;
    ui.press("id:channel-option-2")?;
    ui.wait_for("id:film-0")?;
    ui.press("id:film-1")?;
    assert!(ui.screen().accessibility_state("id:film-1")?.selected);
    ui.press("id:channel-option-0")?;
    ui.press("id:channel-option-2")?;
    assert!(ui.screen().accessibility_state("id:film-1")?.selected);
    Ok(())
}
