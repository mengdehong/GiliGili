mod common;
use common::*;
use nsh_core::{Command, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use ui_nsh::{
    kit::player_chrome::{transcript_line, transcript_row},
    policy::{DeviceKind, reactive_context},
};

#[component]
fn TranscriptRows() -> impl IntoElement {
    let ctx = reactive_context(DeviceKind::Handheld, signal(true), Some(800.));
    let result = signal(String::new());
    let selection = signal(0);
    let count = signal(100usize);
    view()
        .size_full()
        .child(text(move || result.get()))
        .child(
            view()
                .test_id("filter")
                .on_press(move || count.set(0))
                .child(text("筛选")),
        )
        .child(
            list(
                move || count.get(),
                move |at| {
                    let line = transcript_line(
                        false,
                        || "00:12".into(),
                        move || format!("第 {} 行 · {}", at.index(), "窄屏长字幕".repeat(6)),
                        || false,
                        || false,
                        move || result.set("跳转".to_owned()),
                    )
                    .on_long_press(move || result.set("原文".to_owned()));
                    transcript_row(
                        ctx,
                        at,
                        line,
                        true,
                        move |i| selection.get() == i,
                        move |i| {
                            selection.set(i);
                            result.set(format!("链接 {i}"));
                        },
                    )
                },
            )
            .test_id("rows")
            .estimated_item_size(px(96.))
            .flex_1(),
        )
}

#[test]
fn transcript_links_keep_their_own_tap_target_and_recycled_row_identity() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<TranscriptRows>());
    cfg.viewport = Size {
        width: px(640.),
        height: px(400.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for("id:caption-link-0")?;
    ui.press("id:caption-link-0")?;
    ui.wait_for("text:链接 0")?;
    for (w, h) in [(300., 580.), (640., 400.)] {
        ui.set_viewport(Size {
            width: px(w),
            height: px(h),
        })?;
        let line = ui
            .screen()
            .layout("id:caption-line-0")?
            .ok_or("line")?
            .bounds;
        let link = ui
            .screen()
            .layout("id:caption-link-0")?
            .ok_or("link")?
            .bounds;
        assert!(line.origin.x + line.size.width <= link.origin.x);
        assert!(link.origin.x + link.size.width <= px(w));
        assert!(
            ui.screen()
                .accessibility_state("id:caption-link-0")?
                .selected
        );
    }
    ui.long_press("id:caption-line-0")?;
    ui.wait_for("text:原文")?;
    ui.press("id:caption-line-0")?;
    ui.wait_for("text:跳转")?;
    ui.scroll("id:rows", px(1100.))?;
    let i = (3..100)
        .find(|i| {
            ui.screen()
                .layout(&format!("id:caption-link-{i}"))
                .ok()
                .flatten()
                .is_some_and(|link| !link.clipped && !link.hidden)
        })
        .ok_or("no visible link")?;
    ui.press(&format!("id:caption-link-{i}"))?;
    ui.wait_for(&format!("text:链接 {i}"))?;
    ui.press("id:filter")?;
    assert!(ui.screen().id(&format!("id:caption-link-{i}")).is_err());
    Ok(())
}

#[test]
#[ignore = "opens a subtitled upload in a guest tablet session"]
fn tablet_transcript_keeps_fullscreen_and_caption_policy() -> Result<(), String> {
    let (_private, mut ui) = guest_live_with_device(false, false, true, false, Some(800))?;
    expect(&mut ui, "id:rail-home")?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    let id = open_upload(&mut ui, "https://www.bilibili.com/video/BV1et411b73Z?p=2")?;
    ui.native_event("id:native-player","status",json!({"id":id,"phase":"ready","foreground":true,"firstFrame":true,"playing":false,"durationMs":565000,"positionMs":12500}))?;
    assert!(ui.screen().id("id:detail-transcript").is_err());
    expect(&mut ui, "id:player-captions")?;
    let initially_enabled = ui
        .screen()
        .native_component("id:native-player")?
        .unwrap()
        .props["subtitles"]
        .clone();
    ui.press("id:player-fullscreen")?;
    ui.press("id:player-captions")?;
    expect(&mut ui, "text:字幕文本与搜索")?;
    ui.press("text:字幕文本与搜索")?;
    expect(&mut ui, "id:fullscreen-reader")?;
    assert!(stage_size(&ui)?.width.0 < 1280.);
    ui.clear_commands();
    key(&mut ui, "tab")?;
    key(&mut ui, "ok")?;
    assert!(
        ui.screen()
            .clipboard()
            .is_some_and(|v| v.starts_with("https://www.bilibili.com/video/BV1et411b73Z?p=2&t="))
    );
    assert!(
        !ui.screen()
            .commands()
            .iter()
            .any(|(_, cmd)| matches!(cmd, Command::Native { name, .. } if name.as_ref() == "seek"))
    );
    key(&mut ui, "shiftTab")?;
    ui.press("id:caption-copy-all")?;
    assert!(
        ui.screen()
            .clipboard()
            .is_some_and(|value| value.contains('\n'))
    );
    for (width, height) in [(800., 1280.), (1280., 800.)] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(height),
        })?;
        expect(&mut ui, "id:transcript")?;
        assert_eq!(media_id(ui.screen()), Some(id));
    }
    key(&mut ui, "back")?;
    assert_eq!(stage_size(&ui)?.width.0, 1280.);
    assert_eq!(
        ui.screen()
            .native_component("id:native-player")?
            .unwrap()
            .props["subtitles"],
        initially_enabled
    );
    key(&mut ui, "back")?;
    assert!(ui.screen().id("id:detail-transcript").is_err());
    expect(&mut ui, "id:player-captions")?;
    Ok(())
}
