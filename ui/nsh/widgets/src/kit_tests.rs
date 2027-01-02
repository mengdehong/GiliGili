use crate::{
    controls::{ButtonVariant, button},
    focus::focus_chrome,
    icons,
    sheet::sheet_row,
    status::Notice,
    tabs::{ScrollableTabs, TabItem},
    test_support::{find, has_text as contains, node},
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
        accent_fill: Some(rgb(0xff9cb4)),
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
            || true,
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
    let (_, row_props) = find(&batch, "Speed 1.5×")?;
    assert!(row_props.accessibility.state.selected && row_props.accessibility.state.disabled);
    assert!(contains(&batch, "Private"));
    let button = find(&batch, "Sign in")?.0;
    assert_eq!(
        style_of(&batch, button)?.background_color,
        rgb(0xff9cb4).to_packed()
    );
    core.component_event(button, EventKind::Press, &EventPayload::None);
    assert!(contains(
        &core.commit().ok_or("sign-in action failed")?,
        "No items"
    ));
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
fn surface_follows_palette_color_and_opacity_changes() -> Result {
    let (mut core, batch) = mount()?;
    let id = node(&batch, "surface").ok_or("surface missing")?;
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
        icons::PLAY_SOLID,
        icons::PAUSE,
        icons::SPEED,
        icons::LOCK,
        icons::UNLOCK,
        icons::HEADSET,
        icons::AIRPLAY,
        icons::HD_DISPLAY,
        icons::TIMER,
        icons::DANMAKU_ON,
        icons::DANMAKU_OFF,
        icons::DANMAKU_SETTINGS,
        icons::WATCH_LATER,
        icons::HISTORY,
        icons::COINS,
        icons::COINS_SOLID,
        icons::COINS_DOUBLE,
        icons::HEART,
        icons::HEART_SOLID,
    ] {
        assert!(source.contains("currentColor"));
        assert!(source.contains("viewBox=\"0 0 24 24\""));
    }
    for linear in [
        icons::ASPECT,
        icons::LOCK,
        icons::UNLOCK,
        icons::SPEED,
        icons::RESTART,
        icons::ROTATE,
        icons::PICTURE,
        icons::SOCIAL,
        icons::DANMAKU_ON,
        icons::DANMAKU_OFF,
        icons::DANMAKU_SETTINGS,
        icons::WATCH_LATER,
        icons::HISTORY,
        icons::COINS,
        icons::COINS_DOUBLE,
    ] {
        assert!(linear.contains(r#"stroke-width="1.5""#));
    }
    assert!(icons::PLAY_SOLID.contains(r#"fill="currentColor""#));
    assert!(icons::PAUSE.contains(r#"fill="currentColor""#));
    assert_ne!(icons::LOCK, icons::UNLOCK);
    assert_ne!(icons::LIVE, icons::ANIME);
    for action in [
        crate::detail::Action::Like,
        crate::detail::Action::Coin,
        crate::detail::Action::Favorite,
        crate::detail::Action::Download,
        crate::detail::Action::Subscribe,
    ] {
        assert_ne!(action.glyph(false), action.glyph(true));
    }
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
    let disabled = find(&batch, "Disabled")?.0;
    assert!(!next.items.iter().any(|item| match item {
        MountItem::ViewProps { id, props } if *id == disabled => props.accessibility.state.selected,
        MountItem::ViewStyle { id, style } if *id == disabled => style.borders.is_visible(),
        _ => false,
    }));
    Ok(())
}

#[component]
fn TabletControls() -> impl IntoElement {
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
fn tablet_controls_show_check_and_accent_underline_with_quiet_switch_thumb() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(200.),
        },
    );
    core.mount_root(&Root::of::<TabletControls>());
    let batch = core.commit().ok_or("missing controls")?;
    let track = node(&batch, "track").ok_or("missing switch")?;
    let thumb = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Insert { parent, child, .. } if *parent == track => Some(*child),
            _ => None,
        })
        .ok_or("missing thumb")?;
    let track_frame = frame_of(&batch, track)?;
    let thumb_frame = frame_of(&batch, thumb)?;
    assert_eq!(
        thumb_frame.origin.y * 2. + thumb_frame.size.height,
        track_frame.size.height
    );
    let palette = UiPalette::default();
    assert!(
        batch
            .items
            .iter()
            .any(|item| matches!(item, MountItem::ViewStyle {id, style}
        if *id == thumb && style.background_color == palette.ink.to_packed()))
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
    let offset = |batch: &MountBatch| -> Result<f32> {
        Ok(style_of(batch, thumb)?
            .transform
            .ops()
            .iter()
            .find(|op| op.kind == nsh_core::TransformKind::TranslateX)
            .map_or(0., |op| op.value))
    };
    assert!(frame_of(&next, thumb).is_err());
    assert_eq!(
        thumb_frame.origin.x * 2. + thumb_frame.size.width + px(offset(&next)?),
        track_frame.size.width
    );
    assert_eq!(
        find(&next, "Option")?.1.accessibility.state.checked,
        Some(nsh_core::Checked::True)
    );
    let mark = *children_of(&batch, id).last().ok_or("missing check")?;
    assert_eq!(style_of(&batch, mark)?.opacity, 0.);
    assert_eq!(style_of(&next, mark)?.opacity, 1.);
    let glyphs = children_of(&batch, mark);
    assert!(batch.items.iter().any(|item| matches!(
        item,
        MountItem::Create {
            id, kind: nsh_core::ViewKind::Image | nsh_core::ViewKind::Canvas,
            ..
        } if glyphs.contains(id)
    )));
    Ok(())
}

#[test]
fn switches_follow_desktop_contrast_and_custom_theme() {
    use crate::controls::switch_colors;
    let light = light_glacier_palette();
    let dark = UiPalette::default();
    for (p, on, off, thumb) in [
        (
            light,
            rgb(0x10a6ed),
            light.pressed.blend(light.ink.opacity(0.08)),
            light.popover,
        ),
        (
            dark,
            rgb(0x51aff7),
            dark.background.blend(dark.ink.opacity(0.24)),
            dark.ink,
        ),
    ] {
        assert_eq!(switch_colors(&p, true), (on, thumb));
        assert_eq!(switch_colors(&p, false), (off, thumb));
        let custom = UiPalette {
            accent_fill: Some(p.success),
            ..p
        };
        assert_eq!(switch_colors(&custom, true), (p.success, p.on_accent));
        assert_eq!(switch_colors(&custom, false), (p.input, p.on_accent));
    }
}

#[test]
fn light_settings_segments_follow_selection_tint_while_dark_stays_neutral() {
    let dark = UiPalette::default();
    assert_eq!(
        tokens::segment_fill_for(&dark, true, false),
        dark.ink.opacity(0.09)
    );
    assert_eq!(tokens::segment_ink_for(&dark, true), dark.ink);
    assert_eq!(tokens::segment_weight_for(&dark, true), FontWeight::MEDIUM);
    assert_eq!(tokens::segment_trough_bg_for(&dark), dark.background);
    assert_eq!(tokens::slider_rail_for(&dark), dark.ink.opacity(0.2));

    let light = light_glacier_palette();
    assert_eq!(
        tokens::segment_fill_for(&light, true, false),
        light.popover.blend(light.selection.opacity(0.88))
    );
    assert_eq!(
        tokens::segment_ink_for(&light, true),
        light.accent.blend(light.ink.opacity(0.25))
    );
    assert_eq!(tokens::segment_weight_for(&light, true), FontWeight::NORMAL);
    assert_eq!(tokens::segment_trough_bg_for(&light), light.popover);
    assert_eq!(
        tokens::slider_rail_for(&light),
        light.hover.blend(light.pressed.opacity(0.50))
    );

    let mut glass = light;
    glass.surface = glass.surface.opacity(0.3);
    assert!(tokens::segment_fill_for(&glass, true, false).a >= 0.44);
    assert_eq!(tokens::segment_ink_for(&glass, true), glass.ink);
    assert_eq!(tokens::segment_weight_for(&glass, true), FontWeight::MEDIUM);
    assert!((tokens::segment_trough_bg_for(&glass).a - 0.3 * 0.36).abs() < 0.001);
}

#[component]
fn EqualSegmentsFixture() -> impl IntoElement {
    let selected = signal(0usize);
    view().size_full().child(crate::settings::segments(
        "seg",
        vec!["记住".into(), "关闭".into(), "自动".into()],
        move || selected.get(),
        true,
        false,
        |_| view(),
        || true,
        move |i, _| selected.set(i),
    ))
}

#[test]
fn stacked_segments_fill_trough_with_equal_width_options() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(364.),
            height: px(120.),
        },
    );
    core.mount_root(&Root::of::<EqualSegmentsFixture>());
    let batch = core.commit().ok_or("missing segments")?;
    let mut frames = Vec::new();
    for i in 0..3 {
        let id = find_by_test_id(&batch, &format!("seg-option-{i}"))?;
        frames.push(frame_of(&batch, id)?);
    }
    let inset = crate::settings::SEGMENT_INSET;
    let widths: Vec<f32> = frames.iter().map(|f| f.size.width.0).collect();
    assert!(
        widths.iter().all(|w| (*w - widths[0]).abs() <= 1.),
        "{widths:?}"
    );
    assert!(
        (widths.iter().sum::<f32>() - (362. - 4. * inset)).abs() <= 1.,
        "{widths:?}"
    );
    for pair in frames.windows(2) {
        let gap = pair[1].origin.x.0 - (pair[0].origin.x.0 + pair[0].size.width.0);
        assert!((gap - inset).abs() <= 1., "{frames:?}");
    }
    Ok(())
}

