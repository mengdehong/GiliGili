use crate::{article as a, dynamics as d, messages as m, rich_text::Run};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, element::Root,
    prelude::*,
};

#[component]
fn Family() -> impl IntoElement {
    let result = signal(String::new());
    let send = move |s: &'static str| result.set(s.into());
    let original = d::Card {
        runs: vec![Run::Plain("正文".into()), Run::link("链接", "link")],
        pictures: (0..10)
            .map(|_| d::Photo {
                url: "cover".into(),
                size: None,
                action: "photo",
            })
            .collect(),
        media: vec![d::Media {
            kind: d::Kind::Video,
            title: "视频".into(),
            cover: Some("video".into()),
            summary: String::new(),
            meta: String::new(),
            badge: None,
            action: Some("video"),
        }],
        open: Some("original"),
        ..Default::default()
    };
    let card = d::Card {
        original: Some(Box::new(original)),
        ..Default::default()
    };
    view()
        .w_full()
        .child(text(move || result.get()))
        .child(card.render("42", d::Layout::default(), send))
        .child(
            m::Conversation {
                name: "私信".into(),
                unread: 108,
                ..Default::default()
            }
            .render(),
        )
        .child(
            m::Bubble {
                outgoing: true,
                body: vec![Run::Plain("消息".into())],
                timestamp: Some("10:02".into()),
                ..Default::default()
            }
            .render(|| 300., 14., send),
        )
        .child(
            m::Notice {
                heading: "提及".into(),
                body: vec![Run::link("目标", "target")],
                quote: vec![Run::Plain("引用".into())],
                ..Default::default()
            }
            .render(14., 46., send),
        )
        .child(
            a::Header {
                title: "专栏".into(),
                author: Some(("作者".into(), None)),
                ..Default::default()
            }
            .render(
                false,
                move || send("author"),
                Some(d::tools(&[d::Tool::new("关注", "follow")], send)),
            ),
        )
        .children(
            [
                a::Kind::Heading,
                a::Kind::Quote,
                a::Kind::Code,
                a::Kind::Paragraph,
            ]
            .into_iter()
            .map(move |kind| {
                a::paragraph(
                    kind,
                    vec![a::Span::new(Run::Plain(format!("{kind:?}")))],
                    || 16.,
                    send,
                )
            }),
        )
}

fn node(batch: &MountBatch, name: &str) -> Option<u32> {
    batch.items.iter().find_map(|item| match item {
        MountItem::ViewProps { id, props }
            if props.test_id.as_deref() == Some(name)
                || props.accessibility.label.as_deref() == Some(name) =>
        {
            Some(*id)
        }
        _ => None,
    })
}
fn shows(batch: &MountBatch, want: &str) -> bool {
    batch
        .items
        .iter()
        .any(|item| matches!(item,MountItem::Text{text,..} if text.text==want))
}
#[test]
fn forwarded_media_links_bubbles_notices_and_author_actions() -> Result<(), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(380.),
            height: px(3100.),
        },
    );
    core.mount_root(&Root::of::<Family>());
    let batch = core.commit().ok_or("mount")?;
    for want in [
        "正文链接",
        "视频",
        "99+",
        "消息",
        "10:02",
        "提及",
        "引用",
        "Heading",
        "Quote",
        "Code",
        "Paragraph",
    ] {
        assert!(shows(&batch, want), "{want}");
    }
    assert!(node(&batch, "social-picture-42-original-9").is_none());
    for (id, want) in [
        ("social-original-42", "original"),
        ("social-media-42-original", "video"),
        ("social-picture-42-original-8", "photo"),
        ("article-author", "author"),
        ("关注", "follow"),
    ] {
        core.component_event(
            node(&batch, id).ok_or(id)?,
            EventKind::Press,
            &EventPayload::None,
        );
        assert!(shows(&core.commit().ok_or(id)?, want), "{id}");
    }
    Ok(())
}
