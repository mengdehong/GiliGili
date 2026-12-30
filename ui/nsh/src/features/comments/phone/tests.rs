use super::*;
use app_core::{
    VideoDetail,
    comments::{Author, Emote, EmoteSize, ReplyPreview},
    links::Bvid,
};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use std::{num::NonZeroU64, time::Duration};

pub(in crate::features::comments) fn video() -> VideoDetail {
    VideoDetail {
        bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
        aid: Some(NonZeroU64::MIN),
        title: String::new(),
        owner: String::new(),
        owner_id: Some(NonZeroU64::MIN),
        owner_avatar: None,
        published_at: None,
        stats: None,
        staff: vec![],
        supporter: Default::default(),
        warning: None,
        description: String::new(),
        cover: None,
        collection: None,
        interactive: false,
        redirected_episode: None,
        parts: vec![],
        playback: Ok(()),
    }
}
pub(in crate::features::comments) fn item() -> Comment {
    let emotes: std::collections::BTreeMap<_, _> = [(
        "[赞]".into(),
        Emote {
            token: "[赞]".into(),
            label: "赞".into(),
            url: "https://i0.hdslb.com/bfs/emote/test.png".into(),
            size: EmoteSize::Small,
        },
    )]
    .into();
    Comment {
        id: NonZeroU64::MIN,
        root: None,
        parent: None,
        author: Author {
            id: Some(NonZeroU64::MIN),
            name: "用户".repeat(32),
            ..Default::default()
        },
        message: "通栏评论正文[赞]".into(),
        posted_at: 1,
        ip_location: None,
        likes: 0,
        vote: Vote::None,
        reply_count: 9,
        previews: vec![ReplyPreview {
            id: NonZeroU64::new(2).unwrap(),
            author_id: None,
            author: "用户".into(),
            message: "一条预览[赞]".into(),
            likes: 0,
            emotes: emotes.clone(),
        }],
        pictures: vec![],
        emotes,
        mentions: Default::default(),
        links: Default::default(),
        folded: false,
        pin: None,
        author_liked: false,
        author_replied: false,
        commercial: false,
    }
}

impl Discussion {
    pub(in crate::features) fn test_fill_comments(self, count: u64) {
        self.request.cancel();
        self.rows.set(
            (1..=count)
                .filter_map(NonZeroU64::new)
                .map(|id| Arc::new(Comment { id, ..item() }))
                .collect(),
        );
    }
}

#[component]
fn Fixture() -> impl IntoElement {
    with_shell(|shell| {
        let video = video();
        let topic = Topic::phone_video(&video).unwrap();
        let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
        let selected = signal("准备");
        let d = d.with_sharing(&video, signal(std::num::NonZeroU32::MIN), move |index| {
            if index == 0 {
                selected.set("当前主评论");
            }
        });
        let panel = element_ref();
        on_host_event("giligili.empty", move |_| {
            let mut blank = item();
            blank.message = "   ".into();
            d.rows.set(vec![Arc::new(blank)]);
        });
        crate::host::on_event(crate::host::KEY, move |key| {
            if let Some(key) = key.as_str()
                && !d.links.key(key)
                && key == "menu"
            {
                d.more_at(0, move || selected.set("打开回复"));
            }
        });
        on_host_event("giligili.testLatest", move |_| {
            d.sort.set(Sort::New);
            let mut row = item();
            row.previews.clear();
            row.message = "长评论".repeat(100);
            d.rows.set(vec![Arc::new(row)]);
        });
        on_host_event("giligili.testFold", move |value| {
            d.display.with(|display| display.prefs.fold_lines = 5);
            let mut row = item();
            row.message = value.as_str().unwrap().to_owned();
            row.previews.clear();
            row.reply_count = 0;
            d.rows.set(vec![Arc::new(row)]);
        });
        on_host_event("giligili.testAnchor", move |_| {
            let mut row = item();
            row.previews.clear();
            row.reply_count = 0;
            d.anchor.replace(Some(CommentAnchor {
                id: NonZeroU64::new(2).unwrap(),
                root: Some(row.id),
            }));
            d.rows.set(vec![Arc::new(row)]);
        });
        on_host_event("giligili.testSent", move |_| {
            d.changed(&nsh_client::replies::Change::Posted {
                row: Some(Box::new(item())),
                root: None,
            });
        });
        shell.load(
            Task::new(),
            Priority::Interactive,
            move |app| topic.bind(app, None),
            move |result| {
                d.bound.set(Some(result.unwrap()));
                d.total.set(Some(12000));
                d.rows.set(vec![Arc::new(item())]);
            },
        );
        view()
            .size_full()
            .child(text(move || d.title("评论")))
            .child(text(move || selected.get()))
            .child(
                view()
                    .test_id("switch-account")
                    .h(px(40.))
                    .on_press(move || {
                        d.bound.set(None);
                        shell.identity_epoch.set(1);
                    })
                    .child(text("切换账号")),
            )
            .child(d.toolbar(
                || None,
                move |tool| {
                    d.activate(tool, panel);
                },
            ))
            .child(d.phone_view(
                panel,
                |_| false,
                move |_| selected.set("打开回复"),
                move || selected.set("登录"),
            ))
            .child(d.replies(panel))
            .child(d.links.layer())
    })
}

