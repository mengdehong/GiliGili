mod common;
use common::*;

#[test]
#[ignore = "opens a public upload using temporary guest data"]
fn tablet_forward_reopens_the_video_without_duplicating_the_grid() -> Result<(), String> {
    let (_root, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:rail-home")?;
    ui.press("id:home-tab-1")?;
    open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    expect(&mut ui, "id:detail-back")?;
    ui.press("id:detail-parts")?;
    ui.press("id:detail-back")?;
    expect(&mut ui, "id:workspace-forward")?;
    assert!(
        !ui.screen()
            .accessibility_state("id:workspace-forward")?
            .disabled
    );
    ui.press("id:workspace-forward")?;
    expect(&mut ui, "id:find-episode")?;
    assert!(
        ui.screen()
            .accessibility_state("id:detail-forward")?
            .disabled
    );
    let dialogs = ui.screen().dialogs().len();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1vYsL6AEu2");
    ui.wait_until("open link", std::time::Duration::from_secs(5), |screen| {
        screen.dialogs().len() > dialogs
    })?;
    ui.answer_dialog(nsh_testing::DialogAnswer::Press("打开".into()))?;
    ui.back()?;
    expect(&mut ui, "id:find-episode")?;
    assert!(
        !ui.screen()
            .accessibility_state("id:detail-forward")?
            .disabled
    );
    ui.press("id:detail-forward")?;
    expect(&mut ui, "id:detail-back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:detail-forward")?
            .disabled
    );
    ui.back()?;
    expect(&mut ui, "id:find-episode")?;
    ui.back()?;
    ui.press("id:workspace-back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:workspace-back")?
            .disabled
    );
    ui.press("id:workspace-forward")?;
    ui.send_host_event("giligili.shortcut", serde_json::json!("alt-right"))?;
    expect(&mut ui, "id:find-episode")?;
    ui.press("id:rail-home")?;
    assert!(
        !ui.screen()
            .accessibility_state("id:workspace-forward")?
            .disabled
    );
    ui.press("id:home-tab-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:workspace-forward")?
            .disabled
    );
    Ok(())
}
