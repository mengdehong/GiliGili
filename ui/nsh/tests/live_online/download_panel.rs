use crate::common::*;
use nsh_core::prelude::{Size, px};

#[test]
#[ignore = "reads a public guest download catalog without submitting a transfer"]
fn audio_mode_is_reachable_after_resize_and_excludes_video_controls() -> Result<(), &'static str> {
    let (_private, mut ui) = guest_live_platform(false, true, true)?;
    ui.answer_dialogs_myself();
    accept_incoming(&mut ui, "https://www.bilibili.com/video/BV1hp4y1k7SV?p=1")?;
    wait_media(&mut ui, 0)?;
    expect(&mut ui, "id:download-open")?;
    ui.press("id:download-open").map_err(|_| "open")?;
    expect(&mut ui, "id:download-quality")?;
    for (width, height) in [(354., 740.), (1100., 650.), (410., 540.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })
        .map_err(|_| "resize")?;
        for id in [
            "id:download-audio-only",
            "id:download-filter",
            "id:download-submit",
        ] {
            let item = ui.screen().layout(id).map_err(|_| id)?.ok_or(id)?;
            assert!(
                item.bounds.size.width.0 >= 44. && item.bounds.size.height.0 >= 44.,
                "{id} hit area"
            );
            assert!(!item.clipped && !item.hidden, "{id} not visible");
        }
    }
    ui.press("id:download-audio-only")
        .map_err(|_| "audio mode")?;
    expect(&mut ui, "id:download-audio")?;
    assert!(ui.screen().id("id:download-quality").is_err());
    assert!(ui.screen().id("id:download-extras").is_err());
    ui.press("id:download-submit").map_err(|_| "submit")?;
    expect(&mut ui, "id:choices")?;
    key(&mut ui, "ok")?;
    expect(&mut ui, "id:download-panel")?;
    ui.press("id:download-audio-only")
        .map_err(|_| "video mode")?;
    expect(&mut ui, "id:download-quality")?;
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:download-panel").is_err());
    Ok(())
}
