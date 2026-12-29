use super::*;
use app_core::{
    article::ArticleSource,
    dynamics::{DynamicId, Person},
    links::{VideoId, VideoLink},
};
use mobile_client::article::Source;
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use std::num::NonZeroU64;

fn sample() -> PostPreview {
    PostPreview {
        source: Source::post(DynamicId(NonZeroU64::MIN)),
        author: Some(Person {
            id: NonZeroU64::MIN,
            name: "自然观察员".repeat(12),
            avatar: None,
        }),
        published: "昨天 19:30".into(),
        action: None,
        title: "雨后".into(),
        text: "春雨过后，山间的溪水涨了。".into(),
        spans: vec![],
        pictures: vec![],
        media: None,
        original: None,
        stats: Default::default(),
        commercial: false,
        folded: None,
        pinned: false,
        private: false,
        owned: false,
        topic: None,
        vote: None,
        reservation: None,
        post: None,
    }
}

#[component]
fn PostActions() -> impl IntoElement {
    crate::with_shell(|shell| {
        let b = browser(shell);
        let mut post = sample();
        post.owned = true;
        let mut page = super::super::tests::sample_page(1);
        page.items[0].target = Target::Reading(post.source);
        page.items[0].post = Some(std::sync::Arc::new(post));
        b.display(page.into(), Load::Open);
        b.sheet.set(Some(Sheet::Post(0)));
        view()
            .size_full()
            .child(text(move || b.banner.get().unwrap_or_default()))
            .child(when(
                move || b.social.is_card_busy(DynamicId(NonZeroU64::MIN)),
                || text("处理中"),
            ))
            .child(when(
                move || b.sheet.get().is_some(),
                move || social::post_menu(b, 0),
            ))
    })
}

#[test]
fn phone_pin_finishes_after_post_menu_closes() -> Result<(), String> {
    let (_private, mut ui) = space_dm_test::start_harness::<PostActions>(390., 780., 390)?;
    ui.wait_for("text:置顶")?;
    ui.press("text:置顶")?;
    ui.wait_for("text:登录主账号后可操作动态。")?;
    assert!(!ui.shows("处理中"));
    assert!(!ui.shows("置顶"));
    Ok(())
}

#[test]
fn social_actions_use_distinct_icons_from_playback_controls() {
    for desktop in [false, true] {
        let card = model(&sample(), desktop, true, true, true);
        let glyphs: Vec<_> = card.actions.iter().filter_map(|tool| tool.glyph).collect();
        assert_eq!(glyphs, [THUMB, REPOST, COMMENT]);
        assert_ne!(REPOST, REPEAT);
        assert_ne!(COMMENT, CHAT);
    }
}

fn media(label: &str, target: Target) -> PostMedia {
    PostMedia {
        label: label.into(),
        target: Some(target),
        cover: Some("https://i0.hdslb.com/fixture.jpg".into()),
        duration: None,
        views: None,
        danmaku: None,
        detail: None,
    }
}

