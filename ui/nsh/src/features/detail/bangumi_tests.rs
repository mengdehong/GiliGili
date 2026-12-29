use super::*;
use app_core::{
    article::ArticleSource,
    links::Bvid,
    pgc::{
        EpisodeSection, FollowStatus, Rating, Season, SeasonChoice, SeasonEpisode, SeasonKind,
        SeasonOwner, SeasonStats, SeasonViewing,
    },
    pgc_reviews::{
        Review, ReviewCursor, ReviewId, ReviewKind, ReviewPage, ReviewScore, ReviewSort,
    },
};
use mobile_client::catalog::engagement::{Status, Subscription};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::json;
use std::{num::NonZeroU64, rc::Rc};

fn sample_series(kind: SeasonKind) -> Arc<Detail> {
    sample_series_with_seasons(kind, Vec::new())
}

fn sample_series_with_seasons(kind: SeasonKind, seasons: Vec<SeasonChoice>) -> Arc<Detail> {
    let ep_id = NonZeroU64::new(1001).unwrap();
    let bvid = Bvid::from_aid(NonZeroU64::new(42).unwrap()).unwrap();
    let episode = |idx: u64, title: &str, preview: Option<&str>| SeasonEpisode {
        id: NonZeroU64::new(1000 + idx).unwrap(),
        title: title.into(),
        cover: None,
        badge: (idx > 1).then(|| "会员".into()),
        restriction: None,
        preview: preview.map(str::to_owned),
        aid: NonZeroU64::new(41 + idx),
        bvid: Some(bvid.clone()),
        cid: NonZeroU64::new(76 + idx),
        duration_ms: 1_440_000,
    };
    let season = Season {
        id: NonZeroU64::new(2001).unwrap(),
        kind,
        category: None,
        media_id: NonZeroU64::new(3001),
        title: if kind == SeasonKind::Anime {
            "星海物语".into()
        } else {
            "银幕纪事".into()
        },
        subtitle: None,
        description: "作品简介内容".into(),
        cover: None,
        areas: vec!["日本".into()],
        styles: vec!["科幻".into()],
        rating: Some(Rating {
            score: 9.6,
            count: Some(12_000),
        }),
        stats: SeasonStats {
            views: Some(520_000),
            danmakus: Some(18_000),
            follow_text: None,
        },
        update: Some("全12话".into()),
        published: None,
        seasons,
        sections: vec![EpisodeSection {
            title: "正片".into(),
            episodes: vec![
                episode(1, "第1话 启程", Some("会员专享试看")),
                episode(2, "第2话 远航与星尘的边界", None),
                episode(3, "第3话 抵达轨道站", None),
                episode(4, "第4话 静默信号", None),
            ],
        }],
        selected: Some((0, 0)),
        resume: None,
        viewing: SeasonViewing::default(),
        owner: Some(SeasonOwner {
            name: Some("不应渲染的出品方".into()),
            id: NonZeroU64::new(999),
        }),
    };
    let ep = &season.sections[0].episodes[0];
    let video = ep.detail(&season).unwrap();
    let requested = ep.video_link().unwrap();
    Arc::new(Detail::for_series_test(season, ep_id, video, requested))
}

fn sample_review(id: u64, author: &str, title: Option<&str>, content: &str) -> Review {
    Review {
        id: ReviewId::new(id),
        author_id: NonZeroU64::new(id),
        author: author.into(),
        avatar: None,
        likes: Some(42),
        title: title.map(str::to_owned),
        content: content.into(),
        date: Some("2025-08-01".into()),
        score: Some(ReviewScore::Five),
        article: None,
    }
}

fn render_fixture(shell: Shell, kind: SeasonKind) -> View {
    render_detail_fixture(shell, sample_series(kind))
}

