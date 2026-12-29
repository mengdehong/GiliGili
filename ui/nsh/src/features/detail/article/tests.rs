//! Isolate input handling from public endpoints which can be rate limited.
//! No cookies, transport responses, network hosts or article content needed.
use super::*;
use app_core::{article::ArticleSpan, dynamics::Person};
use mobile_client::article::{Body, Image};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use std::{num::NonZeroU64, rc::Rc};

#[component]
fn Fixture() -> impl IntoElement {
    crate::with_shell(|shell| {
        let source = app_core::article::ArticleSource::Read(NonZeroU64::MIN).into();
        let nav = Navigation::new();
        nav.start(Target::Reading(source));
        let activated = signal(false);
        let grid_link: GridLink = stored(Rc::new(move |place, path| {
            if matches!(place, catalog::Browse::Creator(q) if q.at.uid.get() == 2) {
                activated.set(true);
            }
            nav.restore(path);
        }));
        let body = Body {
            blocks: (0..100)
                .map(|index| {
                    if index == 0 {
                        return Block::Image(1);
                    }
                    if index == 61 {
                        return Block::Media {
                            reference: 0,
                            cover: None,
                            badge: None,
                            meta: None,
                        };
                    }
                    Block::Paragraph(
                        TextKind::Paragraph,
                        vec![Run {
                            span: ArticleSpan {
                                text: format!("段落 {index}。").repeat(12),
                                ..Default::default()
                            },
                            reference: None,
                        }],
                    )
                })
                .collect(),
            images: vec![
                Image {
                    url: "https://example.invalid/1".to_owned(),
                    size: None,
                },
                Image {
                    url: "asset:/reading-test/long.png".to_owned(),
                    size: Some((1125, 20608)),
                },
            ],
            headings: vec![(60, "第六十一段".into())],
            references: vec![service::Reference {
                label: "关联项目".into(),
                target: service::Link::Target(Target::Creator(NonZeroU64::new(2).unwrap().into())),
            }],
        };
        let doc = Arc::new(Document {
            source,
            title: "试读".into(),
            author: Some(Person {
                id: NonZeroU64::MIN,
                name: "作者".to_string(),
                avatar: None,
            }),
            published: None,
            interactions: Default::default(),
            comments: None,
            topic: None,
            dynamic: None,
            share_card: None,
            body,
        });
        view()
            .size_full()
            .child(dynamic(move || {
                let saved = match nav.route.get() {
                    navigation::DetailRoute::Closed => return None,
                    navigation::DetailRoute::Restoring { previous, .. } => match previous.take() {
                        Some(navigation::Previous::Article(location)) => location,
                        _ => Location {
                            document: doc.clone(),
                            top: 0,
                            scale: 1,
                        },
                    },
                    navigation::DetailRoute::Open { .. } => Location {
                        document: doc.clone(),
                        top: 0,
                        scale: 1,
                    },
                };
                Some(untracked(|| {
                    page(shell, source, nav, grid_link, Some(saved))
                }))
            }))
            .child(when(activated, || {
                view()
                    .absolute()
                    .top_0()
                    .right_0()
                    .size(px(20.))
                    .test_id("post-selected")
                    .child(text("✓"))
            }))
    })
}

