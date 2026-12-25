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
                pinned: true,
                muted: true,
                ..Default::default()
            }
            .render(1.),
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
                1.,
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

#[test]
fn conversation_controls_reflect_current_state() {
    use m::SessionAction::*;
    assert_eq!(
        m::session_actions(true, false, true),
        vec![
            ("标记已读", Read),
            ("取消置顶", Pin(false)),
            ("设为免打扰", Mute(true)),
            ("删除会话", Delete)
        ]
    );
    assert!(
        !m::session_actions(false, true, false)
            .iter()
            .any(|(_, a)| matches!(a, Mute(_)))
    );
}

#[component]
fn Compose() -> impl IntoElement {
    let draft = crate::composer::Draft::new();
    let status = signal(String::new());
    let send =
        move |value: &'static str| status.set(format!("{value} {}", draft.text.get_untracked()));
    view()
        .w_full()
        .child(text(move || status.get()))
        .child(d::composer(
            d::editor(draft, || false),
            d::photos(
                "draft",
                &[d::Photo {
                    url: "draft".into(),
                    size: None,
                    action: "preview",
                }],
                send,
            ),
            &[
                d::Tool::new("表情", "emoji"),
                d::Tool::new("话题", "topic"),
                d::Tool::new("仅自己可见", "visibility"),
            ],
            d::Tool::new("发布", "publish"),
            send,
        ))
}

#[test]
fn multiline_composer_dispatches_draft_tools_and_publication() -> Result<(), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(390.),
            height: px(1000.),
        },
    );
    core.mount_root(&Root::of::<Compose>());
    let batch = core.commit().ok_or("mount")?;
    core.component_event(
        node(&batch, "dynamic-editor-body").ok_or("field")?,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "第一行\n第二行".into(),
            count: 1,
        },
    );
    let _ = core.commit();
    for (label, event) in [
        ("表情", "emoji"),
        ("话题", "topic"),
        ("仅自己可见", "visibility"),
        ("social-picture-draft-0", "preview"),
        ("发布", "publish"),
    ] {
        core.component_event(
            node(&batch, label).ok_or(label)?,
            EventKind::Press,
            &EventPayload::None,
        );
        assert!(shows(
            &core.commit().ok_or(label)?,
            &format!("{event} 第一行\n第二行")
        ));
    }
    Ok(())
}

#[component]
fn Actions() -> impl IntoElement {
    let last = signal(String::new());
    let send = move |action: &'static str| last.set(action.into());
    let row = m::Conversation {
        name: "小林".into(),
        unread: 5,
        ..Default::default()
    };
    let choices = m::session_actions(false, true, true)
        .into_iter()
        .map(|(label, op)| {
            let event = match op {
                m::SessionAction::Read => "read",
                m::SessionAction::Pin(_) => "pin",
                m::SessionAction::Mute(_) => "mute",
                m::SessionAction::Delete => "delete",
            };
            d::Tool::new(label, event)
        })
        .collect::<Vec<_>>();
    view()
        .w_full()
        .child(text(move || last.get()))
        .child(d::menu(row.render(1.), &choices, send))
        .child(
            m::Notice {
                heading: "系统消息".into(),
                system: true,
                body: vec![Run::link("查看详情", "jump")],
                actions: vec![d::Tool::new("删除通知", "remove")],
                ..Default::default()
            }
            .render(14., 48., send),
        )
        .child(
            m::Bubble {
                heading: "消息助手".into(),
                details: vec![("分组".into(), "通知".into())],
                actions: vec![d::Tool::new("打开助手", "assistant")],
                ..Default::default()
            }
            .render(|| 320., 14., send),
        )
        .child(a::actions(
            &[
                a::Action::Coin.tool(None, false, "coin"),
                a::Action::Comments.tool(Some("6".into()), false, "comments"),
            ],
            send,
        ))
        .child(a::media(
            8,
            "视频".into(),
            None,
            false,
            || false,
            move || send("video"),
        ))
}

#[test]
fn menu_and_notification_commands_keep_their_targets() -> Result<(), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(380.),
            height: px(980.),
        },
    );
    core.mount_root(&Root::of::<Actions>());
    let batch = core.commit().ok_or("mount")?;
    let press = |core: &mut Core<ApproxTextEngine>, node| {
        core.component_event(node, EventKind::Press, &EventPayload::None)
    };
    for (id, want) in [
        ("置顶", "pin"),
        ("取消免打扰", "mute"),
        ("删除会话", "delete"),
    ] {
        press(&mut core, node(&batch, "更多").ok_or("menu")?);
        let menu = core.commit().ok_or("menu")?;
        press(&mut core, node(&menu, id).ok_or(id)?);
        assert!(shows(&core.commit().ok_or(id)?, want));
    }
    let link = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Text { text, .. } => text.links.first().map(|l| l.node),
            _ => None,
        })
        .ok_or("target")?;
    press(&mut core, link);
    assert!(shows(&core.commit().ok_or("target")?, "jump"));
    for (id, want) in [
        ("删除通知", "remove"),
        ("打开助手", "assistant"),
        ("article-coin", "coin"),
        ("article-comments", "comments"),
        ("post-media-8", "video"),
    ] {
        press(&mut core, node(&batch, id).ok_or(id)?);
        assert!(shows(&core.commit().ok_or(id)?, want), "{id}");
    }
    Ok(())
}