fn comments_ui(
    width: u16,
    clipboard: bool,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<Fixture>().capabilities_json(
        r#"{"clipboard":true,"host":["giligili.key","giligili.environment","giligili.getEnvironment","giligili.codecs"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.environment.clipboard_write_result = true;
    cfg.viewport = Size {
        width: px(f32::from(width)),
        height: px(660.),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": false,
                "clipboard": clipboard,
                "smallest_width_dp": width,
                "secure_storage": false,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )
        .map_err(|_| "launch")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for_within("id:comment-thread-1", Duration::from_secs(5))?;
    Ok((private, ui))
}

#[test]
fn comment_expands_only_when_the_line_limit_hides_text() -> Result<(), String> {
    let (_dir, mut ui) = comments_ui(390, false)?;
    let toggle = "id:comment-expand-1";
    for body in ["一\n二\n三\n四", "一\n二\n三\n四\n五"] {
        ui.send_host_event("giligili.testFold", json!(body))?;
        assert!(ui.shows(body));
        assert!(ui.screen().id(toggle).is_err(), "{body}");
    }
    let body = "一\n二\n三\n四\n五\n六";
    ui.send_host_event("giligili.testFold", json!(body))?;
    ui.wait_for(toggle)?;
    let height = |ui: &Headless| {
        ui.screen()
            .layout(&format!("text:{body}"))
            .unwrap()
            .unwrap()
            .bounds
            .size
            .height
    };
    let collapsed = height(&ui);
    ui.press(toggle)?;
    ui.wait_for("text:收起")?;
    assert!(height(&ui) > collapsed);
    ui.press(toggle)?;
    assert_eq!(height(&ui), collapsed);

    let wrapped = format!("一\n二\n三\n四\n{}", "字".repeat(32));
    ui.send_host_event("giligili.testFold", json!(wrapped))?;
    for width in [640., 280., 640.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(660.),
        })?;
        assert!(ui.shows(&wrapped));
        assert_eq!(ui.screen().id(toggle).is_ok(), width == 280.);
    }
    Ok(())
}

#[test]
fn phone_keeps_the_thread_reachable_for_a_linked_reply_with_zero_count() -> Result<(), String> {
    let (_dir, mut ui) = comments_ui(390, false)?;
    ui.send_host_event("giligili.testAnchor", json!(true))?;
    assert!(ui.shows("查看回复"));
    ui.press("text:通栏评论正文\u{fffc}")?;
    assert!(ui.shows("打开回复"));
    Ok(())
}

#[test]
fn tablet_shares_raw_long_comments_only_when_available() -> Result<(), String> {
    for (width, clipboard) in [(320, true), (820, false)] {
        let (_dir, mut ui) = comments_ui(width, clipboard)?;
        ui.press("id:comment-more-1")?;
        ui.wait_for("text:查看回复")?;
        assert!(!ui.shows("复制整条评论") && !ui.shows("复制评论链接"));
    }
    let (_dir, mut ui) = comments_ui(820, true)?;
    ui.send_host_event("giligili.testLatest", json!(true))?;
    ui.press("id:comment-more-1")?;
    ui.press("text:复制整条评论")?;
    assert_eq!(ui.screen().clipboard(), Some("长评论".repeat(100).as_str()));
    ui.engine().control().dispatch_event(
        nsh_core::ROOT_ID,
        nsh_core::EventKind::ClipboardWrite,
        nsh_core::EventPayload::Map(vec![("written", nsh_core::PayloadValue::Bool(false))]),
    );
    ui.wait_for("text:复制失败")?;
    assert!(ui.shows("当前主评论"));
    ui.send_host_event("giligili.empty", json!(true))?;
    ui.send_host_event("giligili.key", json!("menu"))?;
    ui.wait_for("text:复制评论链接")?;
    assert!(!ui.shows("复制整条评论"));
    ui.press("text:复制评论链接")?;
    assert_eq!(
        ui.screen().clipboard(),
        Some("https://www.bilibili.com/video/BV1B7411m7LV?comment_on=1&comment_root_id=1")
    );
    Ok(())
}

