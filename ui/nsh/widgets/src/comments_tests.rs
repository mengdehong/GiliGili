use crate::{
    comments::*,
    composer,
    rich_text::{self, Run},
    test_support::{has_text, node},
    tokens::ControlStyle,
};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountItem, element::Root, prelude::*,
};

#[test]
fn topic_and_article_boundaries_keep_surrounding_text() {
    let runs = rich_text::references("看 #Rust# cv42 cv0 acv12 cv3a", |s| Some(s.to_owned()));
    assert_eq!(
        runs.iter().filter_map(Run::action).collect::<Vec<_>>(),
        ["#Rust#", "cv42"]
    );
    assert_eq!(
        runs.iter().map(Run::label).collect::<String>(),
        "看 #Rust# cv42 cv0 acv12 cv3a"
    );
}

#[test]
fn attachments_fit_without_dividing_by_zero() {
    assert_eq!(thumbnail_size(false, None, 84.), (84., 84.));
    assert_eq!(thumbnail_size(true, Some((0, 0)), 84.), (180., 180.));
    assert_eq!(thumbnail_size(true, Some((4, 1)), 84.).0, 256.);
    assert_eq!(thumbnail_size(true, Some((1, 4)), 84.), (148., 220.));
}

#[component]
fn Fixture() -> impl IntoElement {
    let ctx = computed(ControlStyle::default);
    let event = signal(String::new());
    let draft = composer::Draft::new();
    let target = signal(Some("Ada".to_owned()));
    let runs = vec![
        Run::Plain("你好".into()),
        Run::Emote {
            source: "https://example.org/a".into(),
            label: "[赞]".into(),
            large: false,
        },
        Run::link("1:30", 90u64),
    ];
    let body = rich_text::paragraph(runs, 14., true, move |seconds| {
        event.set(seconds.to_string())
    });
    let card = Card::new("7", "Ada", body)
        .action(Action::Like, "1", false)
        .action(Action::Thread, "2", false);
    view()
        .w_full()
        .child(text(move || event.get()))
        .child(card.render(
            ctx,
            || false,
            |_| false,
            move |a| event.set(format!("{a:?}")),
        ))
        .child(composer::Composer::new(draft, "写回复…").render(
            move || target.get(),
            || false,
            move |e| match e {
                composer::Event::CancelReply => target.set(None),
                composer::Event::Submit(value) => event.set(value),
                composer::Event::Change => {}
            },
        ))
}

#[test]
fn rich_body_thread_and_draft_are_interactive() -> Result<(), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(320.),
            height: px(900.),
        },
    );
    core.mount_root(&Root::of::<Fixture>());
    let batch = core.commit().ok_or("empty fixture")?;
    assert!(has_text(&batch, "你好\u{fffc}1:30"));
    let link = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Text { text, .. } => text.links.first().map(|l| l.node),
            _ => None,
        })
        .ok_or("missing seek link")?;
    core.component_event(link, EventKind::Press, &EventPayload::None);
    assert!(has_text(&core.commit().ok_or("seek")?, "90"));
    let field = node(&batch, "comment-input").ok_or("comment-input")?;
    let send = node(&batch, "comment-send").ok_or("comment-send")?;
    core.component_event(
        field,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "你好".to_owned(),
            count: 1,
        },
    );
    let _ = core.commit();
    core.component_event(send, EventKind::Press, &EventPayload::None);
    assert!(has_text(&core.commit().ok_or("submit")?, "你好"));
    node(&batch, "[赞]").ok_or("[赞]")?;
    let like = node(&batch, "comment-like-7").ok_or("comment-like-7")?;
    let replies = node(&batch, "comment-thread-7").ok_or("comment-thread-7")?;
    let frame = |node| {
        batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Frame { id, frame } if *id == node => Some(*frame),
                _ => None,
            })
            .ok_or("frame")
    };
    assert!(has_text(&batch, "查看 2 条回复"));
    assert!(node(&batch, "comment-reply-7").is_none());
    assert!(frame(like)?.size.width.0 > 0. && frame(replies)?.size.width.0 > 0.);
    for (name, result) in [("comment-like-7", "Like"), ("comment-thread-7", "Thread")] {
        core.component_event(
            node(&batch, name).ok_or(name)?,
            EventKind::Press,
            &EventPayload::None,
        );
        assert!(has_text(&core.commit().ok_or(name)?, result), "{name}");
    }
    core.component_event(
        node(&batch, "取消回复").ok_or("取消回复")?,
        EventKind::Press,
        &EventPayload::None,
    );
    assert!(core.commit().is_some());
    Ok(())
}

#[component]
fn PhoneComments() -> impl IntoElement {
    let ctx = computed(|| ControlStyle {
        layout: crate::tokens::ControlLayout::Phone,
        ..ControlStyle::default()
    });
    view()
        .w_full()
        .children(["", "1", "1234"].into_iter().map(move |count| {
            Card::new(count, "Ada", text("你好"))
                .action(Action::Like, count, false)
                .action(Action::Reply, "", false)
                .render(ctx, || false, |_| false, |_| {})
        }))
}

#[test]
fn phone_like_icon_starts_at_content_edge() -> Result<(), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(320.),
            height: px(900.),
        },
    );
    core.mount_root(&Root::of::<PhoneComments>());
    let batch = core.commit().ok_or("empty")?;
    let frame = |node| {
        batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Frame { id, frame } if *id == node => Some(*frame),
                _ => None,
            })
            .ok_or("frame")
    };
    for count in ["", "1", "1234"] {
        let like = node(&batch, &format!("comment-like-{count}")).ok_or("like")?;
        let icon = batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Insert { parent, child, .. } if *parent == like => Some(*child),
                _ => None,
            })
            .ok_or("icon")?;
        assert!(frame(like)?.size.width >= px(40.));
        assert_eq!(frame(like)?.origin.x + frame(icon)?.origin.x, px(0.));
    }
    Ok(())
}