#[test]
fn focus_outline_font_gallery_and_pop() -> Result<(), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<Fixture>()
        .app_id("io.github.giligili.fixture")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","giligili.fullscreen"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(960.),
        height: px(540.),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    let start = json!({"tv":false,"smallest_width_dp":800,"secure_storage":false,"offline_replay":true,"files":private.files(),"cache":private.cache()});
    cfg.host.send("giligili.environment", start)?;
    // A retained surface may hear more than one host attach. Only the
    // first launch should configure the private roots.
    cfg.host.send("giligili.environment", json!(null))?;
    cfg.host.handle("giligili.codecs", move |call| {
        call.resolve(json!(["video/avc"]))
    });
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for("id:article-body")?;
    let keys = |ui: &mut Headless, steps: &str| -> Result<(), String> {
        for word in steps.split_ascii_whitespace() {
            ui.send_host_event("giligili.key", json!(word))?;
        }
        Ok(())
    };
    ui.wait_for("id:article-image-1")?;
    ui.press("id:article-image-1")?;
    ui.wait_for("text:2 / 2").map_err(|_| "touch image")?;
    ui.back()?;
    ui.wait_for("id:article-image-1")?;
    assert!(
        !ui.screen()
            .accessibility_state("id:article-image-1")?
            .selected
    );
    keys(&mut ui, "ok")?;
    ui.wait_for("text:2 / 2").map_err(|_| "remote image")?;
    keys(&mut ui, "back")?;
    assert!(
        ui.screen()
            .accessibility_state("id:article-image-1")?
            .selected
    );
    keys(&mut ui, "tab ok")?;
    ui.wait_for("text:正文字号")?;
    keys(&mut ui, "down ok menu")?;
    ui.wait_for("text:目录与链接")?;
    keys(&mut ui, "down down down ok")?;
    ui.wait_for("id:gallery")?;
    ui.wait_for("text:1 / 2")?;
    keys(&mut ui, "right")?;
    ui.wait_for("text:2 / 2")?;
    keys(&mut ui, "back menu down down down down ok")?;
    ui.wait_for(&format!("text:{}", "段落 60。".repeat(12)))?;
    assert!(ui.screen().accessibility_state("id:post-media-0")?.selected);
    assert!(ui.screen().id("id:post-selected").is_err());
    keys(&mut ui, "ok")?;
    ui.wait_for("id:post-selected")?;
    ui.wait_for(&format!("text:{}", "段落 60。".repeat(12)))?;
    keys(&mut ui, "menu down ok")?;
    ui.wait_for(&format!("text:{}", "段落 60。".repeat(12)))?;
    keys(&mut ui, "back")?;
    assert!(ui.screen().id("id:article-body").is_err());
    Ok(())
}

#[test]
fn visible_image_keeps_original_number_and_video_shortcut() {
    let mut blocks = vec![
        Block::Rule,
        Block::Image(1),
        Block::Image(5),
        Block::Rule,
        Block::Rule,
    ];
    assert_eq!(visible_media(&blocks, 0, 0), None);
    assert_eq!(visible_media(&blocks, 1, 5), Some(Inline::Picture(5)));
    assert_eq!(visible_media(&blocks, 0, 2), Some(Inline::Picture(1)));
    blocks.push(Block::Media {
        reference: 4,
        cover: None,
        badge: None,
        meta: None,
    });
    assert_eq!(visible_media(&blocks, 1, 6), Some(Inline::Link(4)));
    assert_eq!(visible_media(&blocks, 9, usize::MAX), None);
}