#[test]
fn phone_comments_keep_guest_actions_local_and_reset_draft_on_account_change() -> Result<(), String>
{
    let (_dir, mut ui) = comments_ui(320, false)?;
    assert_eq!(ui.screen().count("label:[赞]")?, 2);
    for text in [
        "热门",
        "最新",
        "评论 · 1.2万",
        "UP",
        "通栏评论正文\u{fffc}",
        "用户：一条预览\u{fffc}",
        "查看 9 条回复",
    ] {
        assert!(ui.shows(text), "{text}");
    }
    assert!(ui.shows("1.2万"));
    assert!(!ui.shows("热门评论 · 1.2万"));
    assert!(ui.screen().id("id:comment-mine").is_err());
    assert!(!ui.shows("0 赞"));
    for id in [
        "id:comment-sort-new",
        "id:comment-refresh",
        "id:comment-thread-1",
        "id:comment-previews-1",
        "id:comment-like-1",
        "id:comment-dislike-1",
        "id:comment-reply-1",
        "id:comment-more-1",
        "id:comment-input",
    ] {
        let layout = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!layout.hidden && !layout.clipped, "{id}");
    }
    let refresh = ui.screen().layout("id:comment-refresh")?.unwrap().bounds;
    let sort = ui.screen().layout("id:comment-sort-new")?.unwrap().bounds;
    assert_eq!(refresh.size.height.0, 30.);
    assert_eq!(refresh.size.height.0, sort.size.height.0 + 4.);
    let like = ui.screen().layout("id:comment-like-1")?.unwrap().bounds;
    let dislike = ui.screen().layout("id:comment-dislike-1")?.unwrap().bounds;
    let reply = ui.screen().layout("id:comment-reply-1")?.unwrap().bounds;
    let more = ui.screen().layout("id:comment-more-1")?.unwrap().bounds;
    let thread = ui.screen().layout("id:comment-thread-1")?.unwrap().bounds;
    assert!(more.origin.y.0 < like.origin.y.0);
    assert!(like.origin.x.0 < dislike.origin.x.0 && dislike.origin.x.0 < reply.origin.x.0);
    assert!(thread.origin.y.0 > like.origin.y.0);
    assert!(ui.screen().id("label:查看 9 条回复").is_ok());
    assert!(!ui.shows("共 9 条回复"));
    let field = ui.screen().layout("id:comment-input")?.unwrap().bounds;
    let send = ui.screen().layout("id:comment-send")?.unwrap().bounds;
    assert!(field.origin.x.0 + field.size.width.0 <= send.origin.x.0);
    assert!((field.origin.y.0 - send.origin.y.0).abs() < 3.);
    assert!(ui.screen().accessibility_state("id:comment-send")?.disabled);
    ui.press("id:comment-thread-1")?;
    assert!(ui.shows("打开回复"));
    ui.press("id:comment-like-1")?;
    assert!(ui.shows("登录"));
    assert!(
        !ui.screen()
            .accessibility_state("id:comment-like-1")?
            .selected
    );
    ui.send_host_event("giligili.testLatest", json!(true))?;
    assert!(ui.shows("1.2万"));
    assert!(!ui.shows("最新评论 · 1.2万"));
    assert!(ui.shows("评论 · 1.2万"));
    assert!(ui.screen().id("label:查看 9 条回复").is_ok());
    let expand = ui.screen().layout("id:comment-expand-1")?.unwrap().bounds;
    assert!(expand.size.height.0 <= 24.);
    assert_eq!(
        ui.screen()
            .accessibility_state("id:comment-expand-1")?
            .expanded,
        Some(false)
    );
    ui.press("id:comment-expand-1")?;
    assert!(ui.shows("收起"));
    assert_eq!(
        ui.screen()
            .accessibility_state("id:comment-expand-1")?
            .expanded,
        Some(true)
    );
    ui.press("id:comment-expand-1")?;
    assert!(ui.shows("展开全文"));
    assert_eq!(
        ui.screen()
            .accessibility_state("id:comment-expand-1")?
            .expanded,
        Some(false)
    );
    ui.type_text("id:comment-input", "草稿")?;
    assert!(!ui.screen().accessibility_state("id:comment-send")?.disabled);
    ui.send_host_event("giligili.testSent", json!(true))?;
    let mine = ui.screen().layout("id:comment-mine")?.ok_or("mine")?;
    assert!(!mine.hidden && !mine.clipped);
    ui.press("id:switch-account")?;
    assert!(ui.screen().id("id:comment-mine").is_err());
    assert!(ui.screen().accessibility_state("id:comment-send")?.disabled);
    Ok(())
}

