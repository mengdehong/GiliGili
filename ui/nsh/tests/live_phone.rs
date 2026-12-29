mod common;
use common::*;
use nsh_core::{
    Command,
    prelude::{Haptic, HapticImpact, Size, point, px},
};
use nsh_testing::DragOptions;

#[test]
fn phone_live_guest_browses_without_a_second_toolbar_or_sign_in() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    ui.wait_for("id:home-tab-live")?;
    check_hold_feedback(&mut ui)?;
    ui.long_press("id:home-tab-live")?;
    ui.wait_for("id:live-directory")?;
    ui.back()?;
    assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
    ui.press("id:home-tab-live")?;
    assert!(ui.screen().id("id:library-sign-in").is_err());
    for (width, height) in [(320., 660.), (844., 390.), (390., 844.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        ui.long_press("id:home-tab-live")?;
        ui.wait_for("id:live-directory")?;
        assert!(ui.shows("直播分区") && ui.shows("热门直播"));
        ui.back()?;
        ui.wait_for("id:home-tab-live")?;
        assert!(
            ui.screen()
                .accessibility_state("id:home-tab-live")?
                .selected
        );
    }

    ui.drag(
        "id:videos",
        point(px(-156.), px(12.)),
        DragOptions::default(),
    )?;
    assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
    ui.press("id:home-tab-live")?;
    ui.wait_for("id:home-tab-live")?;
    ui.back()?;
    assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
    Ok(())
}

fn check_hold_feedback(ui: &mut nsh_testing::Headless) -> Result<(), String> {
    let impact = Command::Haptic(Haptic::Impact(HapticImpact::Light));
    ui.clear_commands();
    ui.drag(
        "id:home-tab-live",
        point(px(132.), px(2.)),
        DragOptions::default(),
    )?;
    assert!(ui.screen().id("id:live-directory").is_err());
    assert!(!ui.screen().sent(&impact));
    ui.press("id:home-tab-live")?;
    assert!(!ui.screen().sent(&impact));
    for (tab, title, reduced) in [
        ("id:home-tab-live", "直播分区", false),
        ("id:home-tab-5", "番剧索引", false),
        ("id:home-tab-6", "影视索引", true),
    ] {
        ui.set_environment("reduce motion", |env| env.reduce_motion = reduced)?;
        ui.clear_commands();
        ui.long_press(tab)?;
        ui.wait_for(&format!("text:{title}"))?;
        assert_eq!(
            ui.screen()
                .commands()
                .iter()
                .filter(|(_, command)| *command == impact)
                .count(),
            1,
            "{tab}"
        );
        ui.back()?;
        ui.wait_for("id:home-tab-live")?;
        assert!(
            ui.screen()
                .accessibility_state("id:home-tab-live")?
                .selected
        );
    }
    ui.set_environment("restore motion", |env| env.reduce_motion = false)?;
    ui.press("id:home-tab-0")?;
    Ok(())
}
