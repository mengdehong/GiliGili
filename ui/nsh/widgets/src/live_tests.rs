use crate::{
    live::*,
    rich_text::Run,
    test_support::{has_text, node},
    tokens::ControlStyle,
};
use nsh_core::{ApproxTextEngine, Core, EventKind, EventPayload, element::Root, prelude::*};

#[component]
fn Fixture() -> impl IntoElement {
    let style = computed(ControlStyle::default);
    let followed = signal(false);
    let header = computed(move || Header {
        name: "主播甲".into(),
        follow: Follow::Available {
            following: followed.get(),
            busy: false,
        },
        ..Default::default()
    });
    view().size_full().child(dynamic(move || {
        anchor_bar(style, header.get(), move |a| {
            if a == Action::Follow {
                followed.set(true)
            }
        })
    }))
}

#[test]
fn follow_press_updates_anchor() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(420.),
            height: px(280.),
        },
    );
    core.mount_root(&Root::of::<Fixture>());
    let batch = core.commit().ok_or("initial render")?;
    assert!(batch.items.iter().any(|item| match item {
        nsh_core::MountItem::Text { text, .. } if text.text == "＋ 关注" =>
            text.spans.first().is_some_and(
                |span| span.style.color == crate::tokens::UiPalette::default().ink.to_packed()
            ),
        _ => false,
    }));
    let id = node(&batch, "＋ 关注").ok_or("follow")?;
    let before = core.measure(id).ok_or("follow bounds")?;
    core.component_event(id, EventKind::Press, &EventPayload::None);
    let update = core.commit().ok_or("update")?;
    assert!(has_text(&update, "已关注"));
    let following = node(&update, "已关注").or_else(|| {
        update.items.iter().find_map(|item| match item {
            nsh_core::MountItem::AccessibilityLabel { id, label }
                if label.as_deref() == Some("已关注") =>
            {
                Some(*id)
            }
            _ => None,
        })
    });
    let after = core
        .measure(following.ok_or("following")?)
        .ok_or("following bounds")?;
    assert_eq!(before.frame.size, after.frame.size);
    assert_eq!(before.page.x, after.page.x);
    Ok(())
}

#[test]
fn feed_preserves_badges_and_emotes_while_paused() {
    let row = Message {
        key: 1,
        sender: None,
        author: "小明".into(),
        medal: Some("星 3".into()),
        parts: vec![Run::Emote {
            label: "[花]".into(),
            source: "flower".into(),
            large: false,
        }],
    };
    let mut tail = Tail::default();
    let old = vec![std::sync::Arc::new(row)];
    let new = vec![std::sync::Arc::new(Message {
        key: 2,
        ..Default::default()
    })];
    tail.scroll(&old, 80.);
    tail.scroll(&new, 60.);
    let rows = tail.visible(|| new.clone(), Clone::clone);
    assert_eq!(rows[0].medal.as_deref(), Some("星 3"));
    assert_eq!(rows[0].parts[0].label(), "[花]");
    tail.latest();
    assert_eq!(tail.visible(|| new.clone(), Clone::clone)[0].key, 2);
    tail.scroll(&new, 20.);
    tail.scroll(&new, 1.);
    assert!(!tail.paused());
}

#[test]
fn only_consecutive_identical_messages_from_the_same_sender_are_grouped() {
    let row = |key, sender, body: &str| {
        std::sync::Arc::new(Message {
            key,
            sender: std::num::NonZeroU64::new(sender),
            author: "同名".into(),
            parts: vec![Run::Plain(body.into())],
            ..Default::default()
        })
    };
    let rows = [
        row(1, 7, "好"),
        row(2, 7, "好"),
        row(3, 8, "好"),
        row(4, 7, "好"),
        row(5, 7, "棒"),
        row(6, 0, "好"),
        row(7, 0, "好"),
    ];
    let groups: Vec<_> = grouped(&rows)
        .into_iter()
        .map(|(row, count)| (row.key, count))
        .collect();
    assert_eq!(groups, [(2, 2), (3, 1), (4, 1), (5, 1), (6, 1), (7, 1)]);
}

#[test]
fn ticker_selection_follows_identity_and_expires() {
    let a = Highlight {
        key: 1,
        price: 30,
        ..Default::default()
    };
    let b = Highlight {
        key: 2,
        price: 1000,
        ..Default::default()
    };
    assert_ne!(a.tint(), b.tint());
    let mut ticker = Ticker::default();
    ticker.select(1, true);
    assert_eq!(ticker.current(&[b.clone(), a]), Some((1, true)));
    assert_eq!(ticker.current(&[b]), Some((0, false)));
    assert_eq!(ticker.current(&[]), None);
    assert_eq!(countdown(61), "2 分");
    assert_eq!(countdown(0), "已结束");
}

