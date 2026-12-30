use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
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
