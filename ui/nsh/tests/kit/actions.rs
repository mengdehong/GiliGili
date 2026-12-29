use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use ui_nsh::{
    kit::{
        controls::{ButtonVariant, button, switch_row, value_indicator},
        player_chrome::{HudAction, hud_action, hud_switch},
        sheet::{option_row, sheet_key},
    },
    policy::{DeviceKind, reactive_context},
};

#[component]
fn Actions() -> impl IntoElement {
    let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(800.));
    let enabled = signal(false);
    let following = signal(false);
    let selected = signal(false);
    let focus = signal(0usize);
    let open = signal(true);
    let muted = signal(false);
    let playing = signal(false);
    let choose = move || selected.set(!selected.get_untracked());
    on_host_event("giligili.key", move |event| {
        if open.get_untracked() {
            sheet_key(
                event.as_str().unwrap_or_default(),
                focus,
                2,
                move || open.set(false),
                move |idx| {
                    if idx == 1 && enabled.get_untracked() {
                        choose();
                    }
                },
            );
        }
    });
    view()
        .flex_1()
        .child(
            switch_row(
                ctx,
                None,
                "启用",
                None,
                || false,
                move || enabled.get(),
                || true,
                move || enabled.set(!enabled.get_untracked()),
            )
            .test_id("enable"),
        )
        .child(
            button(
                ctx,
                None,
                "选择",
                ButtonVariant::Primary,
                || false,
                move || selected.get(),
                move || enabled.get(),
                choose,
            )
            .test_id("act"),
        )
        .child(when(open, move || {
            option_row(
                ctx,
                None,
                "清晰度",
                move || if selected.get() { "自动" } else { "原画" },
                move || focus.get() == 1,
                move || selected.get(),
                false,
                move || enabled.get(),
                choose,
            )
            .test_id("quality")
        }))
        .child(
            value_indicator(
                ctx,
                move || if selected.get() { "自动" } else { "原画" },
                true,
            )
            .test_id("indicator"),
        )
        .child(
            ui_nsh::kit::controls::sized_icon_button(
                ctx,
                ui_nsh::tokens::icons::HISTORY,
                "跟随播放",
                48.,
                || true,
                move || following.get(),
                move || following.set(!following.get_untracked()),
            )
            .test_id("follow"),
        )
        .child(
            hud_switch(
                ctx,
                move || HudAction::audio(muted.get()),
                || false,
                move || muted.get(),
                move || muted.set(!muted.get_untracked()),
            )
            .test_id("sound"),
        )
        .child(
            hud_action(
                ctx,
                move || HudAction::playback(playing.get()),
                || false,
                || false,
                move || playing.set(!playing.get_untracked()),
            )
            .bind_test_id(move || {
                if playing.get() {
                    "pause".to_owned()
                } else {
                    "play".to_owned()
                }
            }),
        )
}

