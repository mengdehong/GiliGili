mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn phone_results_keep_categories_below_query() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, false, Some(412))?;
    ui.wait_for("id:search-open")?;
    ui.press("id:search-open")?;
    ui.wait_for("id:search-input")?;
    ui.type_text("id:search-input", "C++")?;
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
    Ok(())
}