#[component]
fn DynamicDetailFixture() -> impl IntoElement {
    use app_core::dynamics::{
        DynamicId, Reservation, ReservationControl, ReservationToggle, Segment, Stats, Topic,
    };
    crate::with_shell(|shell| {
        let post_id = DynamicId(NonZeroU64::new(88).unwrap());
        let source = service::Source::post(post_id);
        let nav = Navigation::new();
        nav.start(Target::Reading(source));
        let opened_topic = signal(false);
        let grid_link: GridLink = stored(Rc::new(move |place, path| {
            if matches!(
                place,
                catalog::Browse::Social(mobile_client::social::Query {
                    stream: mobile_client::social::Stream::Topic { id, .. },
                    ..
                }) if id.get() == 55
            ) {
                opened_topic.set(true);
            }
            nav.restore(path);
        }));
        let post = Arc::new(app_core::dynamics::Post {
            id: post_id,
            author: Some(Person {
                id: NonZeroU64::new(1).unwrap(),
                name: "我的动态".into(),
                avatar: None,
            }),
            published: "刚刚".into(),
            published_action: None,
            title: "动态详情测试".into(),
            body: vec![Segment::Text("这是一条带投票和直播预约的动态。".into())],
            caption: None,
            commercial: false,
            pictures: Vec::new(),
            topic: Some(Topic {
                id: NonZeroU64::new(55).unwrap(),
                name: "话题标签".into(),
            }),
            original: None,
            media: None,
            stats: Stats {
                likes: 12,
                liked: false,
                comments: 3,
                forwards: 4,
            },
            pinned: false,
            private: false,
            vote: Some(NonZeroU64::new(77).unwrap()),
            vote_title: Some("最喜欢的季节".into()),
            reservation: Some(Reservation {
                id: NonZeroU64::new(66).unwrap(),
                title: "周末直播".into(),
                time: Some("周六 20:00".into()),
                participation: Some("99 人预约".into()),
                total: Some(99),
                control: ReservationControl::Toggle(ReservationToggle {
                    status: 0,
                    checked_status: 1,
                    check_label: "已预约".into(),
                    uncheck_label: "预约直播".into(),
                }),
            }),
            comment_subject: None,
            folded: None,
            folded_ids: Vec::new(),
            full_text_in_opus: false,
            comments_closed: false,
            comments_selected: false,
        });
        let doc = Arc::new(Document {
            source,
            title: "动态详情测试".into(),
            author: post.author.clone(),
            published: Some("刚刚".into()),
            interactions: Default::default(),
            comments: Some(3),
            topic: None,
            dynamic: Some(service::DynamicMeta {
                id: post_id,
                owned: true,
                pinned: false,
                private: false,
                topic: post.topic.clone(),
                vote: Some((NonZeroU64::new(77).unwrap(), Some("最喜欢的季节".into()))),
                reservation: post.reservation.clone(),
                comments_closed: false,
                comments_selected: false,
                forwards: 4,
                post,
            }),
            share_card: None,
            body: Body {
                blocks: vec![Block::Paragraph(
                    TextKind::Paragraph,
                    vec![
                        Run {
                            span: ArticleSpan {
                                text: "这是一条带投票和直播预约的动态。".into(),
                                ..Default::default()
                            },
                            reference: None,
                        },
                        Run {
                            span: ArticleSpan {
                                text: "[测试包_开心]".into(),
                                emoji: Some("https://i0.hdslb.com/bfs/emote/large.gif".into()),
                                emoji_size: app_core::comments::EmoteSize::Large,
                                ..Default::default()
                            },
                            reference: None,
                        },
                    ],
                )],
                ..Body::default()
            },
        });
        view()
            .size_full()
            .child(page(
                shell,
                source,
                nav,
                grid_link,
                Some(Location::start(doc)),
            ))
            .child(when(opened_topic, || {
                view().test_id("topic-opened").child(text("topic-ok"))
            }))
    })
}

#[test]
fn dynamic_detail_exposes_vote_reservation_repost_reactions_and_author_actions()
-> Result<(), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<DynamicDetailFixture>()
        .app_id("io.github.giligili.dynamic.detail.test")
        .capabilities_json(
            r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(840.),
        height: px(760.),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host.send(
        "giligili.environment",
        json!({
            "tv": false,
            "clipboard": true,
            "smallest_width_dp": 840,
            "secure_storage": true,
            "offline_replay": true,
            "files": private.files(),
            "cache": private.cache()
        }),
    )?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for("id:article-topic-chip")?;
    assert!(ui.shows("#话题标签#"));
    ui.wait_for("id:dynamic-vote-card-detail")?;
    let emote = ui
        .screen()
        .layout("label:[测试包_开心]")?
        .ok_or("large emote")?;
    assert!(emote.bounds.size.width.0 > 28.);
    ui.wait_for("id:dynamic-reservation-card-detail")?;
    assert!(ui.shows("预约直播"));
    assert!(!ui.shows("赞转名单"));
    assert!(!ui.shows("保存长图"));
    let bar = ui
        .screen()
        .layout("id:article-interactions")?
        .ok_or("interactions bar")?
        .bounds;
    assert!(
        bar.size.height.0 <= 48.,
        "interactions bar should stay on a single row: {bar:?}"
    );

    ui.press("id:dynamic-vote-card-detail")?;
    ui.wait_for("id:dynamic-vote-sheet")?;
    ui.back()?;

    ui.press("id:article-interactions-more")?;
    ui.wait_for("text:赞转名单")?;
    ui.press("text:赞转名单")?;
    ui.wait_for("id:dynamic-reactions-sheet")?;
    ui.back()?;

    ui.press("id:article-repost")?;
    ui.wait_for("id:dynamic-repost-sheet")?;
    ui.back()?;

    ui.press("id:article-more")?;
    ui.wait_for("text:编辑动态")?;
    assert!(ui.shows("置顶动态"));
    assert!(ui.shows("删除动态"));
    assert!(ui.shows("保存动态长图"));
    ui.press("text:编辑动态")?;
    ui.wait_for("id:dynamic-compose-sheet")?;
    assert!(ui.shows("编辑动态"));
    ui.back()?;

    ui.press("id:article-more")?;
    ui.wait_for("text:删除动态")?;
    ui.press("text:删除动态")?;
    ui.wait_for("id:dynamic-delete-confirm")?;
    ui.press("text:取消")?;

    ui.press("id:article-topic-chip")?;
    ui.wait_for("id:topic-opened")?;
    Ok(())
}

