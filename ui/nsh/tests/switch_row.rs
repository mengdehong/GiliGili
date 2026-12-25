use nsh_core::{Checked, platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use ui_nsh::{
    kit::controls::switch_row,
    policy::{DeviceKind, reactive_context},
};

#[component]
fn SwitchFixture() -> impl IntoElement {
    let ctx = reactive_context(DeviceKind::AndroidTv, signal(true), None);
    let checked = signal(false);
    let calls = signal(0);
    view()
        .flex_col()
        .child(
            switch_row(
                ctx,
                None,
                "静音",
                None,
                || true,
                move || checked.get(),
                move || calls.get() == 0,
                move || {
                    calls.update(|n| *n += 1);
                    checked.update(|b| *b = !*b);
                },
            )
            .test_id("switch"),
        )
        .child(text(move || format!("调用 {}", calls.get())))
}

#[test]
fn checked_state_is_independent_of_focus_and_disabled_rows_ignore_presses() -> Result<(), String> {
    let mut config = EngineConfig::new(windowed_root::<SwitchFixture>());
    config.environment.os = Os::Android;
    let mut ui = Headless::start(config).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let id = "id:switch";
    let before = ui.screen().accessibility_state(id)?;
    assert!(before.selected && !before.disabled);
    assert_eq!(before.checked, Some(Checked::False));
    ui.press(id)?;
    let after = ui.screen().accessibility_state(id)?;
    assert!(after.disabled);
    assert_eq!(after.checked, Some(Checked::True));
    let _ = ui.press(id);
    assert!(ui.shows("调用 1"));
    Ok(())
}