fn render_detail_fixture(shell: Shell, detail: Arc<Detail>) -> View {
    shell
        .preferences
        .update(|prefs| prefs.apply_layout(Default::default()));
    let nav = Navigation::new();
    let grid_link: GridLink = stored(Rc::new(|_, _| {}));
    let d = Details::new(
        shell,
        detail,
        nav,
        grid_link,
        None,
        None,
        LaunchMode::Fresh {
            start_audio: false,
            follow: None,
            watch_later: false,
        },
    );
    let panel = d.workspace.actions().expect("actions panel");
    if shell.tv {
        d.player.set_full(false);
    }
    on_host_event("test.cmd", move |value| match value.as_str() {
        Some("sub-unfollowed") => {
            panel.test_clear_busy();
            panel.test_set_subscription(
                Some(Subscription {
                    actor: NonZeroU64::MIN,
                    season: NonZeroU64::new(2001).unwrap(),
                    status: FollowStatus::Unfollowed,
                }),
                false,
            );
        }
        Some("sub-watching") => {
            panel.test_clear_busy();
            panel.test_apply_subscription(
                d,
                FollowStatus::Unfollowed,
                Subscription {
                    actor: NonZeroU64::MIN,
                    season: NonZeroU64::new(2001).unwrap(),
                    status: FollowStatus::Watching,
                },
            );
        }
        Some("sub-plan") => {
            panel.test_clear_busy();
            panel.test_apply_subscription(
                d,
                FollowStatus::Watching,
                Subscription {
                    actor: NonZeroU64::MIN,
                    season: NonZeroU64::new(2001).unwrap(),
                    status: FollowStatus::Plan,
                },
            );
        }
        Some("sub-finished") => {
            panel.test_clear_busy();
            panel.test_apply_subscription(
                d,
                FollowStatus::Plan,
                Subscription {
                    actor: NonZeroU64::MIN,
                    season: NonZeroU64::new(2001).unwrap(),
                    status: FollowStatus::Finished,
                },
            );
        }
        Some("sub-cancel") => {
            panel.test_clear_busy();
            panel.test_apply_subscription(
                d,
                FollowStatus::Finished,
                Subscription {
                    actor: NonZeroU64::MIN,
                    season: NonZeroU64::new(2001).unwrap(),
                    status: FollowStatus::Unfollowed,
                },
            );
        }
        Some("sub-guest") => {
            panel.test_clear_busy();
            panel.test_set_subscription(None, true);
            panel.test_set_status(None, true);
        }
        Some("ep-ready") => {
            panel.test_clear_busy();
            panel.test_set_status(
                Some(Status {
                    actor: NonZeroU64::MIN,
                    liked: false,
                    disliked: false,
                    coins: 0,
                    favorited: false,
                }),
                false,
            );
        }
        Some("ep-reacted") => {
            panel.test_clear_busy();
            panel.test_set_status(
                Some(Status {
                    actor: NonZeroU64::MIN,
                    liked: true,
                    disliked: false,
                    coins: 2,
                    favorited: true,
                }),
                false,
            );
        }
        Some("reviews-error") => {
            let r = panel.test_reviews();
            r.test_cancel_load();
            r.apply_result(
                r.test_kind(),
                false,
                Err(RequestError::Retryable("评价接口暂时不可用".into())),
            );
        }
        Some("reviews-empty") => {
            let r = panel.test_reviews();
            r.test_cancel_load();
            r.apply_result(
                r.test_kind(),
                false,
                Ok(ReviewPage {
                    items: Vec::new(),
                    next: None,
                    total: Some(0),
                }),
            );
        }
        Some("reviews-page1") => {
            let r = panel.test_reviews();
            r.test_cancel_load();
            let items = if r.test_kind() == ReviewKind::Long {
                let mut long = sample_review(
                    1,
                    "观影者甲",
                    Some("深度长评标题"),
                    "这是一条测试评价正文，用于验证星级、摘要与全文展示。",
                );
                long.avatar = Some("https://i0.hdslb.com/bfs/face/long.jpg".into());
                long.article = Some(ArticleSource::Read(NonZeroU64::new(6105314).unwrap()));
                vec![long]
            } else {
                let mut brief = sample_review(1, "观影者甲", None, "神作");
                brief.likes = None;
                let long_short = sample_review(
                    3,
                    "观影者丙",
                    None,
                    &"这是一段超过一百四十个字符的较长短评内容，用来确认只有真正超长的短评才会显示查看全文按钮。".repeat(4),
                );
                vec![brief, long_short]
            };
            r.apply_result(
                r.test_kind(),
                false,
                Ok(ReviewPage {
                    items,
                    next: Some(ReviewCursor("cursor-2".into())),
                    total: Some(25),
                }),
            );
        }
        Some("reviews-more-err") => {
            let r = panel.test_reviews();
            r.test_cancel_load();
            r.test_mark_loading_more();
            r.apply_result(
                r.test_kind(),
                true,
                Err(RequestError::Retryable("网络波动".into())),
            );
        }
        Some("reviews-page2") => {
            let r = panel.test_reviews();
            r.test_cancel_load();
            r.test_mark_loading_more();
            r.apply_result(
                r.test_kind(),
                true,
                Ok(ReviewPage {
                    items: vec![
                        sample_review(1, "观影者甲", None, "重复条目应去重"),
                        sample_review(2, "观影者乙", None, "第二页新增短评正文"),
                    ],
                    next: None,
                    total: Some(25),
                }),
            );
        }
        Some("set-comment-total") => {
            d.discussion.test_set_total(Some(12_000));
        }
        Some("assert-one-tap-busy") => {
            assert!(
                panel.test_busy() || panel.test_login_open(),
                "unfollowed subscribe should commit immediately"
            );
        }
        Some("assert-sort-newest") => {
            assert!(panel.test_reviews().test_sort() == ReviewSort::Newest);
        }
        Some("assert-modal-open") => {
            assert!(d.modal_open(), "expected detail modal_open() to be true");
        }
        Some("assert-modal-closed") => {
            assert!(!d.modal_open(), "expected detail modal_open() to be false");
        }
        _ => {}
    });
    d.render()
}