#[component]
fn WrappedSegmentsFixture() -> impl IntoElement {
    let selected = signal(0usize);
    view().size_full().child(
        crate::settings::segments(
            "wrap",
            vec!["浅色".into(), "深色".into(), "玄石".into(), "星海".into()],
            move || selected.get(),
            true,
            true,
            |_| view().size(px(12.)),
            || true,
            move |i, _| selected.set(i),
        )
        .test_id("wrap-trough"),
    )
}

#[test]
fn wrapped_segments_keep_concentric_trough_gaps() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(320.),
            height: px(160.),
        },
    );
    core.mount_root(&Root::of::<WrappedSegmentsFixture>());
    let batch = core.commit().ok_or("missing wrapped segments")?;
    let inset = crate::settings::SEGMENT_INSET;
    let trough = find_by_test_id(&batch, "wrap-trough")?;
    assert_eq!(
        style_of(&batch, trough)?.border_radius,
        px(crate::tokens::radius::MD)
    );
    let rows = children_of(&batch, trough);
    assert_eq!(rows.len(), 2);
    let row0 = frame_of(&batch, rows[0])?;
    let row1 = frame_of(&batch, rows[1])?;
    let row_gap = row1.origin.y.0 - (row0.origin.y.0 + row0.size.height.0);
    assert!((row_gap - inset).abs() <= 1., "{row0:?} {row1:?}");
    let frames: Vec<_> = (0..4)
        .map(|i| {
            let id = find_by_test_id(&batch, &format!("wrap-option-{i}"))?;
            frame_of(&batch, id)
        })
        .collect::<Result<_>>()?;
    assert!((frames[0].size.width.0 - frames[1].size.width.0).abs() <= 1.);
    assert!((frames[0].size.width.0 - frames[2].size.width.0).abs() <= 1.);
    let col_gap_0 = frames[1].origin.x.0 - (frames[0].origin.x.0 + frames[0].size.width.0);
    let col_gap_1 = frames[3].origin.x.0 - (frames[2].origin.x.0 + frames[2].size.width.0);
    assert!((col_gap_0 - inset).abs() <= 1., "{frames:?}");
    assert!((col_gap_1 - inset).abs() <= 1., "{frames:?}");
    Ok(())
}

