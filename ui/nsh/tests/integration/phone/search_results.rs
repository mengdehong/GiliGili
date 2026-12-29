use crate::common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn phone_search_avoids_ime_keeps_categories_below_query_and_removes_recent_terms()
-> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, false, Some(412))?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(800.),
    })?;
    ui.wait_for("id:search-open")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-input")?;
    ui.set_environment("phone safe area", |env| {
        env.safe_area.top = px(24.);
        env.safe_area.bottom = px(16.);
    })?;
    let rect =
        |ui: &nsh_testing::Headless, id: &str| ui.screen().layout(id).unwrap().unwrap().bounds;
    let page = rect(&ui, "id:search-box");
    let nav = rect(&ui, "id:bottom-nav");
    assert_eq!(page.size.width, px(390.));
    assert_eq!(page.origin.y + page.size.height, nav.origin.y);
    assert!(ui.screen().accessibility_state("id:rail-search")?.selected);
    let input = rect(&ui, "id:search-input");
    assert!(input.origin.y.0 >= 24. && input.origin.y.0 < 48.);
    assert!(
        ui.screen()
            .view_style("id:search-input")?
            .is_none_or(|style| style.background_color.is_none()),
        "embedded search input must not paint its own background"
    );
    assert!(
        input.size.height < px(36.),
        "embedded search input should fit inside the bordered search bar, got {:?}",
        input.size.height
    );
    let list = rect(&ui, "id:search-directory");
    assert_eq!(list.origin.y + list.size.height, nav.origin.y);
    ui.set_environment("show keyboard", |env| env.keyboard_height = px(300.))?;
    assert!(ui.screen().id("id:bottom-nav").is_err());
    let list = rect(&ui, "id:search-directory");
    assert_eq!(list.origin.y + list.size.height, px(500.));
    assert_eq!(rect(&ui, "id:search-input").origin.y, input.origin.y);
    ui.set_clipboard(Some("C++".into()));
    ui.press("id:search-paste")?;
    ui.wait_for("id:search-clear")?;
    assert_eq!(ui.screen().input_text("id:search-input")?, Some("C++"));
    assert!(ui.screen().id("id:search-hot").is_err());
    assert!(ui.screen().id("id:search-discovery").is_err());
    assert!(!ui.shows("在线联想"));
    assert!(rect(&ui, "id:search-query").size.height.0 >= 48.);
    assert!(ui.screen().id("id:search-categories").is_err());
    ui.set_environment("landscape keyboard", |env| {
        env.keyboard_height = px(190.);
        env.safe_area.left = px(40.);
        env.safe_area.right = px(16.);
    })?;
    ui.set_viewport(Size {
        width: px(800.),
        height: px(360.),
    })?;
    let list = rect(&ui, "id:search-directory");
    assert!(list.size.height.0 > 0.);
    assert_eq!(list.origin.y + list.size.height, px(170.));
    for id in [
        "id:search-back",
        "id:search-input",
        "id:search-clear",
        "id:search-submit",
    ] {
        let control = rect(&ui, id);
        assert!(
            control.origin.x.0 >= 40. && control.origin.x.0 + control.size.width.0 <= 784.,
            "{id}"
        );
        assert!(
            control.origin.y.0 >= 24. && control.origin.y + control.size.height <= list.origin.y,
            "{id}"
        );
    }
    assert_eq!(ui.screen().input_text("id:search-input")?, Some("C++"));
    ui.set_environment("hide keyboard", |env| {
        env.keyboard_height = px(0.);
        env.safe_area = Default::default();
    })?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(800.),
    })?;
    ui.submit("id:search-input")?;
    ui.wait_for("id:search-categories")?;
    for width in [412., 320.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(800.),
        })?;
        let rect = |id: &str| ui.screen().layout(id).unwrap().unwrap().bounds;
        let query = rect("id:search-open");
        let filter = rect("id:search-filters");
        assert!(query.size.width.0 > width * 0.55);
        for i in 0..6 {
            let tab = rect(&format!("id:category-{i}"));
            assert!(tab.origin.y >= filter.origin.y + filter.size.height);
            assert!(tab.origin.x.0 >= 0. && tab.origin.x.0 + tab.size.width.0 <= width);
        }
        assert!(ui.shows("直播"));
    }
    ui.press("id:search-open")?;
    ui.wait_for("id:search-query")?;
    assert!(ui.screen().id("id:search-recent").is_err());
    ui.press("id:search-clear")?;
    ui.wait_for("id:search-remove-0")?;
    ui.wait_for("id:search-hot")?;
    ui.wait_for("id:search-discovery")?;
    ui.press("id:search-remove-0")?;
    ui.wait_until("history removed", std::time::Duration::from_secs(3), |s| {
        s.id("id:search-recent").is_err() && s.id("id:search-hot").is_ok()
    })?;
    ui.press("id:search-back")?;
    ui.wait_for_gone("id:search-box", std::time::Duration::from_secs(2))?;
    ui.wait_for("id:search-categories")?;
    ui.back()?;
    ui.wait_for("id:home-tab-0")?;
    Ok(())
}
