use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{DragOptions, Headless, windowed_root};
use ui_nsh::{
    kit::sheet::{Popover, volume_slider},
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
                volume_slider(
                    ctx,
                    "level",
                    move || level.get(),
                    || false,
                    move |v| level.set(v),
                ),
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
        "label:播放器音量",
        point(px(-54.), px(0.)),
        DragOptions::default(),
    )?;
    assert!(!ui.shows("音量 50"));
    assert!(ui.screen().id("id:options").is_ok());
    ui.press("id:level-value")?;
    ui.wait_for("id:level-input")?;
    ui.clear("id:level-input")?;
    ui.type_text("id:level-input", "42.8")?;
    ui.submit("id:level-input")?;
    ui.wait_for("text:音量 43")?;
    assert!(ui.screen().id("id:level-reset").is_err());
    let row = ui.screen().layout("id:level")?.ok_or("level")?.bounds;
    let number = ui
        .screen()
        .layout("id:level-value")?
        .ok_or("level-value")?
        .bounds;
    assert!(row.right() - number.right() <= px(12.));
    ui.press("label:关闭")?;
    assert!(ui.screen().id("id:options").is_err());
    Ok(())
}

#[component]
fn LevelFixture() -> impl IntoElement {
    let light = signal(true);
    view()
        .w_full()
        .h(move || px((window().width.0 * 9. / 16.).min(window().height.0)))
        .child(
            view()
                .test_id("stage")
                .size_full()
                .on_press(move || light.set(!light.get_untracked())),
        )
        .child(dynamic(move || {
            let brightness = light.get();
            ui_nsh_widgets::player::touch_level_indicator(
                brightness,
                "提示",
                move || if brightness { 65 } else { 100 },
                || false,
            )
        }))
}

#[test]
fn touch_levels_stay_centered_across_rotation_and_resize() -> Result<(), String> {
    let bar = |ui: &Headless| -> Result<_, String> {
        let screen = ui.screen();
        let style = screen
            .view_style("id:player-level")?
            .ok_or("indicator style")?;
        assert!(style.background_color.is_none());
        assert!((style.opacity - 0.8).abs() < 0.01);
        Ok(screen.layout("id:player-level")?.ok_or("indicator")?.bounds)
    };
    for os in [Os::Android, Os::Ios] {
        let mut cfg = EngineConfig::new(windowed_root::<LevelFixture>());
        cfg.environment.os = os;
        cfg.viewport = Size::new(px(320.), px(640.));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        for (width, height) in [(320., 640.), (800., 440.), (800., 1280.), (1280., 800.)] {
            ui.set_viewport(Size::new(px(width), px(height)))?;
            let stage = ui.screen().layout("id:stage")?.ok_or("stage")?.bounds;
            let level = bar(&ui)?;
            assert!(
                (level.origin.x.0 + level.size.width.0 / 2. - stage.size.width.0 / 2.).abs() < 1.
            );
            assert!(
                (level.origin.y.0 + level.size.height.0 / 2. - stage.size.height.0 / 2.).abs() < 1.
            );
            assert!(level.size.width.0 > 160. && level.size.height.0 < 44.);
            assert!(ui.shows("65%"));
            ui.press("id:stage")?;
            assert!(ui.shows("100%"));
            assert_eq!(bar(&ui)?, level);
            ui.press("id:stage")?;
        }
    }
    Ok(())
}