#[component]
fn AnimeFixture() -> impl IntoElement {
    crate::with_shell(|shell| render_fixture(shell, SeasonKind::Anime))
}

#[component]
fn FilmFixture() -> impl IntoElement {
    crate::with_shell(|shell| render_fixture(shell, SeasonKind::Film))
}

#[component]
fn MultiSeasonAnimeFixture() -> impl IntoElement {
    crate::with_shell(|shell| {
        let seasons = vec![
            SeasonChoice {
                id: NonZeroU64::new(2001).unwrap(),
                title: "第一季".into(),
                progress: None,
            },
            SeasonChoice {
                id: NonZeroU64::new(2002).unwrap(),
                title: "第二季".into(),
                progress: None,
            },
        ];
        render_detail_fixture(
            shell,
            sample_series_with_seasons(SeasonKind::Anime, seasons),
        )
    })
}

fn build_fixture(
    kind: SeasonKind,
    tv: bool,
    smallest_width_dp: u16,
    width: f32,
    height: f32,
) -> Result<(tempfile::TempDir, Headless), String> {
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = match kind {
        SeasonKind::Film => windowed_root::<FilmFixture>(),
        _ => windowed_root::<AnimeFixture>(),
    }
    .app_id("io.github.giligili.bangumi")
        .capabilities_json(
            r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.codecs","giligili.fullscreen","giligili.canBack","test.cmd"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(width),
        height: px(height),
    };
    cfg.support_dir = Some(private.path().join("runtime"));
    cfg.data_dir = Some(private.path().join("state"));
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": tv,
                "smallest_width_dp": smallest_width_dp,
                "secure_storage": true,
                "offline": true,
                "clipboard": true,
                "files": crate::fixture_storage().join("files"),
                "cache": crate::fixture_storage().join("cache")
            }),
        )
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.fullscreen", "giligili.canBack"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    Ok((private, ui))
}

