use crate::common::*;
use nsh_core::{
    Checked,
    prelude::{Size, px},
};
use nsh_testing::Headless;
use std::time::Duration;

fn group(ui: &Headless, ids: &[&str], columns: usize) -> Result<(), String> {
    let mut top = None;
    for row in ids.chunks(columns) {
        let mut right: Option<f32> = None;
        let checked = |id: &str| -> Result<bool, String> {
            Ok(ui.screen().accessibility_state(id)?.checked.ok_or(id)? == Checked::True)
        };
        for (index, &id) in row.iter().enumerate() {
            let layout = ui.screen().layout(id)?.ok_or(id)?;
            let bounds = layout.bounds;
            assert!(
                !layout.hidden && bounds.size.width.0 >= 44.,
                "{id}: {layout:?}"
            );
            if let Some(x) = right {
                assert_eq!(bounds.origin.y, top.ok_or("first item")?);
                assert!((bounds.origin.x.0 - x).abs() <= 1., "{id}: {layout:?}");
            } else {
                assert!(top.is_none_or(|y| bounds.origin.y > y));
                top = Some(bounds.origin.y);
            }
            right = Some(bounds.origin.x.0 + bounds.size.width.0);
            if columns < ids.len() {
                assert!(bounds.size.height.0 >= 44., "{id}: {layout:?}");
            }
            if checked(id)? {
                let radius = px(ui_nsh_widgets::tokens::radius::SEGMENT);
                let left = if index > 0 && checked(row[index - 1])? {
                    px(0.)
                } else {
                    radius
                };
                let right = if index + 1 < row.len() && checked(row[index + 1])? {
                    px(0.)
                } else {
                    radius
                };
                assert_eq!(
                    ui.screen().view_style(id)?.ok_or(id)?.corner_radii,
                    [left, right, right, left],
                    "{id}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn phone_and_tablet_groups_reflow_without_changing_independent_choices() -> Result<(), String> {
    let (root, mut ui) = guest_with_device(false, false, true, true, Some(412))?;
    ui.set_viewport(Size {
        width: px(300.),
        height: px(1280.),
    })?;
    for id in ["id:nav-mine", "id:mine-settings", "id:settings-viewing"] {
        ui.wait_for(id)?;
        ui.press(id)?;
    }
    ui.wait_for("id:settings-skip-option-0")?;
    let selected = (0..3)
        .map(|i| format!("id:settings-skip-option-{i}"))
        .find(|id| ui.screen().selected(id).unwrap_or(false))
        .ok_or("missing selected seek step")?;
    let selected_style = ui
        .screen()
        .view_style(&selected)?
        .ok_or("missing seek step style")?;
    assert_eq!(
        selected_style.corner_radii,
        [px(ui_nsh_widgets::tokens::radius::SEGMENT); 4]
    );
    let fill = selected_style
        .background_color
        .ok_or("missing selected segment background")?;
    assert_eq!(fill >> 8, ui_model::design::INK);
    assert!((1..=32).contains(&(fill & 255)));
    ui.wait_for("id:settings-danmaku-options")?;
    ui.press("id:settings-danmaku-options")?;
    let ids = [
        "id:settings-dm-scroll",
        "id:settings-dm-top",
        "id:settings-dm-bottom",
        "id:settings-dm-colored",
        "id:settings-dm-advanced",
    ];
    ui.wait_for(ids[4])?;
    group(&ui, &ids, 3)?;
    let checked = ui
        .screen()
        .view_style(ids[4])?
        .ok_or("missing advanced option style")?;
    assert_eq!(checked.background_color, Some(fill));
    let center = |id: &str| -> Result<_, String> {
        Ok(ui.screen().layout(id)?.ok_or(id)?.bounds.center().x.0)
    };
    assert!((center(ids[4])? - center("id:settings-dm-advanced >> text:高级")?).abs() <= 1.);
    assert_eq!(
        ui.screen().accessibility_state(ids[4])?.checked,
        Some(Checked::True)
    );
    let colored = ui.screen().accessibility_state(ids[3])?.checked;
    ui.press(ids[4])?;
    ui.wait_until("block advanced danmaku", Duration::from_secs(4), |screen| {
        screen
            .accessibility_state(ids[4])
            .is_ok_and(|a| a.checked == Some(Checked::False))
    })?;
    ui.set_viewport(Size {
        width: px(560.),
        height: px(960.),
    })?;
    group(&ui, &ids, 5)?;
    assert_eq!(
        ui.screen().accessibility_state(ids[4])?.checked,
        Some(Checked::False)
    );
    assert_eq!(ui.screen().accessibility_state(ids[3])?.checked, colored);
    drop(ui);
    let mut ui = guest_in(root.path(), false, false, true, true, Some(800))?;
    ui.set_viewport(Size {
        width: px(960.),
        height: px(960.),
    })?;
    ui.wait_for("id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.press("id:settings-content")?;
    group(
        &ui,
        &[
            "id:settings-search-suggestions",
            "id:settings-search-hot",
            "id:settings-search-discovery",
            "id:settings-search-default",
        ],
        4,
    )?;
    ui.press("id:settings-discussion")?;
    let sections = ["id:settings-video-comments", "id:settings-series-comments"];
    let info = [
        "id:settings-ip-location",
        "id:settings-vip",
        "id:settings-level",
        "id:settings-author-liked",
    ];
    ui.wait_for(sections[0])?;
    group(&ui, &sections, 2)?;
    group(&ui, &info, 4)?;
    for state in [Checked::False, Checked::True] {
        ui.press(info[1])?;
        ui.wait_until("toggle VIP badge", Duration::from_secs(4), |screen| {
            screen
                .accessibility_state(info[1])
                .is_ok_and(|s| s.checked == Some(state))
        })?;
        group(&ui, &info, 4)?;
    }
    let before = mobile_client::load_preferences()
        .map_err(|_| "load comments")?
        .comments;
    ui.press(sections[0])?;
    ui.wait_until("comment visibility saved", Duration::from_secs(4), |_| {
        mobile_client::load_preferences().is_ok_and(|p| p.comments.show_video != before.show_video)
    })?;
    ui.set_viewport(Size {
        width: px(390.),
        height: px(960.),
    })?;
    group(&ui, &sections, 2)?;
    group(&ui, &info, 2)?;
    let after = mobile_client::load_preferences()
        .map_err(|_| "reload comments")?
        .comments;
    assert_eq!(after.show_bangumi, before.show_bangumi);
    assert_ne!(after.show_video, before.show_video);
    Ok(())
}