#[test]
fn reply_context_stays_on_one_line_and_respects_folded_comments() {
    let mut row = item();
    row.message = " 第一行\n第二行 ".into();
    assert_eq!(super::composer::reply_excerpt(&row), "第一行 第二行");
    row.folded = true;
    assert_eq!(super::composer::reply_excerpt(&row), "评论已折叠");
    row.folded = false;
    row.message.clear();
    row.pictures.push(app_core::comments::Picture {
        url: String::new(),
        width: 1,
        height: 1,
        motion: None,
    });
    assert_eq!(super::composer::reply_excerpt(&row), "[图片]");
}

#[test]
fn timestamps_are_relative_and_never_negative() {
    assert_eq!(relative(0, 123), "");
    assert_eq!(relative(200, 123), "刚刚");
    assert_eq!(relative(100, 160), "1分钟前");
    assert_eq!(relative(100, 3700), "1小时前");
    assert_eq!(relative(100, 86500), "1天前");
}

#[component]
fn EpochSwitchFixture() -> impl IntoElement {
    with_shell(|shell| {
        let gate = EpochGate::new(0);
        assert_eq!(gate.current(), 0);
        assert!(gate.matches(0));
        assert!(!gate.observe(0));
        let req_a = gate.current();
        assert!(gate.observe(1));
        assert!(!gate.matches(req_a));
        assert!(gate.matches(1));
        let req_b = gate.current();
        assert!(gate.observe(2));
        assert!(!gate.matches(req_a));
        assert!(!gate.matches(req_b));
        assert!(gate.matches(2));

        let video = video();
        let topic = Topic::phone_video(&video).unwrap();
        let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
        let probe = signal(String::from("init"));
        on_host_event("giligili.testEpoch", move |value| {
            let next = value.as_u64().unwrap();
            shell.identity_epoch.set(next);
        });
        on_host_event("giligili.testProbe", move |_| {
            let current = shell.identity_epoch.get_untracked();
            probe.set(format!(
                "epoch:{current}:gate:{}:matches:{}:loading:{}",
                d.epoch.current(),
                d.epoch.matches(current),
                d.load.with_untracked(DiscussionLoad::is_loading),
            ));
        });
        on_host_event("giligili.testDoubleRefresh", move |_| {
            d.load(LoadMode::Reset);
            d.load(LoadMode::Reset);
        });
        view()
            .size_full()
            .child(text(move || probe.get()).test_id("epoch-status"))
            .child(text(move || {
                format!("live_loading:{}", d.load.with(DiscussionLoad::is_loading))
            }))
    })
}

#[test]
fn discussion_epoch_gate_tracks_rapid_account_switches_and_never_swallows_reloads()
-> Result<(), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<EpochSwitchFixture>().capabilities_json(
        r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.testEpoch","giligili.testProbe","giligili.testDoubleRefresh"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(320.),
        height: px(660.),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": false,
                "smallest_width_dp": 320,
                "secure_storage": false,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )
        .map_err(|_| "launch")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.send_host_event("giligili.testProbe", json!(true))?;
    ui.wait_for("text:epoch:0:gate:0:matches:true:loading:false")?;

    for next in [1u64, 2, 3] {
        ui.send_host_event("giligili.testEpoch", json!(next))?;
        ui.send_host_event("giligili.testProbe", json!(true))?;
        ui.wait_for(&format!(
            "text:epoch:{next}:gate:{next}:matches:true:loading:false"
        ))?;
    }
    Ok(())
}