#[component]
fn Fixture() -> impl IntoElement {
    let ctx = crate::policy::reactive_context(
        crate::policy::DeviceKind::Handheld,
        signal(false),
        Some(320.),
    );
    let saved = signal(false);
    let selected = signal("");
    let activate = move |action| {
        selected.set(match action {
            Action::Open(Target::Creator(_)) => "作者空间",
            Action::Open(Target::Online(_)) => "视频播放",
            Action::Open(Target::Live(_)) => "进入直播",
            Action::Open(Target::Reading(s)) if s == sample().source => "原动态",
            Action::Open(Target::Reading(_)) => "专栏阅读",
            Action::Pictures(items, 2) if items.len() == 4 => "大图三",
            Action::Read => "动态阅读",
            Action::Menu => "动态菜单",
            _ => "未知目标",
        });
    };
    let mut video = sample();
    video.title = "溪流实录".into();
    video.media = Some(media(
        "溪流实录",
        Target::Online(VideoLink {
            id: VideoId::Av(NonZeroU64::MIN),
            part: None,
            start: None,
        }),
    ));
    let mut photos = sample();
    photos.pictures = (0..4)
        .map(|i| Picture {
            url: format!("https://i0.hdslb.com/fixture-{i}.jpg"),
            size: Some((640, 480)),
        })
        .collect();
    let mut repost = sample();
    repost.source = Source::post(DynamicId(NonZeroU64::new(2).unwrap()));
    repost.text = "转发给朋友".into();
    repost.original = Some(Box::new(photos));
    let mut article = sample();
    article.media = Some(media(
        "山间日记",
        Target::Reading(ArticleSource::Read(NonZeroU64::MIN).into()),
    ));
    let mut live = sample();
    live.media = Some(media("溪边直播", Target::Live(NonZeroU64::MIN)));
    let mut long = sample();
    long.text = "没有配图的长文。".repeat(48);
    view()
        .size_full()
        .flex_col()
        .child(text(move || selected.get()))
        .children(
            [video, repost, article, live, long]
                .iter()
                .enumerate()
                .map(move |(i, item)| {
                    view()
                        .w_full()
                        .p(px(16.))
                        .on_press(move || activate(Action::Read))
                        .child(post_view(
                            ctx,
                            &i.to_string(),
                            item,
                            ctx.get_untracked().content_width().min(748.),
                            false,
                            || false,
                            activate,
                            move |id, video| {
                                assert_eq!(video, &VideoId::Av(NonZeroU64::MIN));
                                Some(
                                    ui_nsh_widgets::VideoCard::watch_later_button(
                                        move || saved.get(),
                                        || false,
                                        move || {
                                            saved.update(|value| *value = !*value);
                                            selected.set(if saved.get_untracked() {
                                                "已加入"
                                            } else {
                                                "已移出"
                                            });
                                        },
                                    )
                                    .test_id(&format!("social-later-{id}")),
                                )
                            },
                        ))
                }),
        )
}

#[test]
fn narrow_feed_routes_each_tap_and_reserves_picture_space() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<Fixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(320.),
        height: px(2300.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let height = |ui: &Headless| {
        ui.screen()
            .layout("id:social-body-4")
            .unwrap()
            .unwrap()
            .bounds
            .size
            .height
            .0
    };
    for id in ["1-original", "2", "3", "4"] {
        assert!(ui.screen().id(&format!("id:social-later-{id}")).is_err());
    }
    let button = "id:social-later-0";
    let bounds = ui.screen().layout(button)?.ok_or(button)?.bounds;
    let cover = ui
        .screen()
        .layout("id:social-cover-0")?
        .ok_or("cover")?
        .bounds;
    assert!((bounds.origin.y.0 - cover.origin.y.0).abs() < 1.);
    assert!(
        (bounds.origin.x.0 + bounds.size.width.0 - cover.origin.x.0 - cover.size.width.0).abs()
            < 1.
    );
    assert!(!ui.shows("更多"));
    ui.long_press("id:social-cover-0")?;
    assert!(ui.shows("动态菜单") && !ui.shows("视频播放"));
    for (state, title) in [(true, "已加入"), (false, "已移出")] {
        ui.press(button)?;
        assert!(ui.shows(title));
        assert_eq!(ui.screen().accessibility_state(button)?.selected, state);
    }
    let collapsed = height(&ui);
    ui.press("text:展开全文")?;
    assert!(height(&ui) > collapsed);
    ui.press("text:收起")?;
    assert_eq!(height(&ui), collapsed);
    assert_eq!(
        ui.screen()
            .texts()
            .iter()
            .filter(|s| **s == "溪流实录")
            .count(),
        1
    );
    for (id, expected) in [
        ("id:social-author-0", "作者空间"),
        ("id:social-body-0", "动态阅读"),
        ("id:social-cover-0", "视频播放"),
        ("id:social-body-1-original", "原动态"),
        ("id:social-picture-1-original-2", "大图三"),
        ("id:social-summary-2", "专栏阅读"),
        ("id:social-media-3", "进入直播"),
        ("id:social-body-4", "动态阅读"),
        ("text:溪流实录", "视频播放"),
    ] {
        let bounds = ui.screen().layout(id)?.ok_or(id)?.bounds;
        assert!(
            bounds.size.width.0 > 0. && bounds.origin.x.0 + bounds.size.width.0 <= 320.,
            "{id}: {bounds:?}"
        );
        ui.press(id)?;
        assert!(ui.shows(expected), "{id} should open {expected}");
    }
    let left = ui
        .screen()
        .layout("id:social-picture-1-original-0")?
        .ok_or("image")?
        .bounds;
    let right = ui
        .screen()
        .layout("id:social-picture-1-original-1")?
        .ok_or("image")?
        .bounds;
    assert!(left.size.width.0 > 100. && (left.size.width.0 - left.size.height.0).abs() < 1.);
    assert!(right.origin.x.0 >= left.origin.x.0 + left.size.width.0);
    Ok(())
}

