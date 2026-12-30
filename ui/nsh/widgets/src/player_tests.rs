use crate::{
    player::*,
    test_support::{has_text as contains, node, press},
    tokens::ControlStyle,
};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, element::Root,
    prelude::*,
};

#[component]
fn PlayerFixture() -> impl IntoElement {
    let style = computed(ControlStyle::default);
    let playing = signal(false);
    let focus = signal(4usize);
    view()
        .size_full()
        .child(hud_action(
            style,
            move || HudAction::playback(playing.get()),
            || false,
            || false,
            move || playing.update(|v| *v = !*v),
        ))
        .child(view().label("previous").on_press(move || {
            more_tools_key(
                "up",
                &[
                    ToolEntry::action("audio", "", "Audio"),
                    ToolEntry::divider(),
                ],
                focus,
                || {},
                |_| {},
            );
        }))
        .child(text(move || format!("row {}", focus.get())))
}

type Result<T = ()> = std::result::Result<T, &'static str>;
fn drawings(batch: &MountBatch) -> usize {
    batch
        .items
        .iter()
        .filter(|item| {
            matches!(
                item,
                MountItem::Canvas { .. }
                    | MountItem::Image {
                        source: Some(_),
                        ..
                    }
            )
        })
        .count()
}

#[component]
fn GlyphCatalog() -> impl IntoElement {
    view()
        .flex_row()
        .flex_wrap()
        .children(crate::icons::glyph::ALL.iter().flat_map(|glyph| {
            [glyph.svg(false), glyph.svg(true)]
                .into_iter()
                .chain(glyph.layers.iter().map(|layer| layer.svg(false)))
                .map(|source| crate::icons::icon(source, 18., || rgb(0xffffff)))
        }))
}

#[test]
fn all_motion_layers_mount() -> Result {
    let (_, batch) = fixture(Root::of::<GlyphCatalog>())?;
    let count: usize = crate::icons::glyph::ALL
        .iter()
        .map(|g| 2 + g.layers.len())
        .sum();
    assert_eq!(drawings(&batch), count);
    Ok(())
}

#[test]
fn playback_glyph_respects_reduced_motion_and_shortened_menu_restores_focus() -> Result {
    let (mut core, batch) = fixture(Root::of::<PlayerFixture>())?;
    assert_eq!(drawings(&batch), 1);
    let animated = press(&mut core, &batch, "播放")?;
    assert!(drawings(&animated) > 1);
    core.set_environment(Environment {
        reduce_motion: true,
        ..Environment::default()
    });
    let cancelled = core.commit().ok_or("missing static glyph")?;
    assert_eq!(drawings(&cancelled), 1);
    let paused = press(&mut core, &animated, "暂停")?;
    assert_eq!(drawings(&paused), 1);
    assert!(contains(&press(&mut core, &batch, "previous")?, "row 0"));
    Ok(())
}

#[component]
fn IconPressFixture() -> impl IntoElement {
    use crate::tokens::ControlLayout;
    let pressed = signal("");
    view()
        .children(
            [("phone", ControlLayout::Phone), ("tv", ControlLayout::Tv)].map(|(name, layout)| {
                let ctx = computed(move || ControlStyle {
                    layout,
                    ..ControlStyle::default()
                });
                floating_icon_button(
                    ctx,
                    crate::icons::ANIME,
                    name,
                    || false,
                    || false,
                    move || pressed.set(name),
                )
            }),
        )
        .child(text(move || format!("pressed {}", pressed.get())))
}

#[test]
fn a_phone_press_animates_once_and_remote_activation_keeps_the_action() -> Result {
    let (mut core, batch) = fixture(Root::of::<IconPressFixture>())?;
    for (name, animated) in [("tv", false), ("phone", true)] {
        let (target, _) = crate::test_support::find(&batch, name)?;
        core.component_event(target, EventKind::PressDown, &EventPayload::None);
        assert_eq!(core.commit().is_some_and(|b| drawings(&b) > 1), animated);
        assert!(contains(
            &press(&mut core, &batch, name)?,
            &format!("pressed {name}")
        ));
    }
    Ok(())
}

