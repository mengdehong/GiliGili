//! No network or platform player needed. An ID on a virtual row must name
//! what is drawn and pressed after the underlying cell changes position.
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

#[component]
fn Rows() -> impl IntoElement {
    let pressed = signal(String::new());
    view().flex_1().child(text(move || pressed.get())).child(
        list(300, move |at| {
            view()
                .h(px(40.))
                .bind_test_id(move || format!("row-{}", at.index()))
                .label(move || format!("item {}", at.index()))
                .on_press(move || pressed.set(format!("pressed {}", at.index())))
                .child(text(move || format!("item {}", at.index())))
        })
        .estimated_item_size(px(40.))
        .test_id("list")
        .flex_1(),
    )
}

#[test]
fn recycled_ids_track_content_and_taps() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<Rows>());
    cfg.viewport = Size {
        width: px(420.),
        height: px(320.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    for distance in [800., -400., 640., -1040.] {
        ui.scroll("id:list", px(distance))?;
        let titles = ui
            .screen()
            .texts()
            .iter()
            .filter_map(|text| text.strip_prefix("item ")?.parse::<usize>().ok())
            .collect::<Vec<_>>();
        assert!(titles.len() >= 5 && titles.len() < 100);
        assert!(titles.windows(2).all(|rows| rows[1] == rows[0] + 1));
        // Offscreen cells can be mounted for overscan without a visible
        // accessibility node. Check every ID, and tap a visible target.
        let mut visible = None;
        for index in titles {
            let id = format!("id:row-{index}");
            assert_eq!(
                ui.screen().count(&id)?,
                1,
                "no unique {index} after {distance}"
            );
            assert_eq!(
                ui.screen().id(&id)?,
                ui.screen().id(&format!("label:item {index}"))?
            );
            assert!(ui.screen().matches(&format!("{id} >> text:item {index}"))?);
            if visible.is_none()
                && ui
                    .screen()
                    .layout(&id)?
                    .is_some_and(|l| !l.clipped && !l.hidden)
            {
                let node = ui
                    .screen()
                    .accessibility(Some(&id))?
                    .ok_or("missing accessible target")?;
                assert_eq!(node.label, Some(format!("item {index}")));
                visible = Some((id, index));
            }
        }
        // A press changes the height of the text above the list. Finish
        // checking this snapshot before letting the virtual window change.
        let (id, index) = visible.ok_or("missing visible row")?;
        ui.press(&id)?;
        assert!(ui.screen().id(&format!("text:pressed {index}")).is_ok());
    }
    Ok(())
}