#[component]
fn DesktopPost() -> impl IntoElement {
    let selected = signal("");
    let activate = move |action| {
        selected.set(match action {
            Action::Open(Target::Online(_)) => "打开视频",
            Action::Open(Target::Creator(_)) => "打开作者",
            _ => "阅读正文",
        })
    };
    let mut video = sample();
    video.title = "溪流实录".into();
    video.media = Some(media(
        "溪流实录",
        Target::Online(VideoLink {
            id: VideoId::Av(NonZeroU64::MIN),
            part: None,
            start: None,
        }),
    ));
    view()
        .size_full()
        .child(text(move || selected.get()))
        .child(
            view()
                .w_full()
                .on_press(move || activate(Action::Read))
                .child(large_post(
                    "0",
                    &video,
                    crate::policy::reactive_context(
                        crate::policy::DeviceKind::AndroidTv,
                        signal(false),
                        Some(540.),
                    ),
                    610.,
                    activate,
                )),
        )
}

#[test]
fn desktop_attachment_and_author_are_distinct_targets() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<DesktopPost>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(610.),
        height: px(640.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    for (id, title) in [
        ("id:social-media-0", "打开视频"),
        ("id:social-author-0", "打开作者"),
        ("id:social-body-0", "阅读正文"),
    ] {
        ui.press(id)?;
        assert!(ui.shows(title));
    }
    assert!(
        ui.screen()
            .layout("id:social-cover-0")?
            .unwrap()
            .bounds
            .size
            .width
            .0
            < 300.
    );
    Ok(())
}

#[component]
fn InteractiveDynamicCardFixture() -> impl IntoElement {
    let ctx = crate::policy::reactive_context(
        crate::policy::DeviceKind::Handheld,
        signal(false),
        Some(412.),
    );
    let selected = signal("none");
    let activate = move |action| {
        selected.set(match action {
            Action::Like => "liked",
            Action::Repost => "reposted",
            Action::Menu => "menu",
            Action::Vote(..) => "vote",
            Action::Reservation(..) => "reservation",
            _ => "other",
        });
    };
    let mut post = sample();
    post.pinned = true;
    post.vote = Some((NonZeroU64::new(11).unwrap(), Some("选择封面".into())));
    post.reservation = Some(app_core::dynamics::Reservation {
        id: NonZeroU64::new(22).unwrap(),
        title: "新品发布会".into(),
        time: Some("明晚 19:00".into()),
        participation: Some("520 人预约".into()),
        total: Some(520),
        control: app_core::dynamics::ReservationControl::Toggle(
            app_core::dynamics::ReservationToggle {
                status: 0,
                checked_status: 1,
                check_label: "已预约".into(),
                uncheck_label: "预约".into(),
            },
        ),
    });
    view()
        .size_full()
        .p(px(12.))
        .gap(px(8.))
        .child(text(move || selected.get()))
        .child(post_view(
            ctx,
            "0",
            &post,
            ctx.get_untracked().content_width().min(748.),
            false,
            move || selected.get() == "reservation",
            activate,
            |_, _| None,
        ))
}