#[test]
fn scrub_and_markers_are_bounded_by_real_media_time() {
    use timeline::{Span, fraction, heat_graph, scrub};
    assert_eq!(fraction(34., 0.), 0.);
    assert_eq!(fraction(f64::INFINITY, 200.), 0.);
    assert_eq!(fraction(203., 200.), 1.);
    assert_eq!(scrub(-1., 20., 300), 0);
    assert_eq!(scrub(11., 20., 300), 165);
    assert_eq!(scrub(51., 20., 300), 300);
    assert_eq!(scrub(4., 0., 300), 0);
    assert_eq!(
        Span::new(-4., 15., 60., 0.),
        Some(Span {
            left: 0.,
            width: 0.25
        })
    );
    assert_eq!(
        Span::new(60., 60., 60., 0.02),
        Some(Span {
            left: 0.98,
            width: 0.02
        })
    );
    assert_eq!(Span::new(30., 26., 40., 0.), None);
    assert_eq!(Span::new(f64::NAN, 36., 40., 0.), None);
    assert_eq!(Span::new(61., 63., 60., 0.), None);
    let mut values = vec![0.; 25000];
    values[12501] = 1.;
    let graph = heat_graph(&values, 0.1, 5000.).unwrap();
    assert!(graph.contains(r##"fill="#ffffff""##) && graph.contains(r##"stroke="#ffffff""##));
    assert!(
        graph.len() < 4096
            && graph.contains('C')
            && graph.contains("fill-opacity=")
            && graph.contains("fill=\"none\" stroke=")
            && graph.contains("stroke-opacity=")
    );
    let dense: Vec<f32> = (0..256).map(|i| ((i % 7) as f32) / 6.).collect();
    assert!(
        heat_graph(&dense, 1., 256.)
            .is_some_and(|v| { v.len() < 6144 && v.matches('C').count() >= 100 })
    );
}

#[test]
fn heat_wave_only_colors_watched_intervals_and_extends_them_in_place() -> Result {
    use timeline::Span;

    #[component]
    fn HeatFixture() -> impl IntoElement {
        let end = signal(0.);
        let watched = computed(move || {
            if end.get() == 0. {
                return vec![];
            }
            vec![
                Span {
                    left: 0.,
                    width: 0.25,
                },
                Span {
                    left: 0.5,
                    width: end.get() - 0.5,
                },
            ]
        });
        let graph = timeline::heat_graph(&[0.1, 0.9, 0.3], 1., 3.).unwrap();
        view()
            .size_full()
            .child(timeline::watched_strip(
                Some(nsh_core::element::ImageSrc::svg_markup(&graph)),
                14.,
                watched,
            ))
            .child(view().label("seek").on_press(move || end.set(0.75)))
            .child(view().label("play").on_press(move || end.set(1.)))
            .child(view().label("clear").on_press(move || end.set(0.)))
    }

    let clips = |batch: &MountBatch| {
        batch
            .items
            .iter()
            .filter_map(|item| {
                let MountItem::ViewStyle { id, style } = item else {
                    return None;
                };
                let nsh_core::ClipPath::Inset(clip) = style.clip_path()? else {
                    return None;
                };
                assert!(style.tint_color.is_some());
                Some((*id, clip.fractions.left.0, clip.fractions.right.0))
            })
            .collect::<Vec<_>>()
    };
    let (mut core, batch) = fixture(Root::of::<HeatFixture>())?;
    assert!(clips(&batch).is_empty());
    let mut ranges = clips(&press(&mut core, &batch, "seek")?);
    ranges.sort_by(|a, b| a.1.total_cmp(&b.1));
    assert_eq!(ranges.len(), 2);
    assert_eq!((ranges[0].1, ranges[0].2), (0., 0.75));
    assert_eq!((ranges[1].1, ranges[1].2), (0.5, 0.25));
    let play = press(&mut core, &batch, "play")?;
    assert_eq!(clips(&play), [(ranges[1].0, 0.5, 0.)]);
    assert!(
        !play
            .items
            .iter()
            .any(|item| matches!(item, MountItem::Image { .. }))
    );
    let clear = press(&mut core, &batch, "clear")?;
    for (range, _, _) in ranges {
        assert!(
            clear
                .items
                .iter()
                .any(|item| matches!(item, MountItem::Delete { id, .. } if *id == range))
        );
    }
    Ok(())
}

#[component]
fn UnlockAndScrimFixture() -> impl IntoElement {
    let style = computed(ControlStyle::default);
    let unlocked = signal(false);
    let markup = timeline::heat_graph(&[0.1, 0.9, 0.3], 1., 3.).unwrap();
    view()
        .size_full()
        .child(top_scrim(68.).test_id("test-top-scrim"))
        .child(bottom_scrim(98.).test_id("test-bottom-scrim"))
        .child(timeline::watched_strip(
            Some(nsh_core::element::ImageSrc::svg_markup(&markup)),
            18.,
            computed(Vec::new),
        ))
        .child(unlock_button(style, move || unlocked.set(true)))
        .child(text(
            move || {
                if unlocked.get() { "unlocked" } else { "locked" }
            },
        ))
}

#[test]
fn unlock_button_is_icon_only_and_scrims_stay_light() -> Result {
    let (mut core, batch) = fixture(Root::of::<UnlockAndScrimFixture>())?;
    assert!(!contains(&batch, "解锁控件"));
    assert!(contains(&batch, "locked"));
    assert!(node(&batch, "player-heat-strip").is_some());
    assert!(batch.items.iter().any(|item| matches!(
        item,
        MountItem::ViewProps { props, .. }
            if props.test_id.as_deref() == Some("unlock-controls")
                && props.accessibility.label.as_deref() == Some("解锁控件")
    )));
    let unlock_id = node(&batch, "unlock-controls").ok_or("missing unlock button")?;
    let unlock_frame = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Frame { id, frame } if *id == unlock_id => Some(*frame),
            _ => None,
        })
        .ok_or("missing unlock frame")?;
    assert_eq!(unlock_frame.size.width, unlock_frame.size.height);

    for (id, max_alpha) in [
        ("test-top-scrim", 0.55_f32),
        ("test-bottom-scrim", 0.68_f32),
    ] {
        let scrim_id = node(&batch, id).ok_or("missing scrim")?;
        let effects = batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::ViewStyle { id, style } if *id == scrim_id => style.effects.as_ref(),
                _ => None,
            })
            .ok_or("missing scrim effects")?;
        let gradient = effects
            .background_images
            .first()
            .ok_or("missing scrim gradient")?;
        assert!(!gradient.stops.is_empty());
        let first_alpha = (gradient.stops.first().unwrap().color.0 & 0xff) as f32 / 255.;
        let last_alpha = (gradient.stops.last().unwrap().color.0 & 0xff) as f32 / 255.;
        assert!(first_alpha > 0.25 && first_alpha <= max_alpha);
        assert_eq!(last_alpha, 0.);
    }

    let updated = press(&mut core, &batch, "解锁控件")?;
    assert!(contains(&updated, "unlocked"));
    Ok(())
}

