use super::*;
use app_core::comments::{Emote, EmoteSize, Subject, SubjectKind};
use app_core::messages::{EmoteSource, NoticeActor, NoticeComment, NoticeSubject};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

#[test]
fn badge_is_limited_to_the_visible_notification_categories() {
    let counts = UnreadCounts {
        conversations: 4,
        ..Default::default()
    };
    assert_eq!(unread_total(counts), 0);
    assert_eq!(
        unread_total(UnreadCounts {
            reply: 2,
            mention: 5,
            ..counts
        }),
        7
    );
    for value in [
        UnreadCounts { reply: 1, ..counts },
        UnreadCounts {
            mention: 1,
            ..counts
        },
        UnreadCounts { like: 1, ..counts },
        UnreadCounts {
            system: 1,
            ..counts
        },
    ] {
        assert_eq!(unread_total(value), 1);
    }
}

fn reply() -> Notification {
    Notification {
        kind: NoticeKind::Reply,
        actors: vec![NoticeActor {
            name: "测试用户".into(),
            avatar: None,
        }],
        title: String::new(),
        content: "这是一条回复[测试包_开心]".into(),
        subject: NoticeSubject::Comment,
        quoted_reply: Some("原评论[测试包_点赞]".into()),
        comment: Some(NoticeComment {
            subject: Subject {
                kind: SubjectKind::Video,
                oid: NonZeroU64::MIN,
            },
            source: NonZeroU64::new(3).unwrap(),
            quoted: NonZeroU64::new(2),
        }),
        cover: None,
        system_segments: Vec::new(),
        target: None,
        timestamp: "2026-12-24 08:30".into(),
        likes: 0,
        muted: false,
        owner: std::num::NonZeroU64::MIN,
        id: Some(1),
        system_cursor: None,
    }
}

fn large_emote(token: &str) -> Emote {
    Emote {
        token: token.into(),
        label: token.into(),
        url: "https://i0.hdslb.com/bfs/emote/test.webp".into(),
        size: EmoteSize::Large,
    }
}

#[test]
fn reply_resolves_only_missing_emotes_and_reuses_them_across_pages() {
    let notice = reply();
    let comment = notice.comment.unwrap();
    let mut queue = NoticeEmoteQueue::default();
    let mut known = NoticeEmotes::default();
    queue.push(&notice);
    assert_eq!(queue.start(&known), Some(EmoteSource::Panel));
    queue.push(&notice);
    assert_eq!(queue.start(&known), None);
    queue.finish();
    known.insert(EmoteSource::Panel, vec![large_emote("[测试包_点赞]")]);
    assert_eq!(
        queue.start(&known),
        Some(EmoteSource::Comment(comment.subject, comment.source))
    );
    queue.finish();
    known.insert(
        EmoteSource::Comment(comment.subject, comment.source),
        vec![large_emote("[测试包_开心]")],
    );
    assert_eq!(queue.start(&known), None);
}

#[component]
fn Replies() -> impl IntoElement {
    let ctx = crate::policy::reactive_context(
        crate::policy::DeviceKind::Handheld,
        signal(false),
        Some(800.),
    );
    let rows = signal_with(vec![reply()], SignalEquals::Never);
    let emotes = signal(NoticeEmotes::default());
    view()
        .size_full()
        .child(text("加载表情").on_press(move || {
            let comment = reply().comment.unwrap();
            emotes.update(|map| {
                map.insert(
                    EmoteSource::Comment(comment.subject, comment.source),
                    vec![large_emote("[测试包_开心]"), large_emote("[测试包_点赞]")],
                )
            });
        }))
        .child(
            list(
                move || rows.with(Vec::len),
                move |at| {
                    view().child(dynamic(move || {
                        list_item(rows, at)
                            .map(|n| notification_card(ctx, n, emotes, || false, |_| {}))
                    }))
                },
            )
            .flex_1()
            .estimated_item_size(px(100.)),
        )
}

#[test]
fn narrow_list_renders_actor_message_and_quote() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<Replies>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(310.),
        height: px(500.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    for s in [
        "测试用户",
        "这是一条回复[测试包_开心]",
        "原评论[测试包_点赞]",
        "2026-12-24 08:30",
    ] {
        assert!(ui.shows(s), "{s}");
    }
    ui.press("text:加载表情")?;
    assert!(ui.shows("这是一条回复\u{fffc}"));
    assert!(ui.shows("原评论\u{fffc}"));
    for token in ["[测试包_开心]", "[测试包_点赞]"] {
        let layout = ui
            .screen()
            .layout(&format!("label:{token}"))?
            .ok_or(token)?;
        assert!(layout.bounds.size.width.0 > 28.);
    }
    Ok(())
}

