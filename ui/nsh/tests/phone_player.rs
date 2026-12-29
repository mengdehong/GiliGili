mod common;
use common::*;
use nsh_core::{Command, platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{DragOptions, Headless, windowed_root};
use serde_json::json;
use ui_nsh::policy::{DeviceKind, reactive_context};

#[component]
fn RetryFixture() -> impl IntoElement {
    let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(320.));
    let retrying = signal(false);
    view()
        .w_full()
        .h(px(180.))
        .child(when(retrying, || text("正在重试")).otherwise(move || {
            ui_nsh_widgets::player::status_overlay(
                ctx,
                "音频输出设备暂不可用，请检查输出设备后重试。",
                Some("重试"),
                Some(std::rc::Rc::new(move || retrying.set(true))),
            )
        }))
}

fn press_retry(ui: &mut Headless) -> Result<(), String> {
    let retry = ui
        .screen()
        .layout("id:player-status-action")?
        .ok_or("retry")?;
    assert!(!retry.hidden && !retry.clipped);
    assert!(retry.bounds.size.height.0 >= 44. && retry.bounds.size.width.0 >= 44.);
    ui.press("id:player-status-action")?;
    Ok(())
}

#[test]
fn retry_is_reachable_on_a_narrow_inline_player() -> Result<(), String> {
    let mut config = EngineConfig::new(windowed_root::<RetryFixture>());
    config.environment.os = Os::Android;
    config.viewport = Size {
        width: px(320.),
        height: px(690.),
    };
    let mut ui = Headless::start(config).map_err(|e| e.to_string())?;
    ui.first_render()?;
    press_retry(&mut ui)?;
    ui.wait_for("text:正在重试")?;
    Ok(())
}

fn seek_targets(ui: &Headless) -> Vec<u64> {
    ui.screen()
        .commands()
        .iter()
        .filter_map(|(_, cmd)| match cmd {
            Command::Native { name, args } if name.as_ref() == "seek" => args.as_u64(),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "uses public video metadata"]
fn portrait_timeline_spans_above_one_row_of_touch_targets() -> Result<(), String> {
    let (_dir, mut ui) = guest_live_with_device(false, true, false, false, Some(320))?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(690.),
    })?;
    expect(&mut ui, "id:rail-home")?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1vYsL6AEu2")?;
    for (width, duration) in [(320., 54_000_000), (412., 1_183_136)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(760.),
        })?;
        ui.native_event(
            "id:native-player",
            "status",
            json!({
                "id":id, "phase":"ready","firstFrame":true,"playing":true,"requested":true,
                "foreground":true,"positionMs":duration-5000,"durationMs":duration,
            }),
        )?;
        ui.wait_for("id:player-progress")?;
        let s = ui.screen();
        let stage = s.layout("id:player-stage")?.ok_or("stage")?.bounds;
        let track = s.layout("id:player-progress")?.ok_or("progress")?;
        assert!(!track.hidden && !track.clipped);
        assert!(track.bounds.size.width.0 >= width - 24.);
        assert!(track.bounds.size.height.0 >= 44.);
        let mut edge = stage.origin.x.0;
        for name in [
            "id:player-pause",
            "id:player-time",
            "id:player-danmaku",
            "id:player-compose",
            "id:player-tracks",
            "id:player-fullscreen",
        ] {
            let item = s.layout(name)?.ok_or(name)?;
            let b = item.bounds;
            assert!(!item.clipped && !item.hidden, "{name}");
            assert!(
                b.size.width.0 >= 44. && b.size.height.0 >= 44.,
                "{name} {:?}",
                b
            );
            assert!(b.origin.x.0 >= edge - 0.1, "{name}");
            assert!(b.origin.y.0 >= track.bounds.origin.y.0 + track.bounds.size.height.0 - 0.1);
            edge = b.origin.x.0 + b.size.width.0;
            assert!(
                (b.origin.y.0 + b.size.height.0 - stage.origin.y.0 - stage.size.height.0).abs()
                    < 1.,
                "{name}"
            );
        }
        assert!((edge - (width - 4.)).abs() < 1.);
        check_double_tap_playback(&mut ui, 0.5)?;
        ui.clear_commands();
        for fraction in [0.2, 0.8] {
            let at = point(px(width * fraction), stage.size.height * 0.5);
            ui.press_at("id:player-stage", at)?;
            ui.press_at("id:player-stage", at)?;
        }
        let seeks = seek_targets(&ui);
        assert_eq!(seeks.len(), 2);
        assert!(seeks[0] < seeks[1], "{width}: {seeks:?}");
        assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
        ui.clear_commands();
        ui.drag(
            "id:player-progress",
            point(px(12.), px(0.)),
            DragOptions::default(),
        )?;
        let seeks = seek_targets(&ui);
        assert_eq!(seeks.len(), 1);
        ui.native_event(
            "id:native-player",
            "status",
            json!({
                "id":id, "phase":"ready","firstFrame":true,"playing":false,
                "foreground":true,"positionMs":seeks[0],"durationMs":duration,
            }),
        )?;
        ui.press("id:player-time")?;
        ui.wait_for("id:player-options")?;
        ui.back()?;
    }
    let bar = |ui: &Headless| -> Result<_, String> {
        let panel = ui.screen().layout("id:player-bottom-bar")?.ok_or("panel")?;
        Ok(panel.bounds)
    };
    let before = bar(&ui)?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id":id, "phase":"error", "errorCategory":"audio_output",
            "foreground":true, "positionMs":5000
        }),
    )?;
    ui.wait_for("id:player-status-action")?;
    assert!(ui.screen().id("id:player-progress").is_err());
    assert_eq!(bar(&ui)?, before);
    press_retry(&mut ui)?;
    ui.wait_for("id:player-progress")?;
    Ok(())
}
