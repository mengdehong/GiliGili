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

fn bounds(batch: &MountBatch, name: &str) -> Result<Bounds<Points>, String> {
    let target = node(batch, name).ok_or(name)?;
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::Frame { id, frame } if *id == target => Some(*frame),
            _ => None,
        })
        .ok_or_else(|| format!("missing frame for {name}"))
}

#[component]
fn DesktopFeed() -> impl IntoElement {
    let last = signal("");
    let send = move |action| last.set(action);
    let card = |count| d::Card {
        runs: vec![Run::Plain("正文".into())],
        pictures: (0..count)
            .map(|i| d::Photo {
                url: format!("https://example.org/{i}.jpg"),
                size: Some((1600, 900)),
                action: if i == 0 { "first" } else { "next" },
            })
            .collect(),
        open: Some("open"),
        ..Default::default()
    };
    let layout = d::Layout {
        mode: d::Mode::Grid,
        width: 584.,
        horizontal: true,
        selectable: true,
        ..Default::default()
    };
    let mut post = card(1);
    post.actions = d::reactions(
        d::Tool::new("3,233", "like"),
        true,
        d::Tool::new("7", "forward"),
        d::Tool::new("544", "comments"),
        false,
    )
    .into();
    post.topic = Some(("晒晒我的游戏皮肤".into(), "topic"));
    post.menu = vec![d::Tool::new("复制动态链接", "copy")];
    let quote = d::Card {
        original: Some(Box::new(card(2))),
        ..Default::default()
    };
    view()
        .w_full()
        .child(text(move || last.get()))
        .child(post.render("feed", layout, send))
        .child(card(2).render("pair", layout, send))
        .child(quote.render("quote", layout, send))
        .child(card(3).render(
            "space",
            d::Layout {
                mode: d::Mode::Feed,
                ..layout
            },
            send,
        ))
        .child(m::chat_composer(view().h(px(44.)), view(), Some((1., 1.))))
}

fn feed() -> Result<(Core<ApproxTextEngine>, MountBatch), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(584.),
            height: px(2200.),
        },
    );
    core.mount_root(&Root::of::<DesktopFeed>());
    let batch = core.commit().ok_or("feed")?;
    Ok((core, batch))
}

#[test]
fn desktop_photo_geometry_and_gallery_targets() -> Result<(), String> {
    let (mut core, batch) = feed()?;
    let single = bounds(&batch, "social-picture-feed-0")?.size;
    assert!(
        single.height.0 > 140. && (single.width.0 / single.height.0 - 16. / 9.).abs() < 0.02,
        "{single:?}"
    );
    for (name, size) in [
        ("pair-1", 126.),
        ("quote-original-0", 96.),
        ("space-2", 176.),
    ] {
        let cell = bounds(&batch, &format!("social-picture-{name}"))?.size;
        assert!(
            (cell.height.0 - size).abs() < 2. && (cell.width.0 - cell.height.0).abs() <= 1.,
            "{name} {cell:?}"
        );
    }
    assert!(shows(&batch, "+1"));
    assert!(shows(&batch, "# 晒晒我的游戏皮肤"));
    assert!(has_icon(&batch, "原动态", crate::icons::CHEVRON_RIGHT));
    assert!(batch.items.iter().any(|item| matches!(item, MountItem::Image {source: Some(source), ..} if &*source.uri == "https://example.org/1.jpg")));
    assert!(node(&batch, "social-picture-quote-original-1").is_none());
    for (id, result) in [
        ("social-picture-pair-1", "next"),
        ("social-picture-quote-original-0", "first"),
        ("原动态", "open"),
        ("话题 晒晒我的游戏皮肤", "topic"),
    ] {
        core.component_event(
            node(&batch, id).ok_or(id)?,
            EventKind::Press,
            &EventPayload::None,
        );
        assert!(shows(&core.commit().ok_or(id)?, result));
    }
    Ok(())
}