#[component]
fn TimelineFixture() -> impl IntoElement {
    let elapsed = signal(1u64);
    let rail = timeline::Rail::playback(4.);
    view()
        .size_full()
        .child(text("Stage"))
        .child(view().label("tick").on_press(move || elapsed.set(5)))
        .child(
            timeline::time_readout(
                computed(move || elapsed.get()),
                computed(|| 10),
                || px(12.),
                |v| format!("0:{v:02}"),
            )
            .w(px(140.))
            .h(px(44.)),
        )
        .child(rail.view(move || elapsed.get() as f32 / 10., || 0.8))
        .child(sleep_badge(
            computed(ControlStyle::default),
            signal("10:00".into()),
        ))
}

fn fixture(root: Root) -> Result<(Core<ApproxTextEngine>, MountBatch)> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(600.),
        },
    );
    core.mount_root(&root);
    let batch = core.commit().ok_or("missing initial mount")?;
    Ok((core, batch))
}

#[test]
fn clock_and_playback_rail_update_in_place() -> Result {
    let (mut core, mut batch) = fixture(Root::of::<TimelineFixture>())?;
    let clock = node(&batch, "player-time").ok_or("clock not mounted")?;
    let frame = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Frame { id, frame } if *id == clock => Some(*frame),
            _ => None,
        })
        .ok_or("clock not measured")?;
    assert_eq!(frame.size.width, px(140.));
    assert!(core.component_event(clock, EventKind::Layout, &EventPayload::Layout(frame)));
    if let Some(update) = core.commit() {
        batch.items.extend(update.items);
    }
    assert!(contains(&batch, "0:01"));
    assert!(contains(&batch, "10:00"));
    let bounds = |batch: &MountBatch, w| {
        batch.items.iter().any(|item| {
            matches!(item, MountItem::Frame {frame, ..} if frame.size.width == px(w) && frame.size.height == px(4.))
        })
    };
    assert!(bounds(&batch, 40.) && bounds(&batch, 320.));
    let tick = press(&mut core, &batch, "tick")?;
    assert!(contains(&tick, "0:05") && bounds(&tick, 200.));
    assert!(!bounds(&tick, 320.) && !contains(&tick, "Stage"));
    assert!(!tick.items.iter().any(|i| matches!(
        i,
        MountItem::Create { .. } | MountItem::Delete { .. } | MountItem::Insert { .. }
    )));
    Ok(())
}