#[component]
fn RichCommentInteractionsFixture() -> impl IntoElement {
    with_shell(|shell| {
        let mut video = video();
        video.owner_id = Some(NonZeroU64::new(10).unwrap());
        let topic = Topic::phone_video(&video).unwrap();
        let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
        let panel = element_ref();
        let login_hits = signal(0usize);

        let mut own = item();
        own.id = NonZeroU64::new(101).unwrap();
        own.author.id = Some(NonZeroU64::new(10).unwrap());
        own.author.name = "作者本人".into();
        own.message = "自己的评论".into();

        let mut other = item();
        other.id = NonZeroU64::new(102).unwrap();
        other.author.id = Some(NonZeroU64::new(20).unwrap());
        other.author.name = "路人评论者".into();
        other.message = "路人评论内容".into();
        other.reply_count = 0;
        other.previews.clear();

        shell.load(
            Task::new(),
            Priority::Interactive,
            move |app| topic.bind(app, Some(Identity::Saved(NonZeroU64::new(10).unwrap()))),
            move |result| {
                d.bound.set(Some(result.unwrap()));
                d.total.set(Some(2));
                d.rows
                    .set(vec![Arc::new(own.clone()), Arc::new(other.clone())]);
            },
        );

        on_host_event("giligili.seedEmotes", move |_| {
            d.phone
                .emotes
                .set(Some(Ok(Arc::new(app_core::comments::EmotePanel::new(
                    vec![
                        app_core::comments::EmotePackage {
                            name: "小黄脸".into(),
                            cover: None,
                            items: vec![app_core::comments::EmoteChoice::Text("[doge]".into())],
                        },
                        app_core::comments::EmotePackage {
                            name: "颜文字".into(),
                            cover: None,
                            items: vec![app_core::comments::EmoteChoice::Text("(⌒▽⌒)".into())],
                        },
                    ],
                )))));
        });
        on_host_event("giligili.seedMention", move |_| {
            d.phone
                .main
                .mention_results
                .set(vec![app_core::dynamics::Person {
                    id: NonZeroU64::new(88).unwrap(),
                    name: "测试好友".into(),
                    avatar: None,
                }]);
            d.phone.main.mentions_open.set(true);
        });
        on_host_event("giligili.seedAttachment", move |_| {
            d.phone.main.pictures.set(vec![app_core::comments::Picture {
                url: "https://i0.hdslb.com/bfs/new_dyn/demo.png".into(),
                width: 200,
                height: 200,
                motion: None,
            }]);
            d.phone.main.sync_attachments();
        });
        on_host_event("giligili.applyPin", move |_| {
            d.changed(&nsh_client::replies::Change::Pinned {
                id: NonZeroU64::new(102).unwrap(),
                pinned: true,
            });
        });
        on_host_event("giligili.applyDelete", move |_| {
            d.changed(&nsh_client::replies::Change::Deleted {
                id: NonZeroU64::new(101).unwrap(),
                root: None,
            });
        });
        on_host_event("giligili.applyReport", move |_| {
            d.changed(&nsh_client::replies::Change::Reported {
                id: NonZeroU64::new(102).unwrap(),
            });
        });

        view()
            .size_full()
            .child(text(move || format!("login:{}", login_hits.get())))
            .child(text(move || {
                format!("draft:[{}]", d.phone.main.field.text.get())
            }))
            .child(text(move || {
                format!(
                    "mentions:{}",
                    d.phone.main.mentions.with(std::collections::BTreeMap::len)
                )
            }))
            .child(d.phone_view(
                panel,
                |_| false,
                |_| {},
                move || login_hits.update(|n| *n += 1),
            ))
            .child(d.phone_replies(panel, move || login_hits.update(|n| *n += 1)))
            .child(d.links.layer())
    })
}

