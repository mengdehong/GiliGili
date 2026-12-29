mod common;

use common::*;
use nsh_testing::Headless;

#[test]
#[ignore = "uses a public upload and guest recommendations"]
fn fullscreen_browsing_on_tv() -> Result<(), &'static str> {
    let (_dir, mut ui) = guest_live()?;
    let first = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;

    key(&mut ui, "down")?;
    if ui.screen().id("id:player-next").is_ok() {
        key(&mut ui, "right")?;
        assert!(
            ui.screen()
                .accessibility_state("id:player-next")
                .is_ok_and(|s| s.selected)
        );
    }
    for step in ["right", "ok", "right"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "id:player-fullscreen-drawer")?;
    assert!(stage_size(&ui)?.width.0 < 640.);
    expect(&mut ui, "id:drawer-related-0")?;
    for step in ["pageDown", "down", "right", "left"] {
        key(&mut ui, step)?;
    }
    let selected = |ui: &Headless| {
        ui.screen()
            .accessibility_state("id:drawer-related-6")
            .is_ok_and(|s| s.selected)
            && ui
                .screen()
                .layout("id:drawer-related-6")
                .ok()
                .flatten()
                .is_some_and(|l| !l.clipped && !l.hidden)
    };
    assert!(selected(&ui));
    assert_eq!(media_id(ui.screen()), Some(first));

    key(&mut ui, "ok")?;
    wait_media(&mut ui, first)?;
    for step in ["back", "back"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "id:player-fullscreen-drawer")?;
    assert!(selected(&ui));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:player-fullscreen-drawer").is_err());
    assert_eq!(stage_size(&ui)?.width.0, 960.);
    assert!(
        ui.screen()
            .accessibility_state("id:player-drawer-episodes")
            .is_ok_and(|s| s.selected)
    );
    Ok(())
}