#[test]
fn phone_pgc_detail_guards_owner_supports_one_tap_subscribe_episode_reactions_and_adaptive_reviews()
-> Result<(), String> {
    let (_root, mut ui) = build_fixture(SeasonKind::Anime, false, 360, 360., 740.)?;
    ui.wait_for("id:detail-subscribe")?;
    assert!(ui.screen().id("id:detail-creator").is_err());
    assert!(ui.shows("追番"));
    assert!(ui.shows("9.6 评价"));
    assert!(ui.shows("全12话"));
    assert!(ui.shows("会员专享试看"));
    for id in ["id:detail-subscribe", "id:detail-reviews"] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(cell.bounds.size.height.0 >= 44., "{id}: {:?}", cell.bounds);
    }
    let parts_bar = ui
        .screen()
        .layout("id:detail-parts")?
        .ok_or("detail-parts")?;
    assert!(
        (parts_bar.bounds.size.height.0 - 38.).abs() < 1.,
        "detail-parts height: {:?}",
        parts_bar.bounds
    );
    assert!(
        parts_bar.bounds.size.width.0 >= 320.,
        "detail-parts should be full-width info bar: {:?}",
        parts_bar.bounds
    );
    assert!(ui.screen().matches("id:detail-parts >> text:选集 ·")?);
    assert!(ui.screen().matches("id:detail-parts >> text:第1话 启程")?);
    assert!(ui.screen().matches("id:detail-parts >> text:1/4")?);

    let mut widths = Vec::new();
    for id in [
        "id:detail-like",
        "id:detail-coin",
        "id:detail-favorite",
        "id:download-open",
        "id:detail-share",
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!cell.hidden && !cell.clipped, "{id}");
        widths.push(cell.bounds.size.width.0);
    }
    assert!(widths.iter().all(|w| (*w - widths[0]).abs() < 1.5));

    ui.send_host_event("test.cmd", json!("sub-guest"))?;
    ui.press("id:detail-subscribe")?;
    ui.wait_for("id:account-back")?;
    ui.back()?;
    ui.wait_for_gone("id:account-back", std::time::Duration::from_secs(2))?;
    ui.press("id:detail-like")?;
    ui.wait_for("id:account-back")?;
    ui.back()?;
    ui.wait_for_gone("id:account-back", std::time::Duration::from_secs(2))?;

    ui.send_host_event("test.cmd", json!("sub-unfollowed"))?;
    ui.press("id:detail-subscribe")?;
    ui.send_host_event("test.cmd", json!("assert-one-tap-busy"))?;
    assert!(!ui.shows("追更状态"));
    ui.send_host_event("test.cmd", json!("sub-watching"))?;
    ui.wait_for("text:已追番 · 在看")?;
    assert!(
        ui.screen()
            .accessibility_state("id:detail-subscribe")?
            .selected
    );

    ui.press("id:detail-subscribe")?;
    ui.wait_for("id:detail-actions-menu")?;
    assert!(ui.shows("追更状态"));
    assert!(ui.shows("想看") && ui.shows("在看") && ui.shows("看过") && ui.shows("取消追番"));
    ui.back()?;

    ui.send_host_event("test.cmd", json!("sub-plan"))?;
    ui.wait_for("text:已追番 · 想看")?;
    ui.send_host_event("test.cmd", json!("sub-finished"))?;
    ui.wait_for("text:已追番 · 看过")?;
    ui.send_host_event("test.cmd", json!("sub-cancel"))?;
    ui.wait_for("text:追番")?;

    ui.send_host_event("test.cmd", json!("ep-ready"))?;
    ui.press("id:detail-coin")?;
    ui.wait_for("id:video-coin-popover")?;
    assert!(ui.shows("投币支持 UP 主") && ui.shows("1 枚") && ui.shows("2 枚"));
    assert!(ui.screen().id("id:coin-also-like").is_ok());
    assert!(ui.screen().id("id:detail-actions-menu").is_err());
    ui.back()?;
    ui.wait_for_gone("id:video-coin-popover", std::time::Duration::from_secs(2))?;

    ui.send_host_event("test.cmd", json!("ep-reacted"))?;
    for id in ["id:detail-like", "id:detail-coin", "id:detail-favorite"] {
        assert!(ui.screen().accessibility_state(id)?.selected, "{id}");
    }
    assert!(ui.shows("点赞") && ui.shows("投币") && ui.shows("收藏"));

    ui.press("id:detail-reviews")?;
    ui.wait_for("id:pgc-reviews")?;
    ui.wait_for("id:reviews-header-rating")?;
    for id in ["id:reviews-tab-long", "id:reviews-tab-short"] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(cell.bounds.size.height.0 >= 44., "{id}: {:?}", cell.bounds);
    }
    let sort_shell = ui.screen().layout("id:reviews-sort-group")?.unwrap().bounds;
    assert!(
        (30. ..=32.5).contains(&sort_shell.size.height.0),
        "reviews-sort-group height: {:?}",
        sort_shell
    );
    assert!(ui.shows("作品评价") && ui.shows("9.6") && ui.shows("1.2万人"));
    assert!(!ui.shows("人评分"));
    ui.send_host_event("test.cmd", json!("reviews-error"))?;
    ui.wait_for("id:reviews-error")?;
    assert!(ui.shows("请求暂时失败，请稍后重试") && ui.shows("重试"));

    ui.send_host_event("test.cmd", json!("reviews-empty"))?;
    ui.wait_for("id:reviews-empty")?;
    assert!(ui.shows("暂无长评"));
    assert!(ui.screen().id("id:reviews-tab-short").is_ok());

    ui.send_host_event("test.cmd", json!("reviews-page1"))?;
    ui.wait_for("id:review-item-0")?;
    assert!(ui.shows("深度长评标题") && ui.shows("阅读全文") && ui.shows("长评 25"));
    assert!(ui.screen().id("id:review-footer-0").is_ok());

    ui.press("id:reviews-tab-short")?;
    ui.send_host_event("test.cmd", json!("reviews-empty"))?;
    ui.wait_for("text:暂无短评")?;

    ui.press("id:reviews-sort-newest")?;
    ui.send_host_event("test.cmd", json!("assert-sort-newest"))?;
    ui.send_host_event("test.cmd", json!("reviews-page1"))?;
    ui.wait_for("id:review-item-0")?;
    ui.wait_for("id:review-item-1")?;
    assert!(ui.shows("观影者甲") && ui.shows("5星") && ui.shows("神作"));
    assert!(ui.shows("短评 25"));
    assert!(ui.screen().id("id:review-footer-0").is_err());
    assert!(ui.screen().id("id:review-footer-1").is_ok());
    assert!(ui.shows("查看全文"));

    ui.send_host_event("test.cmd", json!("reviews-more-err"))?;
    ui.wait_for("id:reviews-more-retry")?;
    assert!(ui.shows("观影者甲"));

    ui.send_host_event("test.cmd", json!("reviews-page2"))?;
    ui.wait_for("id:review-item-2")?;
    assert!(ui.screen().id("id:review-item-3").is_err());
    ui.wait_for("id:reviews-end")?;
    assert!(ui.shows("已显示全部评价"));

    ui.press("id:review-item-0")?;
    ui.wait_for("id:review-content")?;
    assert!(ui.shows("评价详情") && ui.shows("神作"));
    ui.back()?;
    assert!(ui.screen().id("id:review-content").is_err());
    assert!(ui.screen().id("id:pgc-reviews").is_ok());

    let portrait_box = ui.screen().layout("id:reviews-panel")?.unwrap().bounds;
    assert!((portrait_box.size.width.0 - 360.).abs() < 2.);

    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    ui.wait_for("id:review-item-1")?;
    let player_box = ui.screen().layout("id:player")?.unwrap().bounds;
    let drawer_box = ui.screen().layout("id:reviews-panel")?.unwrap().bounds;
    assert!((drawer_box.origin.x.0 - player_box.size.width.0).abs() < 2.);
    assert!(drawer_box.size.width.0 >= 320. && drawer_box.origin.x.0 > 400.);
    let tabs_box = ui.screen().layout("id:reviews-tabs")?.unwrap().bounds;
    let sort_box = ui.screen().layout("id:reviews-sort-group")?.unwrap().bounds;
    assert!(sort_box.origin.x.0 - (tabs_box.origin.x.0 + tabs_box.size.width.0) >= 12.);

    ui.set_viewport(Size {
        width: px(700.),
        height: px(360.),
    })?;
    ui.wait_for("id:reviews-controls")?;
    let narrow_drawer = ui.screen().layout("id:reviews-panel")?.unwrap().bounds;
    assert!(narrow_drawer.size.width.0 <= 324.);
    let narrow_tabs = ui.screen().layout("id:reviews-tabs")?.unwrap().bounds;
    let narrow_sort = ui.screen().layout("id:reviews-sort-group")?.unwrap().bounds;
    assert!(narrow_sort.origin.x.0 - (narrow_tabs.origin.x.0 + narrow_tabs.size.width.0) >= 12.);
    assert!(
        ui.screen()
            .accessibility_state("id:reviews-tab-short")?
            .selected
    );
    assert!(
        ui.screen()
            .accessibility_state("id:reviews-sort-newest")?
            .selected
    );

    ui.back()?;
    assert!(ui.screen().id("id:pgc-reviews").is_err());
    Ok(())
}

