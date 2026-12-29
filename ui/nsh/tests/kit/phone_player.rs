use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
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
