use crate::{live::*, rich_text::Run, tokens::ControlStyle};
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountItem, element::Root, prelude::*,
};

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
    let id = batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.accessibility.label.as_deref() == Some("＋ 关注") =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or("follow")?;
    core.component_event(id, EventKind::Press, &EventPayload::None);
    assert!(
        core.commit()
            .ok_or("update")?
            .items
            .iter()
            .any(|item| matches!(item,MountItem::Text{text,..} if text.text=="已关注"))
    );
    Ok(())
}

#[test]
fn feed_preserves_badges_and_emotes_while_paused() {
    let row = Message {
        key: 1,
        author: "小明".into(),
        badges: vec![Badge::Medal("星 3".into(), true), Badge::Admin],
        parts: vec![Run::Emote {
            label: "[花]".into(),
            source: "flower".into(),
            large: false,
        }],
        ..Default::default()
    };
    let mut tail = Tail::default();
    let old = vec![std::sync::Arc::new(row)];
    let new = vec![std::sync::Arc::new(Message {
        key: 2,
        ..Default::default()
    })];
    tail.scroll(&old, 80.);
    tail.scroll(&new, 60.);
    let rows = tail.visible(&new);
    assert_eq!(rows[0].badges[0].label(), "星 3");
    assert_eq!(rows[0].parts[0].label(), "[花]");
    tail.latest();
    assert_eq!(tail.visible(&new)[0].key, 2);
    tail.scroll(&new, 20.);
    tail.scroll(&new, 1.);
    assert!(!tail.paused());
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
            author: "阿七".into(),
            badges: vec![Badge::Medal("星 7".into(), true)],
            parts: vec![
                Run::Plain("早上好".into()),
                Run::Emote {
                    label: "[花]".into(),
                    source: "https://example.org/flower".into(),
                    large: false,
                },
            ],
            ..Default::default()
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
    view()
        .size_full()
        .child(text(move || sent.get()))
        .child(chat_panel(
            computed(ControlStyle::default),
            computed(move || state.get()),
            draft,
            signal(String::new()),
            true,
            move |event| match event {
                Action::Toggle(Tool::Emotes) => state.update(|s| {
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
                Action::Tab(tab) => state.update(|s| s.tab = tab),
                _ => {}
            },
        ))
}

fn control(batch: &nsh_core::MountBatch, label: &'static str) -> Result<u32, &'static str> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props }
                if props.test_id.as_deref() == Some(label)
                    || props.accessibility.label.as_deref() == Some(label) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or(label)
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
    let has = |b: &nsh_core::MountBatch, s: &str| {
        b.items
            .iter()
            .any(|i| matches!(i,MountItem::Text{text,..} if text.text==s))
    };
    assert!(has(&batch, "星 7"));
    control(&batch, "[花]")?;
    core.component_event(
        control(&batch, "live-super-chat")?,
        EventKind::Press,
        &EventPayload::None,
    );
    assert!(has(&core.commit().ok_or("expand")?, "醒目留言正文"));
    core.component_event(
        control(&batch, "live-input")?,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "你好".into(),
            count: 1,
        },
    );
    let _ = core.commit();
    core.component_event(
        control(&batch, "live-emotes")?,
        EventKind::Press,
        &EventPayload::None,
    );
    let picker = core.commit().ok_or("picker")?;
    core.component_event(
        control(&picker, "[花]")?,
        EventKind::Press,
        &EventPayload::None,
    );
    let _ = core.commit();
    core.component_event(
        control(&batch, "live-send")?,
        EventKind::Press,
        &EventPayload::None,
    );
    let posted = core.commit().ok_or("send")?;
    assert!(has(&posted, "你好[花]"));
    assert!(has(&posted, "已发送"));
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
        control(&batch, "live-feed")?,
        EventKind::Scroll,
        &EventPayload::Map(vec![("size", size(420.)), ("contentSize", size(880.))]),
    );
    let paused = core.commit().ok_or("paused")?;
    let jump = control(&paused, "live-latest")?;
    let received = |b: &nsh_core::MountBatch| {
        b.items
            .iter()
            .any(|i| matches!(i,MountItem::Text{text,..} if text.text=="新消息"))
    };
    core.host_event("incoming", &nsh_core::JsonValue::Null);
    assert!(core.commit().is_none_or(|b| !received(&b)));
    core.component_event(jump, EventKind::Press, &EventPayload::None);
    assert!(received(&core.commit().ok_or("resumed")?));
    Ok(())
}