thread_local! {
    static SAMPLE_SVG: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

#[component]
fn SampleIcon() -> impl IntoElement {
    crate::icons::icon(SAMPLE_SVG.get(), 14., Rgba::default)
}

fn shape_ops(drawing: &nsh_core::canvas::Drawing) -> Vec<String> {
    drawing
        .ops
        .iter()
        .filter(|op| {
            matches!(
                op,
                nsh_core::canvas::CanvasOp::Path(_)
                    | nsh_core::canvas::CanvasOp::Fill(..)
                    | nsh_core::canvas::CanvasOp::Stroke(..)
            )
        })
        .map(|op| format!("{op:?}"))
        .collect()
}

fn has_icon(batch: &MountBatch, name: &str, svg: &'static str) -> bool {
    let Some(button) = node(batch, name) else {
        return false;
    };
    SAMPLE_SVG.set(svg);
    let mut sample = Core::new(
        ApproxTextEngine,
        Size {
            width: px(24.),
            height: px(24.),
        },
    );
    sample.mount_root(&Root::of::<SampleIcon>());
    let expected = sample.commit().and_then(|batch| {
        batch.items.into_iter().find_map(|item| match item {
            MountItem::Canvas { drawing, .. } => Some(shape_ops(&drawing)),
            _ => None,
        })
    });
    batch.items.iter().any(|item| {
        let MountItem::Insert { parent, child, .. } = item else {
            return false;
        };
        *parent == button
            && batch.items.iter().any(|icon| match icon {
                MountItem::Image {
                    id,
                    source: Some(source),
                    ..
                } => {
                    id == child
                        && source
                            .data
                            .as_ref()
                            .is_some_and(|data| data.bytes() == svg.as_bytes())
                }
                MountItem::Canvas { id, drawing } => {
                    id == child && expected.as_ref() == Some(&shape_ops(drawing))
                }
                _ => false,
            })
    })
}

#[test]
fn desktop_actions_keep_counts_and_targets_in_order() -> Result<(), String> {
    let (mut core, batch) = feed()?;
    let mut x = -1.;
    for (id, glyph, result) in [
        ("点赞 3,233", crate::icons::THUMB, "like"),
        ("转发 7", d::REPOST, "forward"),
        ("评论 544", d::COMMENT, "comments"),
        ("详情", crate::icons::CHEVRON_RIGHT, "open"),
    ] {
        assert!(has_icon(&batch, id, glyph), "{id}");
        let frame = bounds(&batch, id)?;
        assert!(frame.origin.x.0 > x, "{id} {frame:?}");
        x = frame.origin.x.0;
        core.component_event(
            node(&batch, id).ok_or(id)?,
            EventKind::Press,
            &EventPayload::None,
        );
        assert!(shows(&core.commit().ok_or(id)?, result));
    }
    assert!(x > 490.);
    let liked = node(&batch, "点赞 3,233").ok_or("like")?;
    assert!(batch.items.iter().any(|item| matches!(item,MountItem::ViewStyle{id, style} if *id == liked && style.background_color.0 != 0)));
    Ok(())
}

#[test]
fn desktop_chat_editor_has_a_filled_rounded_border() -> Result<(), String> {
    let (_, batch) = feed()?;
    let frame = node(&batch, "message-editor-frame").ok_or("composer frame")?;
    assert!(batch.items.iter().any(|i| matches!(i,MountItem::ViewStyle{id,style} if *id == frame
        && style.border_radius.0 >= 7. && style.borders.widths.top == px(1.) && style.background_color.0 != 0)));
    Ok(())
}

#[component]
fn MessageTabs() -> impl IntoElement {
    let result = signal(String::new());
    let style = computed(|| {
        let mut style = crate::tokens::ControlStyle::default();
        style.scale.tab_height = 28.;
        style.scale.icon = 16.;
        style
    });
    view()
        .w_full()
        .child(m::desktop_tabs(
            style.get_untracked(),
            Some(0),
            [0; 5],
            move |index| result.set(format!("tab {index}")),
        ))
        .child(m::desktop_toolbar(
            style.get_untracked(),
            false,
            ["contacts", "refresh", "settings"],
            move |action| result.set(action.to_owned()),
        ))
        .child(text(move || result.get()))
}

#[test]
fn desktop_message_tabs_align_icons_and_labels_on_one_row() -> Result<(), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(800.),
            height: px(100.),
        },
    );
    core.mount_root(&Root::of::<MessageTabs>());
    let batch = core.commit().ok_or("mount")?;
    for (label, icon) in [
        ("私信", m::PRIVATE),
        ("回复我的", crate::icons::CHAT),
        ("@ 我的", m::MENTION),
        ("收到的赞", m::HEART),
        ("系统通知", crate::icons::BELL),
        ("通讯录", m::GROUP),
        ("刷新", crate::icons::REFRESH),
        ("消息设置", crate::icons::SETTINGS),
    ] {
        assert!(has_icon(&batch, label, icon), "{label}");
    }
    let mut x = -1.;
    for (i, id) in [
        "notifications-inbox",
        "notifications-tab-0",
        "notifications-tab-1",
        "notifications-tab-2",
        "notifications-tab-3",
    ]
    .into_iter()
    .enumerate()
    {
        let frame = bounds(&batch, id)?;
        assert_eq!(frame.origin.y, px(0.));
        assert_eq!(frame.size.height, px(28.));
        assert!(frame.origin.x.0 > x);
        if i == 0 {
            assert_eq!(frame.origin.x, px(0.));
        }
        x = frame.origin.x.0;
        core.component_event(
            node(&batch, id).ok_or(id)?,
            EventKind::Press,
            &EventPayload::None,
        );
        assert!(shows(&core.commit().ok_or(id)?, &format!("tab {i}")));
    }
    Ok(())
}

