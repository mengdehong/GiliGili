use crate::{MediaRail, PosterCard, RailStyle, UserCard, VideoCard, VideoRow, tokens::*};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountItem, element::Root, prelude::*,
};

#[component]
fn Cards() -> impl IntoElement {
    let active = signal(false);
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
                    move || active.get(),
                    || false,
                    || true,
                    move || active.set(true),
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

fn check(label: &str, part: &str, bounds: [f32; 3]) -> Result {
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
    let control = find(label)?;
    let id = find(part)?;
    let frame = batch
        .items
        .iter()
        .find_map(|i| match i {
            MountItem::Frame { id: node, frame } if *node == id => Some(frame),
            _ => None,
        })
        .ok_or("missing frame")?;
    assert_eq!(
        [frame.origin.x.0, frame.size.width.0, frame.size.height.0],
        bounds
    );
    let follow = label == "＋ 关注";
    core.component_event(
        find(if follow { label } else { "Video Original" })?,
        EventKind::Press,
        &EventPayload::None,
    );
    let next = core.commit().ok_or("missing update")?;
    let expected = if follow {
        "已关注".to_owned()
    } else {
        label.replace("Original", "New")
    };
    let update = next.items.iter().find_map(|item| match item {
        MountItem::AccessibilityLabel { id, label } if *id == control => label.as_deref(),
        MountItem::ViewProps { id, props } if *id == control => {
            props.accessibility.label.as_deref()
        }
        _ => None,
    });
    assert_eq!(update, Some(expected.as_str()));
    if part == "progress" {
        assert!(next.items.iter().any(|item| {
            matches!(item, MountItem::Frame { id: node, frame }
                if *node == id && frame.size.width == px(240.))
        }));
    }
    Ok(())
}

#[test]
fn video_progress_clamps_and_title_updates() -> Result {
    check("Video Original", "progress", [0., 60., 2.])
}

#[test]
fn poster_keeps_portrait_artwork() -> Result {
    check("Poster Original", "poster", [0., 240., 320.])
}

#[test]
fn creator_keeps_avatar_and_changes_follow_action() -> Result {
    check("＋ 关注", "avatar", [0., 44., 44.])
}

#[test]
fn rail_has_one_gap_between_neighbors() -> Result {
    check("Rail Original", "second", [104., 96., 50.])
}

#[test]
fn row_keeps_thumbnail_beside_metadata() -> Result {
    check("Row Original", "thumb", [0., 96., 54.])
}
