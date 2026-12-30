use crate::{MediaRail, PosterCard, RailStyle, UserCard, VideoCard, VideoRow, tokens::*};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountItem, element::Root, prelude::*,
};

#[component]
fn Cards() -> impl IntoElement {
    let active = signal(false);
    let followed = signal(false);
    let label = move || if active.get() { "New" } else { "Original" };
    let part = |id: &'static str| view().label(id);
    let style = RailStyle {
        title_size: 14.,
        title_lines: 1,
        title_weight: None,
        subtitle_size: 12.,
        gap: 4.,
    };
    view()
        .w(px(240.))
        .child(
            VideoCard::content(
                move || format!("Video {}", label()),
                VideoCard::cover(part("art").size_full(), 4.)
                    .w_full()
                    .child(
                        VideoCard::progress(move || if active.get() { 1.5 } else { 0.25 }, 2.)
                            .label("progress"),
                    ),
                text(label),
            )
            .on_press(move || active.set(true)),
        )
        .child(
            VideoCard::cover(part("poster").size_full(), 6.)
                .aspect_ratio(0.75)
                .w_full()
                .child(PosterCard::badge(label, 1.))
                .label(move || format!("Poster {}", label())),
        )
        .child(
            UserCard::new(44., 14., 12.)
                .identity(
                    part("avatar").size_full(),
                    "Creator",
                    Some(text("Fans")),
                    None,
                    None::<View>,
                )
                .child(UserCard::follow_button(
                    computed(ControlStyle::default),
                    move || followed.get(),
                    || false,
                    || true,
                    move || followed.set(true),
                )),
        )
        .child(
            MediaRail::strip(
                8.,
                [
                    part("first").w(px(96.)).h(px(50.)),
                    part("second").w(px(96.)).h(px(50.)),
                ],
            )
            .label(move || format!("Rail {}", label())),
        )
        .child(
            VideoRow::new(false, 10., 4.)
                .render(
                    part("thumb").w(px(96.)).h(px(54.)),
                    style.title(label, INK),
                    Some(style.subtitle("Owner", MUTED)),
                    None::<View>,
                )
                .label(move || format!("Row {}", label())),
        )
}

type Result<T = ()> = std::result::Result<T, &'static str>;

#[test]
fn video_progress_clamps_and_card_layouts_update() -> Result {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(240.),
            height: px(1300.),
        },
    );
    core.mount_root(&Root::of::<Cards>());
    let batch = core.commit().ok_or("initial render")?;
    let find = |label: &str| {
        batch
            .items
            .iter()
            .find_map(|i| match i {
                MountItem::ViewProps { id, props }
                    if props.accessibility.label.as_deref() == Some(label) =>
                {
                    Some(*id)
                }
                _ => None,
            })
            .ok_or("missing accessibility label")
    };
    let frame_of = |id: u32| {
        batch
            .items
            .iter()
            .find_map(|i| match i {
                MountItem::Frame { id: node, frame } if *node == id => Some(frame),
                _ => None,
            })
            .ok_or("missing frame")
    };
    fn label_in(next: &nsh_core::MountBatch, control: u32) -> Option<&str> {
        next.items.iter().find_map(|item| match item {
            MountItem::AccessibilityLabel { id, label } if *id == control => label.as_deref(),
            MountItem::ViewProps { id, props } if *id == control => {
                props.accessibility.label.as_deref()
            }
            _ => None,
        })
    }

    let cases = [
        ("Video Original", "progress", [0., 60., 2.]),
        ("Poster Original", "poster", [0., 240., 320.]),
        ("+ 关注", "avatar", [0., 44., 44.]),
        ("Rail Original", "second", [104., 96., 50.]),
        ("Row Original", "thumb", [0., 96., 54.]),
    ];
    for (_, part, bounds) in cases {
        let frame = frame_of(find(part)?)?;
        assert_eq!(
            [frame.origin.x.0, frame.size.width.0, frame.size.height.0],
            bounds
        );
    }

    let progress_id = find("progress")?;
    core.component_event(
        find("Video Original")?,
        EventKind::Press,
        &EventPayload::None,
    );
    let active_batch = core.commit().ok_or("missing active update")?;
    for label in [
        "Video Original",
        "Poster Original",
        "Rail Original",
        "Row Original",
    ] {
        let control = find(label)?;
        assert_eq!(
            label_in(&active_batch, control),
            Some(label.replace("Original", "New").as_str())
        );
    }
    assert!(active_batch.items.iter().any(|item| {
        matches!(item, MountItem::Frame { id: node, frame }
            if *node == progress_id && frame.size.width == px(240.))
    }));

    let follow_id = find("+ 关注")?;
    let follow_bounds = frame_of(follow_id)?;
    core.component_event(follow_id, EventKind::Press, &EventPayload::None);
    let follow_batch = core.commit().ok_or("missing follow update")?;
    assert_eq!(label_in(&follow_batch, follow_id), Some("已关注"));
    for item in &follow_batch.items {
        if let MountItem::Frame { id, frame } = item
            && *id == follow_id
        {
            assert_eq!(frame, follow_bounds);
        }
    }
    Ok(())
}
