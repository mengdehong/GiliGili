mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn follows_stay_account_bound_under_the_active_catalog() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(880))?;
    ui.set_viewport(Size {
        width: px(1320.),
        height: px(820.),
    })?;
    for (home, label, index) in [
        ("id:home-tab-5", "我的追番", "全部番剧"),
        ("id:home-tab-6", "我的追剧", "全部影视"),
    ] {
        ui.wait_for(home)?;
        ui.press(home)?;
        ui.wait_for("id:channel-option-1")?;
        assert!(ui.shows(label) && ui.shows(index) && ui.shows("精选"));
        ui.press("id:channel-option-1")?;
        ui.wait_for("id:library-sign-in")?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-1")?
                .selected
        );
        assert!(ui.screen().accessibility_state(home)?.selected);
        ui.press("id:channel-option-0")?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-0")?
                .selected
        );
    }
    Ok(())
}