#[test]
fn social_card_exposes_pinned_badge_vote_reservation_and_more_actions() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<InteractiveDynamicCardFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(412.),
        height: px(900.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    assert!(ui.screen().texts().iter().any(|text| text.contains("置顶")));
    assert!(ui.shows("选择封面"));
    assert!(ui.shows("新品发布会"));
    ui.press("id:dynamic-vote-card-0")?;
    assert!(ui.shows("vote"));
    ui.press("id:dynamic-reservation-toggle-0")?;
    assert!(ui.shows("reservation"));
    assert!(ui.shows("处理中…"));
    assert!(!ui.shows("更多"));
    ui.long_press("id:social-author-0")?;
    assert!(ui.shows("menu"));
    assert!(ui.shows("预约"));
    Ok(())
}

#[component]
fn TabletDesktopParityFixture() -> impl IntoElement {
    let ctx = crate::policy::reactive_context(
        crate::policy::DeviceKind::Handheld,
        signal(false),
        Some(800.),
    );
    let selected = signal("none");
    let activate = move |action| {
        selected.set(match action {
            Action::Read => "detail",
            Action::Menu => "menu",
            Action::Topic(_) => "topic",
            Action::Like => "like",
            _ => "other",
        });
    };
    let mut quoted = sample();
    quoted.pictures = vec![Picture {
        url: "https://i0.hdslb.com/tall.jpg".into(),
        size: Some((400, 1600)),
    }];
    let mut post = sample();
    post.pinned = true;
    post.private = true;
    post.topic = Some(app_core::dynamics::Topic {
        id: NonZeroU64::new(7).unwrap(),
        name: "鸣潮".into(),
    });
    post.media = Some(PostMedia {
        label: "桌面对齐测试视频".into(),
        target: Some(Target::Online(VideoLink {
            id: VideoId::Av(NonZeroU64::MIN),
            part: None,
            start: None,
        })),
        cover: Some("https://i0.hdslb.com/cover.jpg".into()),
        duration: Some(std::time::Duration::from_secs(95)),
        views: Some("1.7万播放".into()),
        danmaku: Some("20弹幕".into()),
        detail: None,
    });
    post.original = Some(Box::new(quoted));
    view()
        .size_full()
        .p(px(16.))
        .child(text(move || selected.get()))
        .child(post_view(
            ctx,
            "0",
            &post,
            748.,
            false,
            || false,
            activate,
            |_, _| None,
        ))
}