fn find_by_test_id(batch: &MountBatch, test_id: &str) -> Result<u32> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props } if props.test_id.as_deref() == Some(test_id) => {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("node missing")
}

fn props_of(batch: &MountBatch, target: u32) -> Result<&ViewProps> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props } if *id == target => Some(props.as_ref()),
            _ => None,
        })
        .ok_or("props missing")
}

fn style_of(batch: &MountBatch, target: u32) -> Result<&nsh_core::ViewStyle> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewStyle { id, style } if *id == target => Some(style.as_ref()),
            _ => None,
        })
        .ok_or("style missing")
}

fn frame_of(batch: &MountBatch, target: u32) -> Result<Bounds<Points>> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Frame { id, frame } if *id == target => Some(*frame),
            _ => None,
        })
        .ok_or("frame missing")
}

fn children_of(batch: &MountBatch, parent_id: u32) -> Vec<u32> {
    batch
        .items
        .iter()
        .filter_map(|item| match item {
            MountItem::Insert { parent, child, .. } if *parent == parent_id => Some(*child),
            _ => None,
        })
        .collect()
}

fn light_glacier_palette() -> UiPalette {
    UiPalette {
        is_dark: false,
        background: rgb(0xf4f9fd),
        chrome: rgb(0xe6f1fa),
        popover: rgb(0xffffff),
        surface: rgb(0xfafcff),
        input: rgb(0x76899a),
        ink: rgb(0x192e40),
        muted: rgb(0x486176),
        meta: rgb(0x546b80),
        border: rgb(0xdde2e6),
        hover: rgb(0xe0ebf4),
        pressed: rgb(0xd4e2ef),
        accent: rgb(0x165d95),
        accent_fill: None,
        switch_on: Some(rgb(0x10a6ed)),
        player_accent: rgb(0x5ab8ff),
        accent_hover: rgb(0x226da5),
        accent_active: rgb(0x124f80),
        selection: rgb(0xdeeefc),
        on_accent: rgb(0xffffff),
        divider: rgb(0x000000),
        danger: rgb(0x973740),
        danger_tint: rgb(0xf5e6e5),
        warning: rgb(0x7c5117),
        warning_tint: rgb(0xf5eddc),
        success: rgb(0x1f7a4c),
        info_tint: rgb(0xe6eff5),
        author_badge: rgb(0x0071bf),
        author_badge_tint: rgb(0xe3f3ff),
        segment_trough: rgb(0x192e40).opacity(0.06),
        segment_thumb: rgb(0xfafcff),
        segment_thumb_border: rgb(0x192e40).opacity(0.08),
    }
}

