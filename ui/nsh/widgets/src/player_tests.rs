use crate::{player::*, tokens::ControlStyle};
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
fn press(core: &mut Core<ApproxTextEngine>, batch: &MountBatch, name: &str) -> Result<MountBatch> {
    let id = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.accessibility.label.as_deref() == Some(name) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("missing target")?;
    core.component_event(id, EventKind::Press, &EventPayload::None);
    core.commit().ok_or("missing update")
}
fn contains(batch: &MountBatch, name: &str) -> bool {
    batch
        .items
        .iter()
        .any(|item| matches!(item, MountItem::Text{text,..} if text.text==name))
}
#[test]
fn playback_and_shortened_menu_keep_working() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(600.),
            height: px(400.),
        },
    );
    core.mount_root(&Root::of::<PlayerFixture>());
    let batch = core.commit().ok_or("mount")?;
    let update = press(&mut core, &batch, "播放")?;
    press(&mut core, &update, "暂停")?;
    assert!(contains(&press(&mut core, &batch, "previous")?, "row 0"));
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
    assert!(
        heat_graph(&values, 0.1, 5000.).is_some_and(|v| v.len() < 4096 && v.contains("L250 1L"))
    );
}

#[component]
fn TimelineFixture() -> impl IntoElement {
    let elapsed = signal(1u64);
    let expansion = timeline::Rail::audio(1.);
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
        .child(expansion.view(move || elapsed.get() as f32 / 10., || 0.8))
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
fn clock_and_audio_rail_update_in_place() -> Result {
    let (mut core, mut batch) = fixture(Root::of::<TimelineFixture>())?;
    let clock = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.test_id.as_deref() == Some("player-time") =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("clock not mounted")?;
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
    let selection = signal(0usize);
    let current = signal(false);
    let state = SendState::new(true, false, "draft");
    view()
        .size_full()
        .child(composer(
            1.,
            Some(view()),
            text("draft"),
            text(state.label()),
            state,
        ))
        .child(color_picker(1., Swatch::Solid(0xffffff), None, move |i| {
            view()
                .label(DANMAKU_COLORS[i].1)
                .on_press(move || selection.set(i))
        }))
        .child(text(move || {
            format!("#{:06x}", DANMAKU_COLORS[selection.get()].0)
        }))
        .child(chapter_heading(
            "00:30".into(),
            "第二章".into(),
            true,
            signal(false),
            1.,
        ))
        .child(transcript_line(
            false,
            || "00:33".into(),
            || "字幕".into(),
            || false,
            move || current.get(),
            move || current.set(true),
        ))
        .child(text(move || if current.get() { "跳转" } else { "待选" }))
        .child(SegmentFields::Interval.editor(1., 2, view(), |_| view()))
        .child(report(
            &[vec![Statistic {
                label: "视频流",
                value: "AV1".into(),
                drops: Some(("丢帧 1".into(), true)),
            }]],
            "暂无播放统计",
            1.,
        ))
}

#[test]
fn composer_rejects_empty_or_pending_and_routes_color() -> Result {
    assert_eq!(SendState::new(true, false, "  "), SendState::Disabled);
    assert_eq!(SendState::new(false, false, "草稿"), SendState::Disabled);
    assert_eq!(SendState::new(true, true, "草稿"), SendState::Busy);
    let (mut core, batch) = fixture(Root::of::<PanelFixture>())?;
    assert!(contains(&batch, "发送"));
    assert!(contains(&press(&mut core, &batch, "红色")?, "#fe5a61"));
    Ok(())
}

#[test]
fn chapter_and_transcript_preserve_jump_target() -> Result {
    let (mut core, batch) = fixture(Root::of::<PanelFixture>())?;
    assert!(contains(&batch, "第二章") && contains(&batch, "00:30"));
    assert!(contains(&press(&mut core, &batch, "00:33，字幕")?, "跳转"));
    Ok(())
}

#[test]
fn submission_fields_follow_behavior_and_report_surfaces_drops() -> Result {
    assert!(SegmentFields::Full(String::new()).boundaries().is_empty());
    assert_eq!(SegmentFields::Point.boundaries(), &["开始时间"]);
    let (_, batch) = fixture(Root::of::<PanelFixture>())?;
    for label in [
        "片段 3",
        "开始时间",
        "结束时间",
        "视频流",
        "AV1",
        " · 丢帧 1",
    ] {
        assert!(contains(&batch, label), "{label}");
    }
    Ok(())
}

#[test]
fn timer_and_hover_actions_respect_playback_and_ownership() {
    let live = sleep_choices(false, true, None, &[15]);
    assert_eq!(
        live.iter().map(|r| r.0).collect::<Vec<_>>(),
        [SleepOption::Custom, SleepOption::Minutes(15)]
    );
    let vod = sleep_choices(true, true, Some("00:10".into()), &[30]);
    assert_eq!(vod[0].0, SleepOption::Cancel);
    assert!(vod.iter().any(|r| r.0 == SleepOption::ToggleWait && r.3));
    let menu = CommentMenu {
        own: false,
        liked: false,
        busy: false,
    };
    assert!(!menu.actions().any(|a| a == CommentAction::Recall));
    let pending = CommentMenu {
        own: true,
        liked: true,
        busy: true,
    };
    assert!(pending.actions().any(|a| a == CommentAction::Recall));
    assert!(!pending.enabled(CommentAction::Recall));
    assert!(pending.enabled(CommentAction::Copy));
    assert_eq!(pending.caption(CommentAction::Like), "取消点赞");
}

#[test]
fn preview_never_spills_outside_the_rail() {
    assert_eq!(timeline::preview_position(500., 0., 160.), 0.);
    assert_eq!(timeline::preview_position(500., 0.5, 160.), 170.);
    assert_eq!(timeline::preview_position(500., 1.2, 160.), 340.);
    assert_eq!(timeline::preview_position(30., 1., 160.), 0.);
}

#[component]
fn NarrowSegments() -> impl IntoElement {
    SegmentFields::Interval.editor(1., 0, view().h(px(34.)), |i| {
        view().flex_row().flex_wrap().gap(px(6.)).children(
            ["input", "current", "begin", "end"].map(|name| {
                view()
                    .test_id(&format!("{i}-{name}"))
                    .w(px(100.))
                    .h(px(30.))
                    .flex_none()
            }),
        )
    })
}

#[test]
fn wrapped_segment_controls_leave_space_for_the_next_boundary() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(290.),
            height: px(600.),
        },
    );
    core.mount_root(&Root::of::<NarrowSegments>());
    let batch = core.commit().ok_or("editor")?;
    let at = |name| {
        batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::ViewProps { id, props } if props.test_id.as_deref() == Some(name) => {
                    core.measure(*id)
                }
                _ => None,
            })
            .ok_or("control")
    };
    let last = at("0-end")?;
    assert!(last.page.y > at("0-input")?.page.y);
    assert!(at("1-input")?.page.y >= last.page.y + last.frame.size.height);
    Ok(())
}
