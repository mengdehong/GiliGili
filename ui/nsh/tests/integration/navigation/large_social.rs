use crate::common::*;
use nsh_core::prelude::{Size, px};

#[test]
fn desktop_filters_and_history_survive_tablet_split_screen() -> Result<(), String> {
    let (_root, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    expect(&mut ui, "id:rail-social")?;
    ui.press("id:rail-social")?;
    expect(&mut ui, "id:large-social-body")?;
    for (index, title) in ["全部", "投稿", "图文", "转发", "番剧"].iter().enumerate() {
        let id = format!("id:social-tab-{index}");
        assert!(ui.shows(title), "{title}");
        ui.press(&id)?;
        assert!(ui.screen().accessibility_state(&id)?.selected);
    }
    ui.set_viewport(Size {
        width: px(395.),
        height: px(772.),
    })?;
    expect(&mut ui, "id:social-tab-4")?;
    assert!(ui.screen().accessibility_state("id:social-tab-4")?.selected);
    key(&mut ui, "back")?;
    assert!(ui.screen().accessibility_state("id:social-tab-3")?.selected);
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    expect(&mut ui, "id:social-compose")?;
    expect(&mut ui, "id:grid-left")?;
    expect(&mut ui, "id:grid-right")?;
    let topics_bounds = ui
        .screen()
        .layout("id:social-topics")?
        .ok_or("topics")?
        .bounds;
    let compose_bounds = ui
        .screen()
        .layout("id:social-compose")?
        .ok_or("compose")?
        .bounds;
    assert!(
        compose_bounds.origin.x.0 > topics_bounds.origin.x.0,
        "compose icon should sit after topics icon in right toolbar"
    );
    ui.press("id:social-topics")?;
    expect(&mut ui, "id:topic-search")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().accessibility_state("id:social-tab-3")?.selected);
    Ok(())
}
