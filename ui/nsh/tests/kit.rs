//! Headless UI tests for `kit/` primitives (`ScrollableTabs`, `AdaptiveSheet`,
//! `more_tools_sheet_with_quick_actions`, `grouped_surface`/`grouped_row`,
//! `floating_pill_button`, and reactive `UiContext` transitions).
use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use ui_nsh::{
    kit::{
        QuickActionTile, ScrollableTabs, SheetConfig, TabItem, ToolEntry, action_pill,
        adaptive_sheet, floating_pill_button, grouped_row, grouped_surface, hud_chip,
        hud_icon_button, more_tools_key, more_tools_sheet_with_quick_actions,
    },
    policy::{DeviceKind, reactive_context},
    tokens,
};

#[component]
fn KitFixture() -> impl IntoElement {
    let keyboard = signal(false);
    let ctx = reactive_context(DeviceKind::Handheld, keyboard, Some(412.));
    let tabs = ScrollableTabs::new();
    let selected = signal(0usize);
    let open = signal(true);
    let tool_focus = signal(0usize);
    let chosen_tool = signal(String::new());
    let chosen_quick = signal(String::new());
    let quick_actions = signal(vec![
        QuickActionTile::new("qa-speed", tokens::icons::REPEAT, "倍速").with_value("1.25×"),
        QuickActionTile::new("qa-quality", tokens::icons::FRAME, "清晰度")
            .with_value("1080P")
            .enabled(false),
        QuickActionTile::new("qa-audio", tokens::icons::MORE_HORIZ, "仅音频").active(true),
        QuickActionTile::new("qa-timer", tokens::icons::MORE_VERT, "定时暂停").with_value("30分"),
    ]);
    let entries = signal(vec![
        ToolEntry::toggle("tool-repeat", tokens::icons::REPEAT, "单集循环", true),
        ToolEntry::divider(),
        ToolEntry::submenu(
            "tool-picture",
            tokens::icons::FRAME,
            "画面调整",
            Some("默认".into()),
        ),
        ToolEntry::action("tool-disabled", tokens::icons::MORE_HORIZ, "暂不可用").disabled(true),
        ToolEntry::action("tool-lock", tokens::icons::MORE_VERT, "锁定控件"),
    ]);

    on_host_event("giligili.key", move |v| {
        let Some(key) = v.as_str() else {
            return;
        };
        keyboard.set(true);
        if open.get_untracked() {
            let list = entries.get_untracked();
            more_tools_key(
                key,
                &list,
                tool_focus,
                move || open.set(false),
                |idx| {
                    if let Some(entry) = list.get(idx) {
                        chosen_tool.set(entry.label.clone());
                    }
                },
            );
        }
    });

    view()
        .size_full()
        .bg(tokens::BG)
        .child(view().flex_row().items_center().h(px(48.)).child(tabs.view(
            ctx,
            || {
                [
                    ("tab-rec", "推荐"),
                    ("tab-hot", "热门"),
                    ("tab-rank", "排行"),
                    ("tab-week", "每周必看"),
                    ("tab-must", "入站必刷"),
                    ("tab-bangumi", "番剧"),
                    ("tab-cinema", "影视"),
                ]
                .into_iter()
                .map(|(id, name)| TabItem::new(name).with_test_id(id))
                .collect()
            },
            move || selected.get(),
            || Some(0),
            move |idx| {
                keyboard.set(false);
                selected.set(idx);
            },
        )))
        .child(
            text(move || format!("chosen:{}", chosen_tool.get()))
                .test_id("chosen-tool")
                .text_color(tokens::INK),
        )
        .child(
            text(move || format!("quick:{}", chosen_quick.get()))
                .test_id("chosen-quick")
                .text_color(tokens::INK),
        )
        .child(floating_pill_button(
            ctx,
            tokens::icons::LOCK,
            "锁定",
            || false,
            || {},
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(tokens::space::SM))
                .child(
                    action_pill(ctx, tokens::icons::LOCK, "收藏", || true, || false, || {})
                        .test_id("kit-action-pill-active"),
                )
                .child(
                    action_pill(ctx, tokens::icons::SPEED, "倍速", || false, || false, || {})
                        .test_id("kit-action-pill-idle"),
                )
                .child(
                    hud_icon_button(
                        ctx,
                        tokens::icons::SPEED,
                        "倍速按钮",
                        || false,
                        || false,
                        || {},
                    )
                    .test_id("kit-hud-icon"),
                )
                .child(hud_chip(ctx, "1080P", || false, || false, || {}).test_id("kit-hud-chip")),
        )
        .child(grouped_surface(
            ctx,
            view()
                .flex_col()
                .child(grouped_row(
                    ctx,
                    Some(tokens::icons::FRAME),
                    "常规设置",
                    Some("主题与启动项".into()),
                    text("默认").text_color(tokens::MUTED),
                    true,
                    48.,
                    || false,
                    || {},
                ))
                .child(grouped_row(
                    ctx,
                    Some(tokens::icons::REPEAT),
                    "播放设置",
                    None,
                    text("硬解").text_color(tokens::MUTED),
                    false,
                    48.,
                    || false,
                    || {},
                )),
        ))
        .child(when(open, move || {
            more_tools_sheet_with_quick_actions(
                ctx,
                "更多工具",
                quick_actions,
                entries,
                tool_focus,
                move || open.set(false),
                move |idx| {
                    let list = quick_actions.get_untracked();
                    if let Some(tile) = list.get(idx) {
                        chosen_quick.set(tile.label.to_string());
                    }
                },
                move |idx| {
                    let list = entries.get_untracked();
                    if let Some(entry) = list.get(idx) {
                        chosen_tool.set(entry.label.clone());
                    }
                },
            )
        }))
}

