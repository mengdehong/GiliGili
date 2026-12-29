//! Real guest pages, synthetic NSH remote input. No platform decoding.
mod common;
use common::*;
use nsh_testing::Headless;
use std::time::Duration;

fn focused(ui: &Headless, id: &str) -> bool {
    ui.screen()
        .accessibility_state(id)
        .is_ok_and(|s| s.selected)
}

#[test]
#[ignore = "requires public topic feed"]
fn topic_origin_and_reader_return() -> Result<(), &'static str> {
    let (_root, mut ui) = guest_live()?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:rail-social").map_err(|_| "rail")?;
    expect(&mut ui, "id:social-card-0")?;
    assert!(ui.screen().id("id:video-card-0").is_err());
    key(&mut ui, "search")?;
    expect(&mut ui, "id:search-input")?;
    assert!(ui.screen().id("id:search-hot").is_err());
    ui.type_text("id:search-input", "Rust")
        .map_err(|_| "type")?;
    ui.submit("id:search-input").map_err(|_| "submit")?;
    expect(&mut ui, "id:social-card-1")?;
    key(&mut ui, "right")?;
    assert!(focused(&ui, "id:social-card-1"));
    key(&mut ui, "back")?;
    expect(&mut ui, "id:social-card-0")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:video-card-0")?;
    expect(&mut ui, "id:topic-description")?;
    assert!(ui.screen().id("id:social-card-0").is_err());
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:article-body")?;
    key(&mut ui, "back")?;
    assert!(focused(&ui, "id:video-card-0"));
    key(&mut ui, "back")?;
    ui.wait_until("topic restored", Duration::from_secs(3), |s| {
        s.accessibility_state("id:social-card-0")
            .is_ok_and(|state| state.selected)
    })
    .map_err(|_| "topic origin")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    Ok(())
}
