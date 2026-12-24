//! Run separately from the recovery test. The app storage root is process-wide.
mod common;
use common::*;
use nsh_testing::Headless;
use serde_json::json;
use std::time::Duration;
fn selected(ui: &Headless, id: &str) -> bool {
    ui.screen()
        .accessibility_state(id)
        .is_ok_and(|state| state.selected)
}

#[test]
#[ignore = "loads the public online catalog in a fresh guest profile"]
fn remote_discovery_and_return() -> Result<(), &'static str> {
    let (_private, mut ui) = guest()?;
    expect(&mut ui, "id:video-card-0")?;
    assert!(selected(&ui, "id:video-card-0"));
    key(&mut ui, "right")?;
    assert!(selected(&ui, "id:video-card-1"));
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:player")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail").is_ok());
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail").is_err());
    assert!(selected(&ui, "id:video-card-1"));
    for step in ["left", "left", "down", "down", "down", "down", "down"] {
        key(&mut ui, step)?;
    }
    assert!(selected(&ui, "id:rail-notifications"));
    key(&mut ui, "down")?;
    assert!(selected(&ui, "id:rail-settings"));
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:settings")?;
    open_setting(&mut ui, "id:settings-rate")?;
    expect(&mut ui, "id:settings-picker")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:settings").is_ok() && ui.screen().id("id:settings-picker").is_err());
    key(&mut ui, "back")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:search-input")?;
    ui.type_text("id:search-input", "Rust")
        .map_err(|_| "text input")?;
    ui.submit("id:search-input").map_err(|_| "search submit")?;
    expect(&mut ui, "id:search-categories")?;
    expect(&mut ui, "id:video-card-0")?;
    ui.press("id:search-filter-3").map_err(|_| "filter press")?;
    expect(&mut ui, "id:search-options")?;
    expect(&mut ui, "text:最多播放")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:search-options").is_err());
    key(&mut ui, "back")?;
    assert!(selected(&ui, "id:video-card-0"));
    for step in ["up", "right", "right", "ok"] {
        key(&mut ui, step)?;
    }
    expect(&mut ui, "id:channel-bar")?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "menu")?;
    assert!(selected(&ui, "id:rank-0"));
    for step in ["right"; 8].into_iter().chain(["ok"]) {
        key(&mut ui, step)?;
    }
    assert!(selected(&ui, "id:rank-8"));
    expect(&mut ui, "id:video-card-0")?;
    for step in ["right", "up", "up", "left", "left", "ok"] {
        key(&mut ui, step)?;
    }
    assert!(ui.screen().id("id:channel-bar").is_err());
    for step in ["up", "right", "right", "ok"] {
        key(&mut ui, step)?;
    }
    assert!(selected(&ui, "id:rank-8"));
    assert!(selected(&ui, "id:video-card-1"));
    key(&mut ui, "back")?;
    assert!(selected(&ui, "id:home-tab-0"));
    key(&mut ui, "back")?;
    assert!(selected(&ui, "id:rank-8"));
    key(&mut ui, "back")?;
    assert!(selected(&ui, "id:rank-0"));
    ui.press("id:play-list").map_err(|_| "open queue")?;
    expect(&mut ui, "text:顺序播放")?;
    key(&mut ui, "ok")?;
    let first = wait_media(&mut ui, 0)?;
    let ended = json!({"id": first, "foreground": true, "firstFrame": true, "phase": "ended", "positionMs": 10000, "durationMs": 10000});
    ui.native_event("id:native-player", "status", ended.clone())
        .map_err(|_| "finished item")?;
    let second = wait_media(&mut ui, first)?;
    ui.native_event("id:native-player", "status", ended)
        .map_err(|_| "late end event")?;
    ui.native_event(
        "id:native-player",
        "skip",
        json!({"id":first,"direction":"next"}),
    )
    .map_err(|_| "late media key")?;
    assert_eq!(media_id(ui.screen()), Some(second));
    key(&mut ui, "back")?;
    expect(&mut ui, "id:playback-queue")?;
    expect(&mut ui, "id:queue-prev")?;
    ui.native_event(
        "id:native-player",
        "skip",
        json!({"id":second,"direction":"previous"}),
    )
    .map_err(|_| "previous item")?;
    wait_media(&mut ui, second)?;
    assert!(ui.screen().id("id:queue-prev").is_err());
    ui.press("id:save-video").map_err(|_| "bookmark")?;
    ui.wait_until("stored", Duration::from_secs(5), |screen| {
        screen
            .accessibility_state("id:save-video")
            .is_ok_and(|s| s.selected)
    })
    .map_err(|_| "save did not finish")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail").is_err());
    ui.press("id:rail-account").map_err(|_| "media")?;
    ui.press("id:mine-history").map_err(|_| "library")?;
    expect(&mut ui, "id:library-sections")?;
    assert!(ui.screen().id("id:library-section-2").is_err());
    ui.press("id:library-section-1").map_err(|_| "saved list")?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "search")?;
    expect(&mut ui, "id:search-input")?;
    ui.type_text("id:search-input", "xXunmatchedLocalTitleXx")
        .map_err(|_| "local search")?;
    ui.submit("id:search-input")
        .map_err(|_| "local search submit")?;
    expect(&mut ui, "id:grid-empty")?;
    assert!(ui.screen().id("id:play-list").is_err());
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:player")?;
    key(&mut ui, "back")?;
    ui.wait_until("selected", Duration::from_secs(5), |screen| {
        screen
            .accessibility_state("id:save-video")
            .is_ok_and(|s| s.selected)
    })
    .map_err(|_| "lost membership")?;
    ui.press("id:save-video").map_err(|_| "remove")?;
    key(&mut ui, "ok")?;
    assert!(selected(&ui, "id:save-video"));
    ui.press("id:save-video").map_err(|_| "remove")?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:grid-empty")?;
    assert!(ui.screen().id("id:video-card-0").is_err());
    Ok(())
}
