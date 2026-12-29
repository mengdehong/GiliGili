use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{DragOptions, Headless, windowed_root};
use ui_nsh::{
    kit::sheet::{Popover, percent_slider},
    policy::{DeviceKind, reactive_context},
};

#[component]
fn VideoMenu() -> impl IntoElement {
    let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(800.));
    let level = signal(50_u16);
    let open = signal(false);
    let anchor = element_ref();
    let dismiss = move || open.set(false);
    view()
        .size_full()
        .child(
            view()
                .absolute()
                .right(px(54.))
                .bottom(px(14.))
                .element_ref(&anchor)
                .size(px(48.))
                .test_id("speaker")
                .on_press(move || open.set(true))
                .child(text(move || format!("音量 {}", level.get()))),
        )
        .child(when(open, move || {
            Popover {
                id: "options",
                anchor,
                title: "播放器音量".into(),
                width: 240.,
                rows: 2,
                back: false,
            }
            .view(
                ctx,
                percent_slider(
                    ctx,
                    "音量",
                    move || level.get(),
                    || false,
                    move |v| level.set(v),
                )
                .test_id("level"),
                |_| {},
                dismiss,
            )
        }))
}

#[test]
fn overlay_tracks_the_trigger_across_resize_and_keeps_drag_in_the_slider() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<VideoMenu>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.press("id:speaker")?;
    ui.wait_for("id:options")?;
    for (w, h) in [(960., 540.), (640., 360.), (800., 620.)] {
        ui.set_viewport(Size {
            width: px(w),
            height: px(h),
        })?;
        let panel = ui.screen().layout("id:options")?.ok_or("menu")?;
        let trigger = ui.screen().layout("id:speaker")?.ok_or("speaker")?.bounds;
        assert!(!panel.clipped && !panel.hidden);
        assert!(panel.bounds.origin.x.0 + panel.bounds.size.width.0 <= w);
        assert!(panel.bounds.origin.x.0 > w - 290.);
        assert!(
            (panel.bounds.origin.y.0 + panel.bounds.size.height.0 + 6. - trigger.origin.y.0).abs()
                < 1.
        );
    }
    ui.drag(
        "label:音量",
        point(px(-54.), px(0.)),
        DragOptions::default(),
    )?;
    assert!(!ui.shows("音量 50"));
    assert!(ui.screen().id("id:options").is_ok());
    ui.press("label:关闭")?;
    assert!(ui.screen().id("id:options").is_err());
    Ok(())
}

#[component]
fn LevelFixture() -> impl IntoElement {
    let light = signal(true);
    view()
        .size_full()
        .child(
            view()
                .test_id("stage")
                .size_full()
                .on_press(move || light.set(false)),
        )
        .child(dynamic(move || {
            ui_nsh_widgets::player::edge_level_indicator(light.get(), "提示", || 65, || false)
        }))
}

#[test]
fn touch_indicators_follow_the_gesture_side_and_leave_the_stage_interactive() -> Result<(), String>
{
    let mut cfg = EngineConfig::new(windowed_root::<LevelFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size::new(px(320.), px(180.));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let bounds = |ui: &Headless| -> Result<_, String> {
        Ok(ui
            .screen()
            .layout("id:player-level")?
            .ok_or("indicator")?
            .bounds)
    };
    let left = bounds(&ui)?;
    assert!(left.origin.x.0 + left.size.width.0 < 105.);
    assert!(left.origin.y.0 + left.size.height.0 < 150.);
    assert!(ui.shows("65%"));
    ui.press("id:stage")?;
    assert!(bounds(&ui)?.origin.x.0 > 215.);
    ui.set_viewport(Size::new(px(800.), px(440.)))?;
    let right = bounds(&ui)?;
    assert!(right.origin.x.0 > 700.);
    assert!(right.origin.y.0 + right.size.height.0 < 220.);
    Ok(())
}
