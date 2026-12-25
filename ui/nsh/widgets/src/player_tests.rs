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