#[test]
fn composer_tools_and_comment_management_actions_work_end_to_end() -> Result<(), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<RichCommentInteractionsFixture>().capabilities_json(
        r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.seedEmotes","giligili.seedMention","giligili.seedAttachment","giligili.applyPin","giligili.applyDelete","giligili.applyReport"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(390.),
        height: px(760.),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": false,
                "smallest_width_dp": 390,
                "secure_storage": false,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )
        .map_err(|_| "launch")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for_within("id:comment-more-101", Duration::from_secs(5))?;

    assert!(ui.screen().id("id:comment-thread-102").is_err());
    assert!(ui.screen().press_target("text:自己的评论")?.is_some());
    for target in ["text:路人评论内容", "text:路人评论者"] {
        ui.screen().id(target)?;
        assert!(ui.screen().press_target(target)?.is_none(), "{target}");
    }
    assert!(ui.screen().id("label:回复 路人评论者").is_ok());
    ui.press("id:comment-reply-102")?;
    ui.wait_for("text:回复 @路人评论者")?;
    assert_eq!(ui.screen().count("text:路人评论内容")?, 2);
    assert!(
        ui.screen()
            .accessibility_state("id:comment-reply-102")?
            .selected
    );
    assert!(
        !ui.screen()
            .accessibility_state("id:comment-reply-101")?
            .selected
    );
    ui.press("label:取消回复")?;
    assert!(ui.screen().id("id:comment-reply-excerpt").is_err());
    assert!(
        !ui.screen()
            .accessibility_state("id:comment-reply-102")?
            .selected
    );
    ui.send_host_event("giligili.seedEmotes", json!(true))?;
    ui.send_host_event("giligili.seedAttachment", json!(true))?;
    ui.wait_for("id:comment-attachment-0")?;
    assert!(!ui.screen().accessibility_state("id:comment-send")?.disabled);
    ui.press("id:comment-emote-btn")?;
    ui.wait_for("id:comment-emote-panel")?;
    ui.press("id:comment-emote-tab-1")?;
    ui.press("id:comment-emote-item-0")?;
    assert!(ui.shows("draft:[(⌒▽⌒)]"));
    ui.press("id:comment-emote-btn")?;
    ui.send_host_event("giligili.seedMention", json!(true))?;
    ui.wait_for("id:comment-mention-item-0")?;
    ui.press("id:comment-mention-item-0")?;
    assert!(ui.shows("draft:[(⌒▽⌒)@测试好友 ]"));
    assert!(ui.shows("mentions:1"));
    ui.press("id:comment-attachment-remove-0")?;
    assert!(ui.screen().id("id:comment-attachment-0").is_err());

    ui.press("id:comment-more-101")?;
    ui.wait_for("text:置顶评论")?;
    assert!(ui.shows("删除评论"));
    assert!(!ui.shows("举报评论"));
    assert!(!ui.shows("屏蔽该作者"));
    ui.press("text:删除评论")?;
    ui.wait_for("id:comment-delete-dialog")?;
    ui.press("text:取消")?;
    assert!(ui.screen().id("id:comment-delete-dialog").is_err());
    ui.send_host_event("giligili.applyDelete", json!(true))?;
    assert!(ui.shows("已删除评论"));
    assert!(ui.screen().id("id:comment-more-101").is_err());

    ui.press("id:comment-more-102")?;
    ui.wait_for("text:举报评论")?;
    assert!(ui.shows("置顶评论"));
    assert!(ui.shows("屏蔽该作者"));
    ui.press("text:举报评论")?;
    ui.wait_for("id:comment-report-sheet")?;
    ui.press("id:comment-report-reason-0")?;
    ui.press("id:comment-report-submit")?;
    assert!(ui.shows("请填写举报说明。"));
    ui.send_host_event("giligili.applyReport", json!(true))?;
    assert!(ui.screen().id("id:comment-report-sheet").is_err());
    assert!(ui.shows("举报已提交"));

    ui.send_host_event("giligili.applyPin", json!(true))?;
    assert!(ui.shows("已置顶评论"));
    ui.press("id:comment-more-102")?;
    ui.wait_for("text:取消置顶")?;

    ui.press("text:屏蔽该作者")?;
    ui.wait_for_within(
        "text:已屏蔽 路人评论者，其评论将不再显示",
        Duration::from_secs(3),
    )?;
    assert!(ui.screen().id("id:comment-more-102").is_err());
    Ok(())
}

#[component]
fn RichDisplayFixture() -> impl IntoElement {
    with_shell(|shell| {
        let mut video = video();
        let owner = NonZeroU64::new(77).unwrap();
        video.owner_id = Some(owner);
        let topic = Topic::phone_video(&video).unwrap();
        let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
        let panel = element_ref();
        let mut row = item();
        row.author.id = Some(NonZeroU64::new(88).unwrap());
        row.author.name = "粑粑柑的诚c".into();
        row.author.level = Some(app_core::space::UserLevel::Senior);
        row.author.medal = Some(app_core::comments::FanMedal {
            name: "辞九門".into(),
            level: 13,
        });
        row.author_liked = true;
        row.author_replied = true;
        row.previews = vec![ReplyPreview {
            id: NonZeroU64::new(20).unwrap(),
            author_id: Some(owner),
            author: "辞九门Ya".into(),
            message: "哦~那个那个".into(),
            likes: 58,
            emotes: Default::default(),
        }];
        shell.load(
            Task::new(),
            Priority::Interactive,
            move |app| topic.bind(app, None),
            move |result| {
                d.bound.set(Some(result.unwrap()));
                d.rows.set(vec![Arc::new(row.clone())]);
            },
        );
        view()
            .size_full()
            .child(d.phone_view(panel, |_| false, |_| {}, || {}))
    })
}

