//! A real 314-part upload. Only input is injected. No player is needed
//! to check the identity of a selected row and the source that replaced it.
mod common;
use common::*;
use nsh_testing::{DialogAnswer, Headless};
use std::time::Duration;

fn steps(ui: &mut Headless, keys: &[&'static str]) -> Result<(), &'static str> {
    for k in keys {
        key(ui, k)?;
    }
    Ok(())
}

fn selected(ui: &mut Headless, row: usize) -> Result<(), &'static str> {
    let prefix = format!("P{} · ", row + 1);
    let native = ui
        .screen()
        .native_component("id:native-player")
        .map_err(|_| "native")?
        .ok_or("no source")?;
    assert!(
        native.props["source"]["title"]
            .as_str()
            .is_some_and(|title| title.starts_with(&prefix))
    );
    assert!(ui.screen().texts().iter().any(|t| t.starts_with(&prefix)));
    // Check the episode users see and hear, including the visible selection
    // and geometry after a long-distance jump through recycled cells.
    let id = format!("label:/^P{} /", row + 1);
    ui.wait_until("active episode", Duration::from_secs(3), |s| {
        s.accessibility_state(&id).is_ok_and(|a| a.selected)
            && s.layout(&id)
                .ok()
                .flatten()
                .is_some_and(|l| !l.clipped && !l.hidden)
    })
    .map_err(|_| "episode not visible")
}

fn find(ui: &mut Headless, term: &str) -> Result<(), &'static str> {
    ui.press("id:find-episode").map_err(|_| "open locator")?;
    expect(ui, "text:输入编号或标题")?;
    key(ui, "ok")?;
    expect(ui, "id:episode-query")?;
    ui.type_text("id:episode-query", term).map_err(|_| "type")?;
    ui.submit("id:episode-query").map_err(|_| "submit")?;
    expect(ui, "text:重新查找")
}

#[test]
#[ignore = "uses a long public upload and guest catalogs"]
fn groups_search_and_cancel_keep_original_rows() -> Result<(), &'static str> {
    let (_dir, mut ui) = guest()?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1et411b73Z?p=2&t=21");
    ui.wait_until("offer", Duration::from_secs(5), |s| !s.dialogs().is_empty())
        .map_err(|_| "link")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "accept")?;
    let first = wait_media(&mut ui, 0)?;
    key(&mut ui, "back")?;
    ui.press("id:detail-tab-1").map_err(|_| "parts")?;
    expect(&mut ui, "text:2 / 314")?;
    selected(&mut ui, 1)?;
    ui.press("id:find-episode").map_err(|_| "open")?;
    expect(&mut ui, "text:P301 – P314")?;
    steps(&mut ui, &["pageDown", "ok", "back", "back"])?;
    assert_eq!(media_id(ui.screen()), Some(first));
    selected(&mut ui, 1)?;
    find(&mut ui, "P9999")?;
    expect(&mut ui, "text:没有匹配项")?;
    steps(&mut ui, &["back", "back"])?;
    assert_eq!(media_id(ui.screen()), Some(first));
    find(&mut ui, "P314")?;
    expect(&mut ui, "text:选集 · 匹配 1 项")?;
    key(&mut ui, "ok")?;
    let last = wait_media(&mut ui, first)?;
    expect(&mut ui, "text:314 / 314")?;
    selected(&mut ui, 313)?;
    ui.press("id:find-episode").map_err(|_| "reopen")?;
    steps(&mut ui, &["down", "down", "ok", "ok", "ok"])?;
    wait_media(&mut ui, last)?;
    expect(&mut ui, "text:1 / 314")?;
    selected(&mut ui, 0)?;
    Ok(())
}
