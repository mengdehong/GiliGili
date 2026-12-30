use crate::common::*;
use nsh_core::prelude::{Size, point, px};
use nsh_testing::DragOptions;

#[test]
fn phone_portrait_and_shortwide_browse_bangumi_and_film_follows_by_status() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, true, true, Some(320))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(740.),
    })?;
    expect(&mut ui, "id:home-tab-5")?;

    for (tab, index_btn_id, follow_label, index_label, continue_label, sign_in_prompt) in [
        (
            "id:home-tab-5",
            "id:anime-index-open",
            "我的追番",
            "番剧索引",
            "继续追番",
            "登录后查看我的追番",
        ),
        (
            "id:home-tab-6",
            "id:film-index-open",
            "我的追剧",
            "影视索引",
            "继续追剧",
            "登录后查看我的追剧",
        ),
    ] {
        ui.long_press(tab)?;
        ui.wait_for(&format!("text:{index_label}"))?;
        ui.back()?;
        assert!(!ui.screen().accessibility_state(tab)?.selected);

        ui.press(tab)?;
        ui.wait_for(index_btn_id)?;
        ui.wait_for("id:pgc-featured")?;
        assert!(ui.screen().id("id:channel-bar").is_err());
        assert!(ui.screen().id("id:follow-status-bar").is_err());
        assert!(ui.screen().id("id:anime-schedule").is_err());
        assert!(
            ui.shows("精选")
                && !ui.shows(continue_label)
                && !ui.shows(index_label)
                && !ui.shows("时间表")
        );

        ui.set_viewport(Size {
            width: px(390.),
            height: px(844.),
        })?;
        ui.wait_for(index_btn_id)?;
        let cell = ui.screen().layout(index_btn_id)?.ok_or(index_btn_id)?;
        assert!(!cell.hidden && !cell.clipped);
        ui.set_viewport(Size {
            width: px(320.),
            height: px(740.),
        })?;
        ui.wait_for(index_btn_id)?;

        ui.press(index_btn_id)?;
        ui.wait_for(&format!("text:{index_label}"))?;
        ui.wait_for("id:index-follows")?;
        ui.wait_for("id:pgc-layout")?;
        ui.wait_for("id:pgc-pins")?;

        ui.press("id:index-follows")?;
        ui.wait_for("id:chart-title")?;
        ui.wait_for("id:follow-status-bar")?;
        assert!(ui.shows(follow_label));
        assert!(ui.screen().id("id:channel-bar").is_err());
        assert!(ui.screen().id(tab).is_err());
        for (i, label) in ["全部", "想看", "在看", "看过"].into_iter().enumerate() {
            let id = format!("id:follow-{i}");
            ui.wait_for(&id)?;
            assert!(ui.shows(label));
        }
        ui.wait_for("id:follow-updates")?;
        ui.wait_for("id:follow-sort")?;
        ui.wait_for("id:follow-layout")?;
        assert!(ui.screen().accessibility_state("id:follow-0")?.selected);
        ui.wait_for("id:library-sign-in")?;
        assert!(ui.shows(sign_in_prompt) && ui.shows("登录主账号"));

        ui.press("id:follow-1")?;
        assert!(ui.screen().accessibility_state("id:follow-1")?.selected);
        assert!(ui.screen().id("id:choices").is_err());

        for (dx, id) in [
            (-135., "id:follow-2"),
            (-135., "id:follow-3"),
            (-135., "id:follow-3"),
            (135., "id:follow-2"),
            (135., "id:follow-1"),
            (135., "id:follow-0"),
            (135., "id:follow-0"),
        ] {
            ui.drag("id:videos", point(px(dx), px(4.)), DragOptions::default())?;
            assert!(ui.screen().accessibility_state(id)?.selected);
        }

        ui.press("id:follow-3")?;
        assert!(ui.screen().accessibility_state("id:follow-3")?.selected);

        key(&mut ui, "menu")?;
        assert!(ui.screen().id("id:choices").is_err());

        ui.set_viewport(Size {
            width: px(844.),
            height: px(390.),
        })?;
        ui.wait_for("id:follow-status-bar")?;
        assert!(ui.screen().id("id:channel-bar").is_err());
        let status_h = ui
            .screen()
            .layout("id:follow-status-bar")?
            .unwrap()
            .bounds
            .size
            .height
            .0;
        assert!((status_h - 38.).abs() < 2.);
        assert!(ui.screen().accessibility_state("id:follow-3")?.selected);
        assert!(ui.shows(sign_in_prompt));

        ui.back()?;
        ui.wait_for(tab)?;
        assert!(ui.screen().accessibility_state(tab)?.selected);
        assert!(ui.screen().id("id:follow-status-bar").is_err());

        ui.set_viewport(Size {
            width: px(320.),
            height: px(740.),
        })?;
    }
    Ok(())
}