#[component]
fn LightPhoneDesignSystemFixture() -> impl IntoElement {
    let selected = signal(0usize);
    let filter_selected = signal(0usize);
    let checked = signal(true);
    let style = computed(|| ControlStyle {
        layout: tokens::ControlLayout::Phone,
        typography: tokens::TypeScale::HANDHELD,
        scale: tokens::ControlScale::HANDHELD,
        focus_visible: false,
        ..ControlStyle::default()
    });
    tokens::provide_palette(computed(light_glacier_palette));
    view()
        .size_full()
        .child(
            crate::controls::SegmentedControl::new()
                .view(
                    style,
                    vec![
                        crate::controls::SegmentedItem::new("热门").with_test_id("seg-hot"),
                        crate::controls::SegmentedItem::new("最新").with_test_id("seg-new"),
                    ],
                    move || selected.get(),
                    |_| false,
                    || true,
                    move |i| selected.set(i),
                )
                .test_id("seg-trough"),
        )
        .child(crate::controls::FilterStrip::new().view(
            style,
            || {
                vec![
                    crate::controls::FilterItem::new("全部").with_test_id("flt-0"),
                    crate::controls::FilterItem::new("动画").with_test_id("flt-1"),
                ]
            },
            move || filter_selected.get(),
            |_| false,
            move |i| filter_selected.set(i),
        ))
        .child(
            button(
                style,
                None,
                "筛选",
                ButtonVariant::Outlined,
                || false,
                || true,
                || true,
                || {},
            )
            .test_id("outlined-active"),
        )
        .child(
            button(
                style,
                None,
                "直播分区",
                ButtonVariant::Quiet,
                || false,
                || false,
                || true,
                || {},
            )
            .test_id("quiet-inactive"),
        )
        .child(
            crate::controls::check_button(
                style,
                "勾选",
                || false,
                move || checked.get(),
                || true,
                move || checked.set(!checked.get_untracked()),
            )
            .test_id("check-phone"),
        )
        .child(crate::sheet::drag_handle().test_id("drag-wrap"))
}

