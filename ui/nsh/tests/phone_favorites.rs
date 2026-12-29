mod common;
use common::*;
use nsh_core::prelude::*;

#[test]
fn phone_guest_separates_history_and_favorites_from_watch_later() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(780.),
    })?;

    expect(&mut ui, "id:nav-mine")?;
    ui.press("id:nav-mine")?;
    expect(&mut ui, "id:mine-history")?;

    ui.press("id:mine-history")?;
    assert!(ui.screen().id("id:library-sections").is_err());
    expect(&mut ui, "id:history-heading")?;
    expect(&mut ui, "id:history-find")?;
    expect(&mut ui, "id:grid-empty")?;
    assert!(ui.screen().id("id:history-source").is_err());
    assert!(ui.shows("观看记录"));
    assert!(!ui.shows("本机历史"));
    assert!(ui.screen().id("id:history-edit").is_err());
    assert!(ui.screen().id("id:favorites-toggle").is_err());

    let empty_cta = ui
        .screen()
        .view_style("label:回到首页")?
        .ok_or("missing empty CTA style")?;
    assert_eq!(
        empty_cta.background_color.map(|c| c >> 8),
        Some(ui_model::design::SURFACE)
    );
    assert!(empty_cta.border_widths[0].0 >= 1.);
    assert_eq!(empty_cta.border_colors[0] >> 8, ui_model::design::BORDER);
    assert!((empty_cta.border_colors[0] & 0xff) > 0);

    ui.back()?;
    ui.wait_for("id:mine-later")?;
    ui.press("id:mine-later")?;
    expect(&mut ui, "id:library-filters")?;
    assert!(ui.shows("媒体库"));
    assert!(
        ui.screen()
            .accessibility_state("id:library-section-1")?
            .selected
    );

    assert!(ui.screen().id("id:library-section-3").is_err());
    assert_eq!(
        ui.screen().id("label:观看记录")?,
        ui.screen().id("id:library-section-0")?
    );

    ui.press("id:library-section-2")?;
    expect(&mut ui, "id:favorites-heading")?;
    expect(&mut ui, "id:library-sign-in")?;
    assert!(ui.screen().id("id:library-sections").is_err());
    assert!(ui.screen().id("id:favorites-search").is_err());
    assert!(ui.screen().id("id:new-folder").is_err());
    assert!(ui.shows("收藏与订阅"));
    assert!(ui.shows("请登录并选择主账号"));
    assert!(ui.shows("登录主账号"));

    let sign_in_cta = ui
        .screen()
        .view_style("label:登录主账号")?
        .ok_or("missing sign-in CTA style")?;
    assert_eq!(
        sign_in_cta.background_color.map(|c| c >> 8),
        Some(ui_model::design::ACCENT)
    );

    ui.set_viewport(Size {
        width: px(820.),
        height: px(390.),
    })?;
    expect(&mut ui, "id:favorites-heading")?;
    expect(&mut ui, "id:library-sign-in")?;
    assert!(ui.screen().id("id:library-sections").is_err());

    ui.back()?;
    expect(&mut ui, "id:mine-favorites")?;
    Ok(())
}