#[component]
fn TvSheetFixture() -> impl IntoElement {
    let keyboard = signal(true);
    let ctx = reactive_context(DeviceKind::AndroidTv, keyboard, Some(540.));
    let open = signal(true);
    view().size_full().bg(tokens::BG).child(when(open, move || {
        adaptive_sheet(
            ctx,
            SheetConfig::new("tv-drawer", "播放选项").translucent(),
            move || open.set(false),
            text("画质选择").text_color(tokens::INK),
        )
    }))
}

#[test]
fn scrollable_tabs_and_more_tools_sheet_work_across_resize_and_keys() -> Result<(), String> {
    let root = windowed_root::<KitFixture>().capabilities_json(r#"{"host":["giligili.key"]}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(412.),
        height: px(915.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;

    // All full tab labels are present in the underlined scrollable tab strip.
    assert!(ui.shows("每周必看"));
    assert!(ui.shows("入站必刷"));
    // Grouped settings rows render inside grouped_surface.
    assert!(ui.shows("常规设置"));
    assert!(ui.shows("播放设置"));
    // Phone BottomSheet displays the top 4-tile Quick Actions row.
    assert!(ui.screen().id("id:player-more-tools").is_ok());
    assert!(!ui.shows("更多工具"));
    assert!(ui.shows("倍速"));
    assert!(ui.shows("1.25×"));
    assert!(ui.shows("清晰度"));
    assert!(ui.shows("仅音频"));
    assert!(ui.shows("定时暂停"));
    assert!(ui.shows("单集循环"));
    assert!(ui.screen().accessibility_state("id:qa-quality")?.disabled);
    assert!(ui.screen().accessibility_state("id:qa-audio")?.selected);
    let row_height = |id: &str| -> Result<f32, String> {
        let row = ui.screen().layout(id)?.ok_or("tool row")?;
        Ok(row.bounds.size.height.0)
    };
    let toggle = row_height("id:tool-repeat")?;
    assert!(toggle >= tokens::MIN_TOUCH_TARGET);
    assert_eq!(toggle, row_height("id:tool-picture")?);
    assert_eq!(toggle, row_height("id:tool-lock")?);
    assert_eq!(
        ui.screen().accessibility_state("id:tool-repeat")?.checked,
        Some(nsh_core::Checked::True)
    );
    assert_eq!(
        ui.screen().accessibility_state("id:tool-picture")?.checked,
        None
    );
    assert!(ui.shows("画面调整"));

    // Pressing a quick action tile invokes on_quick_action.
    ui.press("id:qa-audio")?;
    assert!(ui.shows("quick:仅音频"));

    // Pressing down once from index 0 skips the Divider at index 1 and lands on index 2 ("画面调整").
    ui.send_host_event("giligili.key", json!("down"))?;
    ui.send_host_event("giligili.key", json!("ok"))?;
    assert!(ui.shows("chosen:画面调整"));

    // Pressing down again skips disabled index 3 and lands on index 4 ("锁定控件").
    ui.send_host_event("giligili.key", json!("down"))?;
    ui.send_host_event("giligili.key", json!("ok"))?;
    assert!(ui.shows("chosen:锁定控件"));

    // Resize to landscape phone (ShortWide -> RightDrawer) while sheet is mounted:
    // Quick action row hides on RightDrawer while grouped entries remain accessible.
    ui.set_viewport(Size {
        width: px(915.),
        height: px(226.),
    })?;
    assert!(ui.screen().id("id:player-more-tools").is_ok());
    assert!(!ui.shows("更多工具"));
    assert!(!ui.shows("1.25×"));
    ui.send_host_event("giligili.key", json!("up"))?;
    ui.send_host_event("giligili.key", json!("down"))?;
    let lock = ui.screen().layout("id:tool-lock")?.ok_or("lock")?;
    assert!(!lock.clipped && lock.bounds.origin.y.0 + lock.bounds.size.height.0 <= 226.);
    assert!(lock.bounds.size.height.0 >= tokens::MIN_TOUCH_TARGET);

    // Back key dismisses the adaptive sheet cleanly.
    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:player-more-tools").is_err());
    assert!(ui.screen().id("id:tool-lock").is_err());

    // New Wave 1 kit primitives & obsidian HUD pills render and report a11y state cleanly.
    assert!(
        ui.screen()
            .accessibility_state("id:kit-action-pill-active")?
            .selected
    );
    assert!(
        !ui.screen()
            .accessibility_state("id:kit-action-pill-idle")?
            .selected
    );
    assert!(ui.shows("1080P"));

    // Pressing a tab selects it cleanly.
    ui.press("id:tab-must")?;
    assert!(ui.screen().accessibility_state("id:tab-must")?.selected);
    assert!(!ui.screen().accessibility_state("id:tab-rec")?.selected);
    ui.set_viewport(Size {
        width: px(240.),
        height: px(600.),
    })?;
    ui.wait_until(
        "selected tab visible after resize",
        std::time::Duration::from_secs(2),
        |screen| {
            screen
                .layout("id:tab-must")
                .ok()
                .flatten()
                .is_some_and(|tab| !tab.clipped && !tab.hidden)
        },
    )?;
    Ok(())
}

#[test]
fn tv_right_drawer_omits_mouse_close_button() -> Result<(), String> {
    let root = windowed_root::<TvSheetFixture>();
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;

    assert!(ui.shows("播放选项"));
    assert!(ui.shows("画质选择"));
    // TV top-level drawer must omit the mouse "关闭" × button.
    assert!(ui.screen().accessibility_state("关闭").is_err());
    Ok(())
}