#[test]
fn light_phone_design_system_tokens_shadows_radii_and_hit_targets() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(390.),
            height: px(400.),
        },
    );
    core.mount_root(&Root::of::<LightPhoneDesignSystemFixture>());
    let batch = core.commit().ok_or("missing light phone fixture")?;
    let light = light_glacier_palette();

    let trough_id = find_by_test_id(&batch, "seg-trough")?;
    let trough_style = style_of(&batch, trough_id)?;
    assert_eq!(
        trough_style.background_color,
        light.segment_trough.to_packed()
    );
    assert_eq!(frame_of(&batch, trough_id)?.size.height, px(34.));

    let hot_id = find_by_test_id(&batch, "seg-hot")?;
    let hot_props = props_of(&batch, hot_id)?;
    assert_eq!(hot_props.hit_slop.top, px(8.));
    assert_eq!(hot_props.hit_slop.bottom, px(8.));
    assert!(
        frame_of(&batch, hot_id)?.size.height.0
            + hot_props.hit_slop.top.0
            + hot_props.hit_slop.bottom.0
            >= 44.
    );

    let thumb_has_white_shadow = batch.items.iter().any(|item| match item {
        MountItem::ViewStyle { style, .. } => {
            style.background_color == light.segment_thumb.to_packed()
                && style.borders.colors[0] == light.segment_thumb_border.to_packed()
                && style.effects.as_ref().is_some_and(|e| {
                    e.box_shadows.iter().any(|s| {
                        s.offset_y == px(1.)
                            && s.blur == px(2.)
                            && s.color == rgb(0x000000).opacity(0.08).to_packed()
                    })
                })
        }
        _ => false,
    });
    assert!(thumb_has_white_shadow);

    let has_selected_ink = batch.items.iter().any(|item| match item {
        MountItem::Text { text, .. } if text.text == "热门" => text
            .spans
            .first()
            .is_some_and(|s| s.style.color == light.ink.to_packed()),
        _ => false,
    });
    assert!(has_selected_ink);

    let thumb = children_of(&batch, trough_id)
        .into_iter()
        .find(|&id| {
            style_of(&batch, id)
                .is_ok_and(|s| s.background_color == light.segment_thumb.to_packed())
        })
        .ok_or("missing shared selection indicator")?;
    let new_id = find_by_test_id(&batch, "seg-new")?;
    assert_eq!(frame_of(&batch, thumb)?, frame_of(&batch, hot_id)?);
    core.component_event(new_id, EventKind::Press, &EventPayload::None);
    let switched = core.commit().ok_or("missing selection change")?;
    assert_eq!(frame_of(&switched, thumb)?, frame_of(&batch, new_id)?);

    let flt0 = find_by_test_id(&batch, "flt-0")?;
    assert_eq!(frame_of(&batch, flt0)?.size.height, px(44.));
    let flt1 = find_by_test_id(&batch, "flt-1")?;
    core.component_event(flt1, EventKind::Press, &EventPayload::None);
    let flt_next = core.commit().ok_or("filter press failed")?;
    assert!(props_of(&flt_next, flt1)?.accessibility.state.selected);

    let outlined_id = find_by_test_id(&batch, "outlined-active")?;
    let outlined_style = style_of(&batch, outlined_id)?;
    let outlined_props = props_of(&batch, outlined_id)?;
    assert_eq!(outlined_style.border_radius, px(tokens::radius::SM));
    assert_eq!(outlined_style.borders.colors[0], light.border.to_packed());
    assert_eq!(outlined_props.hit_slop.top, px(6.));
    assert_eq!(outlined_props.hit_slop.left, px(4.));
    assert_eq!(frame_of(&batch, outlined_id)?.size.height, px(32.));

    let quiet_id = find_by_test_id(&batch, "quiet-inactive")?;
    let quiet_style = style_of(&batch, quiet_id)?;
    assert_eq!(
        quiet_style.background_color,
        tokens::transparent().to_packed()
    );
    assert_eq!(
        quiet_style.borders.colors[0],
        light.divider.opacity(0.09).to_packed()
    );

    let check_id = find_by_test_id(&batch, "check-phone")?;
    let check_style = style_of(&batch, check_id)?;
    let check_props = props_of(&batch, check_id)?;
    assert_eq!(check_style.border_radius, px(tokens::radius::SM));
    assert_eq!(check_props.hit_slop.top, px(7.));
    let mark = *children_of(&batch, check_id)
        .last()
        .ok_or("missing check")?;
    let check_width = frame_of(&batch, check_id)?.size.width;
    assert!(frame_of(&batch, mark)?.size.width > px(0.));
    core.component_event(check_id, EventKind::Press, &EventPayload::None);
    let unchecked = core.commit().ok_or("no change to check")?;
    assert_eq!(
        props_of(&unchecked, check_id)?.accessibility.state.checked,
        Some(nsh_core::Checked::False)
    );
    assert_eq!(style_of(&unchecked, mark)?.opacity, 0.);
    assert_eq!(
        frame_of(&unchecked, check_id).map_or(check_width, |f| f.size.width),
        check_width
    );

    let drag_wrap = find_by_test_id(&batch, "drag-wrap")?;
    let drag_bar = *children_of(&batch, drag_wrap)
        .first()
        .ok_or("drag bar missing")?;
    assert_eq!(
        style_of(&batch, drag_bar)?.background_color,
        light.ink.opacity(0.22).to_packed()
    );
    Ok(())
}

#[component]
fn DarkDesktopAndTvSegmentedFixture() -> impl IntoElement {
    let selected = signal(0usize);
    let desktop_style = computed(|| ControlStyle {
        layout: tokens::ControlLayout::Desktop,
        typography: tokens::TypeScale::ARMS_LENGTH,
        scale: tokens::ControlScale::ARMS_LENGTH,
        focus_visible: false,
        ..ControlStyle::default()
    });
    let tv_style = computed(|| ControlStyle {
        layout: tokens::ControlLayout::Tv,
        typography: tokens::TypeScale::TEN_FOOT,
        scale: tokens::ControlScale::TEN_FOOT,
        focus_visible: true,
        ..ControlStyle::default()
    });
    view()
        .size_full()
        .child(
            crate::controls::SegmentedControl::new()
                .view(
                    desktop_style,
                    vec![
                        crate::controls::SegmentedItem::new("A").with_test_id("desk-a"),
                        crate::controls::SegmentedItem::new("B").with_test_id("desk-b"),
                    ],
                    move || selected.get(),
                    |_| false,
                    || true,
                    move |i| selected.set(i),
                )
                .test_id("desk-trough"),
        )
        .child(
            crate::controls::SegmentedControl::new()
                .view(
                    tv_style,
                    vec![
                        crate::controls::SegmentedItem::new("一").with_test_id("tv-0"),
                        crate::controls::SegmentedItem::new("二").with_test_id("tv-1"),
                    ],
                    move || selected.get(),
                    |i| i == 1,
                    || true,
                    move |i| selected.set(i),
                )
                .test_id("tv-trough"),
        )
}