#[component]
fn WideDynamicSplitFixture() -> impl IntoElement {
    use app_core::dynamics::{DynamicId, Segment, Stats};
    crate::with_shell(|shell| {
        let post_id = DynamicId(NonZeroU64::new(99).unwrap());
        let source = service::Source::post(post_id);
        let nav = Navigation::new();
        nav.start(Target::Reading(source));
        let grid_link: GridLink = stored(Rc::new(|_, _| {}));
        let post = Arc::new(app_core::dynamics::Post {
            id: post_id,
            author: Some(Person {
                id: NonZeroU64::new(2).unwrap(),
                name: "鸣潮".into(),
                avatar: None,
            }),
            published: "1小时前".into(),
            published_action: None,
            title: String::new(),
            body: vec![Segment::Text("#鸣潮#\n测试正文".into())],
            caption: None,
            commercial: false,
            pictures: Vec::new(),
            topic: None,
            original: None,
            media: None,
            stats: Stats {
                likes: 100,
                liked: false,
                comments: 981,
                forwards: 20,
            },
            pinned: false,
            private: false,
            vote: None,
            vote_title: None,
            reservation: None,
            comment_subject: None,
            folded: None,
            folded_ids: Vec::new(),
            full_text_in_opus: false,
            comments_closed: false,
            comments_selected: false,
        });
        let doc = Arc::new(Document {
            source,
            title: String::new(),
            author: post.author.clone(),
            published: Some("1小时前".into()),
            interactions: Default::default(),
            comments: Some(981),
            topic: mobile_client::replies::Topic::phone_video(&app_core::VideoDetail {
                bvid: app_core::links::Bvid::parse("BV1B7411m7LV").unwrap(),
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
            }),
            dynamic: Some(service::DynamicMeta {
                id: post_id,
                owned: false,
                pinned: false,
                private: false,
                topic: None,
                vote: None,
                reservation: None,
                comments_closed: false,
                comments_selected: false,
                forwards: 20,
                post,
            }),
            share_card: None,
            body: Body {
                blocks: vec![
                    Block::Paragraph(
                        TextKind::Paragraph,
                        vec![Run {
                            span: ArticleSpan {
                                text: "#鸣潮#\n测试正文".into(),
                                ..Default::default()
                            },
                            reference: None,
                        }],
                    ),
                    Block::Image(0),
                ],
                images: vec![Image {
                    url: "https://i0.hdslb.com/bfs/new_dyn/demo.jpg".into(),
                    size: Some((1920, 1080)),
                }],
                ..Body::default()
            },
        });
        view().size_full().child(page(
            shell,
            source,
            nav,
            grid_link,
            Some(Location::start(doc)),
        ))
    })
}

#[test]
fn tablet_dynamic_detail_uses_balanced_resizable_split_with_comments_header() -> Result<(), String>
{
    let private = crate::fixture_root();
    let root = windowed_root::<WideDynamicSplitFixture>()
        .app_id("io.github.giligili.dynamic.split.test")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(1280.),
        height: px(800.),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host.send(
        "giligili.environment",
        json!({
            "tv": false,
            "smallest_width_dp": 800,
            "secure_storage": false,
            "offline_replay": true,
            "files": private.files(),
            "cache": private.cache()
        }),
    )?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for("id:article-reading-pane")?;
    ui.wait_for("id:article-comments-pane")?;
    ui.wait_for("id:article-comments-header")?;
    ui.wait_for("id:detail-divider")?;

    let reading = ui
        .screen()
        .layout("id:article-reading-pane")?
        .ok_or("reading pane")?
        .bounds;
    let comments = ui
        .screen()
        .layout("id:article-comments-pane")?
        .ok_or("comments pane")?
        .bounds;
    assert!(
        reading.size.width.0 > 820. && comments.size.width.0 <= 410.,
        "tablet dynamic detail should keep ~69/31 split ratio: reading={:?}, comments={:?}",
        reading,
        comments
    );

    let img = ui
        .screen()
        .layout("id:article-image-0")?
        .ok_or("article image")?
        .bounds;
    assert!(
        img.size.height.0 <= 360.,
        "landscape detail image height should stay balanced within viewport: {:?}",
        img
    );
    Ok(())
}

