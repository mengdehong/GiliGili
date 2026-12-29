mod common;

use common::*;
use media_core::playback::{FITS, PictureFit};
use nsh_testing::{DialogAnswer, Headless};
use serde_json::json;
use std::time::Duration;

fn expect_fit(ui: &Headless, fit: PictureFit, source: i64) -> Result<(), &'static str> {
    let player = ui
        .screen()
        .native_component("id:native-player")
        .map_err(|_| "native view")?
        .ok_or("missing native view")?;
    let selection = player
        .props
        .get("pictureFit")
        .and_then(|v| v.as_u64())
        .ok_or("fit property")?;
    assert_eq!(FITS[selection as usize].0, fit);
    assert_eq!(media_id(ui.screen()), Some(source));
    Ok(())
}

fn transform(ui: &Headless, expected: [i8; 4], id: i64) -> Result<(), &'static str> {
    let player = ui
        .screen()
        .native_component("id:native-player")
        .ok()
        .flatten()
        .ok_or("native surface")?;
    assert_eq!(player.props.get("pictureTransform"), Some(&json!(expected)));
    assert_eq!(media_id(ui.screen()), Some(id));
    Ok(())
}

fn menu(ui: &mut Headless) -> Result<(), &'static str> {
    ui.press("id:player-more").map_err(|_| "more")?;
    ui.press("id:more-picture").map_err(|_| "fit action")?;
    expect(ui, "id:player-options")
}

#[test]
#[ignore = "resolves a public guest video"]
fn fit_menu_works_while_paused_without_replacing_the_media() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_with_pip(true)?;
    ui.answer_dialogs_myself();
    ui.send_url_scheme("https://www.bilibili.com/video/BV1B7411m7LV?t=12");
    ui.wait_until("preview", Duration::from_secs(5), |s| {
        !s.dialogs().is_empty()
    })
    .map_err(|_| "preview")?;
    ui.answer_dialog(DialogAnswer::Press("打开".into()))
        .map_err(|_| "confirm")?;
    let id = wait_media(&mut ui, 0)?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id,"phase":"ready","foreground":true,"firstFrame":true,
            "durationMs":589622,"positionMs":12000,"width":1920,"height":1080
        }),
    )
    .map_err(|_| "player status")?;
    expect_fit(&ui, PictureFit::Auto, id)?;
    menu(&mut ui)?;
    for step in ["down", "down", "ok"] {
        key(&mut ui, step)?;
    }
    expect_fit(&ui, PictureFit::Crop, id)?;
    for (pip, fit) in [(true, PictureFit::Auto), (false, PictureFit::Crop)] {
        ui.send_host_event("giligili.pipMode", json!(pip))
            .map_err(|_| "picture in picture")?;
        expect_fit(&ui, fit, id)?;
    }
    menu(&mut ui)?;
    key(&mut ui, "down")?;
    key(&mut ui, "ok")?;
    expect_fit(&ui, PictureFit::Width, id)?;
    menu(&mut ui)?;
    key(&mut ui, "back")?;
    expect_fit(&ui, PictureFit::Width, id)?;
    expect(&mut ui, "id:more-picture")?;
    ui.send_host_event("giligili.shortcut", json!("shift-r"))
        .map_err(|_| "ignored rotation")?;
    transform(&ui, [1, 0, 0, 1], id)?;
    key(&mut ui, "back")?;
    ui.send_host_event("giligili.shortcut", json!("shift-r"))
        .map_err(|_| "rotate")?;
    transform(&ui, [0, -1, 1, 0], id)?;
    menu(&mut ui)?;
    key(&mut ui, "pageUp")?;
    let mirrored = |ui: &Headless| {
        ui.screen()
            .accessibility_state("id:player-choice-1")
            .ok()
            .and_then(|state| state.checked)
    };
    assert_eq!(mirrored(&ui), Some(nsh_core::Checked::False));
    ui.press("id:player-choice-1").map_err(|_| "mirror")?;
    transform(&ui, [0, -1, -1, 0], id)?;
    ui.send_host_event("giligili.pipMode", json!(true))
        .map_err(|_| "pip")?;
    transform(&ui, [1, 0, 0, 1], id)?;
    ui.send_host_event("giligili.pipMode", json!(false))
        .map_err(|_| "pip return")?;
    transform(&ui, [0, -1, -1, 0], id)?;
    menu(&mut ui)?;
    key(&mut ui, "pageUp")?;
    assert_eq!(mirrored(&ui), Some(nsh_core::Checked::True));
    ui.press("id:player-choice-2").map_err(|_| "rotate touch")?;
    transform(&ui, [-1, 0, 0, 1], id)?;
    menu(&mut ui)?;
    key(&mut ui, "pageUp")?;
    ui.press("id:player-choice-0").map_err(|_| "reset touch")?;
    transform(&ui, [1, 0, 0, 1], id)?;
    expect_fit(&ui, PictureFit::Width, id)?;
    Ok(())
}
