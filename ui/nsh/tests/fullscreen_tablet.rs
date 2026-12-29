mod common;

use common::*;
use nsh_core::prelude::{point, px};
use nsh_testing::{DragOptions, Headless};

#[test]
#[ignore = "uses a public upload and guest recommendations"]
fn fullscreen_browsing_on_tablet() -> Result<(), &'static str> {
    let (_dir, mut ui) = guest_live_platform(false, false, false)?;
    let first = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;

    ui.send_host_event("giligili.shortcut", serde_json::json!("f"))
        .map_err(|_| "fullscreen")?;
    ui.press("id:player-drawer-comments")
        .map_err(|_| "open comments")?;
    expect(&mut ui, "id:comment-0")?;
    let original = stage_size(&ui)?.width.0;
    ui.drag(
        "id:fullscreen-divider",
        point(px(-64.), px(0.)),
        DragOptions::default(),
    )
    .map_err(|_| "resize drawer")?;
    assert!((stage_size(&ui)?.width.0 - original + 64.).abs() < 2.);
    ui.drag(
        "id:fullscreen-divider",
        point(px(64.), px(0.)),
        DragOptions::default(),
    )
    .map_err(|_| "restore drawer")?;
    assert_eq!(media_id(ui.screen()), Some(first));
    ui.press("id:comment-0").map_err(|_| "comment")?;
    expect(&mut ui, "id:full-comment")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:comment-1")?;
    ui.press("id:comment-1").map_err(|_| "thread")?;
    expect(&mut ui, "id:comment-replies")?;
    let right = point(px(128.), px(5.));
    ui.drag("id:comment-replies", right, DragOptions::default())
        .map_err(|_| "swipe replies")?;
    assert!(ui.screen().id("id:comment-replies").is_ok());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:comment-replies").is_err());
    ui.drag("id:comment-0", right, DragOptions::default())
        .map_err(|_| "swipe drawer")?;
    expect(&mut ui, "id:player-fullscreen-drawer")?;
    assert!(stage_size(&ui)?.width.0 < 640.);
    expect(&mut ui, "id:drawer-related-0")?;
    for step in ["down", "down", "right", "left"] {
        key(&mut ui, step)?;
    }
    let selected = |ui: &Headless| {
        ui.screen()
            .accessibility_state("id:drawer-related-2")
            .is_ok_and(|s| s.selected)
    };
    assert!(selected(&ui));

    ui.set_viewport(nsh_core::prelude::Size {
        width: nsh_core::prelude::px(800.),
        height: nsh_core::prelude::px(1280.),
    })
    .map_err(|_| "rotate")?;
    let size = stage_size(&ui)?;
    assert_eq!(size.width.0, 800.);
    assert!((440.0..640.0).contains(&size.height.0));
    assert!(selected(&ui));
    key(&mut ui, "right")?;
    assert!(
        ui.screen()
            .accessibility_state("id:drawer-related-3")
            .is_ok_and(|s| s.selected)
    );
    key(&mut ui, "left")?;
    assert!(selected(&ui));
    assert_eq!(media_id(ui.screen()), Some(first));
    ui.press("id:drawer-related-2")
        .map_err(|_| "play recommendation")?;
    wait_media(&mut ui, first)?;
    assert_eq!(stage_size(&ui)?.height.0, 1280.);
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:player-fullscreen-drawer")?;
    assert!(
        ui.screen()
            .layout("id:drawer-related-2")
            .ok()
            .flatten()
            .is_some_and(|l| !l.hidden && !l.clipped)
    );
    key(&mut ui, "right")?;
    key(&mut ui, "left")?;
    assert!(selected(&ui));
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:player-fullscreen-drawer").is_err());
    assert_eq!(stage_size(&ui)?.width.0, 800.);
    Ok(())
}