#[component]
fn RepostDynamicPhoneFixture() -> impl IntoElement {
    use app_core::dynamics::{DynamicId, Segment, Stats, Topic};
    crate::with_shell(|shell| {
        let outer_id = DynamicId(NonZeroU64::new(200).unwrap());
        let orig_id = DynamicId(NonZeroU64::new(201).unwrap());
        let source = service::Source::post(outer_id);
        let nav = Navigation::new();
        nav.start(Target::Reading(source));
        let opened = signal(String::new());
        let grid_link: GridLink = stored(Rc::new(move |place, path| {
            if let catalog::Browse::Creator(q) = place {
                opened.set(format!("creator:{}", q.at.uid));
            } else if let catalog::Browse::Social(social::Query {
                stream: social::Stream::Topic { id, .. },
                ..
            }) = place
            {
                opened.set(format!("topic:{id}"));
            }
            nav.restore(path);
        }));
        let original = app_core::dynamics::Post {
            id: orig_id,
            author: Some(Person {
                id: NonZeroU64::new(302).unwrap(),
                name: "库洛游戏周边".into(),
                avatar: Some("https://i0.hdslb.com/bfs/face/orig.jpg".into()),
            }),
            published: "2026-12-28 12:00".into(),
            published_action: None,
            title: "鸣潮丨「岁暖春生」主题周边情报公开".into(),
            body: vec![
                Segment::Text(
                    "新岁更迭，春意将生，期待与漂泊者共赴烟火新生的热闹新年~\n鸣潮岁暖春生主题周边现货将于2027年1月1日9:00起线上线下开售！\n点击前往线上专题页： ".into(),
                ),
                Segment::Link {
                    label: "网页链接".into(),
                    url: "https://mall.bilibili.com/neul-next/index.html".parse().unwrap(),
                },
                Segment::Text(
                    "\n\n✦新品情报✦\n本次上新包含：主题新春礼盒、2027年纪念台历、一布出金印章摆件、主题毛绒挂件、主题便携折叠购物袋等。\n\n✦赠品活动✦\n单笔订单购买本主题周边满99元赠「岁暖春生主题书签」*1\n\n✦线下活动✦\n库洛游戏线下旗舰店、指定品牌门店线下首发上架。".into(),
                ),
            ],
            caption: None,
            commercial: false,
            pictures: (0..9)
                .map(|i| app_core::comments::Picture {
                    url: format!("https://i0.hdslb.com/bfs/new_dyn/{i}.jpg"),
                    width: 1000,
                    height: 1000,
                    motion: None,
                })
                .collect(),
            topic: Some(Topic {
                id: NonZeroU64::new(56).unwrap(),
                name: "新春周边".into(),
            }),
            original: None,
            media: None,
            stats: Stats::default(),
            pinned: false,
            private: false,
            vote: None,
            vote_title: None,
            reservation: None,
            comment_subject: None,
            folded: None,
            folded_ids: Vec::new(),
            full_text_in_opus: false,
            comments_closed: false,
            comments_selected: false,
        };
        let outer = app_core::dynamics::Post {
            id: outer_id,
            author: Some(Person {
                id: NonZeroU64::new(301).unwrap(),
                name: "鸣潮".into(),
                avatar: Some("https://i0.hdslb.com/bfs/face/outer.jpg".into()),
            }),
            published: "11小时前".into(),
            published_action: None,
            title: String::new(),
            body: vec![
                Segment::Text("鸣潮岁暖春生主题周边现货即将开售，漂泊者可关注".into()),
                Segment::Mention(Person {
                    id: NonZeroU64::new(302).unwrap(),
                    name: "库洛游戏周边".into(),
                    avatar: None,
                }),
                Segment::Text(" 或前往店铺查看。".into()),
            ],
            caption: None,
            commercial: false,
            pictures: Vec::new(),
            topic: Some(Topic {
                id: NonZeroU64::new(55).unwrap(),
                name: "#鸣潮#".into(),
            }),
            original: Some(Box::new(original)),
            media: None,
            stats: Stats {
                likes: 3213,
                liked: false,
                comments: 186,
                forwards: 20,
            },
            pinned: true,
            private: false,
            vote: None,
            vote_title: None,
            reservation: None,
            comment_subject: None,
            folded: None,
            folded_ids: Vec::new(),
            full_text_in_opus: false,
            comments_closed: false,
            comments_selected: false,
        };
        let doc = mobile_client::article::document_for_post(
            source,
            outer,
            app_core::accounts::Identity::Guest,
        )
        .unwrap();
        view()
            .size_full()
            .child(page(
                shell,
                source,
                nav,
                grid_link,
                Some(Location::start(Arc::new(doc))),
            ))
            .child(
                view()
                    .test_id("repost-opened")
                    .child(text(move || opened.get())),
            )
    })
}

