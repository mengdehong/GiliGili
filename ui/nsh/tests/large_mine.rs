mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn tablet_keeps_the_media_library_when_narrow_and_restores_it_from_history() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(800))?;
    expect(&mut ui, "id:rail-account")?;
    ui.press("id:rail-account")?;
    expect(&mut ui, "id:media-library")?;
    for (w, h) in [(1280., 800.), (390., 780.), (900., 550.)] {
        ui.set_viewport(Size {
            width: px(w),
            height: px(h),
        })?;
        expect(&mut ui, "id:mine-account")?;
        expect(&mut ui, "text:观看记录")?;
        assert!(ui.screen().id("id:mine-later").is_ok());
        let rect = |key: &str| ui.screen().layout(key).ok().flatten().unwrap().bounds;
        let user = rect("id:mine-account");
        let history = rect("id:mine-history");
        assert!(history.origin.y.0 >= user.origin.y.0 + user.size.height.0 - 1.);
        assert!(history.origin.x.0 + history.size.width.0 <= w + 0.1);
        assert!(ui.screen().id("id:bottom-nav").is_err());
        assert!(ui.screen().id("id:mine-settings").is_err());
    }
    ui.press("id:mine-history")?;
    expect(&mut ui, "id:history-heading")?;
    expect(&mut ui, "id:history-account")?;
    assert!(ui.screen().id("id:library-section-0").is_err());
    ui.press("id:history-account")?;
    expect(&mut ui, "id:login-qr")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:history-account")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:media-library")?;
    ui.press("id:mine-account")?;
    expect(&mut ui, "id:account-back")?;
    expect(&mut ui, "id:login-qr")?;
    assert!(ui.screen().accessibility_state("id:login-qr")?.selected);
    let form = ui
        .screen()
        .layout("id:login-account")?
        .ok_or("tablet phone field")?;
    assert!(form.bounds.origin.x.0 > 390. && !form.clipped);
    ui.set_viewport(Size {
        width: px(390.),
        height: px(780.),
    })?;
    assert!(ui.screen().accessibility_state("id:login-qr")?.selected);
    assert!(ui.screen().id("id:login-account").is_err());
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:login-send")?;
    assert!(ui.screen().id("id:login-captcha").is_err());
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:login-reveal")?;
    assert!(!ui.shows("忘记密码"));
    for k in ["down", "down", "right", "ok"] {
        key(&mut ui, k)?;
    }
    key(&mut ui, "down")?;
    assert!(ui.screen().accessibility_state("id:login-reveal")?.selected);
    assert!(ui.screen().accessibility_state("id:login-agree")?.selected);
    key(&mut ui, "down")?;
    assert!(ui.screen().accessibility_state("id:login-submit")?.selected);
    key(&mut ui, "down")?;
    assert!(ui.screen().accessibility_state("id:login-submit")?.selected);
    assert!(ui.screen().accessibility_state("id:rail-account")?.selected);
    key(&mut ui, "back")?;
    expect(&mut ui, "id:media-library")?;
    ui.press("id:mine-account")?;
    expect(&mut ui, "id:login-qr")?;
    ui.press("id:rail-home")?;
    assert!(ui.screen().id("id:login-qr").is_err());
    expect(&mut ui, "id:home-tab-0")?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.press("id:rail-account")?;
    ui.press("id:mine-account")?;
    expect(&mut ui, "id:login-qr")?;
    ui.press("id:rail-settings")?;
    expect(&mut ui, "id:settings")?;
    assert!(ui.screen().id("id:login-qr").is_err());
    Ok(())
}
