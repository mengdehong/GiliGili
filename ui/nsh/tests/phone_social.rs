mod common;
use common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;

#[test]
fn phone_guest_timeline_keeps_filter_and_offers_topics_from_search() -> Result<(), String> {
    let (_dir, mut ui) = guest_with_device(false, false, false, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(660.),
    })?;
    ui.wait_for("id:rail-social")?;
    ui.press("id:rail-social")?;
    ui.wait_for("id:social-guest")?;
    assert!(ui.screen().accessibility_state("id:social-tab-0")?.selected);
    assert!(!ui.shows("更多") && !ui.shows("动态与话题"));
    assert!(
        ui.shows("全部")
            && ui.shows("投稿")
            && ui.shows("转发")
            && ui.shows("番剧")
            && ui.shows("图文")
    );
    ui.drag(
        "id:social-guest",
        point(px(-148.), px(0.)),
        DragOptions::default(),
    )?;
    ui.wait_for("id:social-login")?;
    assert!(ui.screen().accessibility_state("id:social-tab-1")?.selected);
    ui.press("id:rail-social")?;
    assert!(ui.screen().accessibility_state("id:social-tab-1")?.selected);
    ui.press("id:social-tab-2")?;
    ui.wait_for("id:social-topics")?;
    ui.press("id:social-topics")?;
    ui.wait_for("text:话题广场")?;
    key(&mut ui, "back")?;
    ui.wait_for("id:social-login")?;
    assert!(ui.screen().accessibility_state("id:social-tab-2")?.selected);
    ui.press("id:social-login")?;
    ui.wait_for("id:login-send")?;
    key(&mut ui, "back")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-topics")?;
    ui.type_text("id:search-input", "Rust")?;
    ui.press("id:search-topics")?;
    ui.wait_for("text:话题  ·  Rust")?;
    Ok(())
}