#[test]
fn film_season_uses_film_follow_copy() -> Result<(), String> {
    let (_root, mut ui) = build_fixture(SeasonKind::Film, false, 360, 360., 740.)?;
    ui.wait_for("id:detail-subscribe")?;
    assert!(ui.shows("追剧"));
    ui.send_host_event("test.cmd", json!("sub-watching"))?;
    ui.wait_for("text:已追剧 · 在看")?;
    ui.press("id:detail-subscribe")?;
    ui.wait_for("id:detail-actions-menu")?;
    ui.wait_for("text:取消追剧")?;
    Ok(())
}

#[test]
fn tv_pgc_exposes_inline_subscribe_dpad_focus_back_stack_and_hides_reviews() -> Result<(), String> {
    let (_root, mut ui) = build_fixture(SeasonKind::Anime, true, 540, 960., 540.)?;
    ui.wait_for("id:detail-action-bar")?;
    for id in [
        "id:detail-subscribe",
        "id:detail-like",
        "id:detail-coin",
        "id:detail-favorite",
        "id:detail-description",
    ] {
        ui.wait_for(id)?;
    }
    assert!(ui.screen().id("id:detail-reviews").is_err());
    assert!(ui.screen().id("id:detail-share").is_err());
    assert!(ui.screen().id("id:detail-more").is_err());
    assert!(ui.screen().id("id:download-open").is_err());
    assert!(!ui.shows("弹幕列表"));

    assert!(ui.screen().layout("id:detail-sidebar-body")?.is_some());
    assert!(ui.screen().id("id:detail-sidebar-recommendations").is_err());

    assert!(ui.screen().id("id:detail-main-comments").is_err());
    assert!(ui.shows("选集") && ui.shows("评论"));

    ui.send_host_event("test.cmd", json!("sub-unfollowed"))?;
    ui.send_host_event("giligili.key", json!("down"))?;
    assert!(
        ui.screen()
            .accessibility_state("id:detail-subscribe")?
            .selected
    );

    ui.send_host_event("giligili.key", json!("ok"))?;
    ui.send_host_event("test.cmd", json!("assert-one-tap-busy"))?;
    ui.send_host_event("test.cmd", json!("sub-watching"))?;
    ui.wait_for("text:已追番 · 在看")?;

    ui.send_host_event("giligili.key", json!("ok"))?;
    ui.wait_for("id:detail-actions-menu")?;
    assert!(ui.shows("追更状态") && ui.shows("想看") && ui.shows("取消追番"));

    ui.send_host_event("giligili.key", json!("back"))?;
    assert!(ui.screen().id("id:detail-actions-menu").is_err());
    assert!(
        ui.screen()
            .accessibility_state("id:detail-subscribe")?
            .selected
    );

    ui.send_host_event("giligili.key", json!("right"))?;
    assert!(ui.screen().accessibility_state("id:detail-like")?.selected);
    Ok(())
}

