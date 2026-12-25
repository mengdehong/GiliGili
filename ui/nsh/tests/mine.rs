mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn mine_fits_a_narrow_window_and_restores_keyboard_focus() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(600.),
    })
    .map_err(|e| e.to_string())?;

    expect(&mut ui, "id:nav-mine")?;
    ui.press("id:nav-mine")?;
    expect(&mut ui, "id:mine-history")?;
    expect(&mut ui, "id:mine-account")?;
    let account = ui.screen().layout("id:mine-account")?.ok_or("account")?;
    assert!(account.bounds.size.height.0 >= 60.);
    expect(&mut ui, "id:mine-cloud")?;
    let mut last = 0.;
    for id in [
        "id:mine-history",
        "id:mine-later",
        "id:mine-downloads",
        "id:mine-saved",
    ] {
        let layout = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!layout.hidden && !layout.clipped);
        assert!(layout.bounds.origin.y.0 > last);
        last = layout.bounds.origin.y.0;
    }
    for rail in ["history", "later", "downloads", "saved"] {
        let empty = ui
            .screen()
            .layout(&format!("id:mine-empty-{rail}"))?
            .ok_or("empty rail")?;
        assert!((64.0..=72.0).contains(&empty.bounds.size.height.0));
    }
    expect(&mut ui, "id:mine-favorites")?;
    assert!(ui.screen().id("id:mine-space").is_err());
    assert!(ui.screen().id("id:mine-play-later").is_err());
    assert!(ui.screen().id("id:mine-strip-history").is_err());
    key(&mut ui, "down")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:library-section-0")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:mine-history")?;
    for _ in 0..3 {
        key(&mut ui, "down")?;
    }
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:library-section-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:library-section-1")?
            .selected
    );
    key(&mut ui, "back")?;
    ui.press("id:mine-account")?;
    expect(&mut ui, "id:account-back")?;
    expect(&mut ui, "id:login-send")?;
    assert!(ui.screen().id("id:login-captcha").is_err());
    for id in [
        "id:login-account",
        "id:login-send",
        "id:login-agree",
        "id:login-submit",
    ] {
        let field = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!field.clipped && !field.hidden, "{id}");
        assert!(
            field.bounds.origin.x.0 >= 0.
                && field.bounds.origin.x.0 + field.bounds.size.width.0 <= 320.
        );
    }
    let submit = ui
        .screen()
        .layout("id:login-submit")?
        .ok_or("submit")?
        .bounds;
    assert!(submit.size.width.0 <= 220.);
    assert!((submit.origin.x.0 + submit.size.width.0 / 2. - 160.).abs() < 1.);
    ui.press("id:login-send")?;
    expect(&mut ui, "text:请先阅读并同意用户协议和隐私政策。")?;
    ui.press("id:login-agree")?;
    ui.press("id:login-send")?;
    expect(&mut ui, "text:请检查区号和手机号。")?;
    ui.press("id:login-password")?;
    ui.type_text("id:login-account", "test@example.com")?;
    ui.press("id:login-submit")?;
    expect(&mut ui, "text:请输入密码。")?;
    ui.set_viewport(Size {
        width: px(580.),
        height: px(320.),
    })?;
    assert_eq!(
        ui.screen().input_text("id:login-account")?,
        Some("test@example.com")
    );
    key(&mut ui, "back")?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(600.),
    })?;
    expect(&mut ui, "id:mine-account")?;
    ui.press("id:mine-later")?;
    ui.press("id:library-filters")?;
    expect(&mut ui, "text:仅显示未看完")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "text:稍后再看 · 未看完")?;
    key(&mut ui, "back")?;
    ui.press("id:mine-downloads")?;
    expect(&mut ui, "id:downloads-search")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:mine-history")?;
    ui.press("id:rail-home")?;
    for n in 1..=12 {
        let bvid = app_core::links::Bvid::from_aid(std::num::NonZeroU64::new(n).unwrap()).unwrap();
        mobile_client::saved::set(
            app_core::VideoCard {
                bvid,
                title: format!("本机{n}{}", "长标题".repeat(26)),
                owner: "作者".repeat(32),
                owner_id: None,
                cover: None,
                duration: Some(std::time::Duration::from_secs(247)),
                views: None,
            },
            app_core::accounts::Identity::Guest,
            true,
        )
        .map_err(|_| "save guest entry")?;
    }
    ui.press("id:nav-mine")?;
    expect(&mut ui, "id:mine-saved-0")?;
    ui.scroll("id:media-library", px(240.))?;
    let tile = ui.screen().layout("id:mine-saved-0")?.ok_or("first tile")?;
    assert!(!tile.clipped && !tile.hidden);
    assert!((125.0..136.0).contains(&tile.bounds.size.width.0));
    assert!(ui.shows("04:07"));
    ui.press("id:mine-saved-0-more")?;
    expect(&mut ui, "id:card-actions")?;
    expect(&mut ui, "text:从本机片单移除")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:mine-strip-saved")?;
    assert!(ui.screen().id("id:mine-saved-10").is_err());
    ui.drag(
        "id:mine-strip-saved",
        nsh_core::prelude::point(px(-130.), px(0.)),
        nsh_testing::DragOptions::default(),
    )?;
    ui.wait_until(
        "third thumbnail visible",
        std::time::Duration::from_secs(2),
        |screen| {
            screen
                .layout("id:mine-saved-2")
                .ok()
                .flatten()
                .is_some_and(|r| !r.clipped && !r.hidden)
        },
    )?;
    ui.scroll("id:media-library", px(-240.))?;
    ui.press("id:mine-history")?;
    expect(&mut ui, "id:library-section-0")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:mine-strip-saved")?;
    let tile = ui.screen().layout("id:mine-saved-0")?.ok_or("first tile")?;
    assert!(tile.clipped || tile.hidden || tile.bounds.origin.x.0 < 0.);
    Ok(())
}