#[test]
fn actions_keep_selection_disabled_and_switch_semantics_across_input_methods() -> Result<(), String>
{
    let root = windowed_root::<Actions>().capabilities_json(r#"{"host":["giligili.key"]}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(320.),
        height: px(560.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    assert!(ui.screen().accessibility_state("id:act")?.disabled);
    assert!(ui.screen().accessibility_state("id:quality")?.disabled);
    ui.send_host_event("giligili.key", json!("tab"))?;
    ui.send_host_event("giligili.key", json!("ok"))?;
    assert!(!ui.screen().accessibility_state("id:act")?.selected);
    ui.press("id:enable")?;
    assert!(!ui.screen().accessibility_state("id:act")?.disabled);
    ui.send_host_event("giligili.key", json!("ok"))?;
    assert!(ui.screen().accessibility_state("id:act")?.selected);
    assert!(ui.shows("自动"));
    ui.press("id:quality")?;
    assert!(!ui.screen().accessibility_state("id:act")?.selected);
    ui.press("id:act")?;
    assert!(ui.screen().accessibility_state("id:quality")?.selected);
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:quality").is_err());
    assert_eq!(
        ui.screen().layout("id:follow")?.unwrap().bounds.size,
        Size {
            width: px(48.),
            height: px(48.)
        }
    );
    assert!(!ui.screen().accessibility_state("id:follow")?.selected);
    ui.press("id:follow")?;
    assert!(ui.screen().accessibility_state("id:follow")?.selected);
    ui.press("id:play")?;
    ui.press("id:pause")?;
    ui.press("id:sound")?;
    assert_eq!(
        ui.screen().accessibility_state("id:sound")?.checked,
        Some(nsh_core::Checked::True)
    );
    assert!(
        ui.screen()
            .layout("id:sound")?
            .ok_or("sound")?
            .bounds
            .size
            .height
            .0
            >= 44.
    );
    Ok(())
}

#[component]
fn Confirm() -> impl IntoElement {
    use ui_nsh::kit::{
        InputContext,
        sheet::{confirmation_dialog, confirmation_key},
    };
    let keys = signal(true);
    let input = InputContext {
        keys,
        ui_ctx: reactive_context(DeviceKind::AndroidTv, keys, None),
        fullscreen_input: true,
    };
    let focus = signal(false);
    let result = signal(None);
    let choose = move |yes| result.set(Some(yes));
    on_host_event("giligili.key", move |e| {
        confirmation_key(e.as_str().unwrap_or_default(), focus, choose)
    });
    view()
        .flex_1()
        .child(when(
            move || result.get().is_none(),
            move || {
                confirmation_dialog(
                    input,
                    "确认移除？",
                    Some("无法撤销".into()),
                    "移除",
                    true,
                    focus,
                    || true,
                    choose,
                )
            },
        ))
        .child(text(move || match result.get() {
            Some(true) => "已移除",
            Some(false) => "保留",
            None => "",
        }))
}

#[test]
fn remote_confirmation_defaults_to_cancel_and_back_never_confirms() -> Result<(), String> {
    for (keys, expected) in [
        (&["ok"][..], "保留"),
        (&["right", "back"], "保留"),
        (&["right", "ok"], "已移除"),
    ] {
        let root = windowed_root::<Confirm>().capabilities_json(r#"{"host":["giligili.key"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(960.),
            height: px(540.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        assert!(ui.shows("无法撤销"));
        for key in keys {
            ui.send_host_event("giligili.key", json!(key))?;
        }
        assert!(ui.shows(expected));
    }
    Ok(())
}

#[component]
fn TabletComment() -> impl IntoElement {
    use ui_nsh_widgets::comments::{Action, Card};
    let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(800.));
    let opened = signal(false);
    view()
        .size_full()
        .child(
            Card::new(1, "作者".repeat(50), text("长评论".repeat(18)))
                .action(Action::Like, "1.2万", false)
                .action(Action::Dislike, "", false)
                .action(Action::Reply, "", false)
                .action(Action::More, "", false)
                .render(
                    ctx,
                    || false,
                    |_| false,
                    move |action| opened.set(action == Action::More),
                ),
        )
        .child(when(opened, || text("评论操作")))
}

#[test]
fn tablet_comment_menu_has_a_touch_target_in_split_view() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<TabletComment>());
    cfg.environment.os = Os::Android;
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    for width in [1280., 390., 320.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(800.),
        })?;
        let id = "id:comment-more-1";
        let menu = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!menu.hidden && !menu.clipped);
        let min = px(ui_nsh_widgets::tokens::ControlScale::ARMS_LENGTH.button);
        assert!(menu.bounds.size.width >= min && menu.bounds.size.height >= min);
        ui.press(id)?;
        assert!(ui.shows("评论操作"));
        ui.press("id:comment-reply-1")?;
        assert!(!ui.shows("评论操作"));
    }
    Ok(())
}

#[component]
fn TransferFixture() -> impl IntoElement {
    use ui_nsh_widgets::downloads::{Phase, RowAction, TaskRow, Transfer, task_row, tasks};
    let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(360.));
    let phase = signal(Phase::Downloading);
    let menu = signal(false);
    let data = computed(move || TaskRow {
        title: "一个较长的视频标题".repeat(4),
        duration: "16:08".into(),
        badges: vec!["1080P".into()],
        transfer: Transfer {
            phase: phase.get(),
            bytes: 500,
            total: Some(1000),
            speed: Some(12),
            ..Default::default()
        },
        ..Default::default()
    });
    view()
        .size_full()
        .child(tasks(
            ctx,
            element_ref(),
            || 1,
            |i| i,
            move |at| {
                task_row(
                    ctx,
                    at,
                    data,
                    move || ctx.get().viewport.width.0,
                    |v| format!("{v} MB"),
                    |_| false,
                    move |action| match action {
                        RowAction::Primary => phase.set(match phase.get_untracked() {
                            Phase::Downloading => Phase::Paused,
                            Phase::Paused => Phase::Failed,
                            _ => Phase::Complete,
                        }),
                        RowAction::Menu => menu.set(true),
                        RowAction::Delete => {}
                    },
                )
            },
            || {},
        ))
        .child(when(move || menu.get(), || text("任务菜单")))
}

#[test]
fn transfer_status_and_actions_stay_in_the_same_row() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<TransferFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size::new(px(320.), px(600.));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for("label:暂停")?;
    assert!(ui.shows("50%") && ui.shows("12 MB/s"));
    assert!(ui.screen().id("label:删除离线任务").is_err());
    let origin = ui
        .screen()
        .layout("label:暂停")?
        .ok_or("pause")?
        .bounds
        .origin;
    for (action, status) in [("暂停", "已暂停"), ("继续", "下载失败"), ("重试", "已下载")]
    {
        let button = format!("label:{action}");
        let layout = ui.screen().layout(&button)?.ok_or(button.clone())?;
        assert_eq!(layout.bounds.origin, origin);
        assert!(!layout.clipped);
        ui.press(&button)?;
        assert!(ui.shows(status));
    }
    assert!(ui.shows("500 MB") && !ui.shows("50%"));
    ui.set_viewport(Size::new(px(720.), px(480.)))?;
    ui.press("label:更多离线操作")?;
    assert!(ui.shows("任务菜单"));
    Ok(())
}
