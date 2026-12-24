mod common;
use common::*;

#[test]
#[ignore = "loads public cards under a temporary guest account"]
fn guest_menu_keeps_local_and_account_saves_separate() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    expect(&mut ui, "id:card-more-0")?;
    ui.press("id:card-more-0")?;
    expect(&mut ui, "text:加入本机片单")?;
    expect(&mut ui, "text:加入稍后再看")?;
    assert!(ui.shows("请先登录主账号"));
    ui.press("text:加入稍后再看")?;
    expect(&mut ui, "id:account-back")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    assert!(media_id(ui.screen()).is_none());
    Ok(())
}