#[component]
fn Sessions() -> impl IntoElement {
    let row = m::Conversation {
        name: "小林".into(),
        timestamp: "14:13".into(),
        ..Default::default()
    };
    view()
        .w_full()
        .child(row.desktop_row(1., Some("open"), &[d::Tool::new("置顶", "pin")], |_| {}))
        .child(
            m::Conversation { muted: true, ..row }
                .render(1.)
                .test_id("next-row"),
        )
}

#[test]
fn session_menu_is_quiet_and_dismisses_without_reflow() -> Result<(), String> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(320.),
            height: px(560.),
        },
    );
    core.mount_root(&Root::of::<Sessions>());
    let batch = core.commit().ok_or("mount")?;
    let trigger = node(&batch, "更多").ok_or("more")?;
    let next = node(&batch, "next-row").ok_or("second")?;
    assert!(!shows(&batch, "免打扰"));
    assert!(has_icon(&batch, "免打扰", crate::icons::MUTE));
    assert!(batch.items.iter().any(
        |i| matches!(i, MountItem::ViewStyle{id,style} if *id == trigger && style.opacity == 0.)
    ));
    core.component_event(
        node(&batch, "conversation-menu-row").ok_or("session")?,
        EventKind::MouseEnter,
        &EventPayload::None,
    );
    let hover = core.commit().ok_or("hover")?;
    assert!(hover.items.iter().any(
        |i| matches!(i,MountItem::ViewStyle{id,style} if *id == trigger && style.opacity == 1.)
    ));
    for dismiss in [EventKind::Cancel, EventKind::PressOutside] {
        core.component_event(trigger, EventKind::Press, &EventPayload::None);
        let opened = core.commit().ok_or("open")?;
        assert!(
            !opened
                .items
                .iter()
                .any(|i| matches!(i,MountItem::Frame{id,..} if *id == next))
        );
        let overlay = opened
            .items
            .iter()
            .find_map(|i| match i {
                MountItem::ViewProps { id, props } if props.overlay_anchor.is_some() => Some(*id),
                _ => None,
            })
            .ok_or("overlay")?;
        let item = node(&opened, "置顶").ok_or("pin")?;
        core.component_event(overlay, dismiss, &EventPayload::None);
        let closed = core.commit().ok_or("close")?;
        assert!(
            closed
                .items
                .iter()
                .any(|i| matches!(i,MountItem::Delete{id} if *id == item))
        );
    }
    Ok(())
}