#[test]
fn phone_comment_shows_medal_level_author_liked_and_owner_reply_preview() -> Result<(), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<RichDisplayFixture>().capabilities_json(
        r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(360.),
        height: px(660.),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": false,
                "smallest_width_dp": 360,
                "secure_storage": false,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )
        .map_err(|_| "launch")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for_within("id:comment-previews-1", Duration::from_secs(5))?;
    assert!(ui.screen().id("label:LV6 硬核会员").is_ok());
    for expected in [
        "辞九門",
        "13",
        "UP 主觉得很赞",
        "辞九门Ya UP ：哦~那个那个",
        "UP 主等人 共 9 条回复",
    ] {
        assert!(ui.shows(expected), "{expected}");
    }
    assert!(ui_nsh_widgets::rich_text::line_height_for(15., true) > 15. * 2.4);
    Ok(())
}

#[component]
fn PullRefreshFixture() -> impl IntoElement {
    with_shell(|shell| {
        let video = video();
        let topic = Topic::phone_video(&video).unwrap();
        let d = Discussion::new(shell, Some(topic), Links::new(shell, true, || {}));
        let panel = element_ref();
        d.sort.set(Sort::New);
        let mut initial = item();
        initial.id = NonZeroU64::new(11).unwrap();
        initial.message = "初始评论内容".into();
        initial.previews.clear();

        shell.load(
            Task::new(),
            Priority::Interactive,
            move |app| topic.bind(app, None),
            move |result| {
                let bound = result.unwrap();
                d.bound.set(Some(bound));
                d.total.set(Some(10));
                d.rows.set(vec![Arc::new(initial.clone())]);
                d.load.set(DiscussionLoad::Ready(TailState::Exhausted));
            },
        );

        on_host_event("giligili.finishRefreshOk", move |value| {
            d.request.cancel();
            let bound = d.bound.get_untracked().unwrap();
            let text = value["message"].as_str().unwrap_or("刷新后的评论");
            let id = value["id"].as_u64().unwrap_or(22);
            let total = value["total"].as_u64();
            let mut fresh = item();
            fresh.id = NonZeroU64::new(id).unwrap();
            fresh.message = text.into();
            fresh.previews.clear();
            let epoch = d.epoch.current();
            d.finish_load(
                LoadMode::Refresh,
                epoch,
                Ok((
                    bound,
                    nsh_client::replies::DiscussionPage {
                        items: vec![fresh],
                        next: None,
                        total,
                        located: None,
                        sent: Vec::new(),
                        unavailable: false,
                    },
                )),
            );
        });
        on_host_event("giligili.finishRefreshErr", move |value| {
            d.request.cancel();
            let message = value.as_str().unwrap_or("网络异常").to_owned();
            let epoch = d.epoch.current();
            d.finish_load(
                LoadMode::Refresh,
                epoch,
                Err(RequestError::Unavailable(message)),
            );
        });
        on_host_event("giligili.setBusy", move |value| {
            d.phone.busy.set(value.as_bool().unwrap_or(false));
        });
        on_host_event("giligili.clearRows", move |_| {
            d.request.cancel();
            d.rows.set(vec![]);
            d.load.set(DiscussionLoad::Ready(TailState::Exhausted));
        });
        on_host_event("giligili.switchEpoch", move |value| {
            let next = value.as_u64().unwrap_or(1);
            shell.identity_epoch.set(next);
            d.request.cancel();
        });
        effect(move || {
            if d.is_refreshing() {
                d.request.cancel();
            }
        });

        view()
            .size_full()
            .child(text(move || format!("refreshing:{}", d.is_refreshing())))
            .child(text(move || {
                format!(
                    "sort:{}",
                    match d.sort.get() {
                        Sort::Hot => "hot",
                        Sort::New => "new",
                    }
                )
            }))
            .child(text(move || format!("total:{:?}", d.total.get())))
            .child(d.tab_tools(
                || None,
                move |tool| {
                    d.activate(tool, panel);
                },
            ))
            .child(d.phone_view(panel, |_| false, |_| {}, || {}))
    })
}