#[test]
fn tablet_dynamics_card_matches_desktop_header_stacked_video_quote_and_footer() -> Result<(), String>
{
    let mut cfg = EngineConfig::new(windowed_root::<TabletDesktopParityFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(780.),
        height: px(1200.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    for want in [
        "置顶",
        "仅自己可见",
        "鸣潮",
        "桌面对齐测试视频",
        "1.7万",
        "弹幕 20",
        "原动态",
        "长图",
        "详情",
    ] {
        assert!(ui.shows(want), "missing {want}");
    }
    assert!(!ui.shows("弹幕 20弹幕"));
    assert!(!ui.shows("1.7万播放"));
    let cover = ui
        .screen()
        .layout("id:social-cover-0")?
        .ok_or("social-cover-0")?
        .bounds;
    assert!(
        cover.size.width.0 > 350.,
        "single-column tablet video cover should stack wide like desktop: {:?}",
        cover
    );
    ui.press("id:social-topic-0")?;
    assert!(ui.shows("topic"));
    ui.press("id:social-more-0")?;
    assert!(ui.shows("menu"));
    ui.press("id:social-detail-0")?;
    assert!(ui.shows("detail"));
    Ok(())
}

#[component]
fn TwoColumnDesktopParityFixture() -> impl IntoElement {
    let ctx = crate::policy::reactive_context(
        crate::policy::DeviceKind::Handheld,
        signal(false),
        Some(800.),
    );
    let activate = move |_action| {};

    let mut video_post = sample();
    video_post.title = String::new();
    video_post.text = String::new();
    video_post.media = Some(PostMedia {
        label: "【TOP100】2026中文说唱年度个人推荐100首".into(),
        target: Some(Target::Online(VideoLink {
            id: VideoId::Av(NonZeroU64::MIN),
            part: None,
            start: None,
        })),
        cover: Some("https://i0.hdslb.com/video.jpg".into()),
        duration: Some(std::time::Duration::from_secs(4109)),
        views: Some("462".into()),
        danmaku: Some("1".into()),
        detail: None,
    });

    let mut game_post = sample();
    game_post.title = String::new();
    game_post.text = "#鸣潮#\n“起始，亦是终焉。”\n下载游戏：网页链接".into();
    game_post.pictures = vec![Picture {
        url: "https://i0.hdslb.com/wuwa.jpg".into(),
        size: Some((1080, 1080)),
    }];
    game_post.media = Some(PostMedia {
        label: "鸣潮".into(),
        target: None,
        cover: Some("https://i0.hdslb.com/game.jpg".into()),
        duration: None,
        views: None,
        danmaku: None,
        detail: Some("游戏"),
    });

    let card = |id: &'static str, post: &PostPreview| {
        view()
            .test_id(&format!("grid-card-{id}"))
            .flex_1()
            .min_w_0()
            .flex_col()
            .border_1()
            .border_color(tokens::hairline_strong)
            .bg(tokens::SURFACE)
            .rounded(px(tokens::radius::MD))
            .px(px(14.))
            .py(px(12.))
            .child(post_view(
                ctx,
                id,
                post,
                593.,
                true,
                || false,
                activate,
                |_, _| None,
            ))
    };

    view().size_full().p(px(16.)).child(
        view()
            .w_full()
            .flex_row()
            .items_stretch()
            .gap(px(14.))
            .child(card("left", &video_post))
            .child(card("right", &game_post)),
    )
}

#[test]
fn two_column_dynamics_aligns_card_heights_pairs_photo_beside_text_and_keeps_game_card_compact()
-> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<TwoColumnDesktopParityFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(1232.),
        height: px(900.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;

    let left_card = ui
        .screen()
        .layout("id:grid-card-left")?
        .ok_or("left card")?
        .bounds;
    let right_card = ui
        .screen()
        .layout("id:grid-card-right")?
        .ok_or("right card")?
        .bounds;
    assert!(
        (left_card.size.height.0 - right_card.size.height.0).abs() < 1.,
        "left and right cards in the same row must have equal height: left={:?}, right={:?}",
        left_card,
        right_card
    );
    assert!(
        right_card.size.height.0 < 360.,
        "paired photo + compact game card must stay compact like desktop: {:?}",
        right_card
    );

    let left_detail = ui
        .screen()
        .layout("id:social-detail-left")?
        .ok_or("left detail")?
        .bounds;
    let right_detail = ui
        .screen()
        .layout("id:social-detail-right")?
        .ok_or("right detail")?
        .bounds;
    assert!(
        (left_detail.origin.y.0 - right_detail.origin.y.0).abs() < 2.,
        "action bars should align at the bottom of stretched cards: left={:?}, right={:?}",
        left_detail,
        right_detail
    );

    let game_cover = ui
        .screen()
        .layout("id:social-cover-right")?
        .ok_or("game cover")?
        .bounds;
    assert!(
        game_cover.size.width.0 <= 121. && game_cover.size.height.0 <= 70.,
        "game promotion attachment cover must stay compact 120x68 like desktop: {:?}",
        game_cover
    );
    assert!(ui.shows("游戏"));

    let body = ui
        .screen()
        .layout("id:social-body-right")?
        .ok_or("right body")?
        .bounds;
    let photo = ui
        .screen()
        .layout("id:social-picture-right-0")?
        .ok_or("right photo")?
        .bounds;
    assert!(
        photo.origin.x.0 > body.origin.x.0 + 100.,
        "photo should pair beside text/game card in 2-column grid: body={:?}, photo={:?}",
        body,
        photo
    );
    assert!(
        photo.size.height.0 <= 181.,
        "paired single photo height should stay <= 180dp like desktop: {:?}",
        photo
    );
    Ok(())
}

#[test]
fn single_photo_url_preserves_landscape_aspect_ratio_without_square_crop() {
    let landscape = Picture {
        url: "https://i0.hdslb.com/bfs/new_dyn/demo.jpg".into(),
        size: Some((1920, 1080)),
    };
    let single = photo_url(&landscape, true);
    assert!(
        single.contains("@960w_540h_1c.webp"),
        "single 16:9 photo should request proportional thumbnail, got: {single}"
    );
    let album = photo_url(&landscape, false);
    assert!(
        album.contains("@320w_320h_1c.webp"),
        "album tile should still request 320x320 square thumbnail, got: {album}"
    );
    let tall = Picture {
        url: "https://i0.hdslb.com/bfs/new_dyn/tall.jpg".into(),
        size: Some((400, 2000)),
    };
    assert_eq!(photo_url(&tall, true), tall.url);
}

#[component]
fn StretchedVideoAndReservationFixture() -> impl IntoElement {
    let ctx = crate::policy::reactive_context(
        crate::policy::DeviceKind::Handheld,
        signal(false),
        Some(800.),
    );
    let activate = move |_action| {};

    let mut left_post = sample();
    left_post.title = "视频预告".into();
    left_post.text = "“你确定24号的平安夜 25号圣诞节 31号跨年 1号元旦 还有14号的情人节 你都是一个人过吗 你不会孤单吗”\n\n“我只是没有对象 我又不是没有班上”".into();
    left_post.pictures = vec![Picture {
        url: "https://i0.hdslb.com/rance.jpg".into(),
        size: Some((1920, 1080)),
    }];
    left_post.reservation = Some(app_core::dynamics::Reservation {
        id: NonZeroU64::new(33).unwrap(),
        title: "视频预约：兰斯3③ | 决战霍霍峡".into(),
        time: Some("2027年1月2日 11:30发布".into()),
        participation: Some("114人预约".into()),
        total: Some(114),
        control: app_core::dynamics::ReservationControl::Toggle(
            app_core::dynamics::ReservationToggle {
                status: 0,
                checked_status: 1,
                check_label: "已预约".into(),
                uncheck_label: "预约".into(),
            },
        ),
    });

    let mut right_post = sample();
    right_post.title = String::new();
    right_post.text = String::new();
    right_post.media = Some(PostMedia {
        label: "西格莉卡 Sakuranbo 【鸣潮MMD】".into(),
        target: Some(Target::Online(VideoLink {
            id: VideoId::Av(NonZeroU64::MIN),
            part: None,
            start: None,
        })),
        cover: Some("https://i0.hdslb.com/video.jpg".into()),
        duration: Some(std::time::Duration::from_secs(25)),
        views: Some("2.6万".into()),
        danmaku: Some("21".into()),
        detail: None,
    });

    let card = |id: &'static str, post: &PostPreview| {
        view()
            .test_id(&format!("stretch-card-{id}"))
            .flex_1()
            .min_w_0()
            .flex_col()
            .border_1()
            .border_color(tokens::hairline_strong)
            .bg(tokens::SURFACE)
            .rounded(px(tokens::radius::MD))
            .px(px(14.))
            .py(px(12.))
            .child(post_view(
                ctx,
                id,
                post,
                593.,
                true,
                || false,
                activate,
                |_, _| None,
            ))
    };

    view().size_full().p(px(16.)).child(
        view()
            .w_full()
            .flex_row()
            .items_stretch()
            .gap(px(14.))
            .child(card("left", &left_post))
            .child(card("right", &right_post)),
    )
}