#[test]
fn tablet_pgc_unifies_one_tap_subscribe_status_label_and_adaptive_reviews_drawer()
-> Result<(), String> {
    let (_root, mut ui) = build_fixture(SeasonKind::Anime, false, 800, 1280., 800.)?;
    ui.wait_for("id:detail-sidebar-toggle")?;
    ui.press("id:detail-sidebar-toggle")?;
    ui.wait_for("id:detail-subscribe")?;
    ui.wait_for("id:detail-reviews")?;
    assert!(ui.shows("追番") && ui.shows("9.6 评价"));

    ui.send_host_event("test.cmd", json!("sub-unfollowed"))?;
    ui.press("id:detail-subscribe")?;
    ui.send_host_event("test.cmd", json!("assert-one-tap-busy"))?;
    assert!(!ui.shows("追更状态"));
    ui.send_host_event("test.cmd", json!("sub-watching"))?;
    ui.wait_for("text:已追番 · 在看")?;

    ui.press("id:detail-reviews")?;
    ui.wait_for("id:pgc-reviews")?;
    let drawer = ui.screen().layout("id:reviews-panel")?.unwrap().bounds;
    assert!(drawer.origin.x.0 > 700.);
    ui.send_host_event("test.cmd", json!("reviews-page1"))?;
    ui.wait_for("id:review-item-0")?;
    assert!(ui.shows("深度长评标题"));
    Ok(())
}