#[component]
fn DmSystemChat() -> impl IntoElement {
    let draft = signal(String::new());
    let busy = signal(false);
    view()
        .size_full()
        .child(
            workspace::Bubble::<MessageTarget> {
                outgoing: false,
                system: true,
                name: None,
                timestamp: Some("12-27 12:29".into()),
                avatar: None,
                body: vec![RichRun::Plain(
                    "对方主动回复或关注你前，最多发送1条消息".into(),
                )],
                cover: None,
                image: None,
                hint: String::new(),
            }
            .render(|| 360., 14., |_| {}),
        )
        .child(workspace::composer(draft, busy, || {}))
}

#[test]
fn dm_chat_renders_system_notice_centered_without_outgoing_bubble() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<DmSystemChat>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(360.),
        height: px(500.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for("id:chat-system-notice")?;
    assert!(ui.screen().id("id:chat-bubble-outgoing").is_err());
    assert!(ui.screen().id("id:chat-bubble-incoming").is_err());
    assert!(ui.shows("对方主动回复或关注你前，最多发送1条消息"));
    ui.wait_for("id:message-input")?;
    Ok(())
}

#[component]
fn ShareAndContactsHost() -> impl IntoElement {
    crate::with_shell(|shell| {
        let mode = signal(0u8);
        let picked = signal(String::new());
        on_host_event("test.mode", move |ev| {
            mode.set(ev.as_u64().unwrap_or(0) as u8);
        });
        view()
            .size_full()
            .child(text(move || picked.get()).test_id("picked-contact"))
            .child(dynamic(move || match mode.get() {
                1 => Some(untracked(move || {
                    share_modal(
                        shell,
                        app_core::messages::ShareCard {
                            title: "测试视频标题".into(),
                            description: "视频简介".into(),
                            cover: None,
                            url: "https://www.bilibili.com/video/BV1xx411c7mD".into(),
                            source: app_core::messages::ShareSource::Video(
                                NonZeroU64::new(42).unwrap(),
                            ),
                        },
                        move || mode.set(0),
                        |_| {},
                    )
                })),
                2 => Some(untracked(move || {
                    share::contacts_sheet(
                        shell,
                        move || mode.set(0),
                        move |id, name| picked.set(format!("{}:{name}", id.uid())),
                    )
                })),
                _ => None,
            }))
    })
}

#[test]
fn share_modal_and_contacts_sheet_support_uid_selection_and_filters() -> Result<(), String> {
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = windowed_root::<ShareAndContactsHost>()
        .app_id("io.github.giligili.dm_share")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","test.mode"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(412.),
        height: px(840.),
    };
    cfg.support_dir = Some(private.path().join("runtime"));
    cfg.data_dir = Some(private.path().join("state"));
    cfg.host
        .send(
            "giligili.environment",
            serde_json::json!({"tv":false,"smallest_width_dp":412,"secure_storage":false,
                "files":crate::fixture_storage().join("files"),
                "cache":crate::fixture_storage().join("cache")}),
        )
        .map_err(|e| e.to_string())?;
    cfg.host.handle("giligili.codecs", |call| {
        call.resolve(serde_json::json!(["video/avc"]))
    });
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;

    ui.send_host_event("test.mode", serde_json::json!(1))?;
    ui.wait_for("id:share-dm-sheet")?;
    assert!(ui.shows("测试视频标题"));
    assert!(ui.shows("最近会话") && ui.shows("关注") && ui.shows("粉丝"));
    assert!(
        ui.screen()
            .accessibility_state("id:share-dm-send")?
            .disabled
    );
    ui.type_text("id:contacts-search-input", "4242")?;
    ui.wait_for("id:contacts-direct-uid")?;
    assert!(ui.shows("选择 UID 4242"));
    ui.press("id:contacts-direct-uid")?;
    ui.wait_for("text:发送给：UID 4242")?;
    ui.press("id:share-dm-cancel")?;
    assert!(ui.screen().id("id:share-dm-sheet").is_err());

    ui.send_host_event("test.mode", serde_json::json!(2))?;
    ui.wait_for("id:contacts-sheet")?;
    assert!(ui.shows("关注") && ui.shows("粉丝"));
    ui.type_text("id:contacts-search-input", "9527")?;
    ui.wait_for("id:contacts-direct-uid")?;
    assert!(ui.shows("私信 UID 9527"));
    ui.press("id:contacts-direct-uid")?;
    ui.wait_for("text:9527:UID 9527")?;
    Ok(())
}