#[test]
fn reservation_sits_above_actions_short_post_does_not_expand_and_sibling_video_grows()
-> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<StretchedVideoAndReservationFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(1232.),
        height: px(900.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;

    assert!(
        !ui.shows("展开全文"),
        "5-line post should not show false expand button"
    );
    assert!(ui.shows("播放 2.6万 · 弹幕 21"));

    let res_bounds = ui
        .screen()
        .layout("id:dynamic-reservation-card-left")?
        .ok_or("reservation card")?
        .bounds;
    let detail_bounds = ui
        .screen()
        .layout("id:social-detail-left")?
        .ok_or("left detail")?
        .bounds;
    assert!(
        res_bounds.origin.y.0 + res_bounds.size.height.0 <= detail_bounds.origin.y.0 + 1.,
        "reservation card must sit above the action bar: res={:?}, detail={:?}",
        res_bounds,
        detail_bounds
    );

    let video_cover = ui
        .screen()
        .layout("id:social-cover-right")?
        .ok_or("right video cover")?
        .bounds;
    assert!(
        video_cover.size.width.0 > 240.,
        "sibling video cover should scale up inside stretched slot like desktop: {:?}",
        video_cover
    );
    Ok(())
}

#[test]
fn inline_tags_render_as_topic_and_search_links_in_both_spans_and_plain_fallback() {
    let topic = app_core::dynamics::Topic {
        id: NonZeroU64::new(7).unwrap(),
        name: "鸣潮".into(),
    };
    let mut from_text = sample();
    from_text.topic = Some(topic.clone());
    from_text.text = "#鸣潮# 看看 #崩坏：星穹铁道# https://example.com/a".into();
    from_text.spans.clear();
    let phone_card = model(&from_text, false, false, true, true);
    assert!(phone_card.detail.is_some());
    assert!(matches!(
        &phone_card.runs[0],
        Run::Link { label, action: Action::Topic(matched), .. }
            if label == "#鸣潮#" && matched == &topic
    ));
    assert!(matches!(
        &phone_card.runs[2],
        Run::Link { label, action: Action::Search(term), .. }
            if label == "#崩坏：星穹铁道#" && term == "崩坏：星穹铁道"
    ));
    assert!(matches!(
        &phone_card.runs[4],
        Run::Link { label, action: Action::OpenUrl(url), .. }
            if label == "https://example.com/a" && url == "https://example.com/a"
    ));
    let tv_card = model(&from_text, false, true, false, false);
    assert!(tv_card.detail.is_none());
    assert!(matches!(
        &tv_card.runs[2],
        Run::Link { label, action: Action::Search(term), .. }
            if label == "#崩坏：星穹铁道#" && term == "崩坏：星穹铁道"
    ));
    assert!(matches!(&tv_card.runs[4], Run::Plain(text) if text == "https://example.com/a"));

    let mut from_spans = sample();
    from_spans.topic = Some(topic.clone());
    from_spans.text = "#鸣潮# #原神#".into();
    from_spans.spans = vec![
        app_core::article::ArticleSpan {
            text: "#鸣潮#".into(),
            link: Some(topic.url()),
            ..Default::default()
        },
        app_core::article::ArticleSpan {
            text: " ".into(),
            ..Default::default()
        },
        app_core::article::ArticleSpan {
            text: "#原神#".into(),
            link: Some(app_core::links::PageLink::search_url("原神")),
            ..Default::default()
        },
    ];
    let spans_card = model(&from_spans, false, false, true, true);
    assert!(matches!(
        &spans_card.runs[0],
        Run::Link { label, action: Action::Topic(matched), .. }
            if label == "#鸣潮#" && matched == &topic
    ));
    assert!(matches!(
        &spans_card.runs[2],
        Run::Link { label, action: Action::Search(term), .. }
            if label == "#原神#" && term == "原神"
    ));
}