#[test]
fn dark_desktop_and_tv_segmented_controls_match_parity_and_focus_rings() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(600.),
            height: px(300.),
        },
    );
    core.mount_root(&Root::of::<DarkDesktopAndTvSegmentedFixture>());
    let batch = core.commit().ok_or("missing dark fixture")?;
    let dark = UiPalette::default();

    let desk_trough = find_by_test_id(&batch, "desk-trough")?;
    assert_eq!(
        style_of(&batch, desk_trough)?.background_color,
        dark.segment_trough.to_packed()
    );
    assert_eq!(frame_of(&batch, desk_trough)?.size.height, px(32.));

    let desk_a = find_by_test_id(&batch, "desk-a")?;
    for id in [desk_trough, desk_a] {
        let slop = props_of(&batch, id)?.hit_slop;
        assert_eq!(
            frame_of(&batch, id)?.size.height + slop.top + slop.bottom,
            px(tokens::MIN_TOUCH_TARGET)
        );
    }

    let dark_thumb_present = batch.items.iter().any(|item| match item {
        MountItem::ViewStyle { style, .. } => {
            style.background_color == dark.segment_thumb.to_packed()
                && style.effects.as_ref().is_some_and(|e| {
                    e.box_shadows.iter().any(|s| {
                        s.offset_y == px(1.)
                            && s.blur == px(2.)
                            && s.color == rgb(0x000000).opacity(0.24).to_packed()
                    })
                })
        }
        _ => false,
    });
    assert!(dark_thumb_present);

    let tv_trough = find_by_test_id(&batch, "tv-trough")?;
    assert_eq!(frame_of(&batch, tv_trough)?.size.height, px(42.));
    let tv_1 = find_by_test_id(&batch, "tv-1")?;
    assert_eq!(props_of(&batch, tv_1)?.hit_slop, EdgeInsets::default());
    let tv_1_style = style_of(&batch, tv_1)?;
    assert!(tv_1_style.borders.is_visible());
    assert_eq!(tv_1_style.borders.colors[0], dark.accent_hover.to_packed());
    assert_eq!(tv_1_style.background_color, dark.hover.to_packed());
    Ok(())
}

#[component]
fn Tier0FoundationWidgetFixture() -> impl IntoElement {
    let style = computed(|| ControlStyle {
        layout: tokens::ControlLayout::Phone,
        typography: tokens::TypeScale::HANDHELD,
        scale: tokens::ControlScale::HANDHELD,
        focus_visible: false,
        ..ControlStyle::default()
    });
    let rail_ctx = computed(move || crate::nav_shell::RailLayout {
        style: ControlStyle {
            focus_visible: true,
            ..style.get()
        },
        scale: 1.,
        width: 56.,
        collapsed: 56.,
        expanded: 180.,
        preview: false,
        height: 800.,
        reveal: 0.,
        button: 44.,
        gap: 6.,
        inset: 8.,
        bottom_height: 56.,
        padding: [0., 0., 0., 0.],
        safe_left: 0.,
        safe_bottom: 0.,
    });
    let mine_profile = computed(|| {
        Some(crate::nav_shell::RailProfile {
            name: "测试账号".into(),
            avatar: Some("https://example.com/avatar.jpg".into()),
        })
    });
    let dismissed = signal(0usize);
    let sheet_layout = computed(|| crate::sheet::SheetLayout {
        presentation: crate::sheet::SheetPresentation::BottomSheet,
        width: 390.,
        height: 240.,
        padding: Edges::default(),
        dim: true,
    });
    let offset = stored(px(0.));
    let scroll_ref = element_ref();
    let cats = crate::settings::categories(
        style,
        vec![
            crate::settings::Tab {
                id: "cat-0",
                label: "账号",
            },
            crate::settings::Tab {
                id: "cat-1",
                label: "外观",
            },
        ],
        false,
        || 0,
        || None,
        |_| {},
    );
    let subtabs = crate::settings::tabs(
        style,
        [
            crate::settings::Tab {
                id: "sub-0",
                label: "播放",
            },
            crate::settings::Tab {
                id: "sub-1",
                label: "弹幕",
            },
            crate::settings::Tab {
                id: "sub-2",
                label: "字幕",
            },
        ],
        |i| i == 0,
        |_| false,
        |_| {},
    );
    let night_swatches = crate::settings::segments(
        "night",
        vec!["玄石".into(), "星海".into(), "松影".into()],
        || 0,
        true,
        true,
        |_| view().size(px(12.)),
        || true,
        |_, _| {},
    );
    let speed_grid = crate::controls::speed_chip_grid(
        style,
        "speed",
        vec![
            "0.5×".into(),
            "0.75×".into(),
            "1×".into(),
            "1.25×".into(),
            "1.5×".into(),
            "2×".into(),
            "3×".into(),
        ],
        |i| i == 2,
        |_| false,
        || true,
        |_| {},
    );
    let body = crate::settings::detail(
        || 390.,
        || false,
        subtabs,
        scroll_ref,
        offset,
        || {},
        view()
            .w_full()
            .flex_col()
            .gap(px(8.))
            .child(night_swatches)
            .child(speed_grid),
    );
    view()
        .size_full()
        .flex_col()
        .child(view().w_full().h(px(56.)).child(cats))
        .child(body)
        .child(crate::nav_shell::destinations(
            rail_ctx,
            view(),
            crate::nav_shell::RailPlacement::Bottom,
            vec![
                crate::nav_shell::RailItem {
                    value: 0usize,
                    profile: None,
                    unread: None,
                    reselect: None,
                    id: "tab-home",
                    glyph: tokens::icons::HOME,
                    label: "首页",
                },
                crate::nav_shell::RailItem {
                    value: 1usize,
                    profile: Some(mine_profile),
                    unread: None,
                    reselect: None,
                    id: "tab-mine",
                    glyph: tokens::icons::PROFILE,
                    label: "我的",
                },
            ],
            |v| v == 1,
            |v| v == 0,
            |_| {},
        ))
        .child(crate::sheet::sheet_backdrop(
            "test-sheet",
            sheet_layout,
            move || dismissed.update(|n| *n += 1),
            crate::sheet::sheet_surface(view().test_id("sheet-panel"), sheet_layout, 0.),
        ))
        .child(text(move || format!("dismissed:{}", dismissed.get())).test_id("dismiss-count"))
}

