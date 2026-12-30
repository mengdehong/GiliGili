use crate::common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;

#[test]
fn mine_fits_a_narrow_window_and_uses_touch_navigation() -> Result<(), String> {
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
    expect(&mut ui, "text:观看记录")?;
    expect(&mut ui, "text:登录后查看稍后再看")?;
    expect(&mut ui, "text:暂无未看完的视频")?;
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
    for action in ["down", "right", "ok"] {
        key(&mut ui, action)?;
    }
    assert!(ui.screen().id("id:history-heading").is_err());
    ui.press("id:mine-history")?;
    expect(&mut ui, "id:history-heading")?;
    expect(&mut ui, "id:history-account")?;
    assert!(ui.screen().id("id:library-section-0").is_err());
    ui.back()?;
    expect(&mut ui, "id:mine-history")?;
    ui.press("id:mine-later")?;
    expect(&mut ui, "id:library-section-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:library-section-1")?
            .selected
    );
    ui.back()?;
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
    for (dx, method) in [(100., "sms"), (-100., "password"), (100., "sms")] {
        ui.drag(
            "id:login-submit",
            point(px(dx), px(2.)),
            DragOptions::default(),
        )?;
        assert!(ui.screen().selected(&format!("id:login-{method}"))?);
    }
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
    ui.back()?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(600.),
    })?;
    expect(&mut ui, "id:mine-account")?;
    ui.press("id:mine-later")?;
    ui.press("id:library-filters")?;
    expect(&mut ui, "text:仅显示未看完")?;
    ui.press("text:仅显示未看完")?;
    expect(&mut ui, "text:媒体库 · 未看完")?;
    ui.back()?;
    ui.press("id:mine-downloads")?;
    expect(&mut ui, "id:downloads-search")?;
    ui.back()?;
    expect(&mut ui, "id:mine-history")?;
    expect(&mut ui, "id:mine-header")?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(800.),
    })?;
    ui.set_environment("phone safe area", |env| {
        env.safe_area.top = px(24.);
        env.safe_area.left = px(8.);
        env.safe_area.right = px(12.);
    })?;
    let rect = |ui: &nsh_testing::Headless, id: &str| {
        ui.screen()
            .layout(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("missing {id}"))
            .map(|layout| layout.bounds)
    };
    let header = rect(&ui, "id:mine-header")?;
    let account = rect(&ui, "id:mine-account")?;
    let settings = rect(&ui, "id:mine-settings")?;
    let page = rect(&ui, "id:mine-page")?;
    assert_eq!(
        ui.screen()
            .view_style("id:mine-header")?
            .and_then(|s| s.background_color),
        None
    );
    assert_eq!(header.origin.x, px(0.));
    assert_eq!(header.origin.y, px(0.));
    assert_eq!(header.size.width, px(390.));
    assert_eq!(header.size.height, px(85.));
    assert!(account.origin.y.0 >= 24. && account.origin.x.0 >= 8.);
    assert!(settings.origin.x.0 + settings.size.width.0 <= 378.);
    assert_eq!(page.origin.y, header.origin.y + header.size.height);

    ui.set_environment("landscape safe area", |env| {
        env.safe_area.top = px(24.);
        env.safe_area.left = px(40.);
        env.safe_area.right = px(16.);
    })?;
    ui.set_viewport(Size {
        width: px(800.),
        height: px(360.),
    })?;
    let rail = rect(&ui, "id:side-rail")?;
    let header = rect(&ui, "id:mine-header")?;
    let account = rect(&ui, "id:mine-account")?;
    let settings = rect(&ui, "id:mine-settings")?;
    assert_eq!(header.origin.y, px(0.));
    assert_eq!(header.origin.x, rail.origin.x + rail.size.width);
    assert_eq!(header.origin.x + header.size.width, px(800.));
    assert!(account.origin.y.0 >= 24.);
    assert!(settings.origin.x.0 + settings.size.width.0 <= 784.);
    Ok(())
}