#[component]
fn PanelFixture() -> impl IntoElement {
    let current = signal(false);
    view()
        .size_full()
        .child(transcript_line(
            false,
            || "00:33".into(),
            || "字幕".into(),
            || false,
            move || current.get(),
            move || current.set(true),
        ))
        .child(text(move || if current.get() { "跳转" } else { "待选" }))
}

#[test]
fn transcript_preserves_jump_target() -> Result {
    let (mut core, batch) = fixture(Root::of::<PanelFixture>())?;
    assert!(contains(&press(&mut core, &batch, "00:33，字幕")?, "跳转"));
    Ok(())
}

#[test]
fn timer_choices_respect_playback() {
    let live = sleep_choices(false, true, None, &[15]);
    assert_eq!(
        live.iter().map(|r| r.0).collect::<Vec<_>>(),
        [SleepOption::Custom, SleepOption::Minutes(15)]
    );
    let vod = sleep_choices(true, true, Some("00:10".into()), &[30]);
    assert_eq!(vod[0].0, SleepOption::Cancel);
    assert!(vod.iter().any(|r| r.0 == SleepOption::ToggleWait && r.3));
}

#[component]
fn BufferingPillFixture() -> impl IntoElement {
    let visible = signal(true);
    let buffering = signal(false);
    let state = computed(move || buffering.get());
    view()
        .size_full()
        .child(
            view()
                .label("to-buffering")
                .on_press(move || buffering.set(true)),
        )
        .child(view().label("hide").on_press(move || visible.set(false)))
        .child(when(
            move || visible.get(),
            move || buffering_message(state, || false, false),
        ))
}

#[test]
fn buffering_pill_shows_spinner_without_copy_and_unmounts_cleanly() -> Result {
    assert_eq!(buffering_label(false), "加载中");
    assert_eq!(buffering_label(true), "缓冲中");

    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(400.),
            height: px(240.),
        },
    );
    core.set_environment(Environment {
        reduce_motion: true,
        ..Environment::default()
    });
    core.mount_root(&Root::of::<BufferingPillFixture>());
    let batch = core.commit().ok_or("missing wait pill")?;
    assert!(!contains(&batch, "加载中"));
    assert!(!contains(&batch, "正在加载视频…"));
    assert!(batch.items.iter().any(|item| matches!(
        item,
        MountItem::ViewProps { props, .. }
            if props.test_id.as_deref() == Some("player-wait-pill")
                && props.accessibility.label.as_deref() == Some("加载中")
    )));
    assert!(batch.items.iter().any(|item| matches!(
        item,
        MountItem::ViewProps { props, .. } if props.test_id.as_deref() == Some("loading-spinner")
    )));
    assert!(batch.items.iter().any(|item| matches!(
        item,
        MountItem::Create {
            kind: nsh_core::ViewKind::Canvas,
            ..
        }
    )));

    let updated = press(&mut core, &batch, "to-buffering")?;
    assert!(!contains(&updated, "缓冲中"));
    assert!(updated.items.iter().any(|item| matches!(
        item,
        MountItem::AccessibilityLabel { label, .. } if label.as_deref() == Some("缓冲中")
    )));

    let hidden = press(&mut core, &batch, "hide")?;
    assert!(
        hidden
            .items
            .iter()
            .any(|item| matches!(item, MountItem::Delete { .. }))
    );
    Ok(())
}
