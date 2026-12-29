use super::*;
use app_core::messages::{NoticeActor, NoticeSubject};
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

#[component]
fn Replies() -> impl IntoElement {
    let ctx = crate::policy::reactive_context(
        crate::policy::DeviceKind::Handheld,
        signal(false),
        Some(800.),
    );
    let rows = signal_with(
        vec![Notification {
            kind: NoticeKind::Reply,
            actors: vec![NoticeActor {
                name: "测试用户".into(),
                avatar: None,
            }],
            title: String::new(),
            content: "这是一条回复".into(),
            subject: NoticeSubject::Comment,
            quoted_reply: Some("原评论".into()),
            cover: None,
            system_segments: Vec::new(),
            target: None,
            timestamp: "2026-12-24 08:30".into(),
            likes: 0,
            muted: false,
            owner: std::num::NonZeroU64::MIN,
            id: Some(1),
            system_cursor: None,
        }],
        SignalEquals::Never,
    );
    view().size_full().child(
        list(
            move || rows.with(Vec::len),
            move |at| {
                view().child(dynamic(move || {
                    list_item(rows, at).map(|n| {
                        notification_card(ctx, n, signal(messages::Emotes::new()), || false, |_| {})
                    })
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
    for s in ["测试用户", "这是一条回复", "原评论", "2026-12-24 08:30"] {
        assert!(ui.shows(s), "{s}");
    }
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
