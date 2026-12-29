mod common;
use common::*;

#[test]
#[ignore = "opens a public episode using temporary guest data"]
fn tablet_episode_back_leaves_theater_and_forward_restores_it() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:rail-home")?;
    open_upload(&mut ui, "https://www.bilibili.com/bangumi/play/ep826497")?;
    expect(&mut ui, "id:detail-sidebar-toggle")?;
    ui.press("id:detail-sidebar-toggle")?;
    expect(&mut ui, "id:player-sidebar")?;
    ui.back()?;
    assert!(ui.screen().id("id:player-sidebar").is_err());
    ui.press("id:detail-back")?;
    expect(&mut ui, "id:workspace-forward")?;
    ui.press("id:workspace-forward")?;
    expect(&mut ui, "id:detail-sidebar-toggle")?;
    assert!(ui.screen().id("id:detail-theater").is_err());
    ui.back()?;
    expect(&mut ui, "id:rail-home")?;
    Ok(())
}