#[test]
fn tier0_widgets_align_settings_compact_nav_indicator_avatar_speed_grid_and_sheet_absorber()
-> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(390.),
            height: px(760.),
        },
    );
    core.mount_root(&Root::of::<Tier0FoundationWidgetFixture>());
    let batch = core.commit().ok_or("missing tier0 fixture")?;

    let cat_bar = find_by_test_id(&batch, "settings-phone-categories")?;
    assert_eq!(frame_of(&batch, cat_bar)?.size.width, px(390.));

    let sub0 = find_by_test_id(&batch, "sub-0")?;
    let sub1 = find_by_test_id(&batch, "sub-1")?;
    let sub2 = find_by_test_id(&batch, "sub-2")?;
    assert!(
        (frame_of(&batch, sub0)?.size.width.0 - frame_of(&batch, sub1)?.size.width.0).abs() < 2.
    );
    assert!(
        (frame_of(&batch, sub1)?.size.width.0 - frame_of(&batch, sub2)?.size.width.0).abs() < 2.
    );

    let n0 = find_by_test_id(&batch, "night-option-0")?;
    let n1 = find_by_test_id(&batch, "night-option-1")?;
    let n2 = find_by_test_id(&batch, "night-option-2")?;
    assert_eq!(
        frame_of(&batch, n0)?.origin.y,
        frame_of(&batch, n2)?.origin.y
    );
    assert!((frame_of(&batch, n0)?.size.width.0 - frame_of(&batch, n1)?.size.width.0).abs() < 2.);

    let speed_grid = find_by_test_id(&batch, "speed-grid")?;
    let speed_rows = children_of(&batch, speed_grid);
    assert_eq!(speed_rows.len(), 2);
    assert!(frame_of(&batch, speed_rows[1])?.origin.y > frame_of(&batch, speed_rows[0])?.origin.y);
    let s0 = find_by_test_id(&batch, "speed-0")?;
    let s3 = find_by_test_id(&batch, "speed-3")?;
    let s4 = find_by_test_id(&batch, "speed-4")?;
    assert_eq!(
        frame_of(&batch, s0)?.origin.y,
        frame_of(&batch, s3)?.origin.y
    );
    assert!((frame_of(&batch, s0)?.size.width.0 - frame_of(&batch, s4)?.size.width.0).abs() < 2.);

    let avatar = find_by_test_id(&batch, "bottom-nav-avatar")?;
    assert_eq!(frame_of(&batch, avatar)?.size.width, px(24.));
    assert_eq!(frame_of(&batch, avatar)?.size.height, px(24.));

    let mine_tab = find_by_test_id(&batch, "tab-mine")?;
    assert!(
        style_of(&batch, mine_tab)
            .ok()
            .is_none_or(|style| style.background_color.is_transparent())
    );
    let home_tab = find_by_test_id(&batch, "tab-home")?;
    let tab_size = frame_of(&batch, mine_tab)?.size;
    assert_eq!(tab_size, frame_of(&batch, home_tab)?.size);
    assert!(tab_size.height >= px(48.));
    let marker = find_by_test_id(&batch, "bottom-nav-indicator")?;
    let highlight = children_of(&batch, home_tab)
        .into_iter()
        .find(|id| {
            style_of(&batch, *id).is_ok_and(|style| !style.background_color.is_transparent())
        })
        .ok_or("missing focus highlight")?;
    let bounds = frame_of(&batch, highlight)?;
    assert!(bounds.size.width < tab_size.width && bounds.size.height < tab_size.height);
    assert!(!style_of(&batch, highlight)?.borders.is_visible());
    assert!(!props_of(&batch, home_tab)?.accessibility.state.selected);
    let line = frame_of(&batch, marker)?;
    assert_eq!(line.size, Size::new(px(28.), px(2.)));
    assert!((line.origin.x.0 * 2. + line.size.width.0 - tab_size.width.0).abs() <= 1.);

    let sheet_panel = find_by_test_id(&batch, "sheet-panel")?;
    let panel_absorbs_press = batch.items.iter().any(|item| {
        matches!(
            item,
            MountItem::Events { id, events }
                if *id == sheet_panel && events.contains(EventKind::Press)
        )
    });
    assert!(panel_absorbs_press);

    let sheet_backdrop = find_by_test_id(&batch, "test-sheet")?;
    let backdrop_absorbs_wheel = batch.items.iter().any(|item| {
        matches!(
            item,
            MountItem::Events { id, events }
                if *id == sheet_backdrop && events.contains(EventKind::Wheel)
        )
    });
    assert!(backdrop_absorbs_wheel);
    Ok(())
}