#[test]
fn phone_comments_pull_to_refresh_preserves_rows_and_recovers_from_errors() -> Result<(), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<PullRefreshFixture>().capabilities_json(
        r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.finishRefreshOk","giligili.finishRefreshErr","giligili.setBusy","giligili.clearRows","giligili.switchEpoch"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(390.),
        height: px(760.),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": false,
                "smallest_width_dp": 390,
                "secure_storage": false,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )
        .map_err(|_| "launch")?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for_within("id:comment-0", Duration::from_secs(5))?;

    let indicator = ui
        .screen()
        .layout("id:pull-refresh-indicator")?
        .ok_or("pull-refresh-indicator")?;
    assert_eq!(indicator.bounds.size.height.0, 30.);
    assert!(ui.shows("refreshing:false"));
    assert!(ui.shows("sort:new"));
    assert!(ui.shows("初始评论内容"));

    ui.drag(
        "id:comment-0",
        point(px(0.), px(160.)),
        nsh_testing::DragOptions::default(),
    )?;
    assert!(ui.shows("refreshing:true"));
    assert!(ui.shows("sort:new"));
    assert!(ui.shows("初始评论内容"));
    assert!(!ui.shows("正在加载评论…"));

    ui.send_host_event(
        "giligili.finishRefreshOk",
        json!({"id": 22, "message": "刷新后的评论", "total": 12}),
    )?;
    assert!(ui.shows("refreshing:false"));
    assert!(ui.shows("刷新后的评论"));
    assert!(!ui.shows("初始评论内容"));
    assert!(ui.shows("total:Some(12)"));

    ui.press("id:comment-sort-new")?;
    assert!(ui.shows("refreshing:true"));
    assert!(ui.shows("刷新后的评论"));
    ui.send_host_event(
        "giligili.finishRefreshOk",
        json!({"id": 23, "message": "再次点击最新后的评论", "total": 13}),
    )?;
    assert!(ui.shows("再次点击最新后的评论"));

    ui.drag(
        "id:comment-0",
        point(px(0.), px(160.)),
        nsh_testing::DragOptions::default(),
    )?;
    assert!(ui.shows("refreshing:true"));
    ui.send_host_event("giligili.finishRefreshErr", json!("刷新超时"))?;
    assert!(ui.shows("refreshing:false"));
    assert!(ui.shows("再次点击最新后的评论"));
    assert!(ui.shows("暂时无法查看此内容"));
    assert!(ui.shows("重试"));

    ui.press("text:重试")?;
    assert!(ui.shows("refreshing:true"));
    assert!(ui.shows("再次点击最新后的评论"));
    ui.send_host_event(
        "giligili.finishRefreshOk",
        json!({"id": 33, "message": "重试恢复后的评论", "total": 13}),
    )?;
    assert!(ui.shows("refreshing:false"));
    assert!(ui.shows("重试恢复后的评论"));
    assert!(!ui.shows("重试"));

    ui.send_host_event("giligili.setBusy", json!(true))?;
    ui.drag(
        "id:comment-0",
        point(px(0.), px(160.)),
        nsh_testing::DragOptions::default(),
    )?;
    assert!(ui.shows("refreshing:false"));
    ui.send_host_event("giligili.setBusy", json!(false))?;

    ui.drag(
        "id:comment-0",
        point(px(0.), px(160.)),
        nsh_testing::DragOptions::default(),
    )?;
    assert!(ui.shows("refreshing:true"));
    ui.send_host_event("giligili.switchEpoch", json!(1))?;
    assert!(ui.shows("refreshing:false"));

    ui.send_host_event("giligili.clearRows", json!(true))?;
    ui.send_host_event("giligili.finishRefreshErr", json!("空列表错误"))?;
    assert!(ui.shows("refreshing:false"));
    assert!(ui.shows("暂时无法查看此内容"));
    assert!(ui.shows("重试"));
    Ok(())
}

#[test]
fn tablet_composer_does_not_double_pad_bottom_safe_area() -> Result<(), String> {
    let (_dir, mut ui) = comments_ui(820, false)?;
    ui.set_environment("tablet gesture bar", |env| {
        env.safe_area = Edges {
            top: px(24.),
            right: px(0.),
            bottom: px(24.),
            left: px(0.),
        };
    })?;
    let field = ui
        .screen()
        .layout("id:comment-input")?
        .ok_or("comment-input")?
        .bounds;
    let bottom_gap = 660. - (field.origin.y.0 + field.size.height.0);
    assert!(
        (bottom_gap - 10.).abs() < 0.5,
        "expected symmetric tablet composer bottom gap (~10pt), got bottom_gap={bottom_gap} (field={field:?})"
    );
    Ok(())
}
