mod common;
use common::*;
use nsh_core::prelude::{Size, px};

#[test]
#[ignore = "loads public cards under a temporary guest account"]
fn guest_menu_routes_watch_later_to_login() -> Result<(), String> {
    let root = mobile_client::IsolatedProcessGuard::new().map_err(|_| "tempdir")?;
    for (width, viewport) in [(800, (960., 540.)), (390, (390., 740.))] {
        let mut ui = guest_live_in(root.path(), false, false, true, true, Some(width))?;
        ui.set_viewport(Size {
            width: px(viewport.0),
            height: px(viewport.1),
        })?;
        expect(&mut ui, "id:video-card-0")?;
        assert!(ui.screen().id("id:card-more-0").is_err());
        ui.long_press("id:video-card-0")?;
        expect(&mut ui, "text:加入稍后再看")?;
        assert!(ui.shows("请先登录主账号"));
        ui.press("text:加入稍后再看")?;
        expect(&mut ui, "id:account-back")?;
        ui.back()?;
        expect(&mut ui, "id:video-card-0")?;
        assert!(media_id(ui.screen()).is_none());
    }
    Ok(())
}