#[component]
fn IconButtonPlateFixture() -> impl IntoElement {
    let phone = computed(|| ControlStyle {
        layout: crate::tokens::ControlLayout::Phone,
        scale: crate::tokens::ControlScale::HANDHELD,
        ..ControlStyle::default()
    });
    let tablet = computed(ControlStyle::default);
    view()
        .size_full()
        .flex_row()
        .child(
            crate::nav_shell::toolbar_action(
                || 48.,
                phone,
                crate::icons::BACK,
                "返回",
                || false,
                || false,
                || true,
                || {},
            )
            .test_id("phone-toolbar-back"),
        )
        .child(
            crate::controls::icon_button(
                tablet,
                crate::icons::MORE_HORIZ,
                "更多",
                || false,
                || false,
                || {},
            )
            .test_id("tablet-icon-more"),
        )
}

#[test]
fn icon_and_toolbar_buttons_keep_touch_target_with_compact_visual_plate() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(390.),
            height: px(200.),
        },
    );
    core.mount_root(&Root::of::<IconButtonPlateFixture>());
    let batch = core.commit().ok_or("missing icon button fixture")?;
    for (id, expected_outer) in [("phone-toolbar-back", 42.), ("tablet-icon-more", 44.)] {
        let button = find_by_test_id(&batch, id)?;
        let outer = frame_of(&batch, button)?;
        assert_eq!(
            outer.size,
            Size::new(px(expected_outer), px(expected_outer))
        );
        let plate = children_of(&batch, button)
            .into_iter()
            .next()
            .ok_or("missing inner plate")?;
        let inner = frame_of(&batch, plate)?;
        assert_eq!(inner.size, Size::new(px(32.), px(32.)));
        assert_eq!(
            style_of(&batch, plate)?.border_radius,
            px(crate::tokens::radius::SM)
        );
    }
    Ok(())
}

#[component]
fn SliderSample() -> impl IntoElement {
    let draft = signal(None);
    view()
        .child(crate::settings::slider(
            "字幕大小",
            vec!["小".into(), "标准".into(), "大".into()],
            true,
            crate::settings::SliderStyle::Standard,
            || 1,
            draft,
            || "标准".into(),
            || true,
            |_| {},
            |readout| view().child(text(move || readout.get())),
        ))
        .child(view().label("预览").on_press(move || draft.set(Some(2))))
        .child(view().label("取消预览").on_press(move || draft.set(None)))
}

#[test]
fn slider_announces_the_visible_value_during_preview_and_after_cancellation() -> Result {
    let mut core = Core::new(ApproxTextEngine, Size::new(px(300.), px(160.)));
    core.mount_root(&Root::of::<SliderSample>());
    let initial = core.commit().ok_or("missing slider")?;
    let slider = find(&initial, "字幕大小")?.0;
    let check = |batch: &MountBatch, index, expected: &str| -> Result {
        let range = props_of(batch, slider)?
            .accessibility
            .value
            .as_ref()
            .ok_or("missing range")?;
        assert_eq!(range.now, Some(index));
        assert_eq!(range.text.as_deref(), Some(expected));
        assert!(contains(batch, expected));
        Ok(())
    };
    check(&initial, 1., "标准")?;
    check(
        &crate::test_support::press(&mut core, &initial, "预览")?,
        2.,
        "大",
    )?;
    check(
        &crate::test_support::press(&mut core, &initial, "取消预览")?,
        1.,
        "标准",
    )
}
