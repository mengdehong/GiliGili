use crate::common::*;
use nsh_testing::Headless;

fn selected(ui: &Headless, id: &str) -> bool {
    ui.screen()
        .accessibility_state(id)
        .is_ok_and(|s| s.selected)
}

#[test]
#[ignore = "requires public catalog and suggestion endpoints"]
fn choose_suggested_query_and_reopen_recent_history() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live()?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:search-input")?;
    assert!(selected(&ui, "id:search-recent"));
    assert!(ui.screen().id("id:search-words").is_err());
    for event in ["down", "right", "ok"] {
        key(&mut ui, event)?;
    }
    expect(&mut ui, "id:search-word-0")?;
    assert!(selected(&ui, "id:search-hot"));
    assert!(ui.screen().id("id:clear-searches").is_err());

    ui.press("id:search-suggestions").map_err(|_| "suggest")?;
    ui.type_text("id:search-input", "Rust")
        .map_err(|_| "type")?;
    ui.press("id:search-recent").map_err(|_| "local")?;
    assert!(ui.screen().id("id:search-words").is_err());
    ui.press("id:search-suggestions")
        .map_err(|_| "suggest again")?;
    expect(&mut ui, "id:search-word-0")?;
    assert!(selected(&ui, "id:search-suggestions"));
    ui.press("id:search-word-0").map_err(|_| "choose")?;
    expect(&mut ui, "id:search-categories")?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:clear-searches")?;
    assert!(selected(&ui, "id:search-recent"));
    assert!(ui.screen().id("id:search-word-1").is_err());
    Ok(())
}