#[test]
fn composer_respects_ime_and_send_gate() {
    let mut text = "看".to_owned();
    insert(&mut text, None, "[花]");
    assert_eq!(text, "看[花]");
    let mut mid = "我🎉看到了".to_owned();
    assert_eq!(insert(&mut mid, Some((4, 3)), "[花]"), 6);
    assert_eq!(mid, "我🎉[花]到了");
    assert!(Gate::Ready.can_send(&text, false));
    assert!(!Gate::Ready.can_send(&text, true));
    assert!(!Gate::Cooldown.can_send(&text, false));
    assert!(!Gate::Unavailable("登录".into()).can_send(&text, false));
    assert!(!Gate::Ready.can_send(" ", false));
}

#[test]
fn docking_requires_available_space() {
    assert_eq!(sidebar(1280., true), Some(396.8));
    assert_eq!(sidebar(819., true), None);
    assert_eq!(sidebar(1000., false), None);
}

#[component]
fn ChatFixture() -> impl IntoElement {
    let draft = crate::composer::Draft::new();
    let state = signal(Chat {
        rows: vec![std::sync::Arc::new(Message {
            key: 7,
            sender: None,
            author: "阿七".into(),
            medal: Some("星 7".into()),
            parts: vec![
                Run::Plain("早上好".into()),
                Run::Emote {
                    label: "[花]".into(),
                    source: "https://example.org/flower".into(),
                    large: false,
                },
            ],
        })],
        highlights: vec![Highlight {
            key: 42,
            price: 100,
            author: "甲".into(),
            text: "醒目留言正文".into(),
            seconds: 15,
        }],
        ..Default::default()
    });
    on_host_event("incoming", move |_| {
        state.update(|s| {
            s.rows = vec![std::sync::Arc::new(Message {
                key: 8,
                author: "新观众".into(),
                parts: vec![Run::Plain("新消息".into())],
                ..Default::default()
            })]
        })
    });
    let sent = signal(String::new());
    let selected_message = signal(String::new());
    view()
        .size_full()
        .child(text(move || sent.get()))
        .child(text(move || selected_message.get()))
        .child(chat_panel(
            computed(ControlStyle::default),
            computed(move || state.get()),
            draft,
            move |event| match event {
                Action::ToggleEmotes => state.update(|s| {
                    s.composer.emotes = Some(Data::Ready(vec![Emote {
                        label: "[花]".into(),
                        image: None,
                        action: EmoteAction::Insert,
                    }]))
                }),
                Action::Close => state.update(|s| s.composer.emotes = None),
                Action::Send(s) => {
                    sent.set(s);
                    state.update(|s| s.composer.gate = Gate::Cooldown)
                }
                Action::Message(key) => selected_message.set(format!("selected:{key}")),
                _ => {}
            },
        ))
}

#[test]
fn mounted_chat_expands_highlight_and_sends_emote_draft() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(350.),
            height: px(620.),
        },
    );
    core.mount_root(&Root::of::<ChatFixture>());
    let batch = core.commit().ok_or("initial render")?;
    assert!(!has_text(&batch, "星 7"));
    node(&batch, "[花]").ok_or("[花]")?;
    core.component_event(
        node(&batch, "live-super-chat").ok_or("live-super-chat")?,
        EventKind::Press,
        &EventPayload::None,
    );
    assert!(has_text(&core.commit().ok_or("expand")?, "醒目留言正文"));
    core.component_event(
        node(&batch, "live-input").ok_or("live-input")?,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "你好".into(),
            count: 1,
        },
    );
    let _ = core.commit();
    core.component_event(
        node(&batch, "live-emotes").ok_or("live-emotes")?,
        EventKind::Press,
        &EventPayload::None,
    );
    let picker = core.commit().ok_or("picker")?;
    core.component_event(
        node(&picker, "[花]").ok_or("[花]")?,
        EventKind::Press,
        &EventPayload::None,
    );
    let _ = core.commit();
    core.component_event(
        node(&batch, "live-send").ok_or("live-send")?,
        EventKind::Press,
        &EventPayload::None,
    );
    let posted = core.commit().ok_or("send")?;
    assert!(has_text(&posted, "你好[花]"));
    assert!(has_text(&posted, "已发送"));
    Ok(())
}

#[test]
fn scroll_away_freezes_rows_until_latest_is_pressed() -> Result<(), &'static str> {
    use nsh_core::PayloadValue;
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(340.),
            height: px(620.),
        },
    );
    core.mount_root(&Root::of::<ChatFixture>());
    let batch = core.commit().ok_or("chat")?;
    let size = |height| {
        PayloadValue::Size(Size {
            width: px(320.),
            height: px(height),
        })
    };
    core.component_event(
        node(&batch, "live-feed").ok_or("live-feed")?,
        EventKind::Scroll,
        &EventPayload::Map(vec![("size", size(420.)), ("contentSize", size(880.))]),
    );
    let paused = core.commit().ok_or("paused")?;
    let jump = node(&paused, "live-latest").ok_or("live-latest")?;
    core.host_event("incoming", &nsh_core::JsonValue::Null);
    assert!(
        core.commit()
            .is_none_or(|b| !has_text(&b, "新观众  新消息"))
    );
    core.component_event(jump, EventKind::Press, &EventPayload::None);
    assert!(has_text(&core.commit().ok_or("resumed")?, "新观众  新消息"));
    Ok(())
}

