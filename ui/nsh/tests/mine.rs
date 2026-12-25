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
    for id in ["id:mine-history", "id:mine-later", "id:mine-downloads"] {
        let layout = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!layout.hidden && !layout.clipped);
        assert!(layout.bounds.origin.y.0 > last);
        last = layout.bounds.origin.y.0;
    }
    for rail in ["history", "later", "downloads"] {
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
    key(&mut ui, "down")?;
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
    Ok(())
}