#[component]
fn RoomHeader() -> impl IntoElement {
    anchor_bar(
        computed(ControlStyle::default),
        Header {
            name: "哦呼w".into(),
            area: Some("燕云十六声".into()),
            popularity: Some("334.8万".into()),
            follow: Follow::Available {
                following: true,
                busy: false,
            },
            info: RoomInfo {
                room: std::num::NonZeroU64::new(2443291),
                ..Default::default()
            },
            like: Some("点赞".into()),
            share: true,
            ..Default::default()
        },
        |_| {},
    )
}

#[test]
fn desktop_anchor_groups_identity_and_room_metadata() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(990.),
            height: px(140.),
        },
    );
    core.mount_root(&Root::of::<RoomHeader>());
    let batch = core.commit().ok_or("header")?;
    let locate = |name: &'static str| {
        batch
            .items
            .iter()
            .find_map(|i| match i {
                MountItem::Text { id, text, .. } if text.text.contains(name) => core.measure(*id),
                _ => None,
            })
            .ok_or(name)
    };
    let anchor = locate("主播")?;
    let follow = locate("已关注")?;
    assert!(anchor.page.x < follow.page.x && follow.page.x < px(250.));
    assert!(locate("房间 2443291")?.page.y > follow.page.y);
    assert!(locate("334.8万 人气")?.page.y > follow.page.y);
    assert!(locate("点赞")?.page.x > px(700.));
    control(&batch, "分享")?;
    control(&batch, "更多操作")?;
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
        .measure(control(&batch, "live-message")?)
        .ok_or("message")?;
    let input = core
        .measure(control(&batch, "live-input")?)
        .ok_or("composer")?;
    let gap = (input.page.y - message.page.y - message.frame.size.height).0;
    assert!((0.0..40.).contains(&gap), "gap {gap}");
    control(&batch, "回到底部")?;
    assert!(control(&batch, "在线").is_err() && control(&batch, "公告").is_err());
    Ok(())
}

#[component]
fn RelatedFixture() -> impl IntoElement {
    let mut style = ControlStyle::default();
    style.typography.body = 14.;
    let cards = (1..=4)
        .filter_map(std::num::NonZeroU64::new)
        .map(|id| RoomCard {
            id,
            title: format!("直播 {id}"),
            streamer: format!("主播 {id}"),
            online: Some("5.8万".into()),
            cover: None,
        })
        .collect();
    view().w_full().child(related_strip(
        computed(move || style),
        Related {
            available_height: Some(176),
            window_actions: true,
            nearby: "同分区热门".into(),
            cards,
            ..Default::default()
        },
        |_| {},
    ))
}

#[test]
fn related_strip_keeps_badges_and_captions_in_view() -> Result<(), &'static str> {
    let mut core = Core::new(
        ApproxTextEngine,
        Size {
            width: px(992.),
            height: px(176.),
        },
    );
    core.mount_root(&Root::of::<RelatedFixture>());
    let batch = core.commit().ok_or("strip")?;
    let mut badges = 0;
    let mut captions = 0;
    for item in &batch.items {
        if let MountItem::Text { id, text, .. } = item {
            let frame = core.measure(*id).ok_or("label")?;
            if text.text == "5.8万 人气" {
                badges += 1;
                assert!(frame.page.x + frame.frame.size.width > px(248. * badges as f32 - 18.));
            } else if text.text.starts_with("主播 ") {
                captions += 1;
                assert!(frame.page.y + frame.frame.size.height <= px(176.));
            } else if text.text == "同分区热门" {
                assert!(frame.page.x < px(12.));
            }
        }
    }
    assert_eq!((badges, captions), (4, 4));
    Ok(())
}