#[test]
fn short_chat_rests_above_the_composer() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(320.),
            height: px(780.),
        },
    );
    core.mount_root(&Root::of::<ChatFixture>());
    let batch = core.commit().ok_or("chat")?;
    let message = core
        .measure(node(&batch, "live-message").ok_or("live-message")?)
        .ok_or("message")?;
    let input = core
        .measure(node(&batch, "live-input").ok_or("live-input")?)
        .ok_or("composer")?;
    for id in ["live-send", "live-emotes"] {
        let button = core.measure(node(&batch, id).ok_or(id)?).ok_or(id)?;
        assert_eq!(input.page.y, button.page.y);
        assert_eq!(input.frame.size.height, button.frame.size.height);
    }
    let gap = (input.page.y - message.page.y - message.frame.size.height).0;
    assert!((0.0..40.).contains(&gap), "gap {gap}");
    assert!(node(&batch, "榜单").is_none());
    assert!(node(&batch, "简介").is_none());
    assert!(node(&batch, "在线").is_none());
    assert!(node(&batch, "公告").is_none());
    Ok(())
}

#[test]
fn anchor_bar_toggles_collapsible_details() -> Result<(), &'static str> {
    #[component]
    fn DetailsFixture() -> impl IntoElement {
        let style = computed(ControlStyle::default);
        let open = signal(false);
        view()
            .size_full()
            .child(dynamic(move || {
                anchor_bar(
                    style,
                    Header {
                        title: "直播标题".into(),
                        name: "主播甲".into(),
                        details_open: open.get(),
                        ..Default::default()
                    },
                    move |a| {
                        if a == Action::ToggleDetails {
                            open.update(|v| *v = !*v);
                        }
                    },
                )
            }))
            .child(when(open, move || {
                details_drawer(
                    style,
                    RoomInfo {
                        room: std::num::NonZeroU64::new(545068),
                        description: "房间简介内容".into(),
                        notice: None,
                    },
                    None,
                    |_| {},
                )
            }))
    }

    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(360.),
            height: px(620.),
        },
    );
    core.mount_root(&Root::of::<DetailsFixture>());
    let initial = core.commit().ok_or("initial")?;
    assert!(node(&initial, "live-details-drawer").is_none());
    assert!(has_text(&initial, "详情"));

    let expanded = crate::test_support::press(&mut core, &initial, "live-details-toggle")?;
    node(&expanded, "live-details-drawer").ok_or("live-details-drawer")?;
    assert!(has_text(&expanded, "收起"));
    assert!(has_text(&expanded, "房间简介内容"));
    Ok(())
}

#[test]
fn pressing_chat_row_emits_message_action() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(340.),
            height: px(620.),
        },
    );
    core.mount_root(&Root::of::<ChatFixture>());
    let batch = core.commit().ok_or("chat")?;
    let updated = crate::test_support::press(&mut core, &batch, "live-row-7")?;
    assert!(has_text(&updated, "selected:7"));
    Ok(())
}

#[test]
fn chat_feed_ring_buffer_shift_reuses_unchanged_rows() -> Result<(), &'static str> {
    #[component]
    fn RingBufferFixture() -> impl IntoElement {
        let draft = crate::composer::Draft::new();
        let make = |k: u64| {
            std::sync::Arc::new(Message {
                key: k,
                sender: std::num::NonZeroU64::new(100 + (k % 13)),
                author: format!("观众{k}"),
                medal: None,
                parts: vec![Run::Plain(format!("第 {k} 条消息"))],
            })
        };
        let state = signal(Chat {
            rows: (1..=128).map(make).collect(),
            ..Default::default()
        });
        let next = stored(129u64);
        on_host_event("batch", move |_| {
            let start = next.get();
            next.replace(start + 4);
            state.update(|chat| {
                let mut rows = chat.rows.clone();
                rows.drain(..4);
                rows.extend((start..start + 4).map(make));
                chat.rows = rows;
            });
        });
        view().size_full().child(chat_panel(
            computed(ControlStyle::default),
            computed(move || state.get()),
            draft,
            |_| {},
        ))
    }

    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(390.),
            height: px(500.),
        },
    );
    core.mount_root(&Root::of::<RingBufferFixture>());
    let _ = core.commit().ok_or("initial")?;
    let _ = core.commit();
    let before = core.work_counts();
    for _ in 0..20 {
        core.host_event("batch", &nsh_core::JsonValue::Null);
        let _ = core.commit();
    }
    let delta = core.work_counts().since(before);
    assert!(
        delta.text_prepares <= 120,
        "expected keyed reuse on ring-buffer shift, got text_prepares={}",
        delta.text_prepares
    );
    Ok(())
}