#[test]
fn tablet_film_opens_details_in_theater_from_fullscreen() -> Result<(), String> {
    let (_root, mut ui) = build_fixture(SeasonKind::Film, false, 800, 800., 1280.)?;
    ui.wait_for("id:detail-sidebar-toggle")?;
    assert!(ui.screen().id("id:detail-theater").is_err());
    ui.send_host_event("giligili.shortcut", json!("f"))?;
    assert!(ui.screen().id("id:detail-sidebar-toggle").is_err());
    ui.send_host_event("giligili.shortcut", json!("o"))?;
    ui.wait_for("id:theater-tab-intro")?;
    ui.wait_for("id:detail-subscribe")?;
    assert!(ui.shows("追剧"));
    assert!(ui.screen().id("id:detail-theater").is_err());
    Ok(())
}

#[test]
fn phone_pgc_renders_full_width_parts_and_seasons_bars_and_locks_scroll_on_reviews()
-> Result<(), String> {
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = windowed_root::<MultiSeasonAnimeFixture>()
        .app_id("io.github.giligili.bangumi.seasons")
        .capabilities_json(
            r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.codecs","giligili.fullscreen","giligili.canBack","test.cmd"]}"#,
        );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(360.),
        height: px(740.),
    };
    cfg.support_dir = Some(private.path().join("runtime"));
    cfg.data_dir = Some(private.path().join("state"));
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": false,
                "smallest_width_dp": 360,
                "secure_storage": true,
                "offline": true,
                "clipboard": true,
                "files": crate::fixture_storage().join("files"),
                "cache": crate::fixture_storage().join("cache")
            }),
        )
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.fullscreen", "giligili.canBack"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;

    ui.wait_for("id:detail-parts")?;
    ui.wait_for("id:detail-seasons")?;
    for (id, tag, title, progress) in [
        ("id:detail-parts", "选集 ·", "第1话 启程", "1/4"),
        ("id:detail-seasons", "系列 ·", "第一季", "1/2"),
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(
            (cell.bounds.size.height.0 - 38.).abs() < 1.,
            "{id}: {:?}",
            cell.bounds
        );
        assert!(cell.bounds.size.width.0 >= 320., "{id}: {:?}", cell.bounds);
        assert!(
            ui.screen().matches(&format!("{id} >> text:{tag}"))?,
            "{id} tag"
        );
        assert!(
            ui.screen().matches(&format!("{id} >> text:{title}"))?,
            "{id} title"
        );
        assert!(
            ui.screen().matches(&format!("{id} >> text:{progress}"))?,
            "{id} progress"
        );
    }

    ui.send_host_event("test.cmd", json!("assert-modal-closed"))?;
    ui.press("id:detail-reviews")?;
    ui.wait_for("id:pgc-reviews")?;
    ui.send_host_event("test.cmd", json!("assert-modal-open"))?;

    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    ui.wait_for("id:reviews-panel")?;
    let player_box = ui.screen().layout("id:player")?.unwrap().bounds;
    let drawer_box = ui.screen().layout("id:reviews-panel")?.unwrap().bounds;
    assert!((drawer_box.origin.x.0 - player_box.size.width.0).abs() < 2.);
    ui.send_host_event("test.cmd", json!("assert-modal-open"))?;

    ui.back()?;
    assert!(ui.screen().id("id:pgc-reviews").is_err());
    ui.send_host_event("test.cmd", json!("assert-modal-closed"))?;
    Ok(())
}
