//! Native playback states here are synthetic. The catalog, NSH engine and
//! resulting handoffs run through the same application root as the device.
mod common;
use common::*;
use nsh_testing::Headless;
use serde_json::json;
#[test]
#[ignore = "requires a guest upload with multiple supported qualities"]
fn bounded_recovery_preserves_intent_and_ignores_replaced_native_events() -> Result<(), &'static str>
{
    let (_private, mut ui) = guest_live()?;
    expect(&mut ui, "id:video-card-0")?;
    key(&mut ui, "ok")?;
    let first = wait_media(&mut ui, 0)?;
    let status = |ui: &mut Headless, id, phase: &str, playing| {
        ui.native_event(
            "id:native-player",
            "status",
            json!({"id":id,"phase":phase,"requested":true,"playing":playing,"foreground":true,
            "released":phase=="error","videoFailure":phase=="error","errorCategory":"decoder",
            "firstFrame":true,"durationMs":180000,"positionMs":5200}),
        )
        .map_err(|_| "status")
    };
    status(&mut ui, first, "ready", true)?;
    status(&mut ui, first, "buffering", false)?;
    status(&mut ui, first, "ready", true)?;
    assert_eq!(media_id(ui.screen()), Some(first));
    status(&mut ui, first, "buffering", false)?;
    let second = wait_media(&mut ui, first)?;
    let check = |screen: &nsh_testing::Screen| -> Option<(u64, bool)> {
        let player = screen.native_component("id:native-player").ok()??;
        let source = player.props.get("source")?;
        Some((
            source.get("positionMs")?.as_u64()?,
            source.get("playing")?.as_bool()?,
        ))
    };
    assert_eq!(check(ui.screen()), Some((5200, true)));
    status(&mut ui, first, "error", false)?;
    assert_eq!(media_id(ui.screen()), Some(second));
    status(&mut ui, second, "error", false)?;
    let third = wait_media(&mut ui, second)?;
    assert_eq!(check(ui.screen()), Some((5200, true)));
    status(&mut ui, third, "error", false)?;
    assert_eq!(media_id(ui.screen()), Some(third));
    for step in ["menu", "down", "ok"] {
        key(&mut ui, step)?;
    }
    let pinned = media_id(ui.screen()).ok_or("pinning video")?;
    status(&mut ui, pinned, "error", false)?;
    assert_eq!(media_id(ui.screen()), Some(pinned));
    key(&mut ui, "back")?;
    key(&mut ui, "back")?;
    expect(&mut ui, "id:video-card-0")?;
    Ok(())
}
