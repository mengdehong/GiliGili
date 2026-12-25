use crate::{
    controls::{ButtonVariant, button},
    focus::focus_chrome,
    icons,
    sheet::sheet_row,
    status::Notice,
    tabs::{ScrollableTabs, TabItem},
    tokens::{self, ControlStyle, UiPalette},
};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, ViewProps,
    element::Root, prelude::*,
};

#[component]
fn KitFixture() -> impl IntoElement {
    let selected = signal(0usize);
    let signed_in = signal(false);
    let style = computed(move || ControlStyle {
        focus_visible: selected.get() == 1,
        ..ControlStyle::default()
    });
    tokens::provide_palette(computed(move || UiPalette {
        surface: if signed_in.get() {
            rgb(0x123456)
        } else {
            rgb(0xabcdef).opacity(0.6)
        },
        ..Default::default()
    }));
    view()
        .size_full()
        .child(view().test_id("surface").size(px(8.)).bg(tokens::SURFACE))
        .child(focus_chrome(
            view().size(px(36.)).label("Focus"),
            style,
            || true,
            || true,
            6.,
        ))
        .child(button(
            style,
            None,
            "Disabled",
            ButtonVariant::Primary,
            || false,
            || false,
            || false,
            move || signed_in.set(true),
        ))
        .child(
            view()
                .h(px(48.))
                .flex_row()
                .child(ScrollableTabs::new().view(
                    style,
                    || {
                        vec![
                            TabItem::new("One"),
                            TabItem::new("Two").with_badge("7").with_test_id("second"),
                        ]
                    },
                    move || selected.get(),
                    || None,
                    move |i| selected.set(i),
                )),
        )
        .child(sheet_row(
            style,
            None,
            "Speed",
            Some("1.5×".into()),
            || false,
            || true,
            false,
            false,
            move || signed_in.set(true),
        ))
        .child(dynamic(move || {
            if signed_in.get() {
                Notice::Empty.inline(style, "No items")
            } else {
                Notice::SignIn.action(
                    style,
                    "Private",
                    "Sign in",
                    || false,
                    move || signed_in.set(true),
                )
            }
        }))
}

type Result<T = ()> = std::result::Result<T, &'static str>;

fn mount() -> Result<(Core<ApproxTextEngine>, MountBatch)> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(480.),
        },
    );
    core.mount_root(&Root::of::<KitFixture>());
    let batch = core.commit().ok_or("missing initial render")?;
    Ok((core, batch))
}

fn find<'a>(batch: &'a MountBatch, label: &str) -> Result<(u32, &'a ViewProps)> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.accessibility.label.as_deref() == Some(label) =>
            {
                Some((*id, props.as_ref()))
            }
            _ => None,
        })
        .ok_or("control missing")
}

fn contains(batch: &MountBatch, label: &str) -> bool {
    batch
        .items
        .iter()
        .any(|item| matches!(item, MountItem::Text {text,..} if text.text == label))
}

#[test]
fn disabled_button_rejects_activation() -> Result {
    let (mut core, batch) = mount()?;
    let (id, props) = find(&batch, "Disabled")?;
    assert!(props.accessibility.state.disabled);
    core.component_event(id, EventKind::Press, &EventPayload::None);
    assert!(
        core.commit()
            .is_none_or(|next| !contains(&next, "No items"))
    );
    Ok(())
}

#[test]
fn sheet_row_exposes_summary_selection_and_disabled_state() -> Result {
    let (_, batch) = mount()?;
    let (_, props) = find(&batch, "Speed 1.5×")?;
    assert!(props.accessibility.state.selected && props.accessibility.state.disabled);
    Ok(())
}

#[test]
fn tabs_keep_badges_separate_and_move_selection_on_press() -> Result {
    let (mut core, batch) = mount()?;
    assert!(contains(&batch, "7"));
    assert!(find(&batch, "One")?.1.accessibility.state.selected);
    let (id, props) = find(&batch, "Two")?;
    assert_eq!(props.test_id.as_deref(), Some("second"));
    assert_eq!(props.accessibility.role, AccessibilityRole::Tab);
    assert!(!props.accessibility.state.selected);
    core.component_event(id, EventKind::Press, &EventPayload::None);
    let next = core.commit().ok_or("selection did not change")?;
    assert!(!find(&next, "One")?.1.accessibility.state.selected);
    assert!(find(&next, "Two")?.1.accessibility.state.selected);
    Ok(())
}

#[test]
fn sign_in_notice_invokes_host_action() -> Result {
    let (mut core, batch) = mount()?;
    assert!(contains(&batch, "Private"));
    core.component_event(
        find(&batch, "Sign in")?.0,
        EventKind::Press,
        &EventPayload::None,
    );
    assert!(contains(
        &core.commit().ok_or("sign-in action failed")?,
        "No items"
    ));
    Ok(())
}

#[test]
fn surface_follows_wallpaper_alpha_and_host_palette_changes() -> Result {
    let (mut core, batch) = mount()?;
    let id = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props } if props.test_id.as_deref() == Some("surface") => {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("surface missing")?;
    let fill = |batch: &MountBatch| {
        batch.items.iter().find_map(|item| match item {
            MountItem::ViewStyle { id: node, style } if *node == id => Some(style.background_color),
            _ => None,
        })
    };
    assert_eq!(fill(&batch), Some(rgb(0xabcdef).opacity(0.6).to_packed()));
    core.component_event(
        find(&batch, "Sign in")?.0,
        EventKind::Press,
        &EventPayload::None,
    );
    assert_eq!(
        fill(&core.commit().ok_or("missing palette update")?),
        Some(rgb(0x123456).to_packed())
    );
    Ok(())
}