#[test]
fn phone_repost_dynamic_detail_matches_desktop_header_quote_links_fold_and_grid()
-> Result<(), String> {
    let private = crate::fixture_root();
    let root = windowed_root::<RepostDynamicPhoneFixture>()
        .app_id("io.github.giligili.dynamic.repost.phone.test")
        .capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(390.),
        height: px(844.),
    };

    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host.send(
        "giligili.environment",
        json!({
            "tv": false,
            "smallest_width_dp": 390,
            "secure_storage": false,
            "offline_replay":true, "files": private.files(),
            "cache": private.cache()
        }),
    )?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.wait_for("id:article-repost-0")?;
    for want in [
        "鸣潮",
        "11小时前",
        "置顶",
        "库洛游戏周边",
        "· 2026-12-28 12:00",
        "原动态",
        "鸣潮丨「岁暖春生」主题周边情报公开",
        "展开全文",
    ] {
        assert!(ui.shows(want), "missing {want}");
    }
    assert!(
        ui.screen().texts().iter().any(|t| t.contains("网页链接")),
        "missing inline 网页链接 in quoted body"
    );
    assert!(!ui.shows("转发自"), "should replace legacy 转发自 header");
    assert!(
        !ui.shows("186 评论"),
        "header should not duplicate comment count"
    );

    ui.press("id:article-more")?;
    ui.wait_for("text:目录与链接")?;
    assert!(
        ui.shows("网页链接"),
        "external web link should remain interactive in document links"
    );
    ui.back()?;

    let collapsed = ui
        .screen()
        .layout("id:article-repost-0")?
        .ok_or("repost card")?
        .bounds;
    let grid_first = ui
        .screen()
        .layout("id:social-picture-article-0-0")?
        .ok_or("grid first picture")?
        .bounds;
    assert!(
        grid_first.origin.y.0 + grid_first.size.height.0 <= 844.,
        "9-grid should be visible above the fold when long quoted text is collapsed: {grid_first:?}"
    );

    ui.press("id:article-expand-0")?;
    ui.wait_for("text:收起全文")?;
    let expanded = ui
        .screen()
        .layout("id:article-repost-0")?
        .ok_or("expanded repost card")?
        .bounds;
    assert!(
        expanded.size.height.0 > collapsed.size.height.0,
        "expanding quoted text should grow the repost card: collapsed={collapsed:?}, expanded={expanded:?}"
    );

    ui.press("id:article-expand-0")?;
    ui.wait_for("text:展开全文")?;

    ui.press("id:article-repost-author-0")?;
    ui.wait_for("text:creator:302")?;
    ui.press("role:link[#鸣潮#]")?;
    ui.wait_for("text:topic:55")?;
    ui.press("role:link[#新春周边#]")?;
    ui.wait_for("text:topic:56")?;
    Ok(())
}