#[test]
fn custom_and_iconoir_player_glyphs_support_tinting() {
    for source in [
        icons::PLAY,
        icons::PAUSE,
        icons::SPEED,
        icons::LOCK,
        icons::UNLOCK,
    ] {
        assert!(source.contains("currentColor"));
        assert!(source.contains("viewBox=\"0 0 24 24\""));
    }
    assert!(icons::PAUSE.contains(r#"fill="currentColor""#));
    assert_ne!(icons::LOCK, icons::UNLOCK);
    assert!(icons::BRAND_MARK.contains("viewBox=\"0 0 128 128\""));
}

#[test]
fn focus_ring_replaces_selection_tint_only_for_keyboard_focus() -> Result {
    let (mut core, batch) = mount()?;
    let id = find(&batch, "Focus")?.0;
    let chrome = |batch: &MountBatch| {
        batch.items.iter().find_map(|item| match item {
            MountItem::ViewStyle { id: node, style } if *node == id => {
                Some((style.background_color, style.borders.is_visible()))
            }
            _ => None,
        })
    };
    let palette = UiPalette::default();
    assert_eq!(chrome(&batch), Some((palette.selection.to_packed(), false)));
    core.component_event(
        find(&batch, "Two")?.0,
        EventKind::Press,
        &EventPayload::None,
    );
    let next = core.commit().ok_or("no focus update")?;
    assert_eq!(chrome(&next), Some((palette.hover.to_packed(), true)));
    Ok(())
}

#[component]
fn DesktopControls() -> impl IntoElement {
    let checked = signal(false);
    let style = computed(ControlStyle::default);
    view()
        .child(crate::controls::switch_indicator(style, move || checked.get()).test_id("track"))
        .child(crate::controls::check_button(
            style,
            "Option",
            || false,
            move || checked.get(),
            || true,
            move || checked.set(!checked.get_untracked()),
        ))
        .child(ScrollableTabs::new().leading(true).view(
            style,
            || vec![TabItem::new("Page")],
            || 0,
            || None,
            |_| {},
        ))
}

#[test]
fn desktop_controls_show_check_and_accent_underline_with_quiet_switch_thumb() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(200.),
        },
    );
    core.mount_root(&Root::of::<DesktopControls>());
    let batch = core.commit().ok_or("missing controls")?;
    let track = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props } if props.test_id.as_deref() == Some("track") => {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("missing switch")?;
    let thumb = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Insert { parent, child, .. } if *parent == track => Some(*child),
            _ => None,
        })
        .ok_or("missing thumb")?;
    let palette = UiPalette::default();
    assert!(
        batch
            .items
            .iter()
            .any(|item| matches!(item, MountItem::ViewStyle {id, style}
        if *id == thumb && style.background_color == palette.on_accent.to_packed()))
    );
    assert!(
        batch
            .items
            .iter()
            .any(|item| matches!(item, MountItem::ViewStyle {style, ..}
        if style.background_color == palette.accent.to_packed()))
    );
    let (id, props) = find(&batch, "Option")?;
    assert_eq!(
        props.accessibility.state.checked,
        Some(nsh_core::Checked::False)
    );
    core.component_event(id, EventKind::Press, &EventPayload::None);
    let next = core.commit().ok_or("no toggle")?;
    assert_eq!(
        find(&next, "Option")?.1.accessibility.state.checked,
        Some(nsh_core::Checked::True)
    );
    assert!(next.items.iter().any(|item| matches!(
        item,
        MountItem::Create {
            kind: nsh_core::ViewKind::Image | nsh_core::ViewKind::Canvas,
            ..
        }
    )));
    Ok(())
}

#[component]
fn ScaledGuide() -> impl IntoElement {
    let style = computed(move || {
        let mut style = ControlStyle::default();
        style.typography.badge = 16.5;
        style.typography.label = 19.5;
        style.typography.meta = 18.;
        style
    });
    tokens::provide_palette(computed(|| UiPalette {
        ink: rgb(0x171819),
        muted: rgb(0x505152),
        ..UiPalette::default()
    }));
    let mut group = crate::shortcuts::Group::new("Section");
    group.add("Jump", vec![vec!["J".into()]]);
    view()
        .w_full()
        .child(crate::shortcuts::desktop_guide(style, vec![group], 1.5))
        .child(crate::nav_shell::scaled_download_badge(4, 1.5))
}

#[test]
fn scaled_shortcuts_and_download_badge_use_desktop_metrics_and_ink() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(480.),
            height: px(480.),
        },
    );
    core.mount_root(&Root::of::<ScaledGuide>());
    let batch = core.commit().ok_or("missing desktop guide")?;
    let parent = |id| {
        batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Insert { parent, child, .. } if *child == id => Some(*parent),
                _ => None,
            })
            .ok_or("missing parent")
    };
    let height = |id| {
        batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Frame { id: node, frame } if *node == id => Some(frame.size.height.0),
                _ => None,
            })
            .ok_or("missing frame")
    };
    let label = |name: &str, color, size| {
        batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Text { id, text, .. } if text.text == name => {
                    let span = text.spans.first()?;
                    assert_eq!(span.style.color, color);
                    assert_eq!(span.style.font_size.0, size);
                    Some(*id)
                }
                _ => None,
            })
            .ok_or("missing label")
    };
    let ink = rgb(0x171819).to_packed();
    label("Section", rgb(0x505152).to_packed(), 18.)?;
    assert_eq!(height(parent(parent(label("Jump", ink, 19.5)?)?)?)?, 39.);
    assert_eq!(height(parent(label("J", ink, 16.5)?)?)?, 33.);
    let count = label("4", UiPalette::default().on_accent.to_packed(), 13.5)?;
    assert_eq!(height(parent(count)?)?, 18.);
    Ok(())
}
