use std::{
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use app_core::{
    Collection, Episode, VideoDetail, VideoPart,
    links::{Bvid, VideoId, VideoLink},
    video::{Note, NotePage, VideoStats},
};
use nsh_client::{
    catalog::{Detail, engagement::Status},
    overlay::Comment,
};
use nsh_core::{Command, platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{DragOptions, Headless, windowed_root};
use serde_json::json;
use ui_model::notes::Page;

use super::*;

fn sample_upload(with_owner: bool) -> Arc<Detail> {
    let bvid = match Bvid::parse("BV1et411b73Z") {
        Some(v) => v,
        None => unreachable!(),
    };
    let video = VideoDetail {
        bvid,
        aid: NonZeroU64::new(1001),
        title: "测试投稿视频标题".into(),
        owner: if with_owner {
            "测试UP主".into()
        } else {
            String::new()
        },
        owner_id: with_owner.then_some(NonZeroU64::MIN),
        owner_avatar: None,
        published_at: None,
        stats: Some(VideoStats {
            views: Some(25_000),
            danmaku: Some(120),
            likes: Some(320),
            replies: Some(45),
            coins: Some(18),
            favorites: Some(64),
            shares: Some(9),
        }),
        staff: vec![],
        supporter: Default::default(),
        warning: None,
        description: "视频简介".into(),
        cover: None,
        collection: None,
        interactive: false,
        redirected_episode: None,
        parts: vec![VideoPart {
            number: NonZeroU32::MIN,
            cid: NonZeroU64::new(7001).unwrap_or(NonZeroU64::MIN),
            title: "第一话".into(),
            duration: Some(Duration::from_secs(300)),
        }],
        playback: Ok(()),
    };
    Arc::new(Detail::upload_fixture(video))
}

fn reset_layout(shell: Shell) {
    shell
        .preferences
        .update(|prefs| prefs.apply_layout(Default::default()));
}

fn render_fixture(shell: Shell, with_owner: bool) -> View {
    reset_layout(shell);
    let nav = Navigation::new();
    let detail = sample_upload(with_owner);
    nav.start(Target::Online(detail.requested.clone()));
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
    if let Some(panel) = d.workspace.actions() {
        panel.set_guest_for_test();
    }
    on_host_event("test.status", move |val| {
        let Some(panel) = d.workspace.actions() else {
            return;
        };
        match val.as_str() {
            Some("guest") => panel.set_guest_for_test(),
            Some("comment-total") => d.discussion.test_set_total(Some(504)),
            Some("many-comments") => d.discussion.test_set_total(Some(12_345_678)),
            Some("unknown-comments") => d.discussion.test_set_total(None),
            Some("liked_and_coined") => panel.set_ready_for_test(Status {
                actor: NonZeroU64::MIN,
                liked: true,
                disliked: false,
                coins: 1,
                favorited: false,
            }),
            Some("ready_undisliked") => panel.set_ready_for_test(Status {
                actor: NonZeroU64::MIN,
                liked: false,
                disliked: false,
                coins: 0,
                favorited: false,
            }),
            Some("ready_disliked") => panel.set_ready_for_test(Status {
                actor: NonZeroU64::MIN,
                liked: false,
                disliked: true,
                coins: 0,
                favorited: false,
            }),
            Some("coined_full") => panel.set_ready_for_test(Status {
                actor: NonZeroU64::MIN,
                liked: false,
                disliked: false,
                coins: 2,
                favorited: false,
            }),
            Some("balance_low") => {
                panel.set_coin_balance_for_test(app_core::space::account::CoinBalance::new(1.5))
            }
            Some("balance_plenty") => {
                panel.set_coin_balance_for_test(app_core::space::account::CoinBalance::new(42.0))
            }
            _ => {}
        }
    });
    on_host_event("test.danmaku", move |val| match val.as_str() {
        Some("loading") => d.player.set_danmaku_loading_for_test(),
        Some("unavailable") => d.player.set_danmaku_unavailable_for_test(),
        Some("disabled") => d.player.set_danmaku_enabled_for_test(false),
        Some("enabled") => d.player.set_danmaku_enabled_for_test(true),
        Some("empty") => {
            d.player.set_danmaku_enabled_for_test(true);
            d.player.set_danmaku_rows_for_test(Arc::from([]));
        }
        Some("next-refresh") => d.player.set_danmaku_loader_for_test("全屏刷新后的弹幕"),
        Some("refreshable") => {
            d.player
                .set_active_for_test(media_core::playback::Mode::Video);
            d.player.set_danmaku_loader_for_test("刷新后的弹幕");
        }
        Some("long-list") => {
            d.player.set_danmaku_enabled_for_test(true);
            d.player.set_danmaku_rows_for_test(
                (1..=40)
                    .map(|i| {
                        Comment::fixture(NonZeroU64::new(i).unwrap(), i * 1000, format!("弹幕{i}"))
                    })
                    .collect(),
            );
        }
        Some("populated") => {
            d.player.set_danmaku_enabled_for_test(true);
            d.player.set_danmaku_rows_for_test(Arc::from([
                Comment::fixture(
                    NonZeroU64::new(11).unwrap_or(NonZeroU64::MIN),
                    12_500,
                    "前方高能",
                ),
                Comment::fixture(
                    NonZeroU64::new(22).unwrap_or(NonZeroU64::MIN),
                    45_000,
                    "精彩片段",
                ),
            ]));
        }
        _ => {}
    });
    on_host_event("test.notes", move |val| {
        let Some(panel) = d.workspace.notes() else {
            return;
        };
        let p1 = NonZeroU32::MIN;
        let p2 = NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN);
        match val.as_str() {
            Some("failed1") => {
                panel.set_page_for_test(None);
                panel.set_failed_for_test(p1, "网络超时");
            }
            Some("empty") => {
                panel.set_page_for_test(Some(Arc::new(Page::new(
                    p1,
                    NotePage {
                        notes: vec![],
                        has_more: false,
                    },
                ))));
            }
            Some("page1") => {
                panel.set_page_for_test(Some(Arc::new(Page::new(
                    p1,
                    NotePage {
                        notes: vec![Note {
                            id: NonZeroU64::new(501).unwrap_or(NonZeroU64::MIN),
                            author: "笔记作者".into(),
                            summary: "第一页公开笔记摘要".into(),
                            published_at: "今天".into(),
                        }],
                        has_more: true,
                    },
                ))));
            }
            Some("turn_failed") => {
                panel.set_failed_for_test(p2, "服务繁忙");
            }
            Some("page2") => {
                panel.set_page_for_test(Some(Arc::new(Page::new(
                    p2,
                    NotePage {
                        notes: vec![Note {
                            id: NonZeroU64::new(502).unwrap_or(NonZeroU64::MIN),
                            author: "笔记作者二".into(),
                            summary: "第二页公开笔记摘要".into(),
                            published_at: "昨天".into(),
                        }],
                        has_more: false,
                    },
                ))));
            }
            Some("roundtrip_bookmark") => {
                let saved = panel.save();
                panel.set_page_for_test(None);
                panel.restore(saved);
            }
            Some("cancel_check") if !panel.is_loading_for_test() => {
                d.player.message("notes-idle");
            }
            _ => {}
        }
    });
    on_host_event("test.danmaku_liked", move |val| {
        let Some(panel) = d.workspace.actions() else {
            return;
        };
        let cid = NonZeroU64::new(7001).unwrap_or(NonZeroU64::MIN);
        let id = NonZeroU64::new(11).unwrap_or(NonZeroU64::MIN);
        match val.as_str() {
            Some("like_0") => panel.set_danmaku_liked_for_test(cid, id, true),
            Some("unlike_0") => panel.set_danmaku_liked_for_test(cid, id, false),
            _ => {}
        }
    });
    on_host_event("test.full", move |val| {
        if let Some(full) = val.as_bool() {
            d.player.set_full(full);
        }
    });
    on_host_event("test.active", move |_| {
        d.player
            .set_active_for_test(media_core::playback::Mode::Video);
    });
    d.render()
}

#[component]
fn PhoneWithOwner() -> impl IntoElement {
    crate::with_shell(|shell| render_fixture(shell, true))
}

#[component]
fn PhoneMissingOwner() -> impl IntoElement {
    crate::with_shell(|shell| render_fixture(shell, false))
}

fn start_fixture<F: Component + 'static>(
    width: f32,
    height: f32,
    smallest_width_dp: u16,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless), String>
where
    F::Props: Default,
{
    let storage = crate::fixture_root();
    let (_private, ui) = start_fixture_in::<F>(&storage, width, height, smallest_width_dp)?;
    Ok((storage, ui))
}

fn start_fixture_in<F: Component + 'static>(
    storage: &mobile_client::IsolatedProcessGuard,
    width: f32,
    height: f32,
    smallest_width_dp: u16,
) -> Result<(tempfile::TempDir, Headless), String>
where
    F::Props: Default,
{
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let dir = private.path();
    let root = windowed_root::<F>().capabilities_json(
        r#"{"clipboard":true,"picker":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.pipMode","giligili.multiWindow","giligili.secure","test.status","test.danmaku","test.danmaku_liked","test.notes","test.full","test.active"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.environment.clipboard_write_result = true;
    cfg.viewport = Size {
        width: px(width),
        height: px(height),
    };
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": false,
                "smallest_width_dp": smallest_width_dp,
                "can_rotate": false,
                "online_audio": true,
                "offline": true,
                "pip": false,
                "secure_storage": true,
                "clipboard": true,
                "offline_replay": true,
                "files": storage.files(),
                "cache": storage.cache()
            }),
        )
        .map_err(|e| e.to_string())?;
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    cfg.host
        .handle("giligili.fullscreen", |call| call.resolve(Value::Null));
    cfg.host
        .handle("giligili.rotate", |call| call.resolve(json!(false)));
    cfg.host
        .handle("giligili.secure", |call| call.resolve(json!(true)));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    Ok((private, ui))
}

fn send_key(ui: &mut Headless, name: &str) -> Result<(), String> {
    if name == "back" {
        return ui.back().map_err(|e| e.to_string());
    }
    ui.send_host_event("giligili.key", json!(name))
        .map_err(|e| e.to_string())
}

#[test]
fn phone_missing_owner_fallback_and_dislike_report_menu() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneMissingOwner>(390., 844., 390)?;
    ui.wait_for("id:detail-more")?;
    ui.send_host_event("test.status", json!("guest"))?;
    assert!(ui.screen().id("id:detail-creator").is_err());
    assert!(ui.screen().matches("id:detail-duration >> text:05:00")?);
    assert!(ui.screen().matches("id:detail-like >> text:320")?);
    assert!(ui.screen().matches("id:detail-coin >> text:18")?);
    assert!(ui.screen().matches("id:detail-favorite >> text:64")?);

    let title = ui
        .screen()
        .layout("id:detail-description")?
        .ok_or("missing title")?
        .bounds;
    let more = ui
        .screen()
        .layout("id:detail-more")?
        .ok_or("missing detail-more")?;
    assert!(!more.hidden && !more.clipped);
    assert!(more.bounds.origin.x.0 >= title.origin.x.0 + title.size.width.0 - 1.);
    assert!((more.bounds.origin.y.0 - title.origin.y.0).abs() < 24.);

    for id in [
        "id:detail-like",
        "id:detail-coin",
        "id:detail-favorite",
        "id:download-open",
        "id:detail-share",
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!cell.hidden && !cell.clipped, "{id}");
    }

    ui.press("id:detail-more")?;
    ui.wait_for("id:detail-actions-menu")?;
    assert!(ui.shows("更多操作"));
    assert!(ui.shows("点踩"));
    assert!(ui.shows("举报视频"));
    assert!(ui.shows("弹幕列表"));
    assert!(ui.shows("查看笔记"));
    assert!(ui.shows("新建/编辑笔记"));

    ui.press("text:点踩")?;
    ui.wait_for("id:account-back")?;
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:account-back", Duration::from_secs(2))?;

    ui.send_host_event("test.status", json!("ready_disliked"))?;
    ui.press("id:detail-more")?;
    ui.wait_for("text:取消点踩")?;

    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    let drawer = ui
        .screen()
        .layout("id:detail-actions-menu")?
        .ok_or("menu drawer")?;
    assert!(!drawer.hidden && !drawer.clipped);
    assert!(ui.shows("取消点踩"));

    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;

    ui.send_host_event("test.status", json!("guest"))?;
    ui.press("id:detail-more")?;
    ui.wait_for("text:举报视频")?;
    ui.press("text:举报视频")?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;
    assert!(ui.screen().id("id:account-back").is_err());
    Ok(())
}

fn check_inline_sort(ui: &Headless, tab: &str) -> Result<(), String> {
    let tab = ui.screen().layout(tab)?.ok_or("tab")?.bounds;
    for id in ["id:comment-sort-hot", "id:comment-sort-new"] {
        assert_eq!(ui.screen().count(id)?, 1);
        let control = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!control.hidden && !control.clipped);
        assert!(control.bounds.origin.x.0 >= tab.origin.x.0 + tab.size.width.0);
        assert!((control.bounds.origin.y.0 - tab.origin.y.0).abs() <= 4.);
    }
    Ok(())
}

#[test]
fn tablet_comment_sort_shares_the_active_pane_header() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(1280., 800., 800)?;
    ui.wait_for("id:detail-info")?;
    ui.send_host_event("test.notes", json!("empty"))?;
    ui.wait_for("id:detail-tab-2 >> text:弹幕")?;
    ui.press("id:detail-tab-1")?;
    ui.wait_for("id:comment-sort-hot")?;
    check_inline_sort(&ui, "id:detail-tab-1")?;
    assert!(ui.screen().id("id:detail-split").is_err());
    assert!(ui.screen().id("id:comment-refresh").is_err());
    ui.send_host_event("test.status", json!("comment-total"))?;
    assert!(!ui.shows("504"));
    ui.press("id:comment-sort-new")?;
    assert!(
        ui.screen()
            .accessibility_state("id:comment-sort-new")?
            .selected
    );
    ui.set_viewport(Size::new(px(1024.), px(640.)))?;
    check_inline_sort(&ui, "id:detail-tab-1")?;
    ui.set_viewport(Size::new(px(1280.), px(800.)))?;
    ui.press("id:detail-info")?;
    assert!(ui.screen().id("id:comment-sort-hot").is_err());
    ui.drag(
        "id:detail-tab-1",
        point(px(0.), px(48.)),
        DragOptions::default(),
    )?;
    ui.wait_for("id:detail-bottom-tab-1")?;
    assert!(ui.screen().id("id:detail-tab-1").is_err());
    assert!(ui.screen().id("id:detail-bottom-tab-0").is_err());
    assert!(ui.screen().id("id:detail-bottom-tab-2").is_err());
    assert!(ui.screen().id("id:comment-refresh").is_err());
    check_inline_sort(&ui, "id:detail-bottom-tab-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:comment-sort-new")?
            .selected
    );
    send_key(&mut ui, "right")?;
    assert!(ui.screen().accessibility_state("id:detail-tab-2")?.selected);
    assert!(
        ui.screen()
            .accessibility_state("id:detail-bottom-tab-1")?
            .selected
    );
    ui.drag(
        "id:detail-bottom-tab-1",
        point(px(0.), px(-70.)),
        DragOptions::default(),
    )?;
    ui.wait_for("id:detail-tab-1")?;
    assert!(ui.screen().id("id:detail-split-divider").is_err());
    check_inline_sort(&ui, "id:detail-tab-1")?;
    Ok(())
}

#[test]
fn tablet_drag_replaces_only_the_docked_tab() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(1280., 800., 800)?;
    ui.wait_for("id:detail-info")?;
    ui.send_host_event("test.notes", json!("empty"))?;
    ui.wait_for("id:detail-tab-2 >> text:弹幕")?;
    let drag = point(px(0.), px(480.));
    ui.drag("id:detail-tab-1", drag, DragOptions::default())?;
    ui.wait_for("id:detail-bottom-tab-1")?;
    ui.drag("id:detail-tab-2", drag, DragOptions::default())?;
    ui.wait_for("id:detail-bottom-tab-2 >> text:弹幕")?;
    assert!(ui.screen().id("id:detail-bottom-tab-1").is_err());
    assert!(ui.screen().id("id:detail-tab-2").is_err());
    assert!(ui.screen().id("id:detail-tab-1").is_ok());
    ui.send_host_event("test.notes", json!("page1"))?;
    ui.wait_for("id:detail-bottom-tab-3 >> text:弹幕")?;
    ui.wait_for("id:detail-tab-2 >> text:笔记")?;
    ui.press("id:detail-close-bottom")?;
    ui.wait_for("id:detail-tab-3 >> text:弹幕")?;
    assert!(ui.screen().id("id:detail-split-divider").is_err());
    Ok(())
}

#[test]
fn phone_comment_tabs_and_sort_fit_one_row() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(320., 680., 320)?;
    ui.wait_for("id:detail-tab-1")?;
    assert!(ui.shows("简介") && ui.shows("评论"));
    assert!(!ui.shows("45"));
    assert!(ui.screen().id("id:comment-sort-hot").is_err());
    ui.press("id:detail-tab-1")?;
    ui.wait_for("id:comment-sort-hot")?;
    assert!(ui.shows("最热") && ui.shows("最新"));
    check_inline_sort(&ui, "id:detail-tab-1")?;
    assert!(ui.screen().id("id:comment-refresh").is_err());
    ui.send_host_event("test.status", json!("many-comments"))?;
    assert!(!ui.shows("1234.6万"));
    check_inline_sort(&ui, "id:detail-tab-1")?;
    ui.set_viewport(Size::new(px(224.), px(680.)))?;
    assert!(!ui.shows("1234.6万"));
    check_inline_sort(&ui, "id:detail-tab-1")?;
    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    assert!(!ui.shows("1234.6万"));
    ui.send_host_event("test.status", json!("unknown-comments"))?;
    assert!(!ui.shows("1234.6万"));
    ui.press("id:detail-tab-0")?;
    ui.wait_for("id:detail-title")?;
    assert!(ui.screen().id("id:comment-sort-hot").is_err());
    Ok(())
}

#[test]
fn phone_danmaku_pull_refresh_works_on_empty_list_and_fullscreen_drawer() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:detail-more")?;
    ui.send_host_event("test.danmaku", json!("refreshable"))?;
    ui.send_host_event("test.danmaku", json!("empty"))?;
    ui.press("id:detail-more")?;
    ui.wait_for("text:弹幕列表")?;
    ui.press("text:弹幕列表")?;
    ui.wait_for("text:当前时段暂无弹幕")?;
    ui.wait_for("id:detail-timeline >> id:pull-refresh-indicator")?;
    ui.drag(
        "id:danmaku-list",
        point(px(0.), px(160.)),
        DragOptions::default(),
    )?;
    ui.wait_for("text:刷新后的弹幕")?;
    send_key(&mut ui, "back")?;
    ui.wait_for("id:detail-overview-feed")?;
    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    ui.send_host_event("test.full", json!(true))?;
    ui.wait_for("id:player-drawer-danmaku")?;
    ui.press("id:player-drawer-danmaku")?;
    ui.wait_for("text:刷新后的弹幕")?;
    ui.send_host_event("test.danmaku", json!("next-refresh"))?;
    ui.drag(
        "id:danmaku-row-0",
        point(px(0.), px(160.)),
        DragOptions::default(),
    )?;
    ui.wait_for("text:全屏刷新后的弹幕")?;
    assert!(ui.screen().id("id:player-fullscreen-drawer").is_ok());
    ui.send_host_event("test.danmaku", json!("disabled"))?;
    ui.wait_for("text:弹幕已关闭")?;
    assert!(
        !ui.screen()
            .matches("id:detail-timeline >> id:pull-refresh-indicator")?
    );
    Ok(())
}

#[test]
fn phone_danmaku_updates_at_top_and_holds_rows_while_reading() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:detail-more")?;
    ui.press("id:detail-more")?;
    ui.wait_for("text:弹幕列表")?;
    ui.press("text:弹幕列表")?;
    ui.send_host_event("test.danmaku", json!("populated"))?;
    ui.wait_for("text:前方高能")?;
    ui.send_host_event("test.danmaku", json!("long-list"))?;
    ui.wait_for("text:弹幕1")?;
    ui.scroll("id:danmaku-list", px(150.))?;
    ui.send_host_event("test.danmaku", json!("populated"))?;
    assert!(ui.screen().id("id:danmaku-row-5").is_ok());
    assert!(!ui.shows("前方高能"));
    ui.scroll("id:danmaku-list", px(-240.))?;
    ui.wait_for("text:前方高能")?;
    Ok(())
}

#[test]
fn phone_danmaku_inline_and_fullscreen_drawer_separation_and_actions() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:detail-more")?;

    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    assert!(ui.screen().id("id:more-danmaku-list").is_err());
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-more-tools", Duration::from_secs(2))?;

    ui.press("id:detail-more")?;
    ui.wait_for("text:弹幕列表")?;
    assert!(ui.screen().id("id:detail-tab-0").is_ok());
    assert!(ui.screen().id("id:detail-tab-1").is_ok());
    assert!(ui.screen().id("id:phone-detail-subheader").is_err());
    ui.press("text:弹幕列表")?;
    ui.wait_for("id:detail-timeline")?;
    assert!(ui.screen().id("id:player-fullscreen-drawer").is_err());
    assert!(ui.screen().id("id:phone-detail-subheader").is_ok());
    assert!(ui.screen().id("id:detail-tab-0").is_err());
    assert!(ui.screen().id("id:detail-tab-1").is_err());
    let subheader = ui
        .screen()
        .layout("id:phone-detail-subheader")?
        .ok_or("subheader")?;
    assert!(!subheader.hidden && !subheader.clipped);
    assert!((subheader.bounds.size.height.0 - 45.).abs() <= 2.);
    assert!(ui.screen().id("label:返回简介").is_ok());

    ui.send_host_event("test.danmaku", json!("loading"))?;
    ui.wait_for("text:正在加载弹幕…")?;

    ui.send_host_event("test.danmaku", json!("empty"))?;
    ui.wait_for("text:当前时段暂无弹幕")?;
    assert!(!ui.shows("刷新弹幕"));

    ui.send_host_event("test.danmaku", json!("disabled"))?;
    ui.wait_for("text:弹幕已关闭")?;
    assert!(
        ui.screen()
            .id("id:detail-timeline >> id:pull-refresh-indicator")
            .is_err()
    );

    ui.send_host_event("test.danmaku", json!("unavailable"))?;
    ui.wait_for("text:当前视频暂不支持弹幕")?;

    ui.send_host_event("test.danmaku", json!("populated"))?;
    ui.wait_for("id:danmaku-row-0")?;
    ui.wait_for("id:danmaku-more-0")?;

    ui.clear_commands();
    ui.press("id:danmaku-row-0")?;
    assert!(ui.screen().commands().iter().any(|(_, cmd)| {
        matches!(cmd, Command::Native { name, args } if name.as_ref() == "seek" && args.as_u64() == Some(12_500))
    }));
    assert!(ui.screen().id("id:detail-timeline").is_ok());

    ui.press("id:danmaku-more-0")?;
    ui.wait_for("id:detail-actions-menu")?;
    assert!(ui.shows("弹幕操作"));
    assert!(ui.shows("复制弹幕"));
    assert!(ui.shows("复制时间点链接"));
    assert!(ui.shows("点赞"));
    assert!(!ui.shows("取消点赞"));
    assert!(ui.shows("举报"));
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;

    ui.send_host_event("test.danmaku_liked", json!("like_0"))?;
    ui.press("id:danmaku-more-0")?;
    ui.wait_for("id:detail-actions-menu")?;
    assert!(ui.shows("取消点赞"));
    assert!(!ui.shows("点赞"));
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;

    ui.send_host_event("test.danmaku_liked", json!("unlike_0"))?;
    ui.press("id:danmaku-more-0")?;
    ui.wait_for("id:detail-actions-menu")?;
    assert!(ui.shows("点赞"));
    assert!(!ui.shows("取消点赞"));
    ui.press("text:复制弹幕")?;
    assert_eq!(ui.screen().clipboard(), Some("前方高能"));
    ui.engine().control().dispatch_event(
        nsh_core::ROOT_ID,
        nsh_core::EventKind::ClipboardWrite,
        nsh_core::EventPayload::Map(vec![("written", nsh_core::PayloadValue::Bool(true))]),
    );
    ui.wait_for("text:弹幕已复制")?;

    ui.send_host_event("test.status", json!("guest"))?;
    ui.long_press("id:danmaku-row-1")?;
    ui.wait_for("text:弹幕操作")?;
    ui.press("text:点赞")?;
    ui.wait_for("id:account-back")?;
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:account-back", Duration::from_secs(2))?;

    ui.press("id:danmaku-more-0")?;
    ui.wait_for("text:举报")?;
    ui.press("text:举报")?;
    ui.wait_for("text:选择举报原因")?;
    ui.press("text:其他")?;
    ui.wait_for("id:danmaku-reason")?;
    ui.type_text("id:danmaku-reason", "广告内容")?;
    ui.press("label:保存")?;
    ui.wait_for("id:account-back")?;
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:account-back", Duration::from_secs(2))?;
    assert!(ui.screen().id("id:detail-timeline").is_ok());

    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    assert!(ui.screen().id("id:detail-timeline").is_ok());
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    assert!(ui.screen().id("id:detail-timeline").is_ok());

    send_key(&mut ui, "back")?;
    ui.wait_for("id:detail-overview-feed")?;

    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    ui.send_host_event("test.full", json!(true))?;
    ui.wait_for("id:player-drawer-danmaku")?;
    let chip = ui
        .screen()
        .layout("id:player-drawer-danmaku")?
        .ok_or("danmaku chip")?;
    let bottom = ui
        .screen()
        .layout("id:player-bottom-bar")?
        .ok_or("bottom bar")?;
    assert!(!chip.hidden && !chip.clipped);
    assert!(chip.bounds.origin.y.0 + chip.bounds.size.height.0 <= bottom.bounds.origin.y.0);

    ui.press("id:player-drawer-danmaku")?;
    ui.wait_for("id:player-fullscreen-drawer")?;
    ui.wait_for("id:detail-timeline")?;
    assert!(!ui.shows("刷新弹幕"));
    ui.wait_for("id:danmaku-more-0")?;
    ui.press("id:danmaku-more-0")?;
    ui.wait_for("id:detail-actions-menu")?;
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;
    assert!(ui.screen().id("id:player-fullscreen-drawer").is_ok());

    ui.clear_commands();
    ui.press("id:danmaku-row-1")?;
    ui.wait_for_gone("id:player-fullscreen-drawer", Duration::from_secs(2))?;
    assert!(ui.screen().commands().iter().any(|(_, cmd)| {
        matches!(cmd, Command::Native { name, args } if name.as_ref() == "seek" && args.as_u64() == Some(45_000))
    }));

    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    assert!(ui.screen().id("id:player-drawer-danmaku").is_err());
    ui.press("id:player-more")?;
    ui.wait_for("id:more-danmaku-list")?;
    ui.press("id:more-danmaku-list")?;
    ui.wait_for("id:player-fullscreen-drawer")?;
    ui.wait_for("id:detail-timeline")?;
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-fullscreen-drawer", Duration::from_secs(2))?;
    send_key(&mut ui, "back")?;
    ui.wait_for("id:detail-overview-feed")?;
    Ok(())
}

#[test]
fn phone_public_notes_edge_states_pagination_rotation_and_back() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:detail-more")?;
    assert!(ui.screen().id("id:video-notes").is_err());

    ui.press("id:detail-more")?;
    ui.wait_for("text:查看笔记")?;
    assert!(ui.shows("新建/编辑笔记"));
    assert!(ui.screen().id("id:detail-tab-0").is_ok());
    ui.press("text:查看笔记")?;
    ui.wait_for("id:video-notes")?;
    ui.wait_for("id:open-note-editor")?;
    let editor_btn = ui
        .screen()
        .layout("id:open-note-editor")?
        .ok_or("open-note-editor")?;
    assert!(!editor_btn.hidden && !editor_btn.clipped);
    assert!(ui.screen().id("id:phone-detail-subheader").is_ok());
    assert!(ui.screen().id("id:detail-tab-0").is_err());
    assert!(ui.screen().id("id:detail-tab-1").is_err());
    assert!(ui.screen().id("label:返回简介").is_ok());

    ui.send_host_event("test.notes", json!("failed1"))?;
    ui.wait_for("text:网络超时")?;
    assert!(ui.shows("重试"));

    ui.send_host_event("test.notes", json!("empty"))?;
    ui.wait_for("text:暂无笔记")?;
    let notes_area = ui
        .screen()
        .layout("id:video-notes")?
        .ok_or("video-notes")?
        .bounds;
    let empty_text = ui
        .screen()
        .layout("text:暂无笔记")?
        .ok_or("empty notes text")?
        .bounds;
    let area_cx = notes_area.origin.x.0 + notes_area.size.width.0 * 0.5;
    let area_cy = notes_area.origin.y.0 + notes_area.size.height.0 * 0.5;
    let text_cx = empty_text.origin.x.0 + empty_text.size.width.0 * 0.5;
    let text_cy = empty_text.origin.y.0 + empty_text.size.height.0 * 0.5;
    assert!((text_cx - area_cx).abs() < 24., "cx={text_cx} vs {area_cx}");
    assert!((text_cy - area_cy).abs() < 48., "cy={text_cy} vs {area_cy}");

    ui.send_host_event("test.notes", json!("page1"))?;
    ui.wait_for("id:notes-list-1")?;
    ui.wait_for("id:video-note-0")?;
    ui.wait_for("id:notes-page-2")?;
    assert!(ui.shows("第一页公开笔记摘要"));
    assert!(ui.shows("下一页"));

    ui.send_host_event("test.notes", json!("turn_failed"))?;
    ui.wait_for("text:翻页失败，可重新选择  ·  服务繁忙")?;
    assert!(ui.screen().id("id:video-note-0").is_ok());

    ui.send_host_event("test.notes", json!("page2"))?;
    ui.wait_for("id:notes-list-2")?;
    ui.wait_for("id:notes-page-1")?;
    assert!(ui.shows("第二页公开笔记摘要"));
    assert!(ui.shows("上一页"));

    ui.set_viewport(Size {
        width: px(844.),
        height: px(390.),
    })?;
    assert!(ui.screen().id("id:notes-list-2").is_ok());
    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    assert!(ui.screen().id("id:notes-list-2").is_ok());

    ui.send_host_event("test.notes", json!("roundtrip_bookmark"))?;
    ui.wait_for("id:notes-list-2")?;
    assert!(ui.shows("第二页公开笔记摘要"));

    ui.press("label:返回简介")?;
    ui.wait_for("id:detail-overview-feed")?;
    assert!(ui.screen().id("id:phone-detail-subheader").is_err());
    assert!(ui.screen().id("id:detail-tab-0").is_ok());
    assert!(ui.screen().id("id:detail-tab-1").is_ok());
    ui.send_host_event("test.notes", json!("cancel_check"))?;
    ui.wait_for("text:notes-idle")?;

    ui.press("id:detail-more")?;
    ui.press("text:查看笔记")?;
    ui.wait_for("id:notes-list-2")?;
    send_key(&mut ui, "back")?;
    ui.wait_for("id:detail-overview-feed")?;
    Ok(())
}

#[test]
fn phone_fullscreen_centered_danmaku_input_pill_responsive_fallback() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(844., 390., 390)?;
    ui.wait_for("id:detail-more")?;
    ui.send_host_event("test.danmaku", json!("enabled"))?;
    ui.send_host_event("test.full", json!(true))?;
    ui.wait_for("id:player-danmaku-pill")?;

    let pill = ui
        .screen()
        .layout("id:player-danmaku-pill")?
        .ok_or("danmaku pill")?;
    let toggle = ui
        .screen()
        .layout("id:player-danmaku")?
        .ok_or("danmaku toggle")?;
    let settings = ui
        .screen()
        .layout("id:player-danmaku-settings")?
        .ok_or("danmaku settings")?;
    let compose = ui
        .screen()
        .layout("id:player-compose")?
        .ok_or("danmaku compose")?;
    let play = ui
        .screen()
        .layout("id:player-play")
        .or_else(|_| ui.screen().layout("id:player-pause"))?
        .ok_or("play toggle")?;
    let time = ui
        .screen()
        .layout("id:player-time")?
        .ok_or("playback time")?;
    let tracks = ui
        .screen()
        .layout("id:player-tracks")?
        .ok_or("tracks chip")?;
    assert!(!pill.hidden && !pill.clipped);
    assert!(!settings.hidden && !settings.clipped);
    assert!((pill.bounds.size.height.0 - 32.).abs() <= 1.5);
    let pill_style = ui
        .screen()
        .view_style("id:player-danmaku-pill")?
        .ok_or("danmaku pill style")?;
    assert_eq!(pill_style.corner_radii, [px(crate::tokens::radius::SM); 4]);
    assert!(pill_style.border_widths.iter().all(|w| w.0 > 0.));
    assert!(pill.bounds.size.width.0 >= 120. && pill.bounds.size.width.0 <= 301.);
    assert!(toggle.bounds.origin.x.0 >= pill.bounds.origin.x.0 - 1.);
    assert!(
        settings.bounds.origin.x.0 >= toggle.bounds.origin.x.0 + toggle.bounds.size.width.0 - 1.
    );
    assert!(
        compose.bounds.origin.x.0 >= settings.bounds.origin.x.0 + settings.bounds.size.width.0 - 1.
    );
    assert!(
        compose.bounds.origin.x.0 + compose.bounds.size.width.0
            <= pill.bounds.origin.x.0 + pill.bounds.size.width.0 + 1.
    );
    assert!(pill.bounds.origin.x.0 > play.bounds.origin.x.0 + play.bounds.size.width.0);
    assert!(
        (pill.bounds.origin.x.0 - (time.bounds.origin.x.0 + time.bounds.size.width.0)).abs() <= 12.
    );
    assert!(pill.bounds.origin.x.0 + pill.bounds.size.width.0 <= tracks.bounds.origin.x.0 + 1.);
    assert!(ui.shows("输入弹幕…"));
    assert!(
        !ui.screen()
            .accessibility_state("id:player-danmaku-settings")?
            .selected
    );

    for id in [
        "id:player-tracks",
        "id:player-rate",
        "id:player-more",
        "id:player-exit-fullscreen",
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!cell.hidden && !cell.clipped, "{id}");
    }

    let before = ui
        .screen()
        .accessibility_state("id:player-danmaku")?
        .checked;
    ui.press("id:player-danmaku")?;
    assert_ne!(
        ui.screen()
            .accessibility_state("id:player-danmaku")?
            .checked,
        before
    );
    ui.press("id:player-danmaku")?;
    assert_eq!(
        ui.screen()
            .accessibility_state("id:player-danmaku")?
            .checked,
        before
    );

    ui.press("id:player-danmaku-settings")?;
    ui.wait_for("id:player-options")?;
    assert!(ui.shows("不透明度"));
    assert!(ui.shows("显示区域"));
    let types = [
        "label:显示滚动弹幕",
        "label:显示顶部弹幕",
        "label:显示底部弹幕",
        "label:显示彩色弹幕",
        "label:显示高级弹幕",
    ];
    let mut end = None::<f32>;
    for label in types {
        let bounds = ui.screen().layout(label)?.ok_or(label)?.bounds;
        if let Some(x) = end {
            assert!((bounds.origin.x.0 - x).abs() <= 1.);
        }
        end = Some(bounds.origin.x.0 + bounds.size.width.0);
        assert!(ui.screen().accessibility_state(label)?.selected);
    }
    ui.press(types[2])?;
    for (index, label) in types.into_iter().enumerate() {
        assert_eq!(ui.screen().accessibility_state(label)?.selected, index != 2);
    }
    ui.press(types[2])?;
    assert!(ui.screen().accessibility_state(types[2])?.selected);
    assert!(
        ui.screen()
            .accessibility_state("id:player-danmaku-settings")?
            .selected
    );
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-options", Duration::from_secs(2))?;
    assert!(
        !ui.screen()
            .accessibility_state("id:player-danmaku-settings")?
            .selected
    );

    ui.press("id:player-compose")?;
    ui.wait_for("id:danmaku-input")?;
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:danmaku-input", Duration::from_secs(2))?;

    ui.set_viewport(Size {
        width: px(560.),
        height: px(390.),
    })?;
    ui.wait_for("id:player-danmaku-pill")?;
    let narrow_pill = ui
        .screen()
        .layout("id:player-danmaku-pill")?
        .ok_or("narrow pill")?;
    let narrow_settings = ui
        .screen()
        .layout("id:player-danmaku-settings")?
        .ok_or("narrow danmaku settings")?;
    assert!(!narrow_pill.hidden && !narrow_pill.clipped);
    assert!(!narrow_settings.hidden && !narrow_settings.clipped);
    assert!(narrow_pill.bounds.size.width.0 >= 120.);
    for id in [
        "id:player-tracks",
        "id:player-rate",
        "id:player-more",
        "id:player-exit-fullscreen",
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!cell.hidden && !cell.clipped, "560dp {id}");
    }

    ui.set_viewport(Size {
        width: px(520.),
        height: px(390.),
    })?;
    assert!(ui.screen().id("id:player-danmaku-pill").is_err());
    assert!(ui.screen().id("id:player-danmaku-settings").is_err());
    let fallback_time = ui
        .screen()
        .layout("id:player-time")?
        .ok_or("fallback time")?;
    let fallback_toggle = ui
        .screen()
        .layout("id:player-danmaku")?
        .ok_or("fallback toggle")?;
    let fallback_compose = ui
        .screen()
        .layout("id:player-compose")?
        .ok_or("fallback compose")?;
    let fallback_tracks = ui
        .screen()
        .layout("id:player-tracks")?
        .ok_or("fallback tracks")?;
    assert!(!fallback_toggle.hidden && !fallback_toggle.clipped);
    assert!(!fallback_compose.hidden && !fallback_compose.clipped);
    assert!(
        (fallback_toggle.bounds.origin.x.0
            - (fallback_time.bounds.origin.x.0 + fallback_time.bounds.size.width.0))
            .abs()
            <= 2.
    );
    assert!(
        fallback_compose.bounds.origin.x.0 + fallback_compose.bounds.size.width.0
            <= fallback_tracks.bounds.origin.x.0 + 1.
    );
    assert!(!ui.shows("输入弹幕…"));
    ui.press("id:player-compose")?;
    ui.wait_for("id:danmaku-input")?;
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:danmaku-input", Duration::from_secs(2))?;

    ui.set_viewport(Size {
        width: px(390.),
        height: px(844.),
    })?;
    assert!(ui.screen().id("id:player-danmaku-pill").is_err());
    assert!(ui.screen().id("id:player-compose").is_ok());
    let portrait_time = ui
        .screen()
        .layout("id:player-time")?
        .ok_or("portrait time")?;
    let portrait_toggle = ui
        .screen()
        .layout("id:player-danmaku")?
        .ok_or("portrait toggle")?;
    let portrait_compose = ui
        .screen()
        .layout("id:player-compose")?
        .ok_or("portrait compose")?;
    let portrait_tracks = ui
        .screen()
        .layout("id:player-tracks")?
        .ok_or("portrait tracks")?;
    assert!(
        (portrait_toggle.bounds.origin.x.0
            - (portrait_time.bounds.origin.x.0 + portrait_time.bounds.size.width.0))
            .abs()
            <= 2.
    );
    assert!(
        portrait_tracks.bounds.origin.x.0
            > portrait_compose.bounds.origin.x.0 + portrait_compose.bounds.size.width.0 + 8.
    );
    Ok(())
}

#[test]
fn adjacent_reactions_keep_full_touch_targets_without_filling_the_row() -> Result<(), String> {
    for (width, height, device) in [(320., 690., 320), (390., 844., 390), (1280., 800., 800)] {
        let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(width, height, device)?;
        ui.wait_for("id:detail-like")?;
        ui.send_host_event("test.status", json!("liked_and_coined"))?;
        for id in ["id:detail-like", "id:detail-coin", "id:detail-favorite"] {
            let cell = ui.screen().layout(id)?.ok_or(id)?;
            assert!(cell.bounds.size.width >= px(44.) && cell.bounds.size.height >= px(44.));
            assert_eq!(
                ui.screen().accessibility_state(id)?.selected,
                id != "id:detail-favorite"
            );
            assert_eq!(
                ui.screen().view_style(id)?.ok_or(id)?.background_color,
                None,
                "{id}"
            );
        }
    }
    Ok(())
}

#[test]
fn tablet_upload_non_regression_menus_and_action_bar() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(1280., 800., 800)?;
    ui.wait_for("id:detail-more")?;
    for id in [
        "id:detail-like",
        "id:detail-coin",
        "id:detail-favorite",
        "id:download-open",
        "id:detail-share",
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!cell.hidden && !cell.clipped, "{id}");
    }

    ui.press("id:detail-more")?;
    ui.wait_for("id:detail-actions-menu")?;
    assert!(ui.shows("查看笔记"));
    assert!(ui.shows("新建/编辑笔记"));
    assert!(ui.shows("点踩"));
    assert!(ui.shows("举报视频"));
    assert!(!ui.shows("弹幕列表"));
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;

    ui.send_host_event("test.full", json!(true))?;
    ui.wait_for("id:player-drawer-danmaku")?;
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    for removed in [
        "id:more-exit-full",
        "id:more-enter-full",
        "id:more-quality",
        "id:more-video-route",
        "id:more-audio-route",
        "id:more-translation",
        "id:more-speed",
        "id:more-danmaku-list",
        "id:more-captions",
        "id:more-sound",
        "id:more-decode",
        "id:more-rotate",
        "id:more-orientation-lock",
        "id:more-lock",
    ] {
        assert!(ui.screen().id(removed).is_err(), "unexpected {removed}");
    }
    assert!(ui.screen().id("id:more-super-resolution").is_ok());
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-more-tools", Duration::from_secs(2))?;
    Ok(())
}

#[test]
fn touch_video_switches_fullscreen_from_bottom_bar_and_more() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:player-fullscreen")?;
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    assert!(ui.screen().id("id:more-enter-full").is_err());
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-more-tools", Duration::from_secs(2))?;
    ui.press("id:player-fullscreen")?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_ok());
    assert!(ui.screen().id("id:player-collapse").is_ok());
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    assert!(ui.screen().id("id:more-exit-full").is_err());
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-more-tools", Duration::from_secs(2))?;
    ui.press("id:player-exit-fullscreen")?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
    assert!(ui.screen().id("id:player-fullscreen").is_ok());
    ui.press("id:player-fullscreen")?;
    ui.wait_for("id:player-exit-fullscreen")?;
    ui.press("id:player-collapse")?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
    assert!(!ui.screen().commands().iter().any(|(_, cmd)| {
        matches!(cmd, Command::Native { name, .. } if name.as_ref() == "toggle")
    }));
    Ok(())
}

#[test]
fn tablet_caption_controls_follow_tracks_and_presentation() -> Result<(), String> {
    use nsh_core::{ImageData, picker::PickedFile};

    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(1280., 800., 800)?;
    ui.answer_picks_myself();
    ui.wait_for("id:player-more")?;
    assert!(ui.screen().id("id:player-captions").is_err());
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    assert!(ui.screen().id("id:more-captions").is_err());
    send_key(&mut ui, "back")?;
    ui.send_host_event("giligili.shortcut", json!("c"))?;
    for name in ["primary.srt", "secondary.srt"] {
        ui.press("text:载入本地字幕")?;
        ui.answer_pick(vec![PickedFile::new(
            name,
            "application/x-subrip",
            ImageData::new(b"1\n00:00:01,000 --> 00:00:03,000\nhello\n".to_vec()),
        )])?;
        ui.wait_for("id:player-captions")?;
        if name == "primary.srt" {
            ui.press("id:player-captions")?;
        }
    }
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    assert!(ui.screen().id("id:more-captions").is_err());
    send_key(&mut ui, "back")?;
    ui.press("id:player-captions")?;
    assert!(ui.shows("字幕文本与搜索"));
    assert!(!ui.shows("时间校正  ·  同步"));
    ui.press("text:字幕设置")?;
    ui.press("text:第二字幕")?;
    ui.wait_for("text:关闭第二字幕")?;
    send_key(&mut ui, "back")?;
    ui.press("text:时间校正  ·  同步")?;
    send_key(&mut ui, "back")?;
    ui.wait_for("text:时间校正  ·  同步")?;
    send_key(&mut ui, "back")?;
    ui.wait_for("text:字幕设置")?;
    assert!(ui.shows("字幕文本与搜索"));
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:player-options", Duration::from_secs(2))?;
    ui.set_viewport(Size {
        width: px(800.),
        height: px(1280.),
    })?;
    ui.press("id:detail-theater")?;
    ui.set_viewport(Size {
        width: px(1280.),
        height: px(800.),
    })?;
    ui.wait_for("id:detail-sidebar-toggle")?;
    assert!(ui.screen().id("id:player-sidebar-toggle").is_err());
    assert!(ui.screen().id("id:player-theater").is_err());
    ui.press("id:player-captions")?;
    ui.wait_for("text:字幕设置")?;
    assert!(!ui.shows("字幕文本与搜索"));
    send_key(&mut ui, "back")?;
    ui.press("id:detail-sidebar-toggle")?;
    ui.wait_for("id:theater-tab-subtitles")?;
    ui.send_host_event("test.full", json!(true))?;
    ui.press("id:player-captions")?;
    ui.wait_for("text:字幕文本与搜索")?;
    ui.press("text:清除本地字幕")?;
    assert!(ui.screen().id("id:player-captions").is_err());
    Ok(())
}

#[test]
fn touch_video_toggles_sound_in_place_and_holds_for_volume() -> Result<(), String> {
    use nsh_core::geometry::point;
    use nsh_testing::{TouchAction, TouchPointer};

    for (width, height, smallest) in [(320., 690., 320), (915., 412., 412), (1280., 800., 800)] {
        let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(width, height, smallest)?;
        if width > height {
            ui.send_host_event("test.full", json!(true))?;
        }
        ui.wait_for("id:player-more")?;
        ui.send_host_event("test.active", json!(true))?;
        let sound = ui.screen().layout("id:player-mute")?.ok_or("mute")?;
        assert!(!sound.hidden && !sound.clipped);
        let next = if width < height {
            "id:player-fullscreen"
        } else {
            "id:player-more"
        };
        let next = ui.screen().layout(next)?.ok_or(next)?.bounds;
        assert_eq!(sound.bounds.origin.y, next.origin.y);
        assert!(sound.bounds.right() <= next.origin.x);
        if width > height {
            let left = ui.screen().layout("id:player-rate")?.ok_or("rate")?;
            assert!(left.bounds.right() <= sound.bounds.origin.x);
        }
        ui.press("id:player-mute")?;
        assert!(ui.screen().id("id:player-options").is_err());
        assert_eq!(
            ui.screen()
                .layout("id:player-unmute")?
                .ok_or("unmute")?
                .bounds,
            sound.bounds
        );
        ui.press("id:player-unmute")?;
        ui.long_press("id:player-mute")?;
        ui.wait_for("id:player-options")?;
        send_key(&mut ui, "back")?;
        ui.wait_for_gone("id:player-options", Duration::from_secs(2))?;
        ui.screen().id("id:player-mute")?;
        let time = ui.screen().layout("id:player-time")?.ok_or("time")?.bounds;
        ui.press("id:player-more")?;
        ui.wait_for("id:player-more-tools")?;
        assert!(ui.screen().id("id:more-sound").is_err());
        send_key(&mut ui, "back")?;
        ui.wait_for_gone("id:player-more-tools", Duration::from_secs(2))?;
        let bounds = ui
            .screen()
            .layout("id:player-stage")?
            .ok_or("stage")?
            .bounds;
        let x = bounds.size.width.0 * 0.8;
        let y = bounds.size.height.0 * 0.5;
        ui.touch(&[TouchPointer::new(
            1,
            vec![
                TouchAction::Down {
                    target: "id:player-stage".into(),
                    position: Some(point(px(x), px(y))),
                },
                TouchAction::Move {
                    position: point(px(x), px(y + bounds.size.height.0)),
                },
                TouchAction::Up,
            ],
        )])?;
        ui.wait_for("id:player-unmute")?;
        let button = ui.screen().layout("id:player-unmute")?.ok_or("unmute")?;
        assert!(!button.hidden && !button.clipped);
        assert_eq!(
            ui.screen().layout("id:player-time")?.ok_or("time")?.bounds,
            time
        );
        ui.press("id:player-unmute")?;
        assert!(ui.screen().id("id:player-options").is_err());
        assert!(ui.screen().id("id:player-unmute").is_err());
        ui.screen().id("id:player-mute")?;
        ui.touch(&[TouchPointer::new(
            2,
            vec![
                TouchAction::Down {
                    target: "id:player-stage".into(),
                    position: Some(point(px(x), px(y))),
                },
                TouchAction::Move {
                    position: point(px(x), px(y - bounds.size.height.0)),
                },
                TouchAction::Up,
            ],
        )])?;
    }
    Ok(())
}

#[test]
fn player_speed_panel_tracks_video_and_snaps_typed_rates() -> Result<(), String> {
    for (width, height, smallest) in [(320., 690., 320), (844., 390., 390), (1280., 800., 800)] {
        let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(width, height, smallest)?;
        ui.wait_for("id:player-more")?;
        if width > height {
            ui.send_host_event("test.full", json!(true))?;
        }
        ui.send_host_event("test.active", json!(true))?;
        if ui.screen().id("id:player-rate").is_ok() {
            ui.press("id:player-rate")?;
        } else {
            ui.press("id:player-more")?;
            ui.wait_for("id:more-speed")?;
            ui.press("id:more-speed")?;
        }
        ui.wait_for("id:player-speed-value >> text:1×")?;
        let stage = ui.screen().layout("id:player-stage")?.ok_or("stage")?;
        let panel = ui.screen().layout("id:player-options")?.ok_or("panel")?;
        assert!(stage.bounds.bottom() <= panel.bounds.origin.y + px(1.));
        assert!(panel.bounds.bottom() <= px(height + 1.));
        assert!(ui.screen().id("id:player-speed-reset").is_err());
        ui.press("id:player-speed-value")?;
        ui.wait_for("id:player-speed-input")?;
        ui.clear("id:player-speed-input")?;
        ui.type_text("id:player-speed-input", "1.41")?;
        ui.submit("id:player-speed-input")?;
        ui.wait_for("id:player-speed-value >> text:1.5×")?;
        assert!(ui.screen().id("id:player-speed-reset").is_err());
        ui.press("id:player-speed-value")?;
        ui.wait_for("id:player-speed-input")?;
        ui.clear("id:player-speed-input")?;
        ui.type_text("id:player-speed-input", "1")?;
        ui.submit("id:player-speed-input")?;
        ui.wait_for("id:player-speed-value >> text:1×")?;
        ui.press("id:player-speed-hold")?;
        ui.wait_for("text:长按倍速")?;
        send_key(&mut ui, "back")?;
        ui.wait_for("id:player-speed-default")?;
        send_key(&mut ui, "back")?;
        ui.wait_for_gone("id:player-options", Duration::from_secs(2))?;
    }
    Ok(())
}

#[test]
fn phone_player_tools_and_quality_use_compact_controls() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:player-more")?;
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    assert!(ui.screen().id("id:more-decode").is_err());
    assert!(ui.screen().id("id:more-super-resolution").is_err());
    assert!(ui.screen().id("id:more-quality").is_err());
    let grid = ui.screen().layout("id:player-tools-grid")?.ok_or("grid")?;
    assert!(grid.bounds.size.height.0 < 320.);
    ui.press("id:more-captions")?;
    ui.wait_for("id:caption-import")?;
    ui.press("id:player-options-back")?;
    ui.wait_for("id:player-more-tools")?;
    send_key(&mut ui, "back")?;
    ui.press("id:player-tracks")?;
    ui.wait_for("id:player-options")?;
    let mut top = None;
    for i in 0..3 {
        let option = ui
            .screen()
            .layout(&format!("id:player-sr-option-{i}"))?
            .ok_or("sr")?;
        assert!(!option.hidden && !option.clipped);
        assert_eq!(
            *top.get_or_insert(option.bounds.origin.y),
            option.bounds.origin.y
        );
    }
    assert!(!ui.shows("听视频"));
    Ok(())
}

#[test]
fn phone_player_tools_follow_controls_when_rotating() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(320., 690., 320)?;
    ui.send_host_event("test.full", json!(true))?;
    ui.wait_for("id:player-more")?;
    ui.press("id:player-more")?;
    ui.wait_for("id:more-captions")?;
    ui.set_viewport(Size {
        width: px(915.),
        height: px(412.),
    })?;
    ui.wait_for_gone("id:more-captions", Duration::from_secs(2))?;
    ui.screen().id("id:player-more-tools")?;
    ui.set_viewport(Size {
        width: px(320.),
        height: px(690.),
    })?;
    ui.wait_for("id:more-captions")?;
    ui.press("id:more-captions")?;
    ui.wait_for("id:caption-import")?;
    Ok(())
}

#[test]
fn phone_caption_actions_survive_import_settings_and_back() -> Result<(), String> {
    use nsh_core::{ImageData, picker::PickedFile};
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(320., 690., 320)?;
    ui.answer_picks_myself();
    ui.wait_for("id:player-more")?;
    ui.press("id:player-more")?;
    ui.press("id:more-captions")?;
    ui.press("id:caption-import")?;
    ui.answer_pick(vec![PickedFile::new(
        "travel.srt",
        "application/x-subrip",
        ImageData::new(b"1\n00:00:01,000 --> 00:00:03,000\nhello\n".to_vec()),
    )])?;
    ui.wait_for("text:已载入本地字幕：travel.srt")?;
    ui.press("id:player-more")?;
    ui.press("id:more-captions")?;
    ui.wait_for("id:caption-settings")?;
    let mut x = 0.;
    for id in [
        "id:caption-reader",
        "id:caption-import",
        "id:caption-settings",
    ] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!cell.clipped && !cell.hidden);
        assert!(cell.bounds.origin.x.0 >= x);
        x = cell.bounds.origin.x.0 + cell.bounds.size.width.0;
    }
    ui.press("id:caption-settings")?;
    ui.wait_for("text:清除本地字幕")?;
    ui.back()?;
    ui.wait_for("id:caption-reader")?;
    ui.back()?;
    ui.wait_for("id:player-more-tools")?;
    Ok(())
}

#[test]
fn phone_landscape_fullscreen_more_omits_hud_and_submenu_duplicates() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(915., 412., 412)?;
    ui.send_host_event("test.full", json!(true))?;
    ui.wait_for("id:player-more")?;
    ui.press("id:player-captions")?;
    ui.wait_for("id:caption-import")?;
    ui.back()?;
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    for removed in [
        "id:more-exit-full",
        "id:more-enter-full",
        "id:more-quality",
        "id:more-video-route",
        "id:more-audio-route",
        "id:more-translation",
        "id:more-speed",
        "id:more-danmaku-list",
        "id:more-captions",
        "id:more-sound",
        "id:more-super-resolution",
        "id:more-decode",
        "id:more-rotate",
        "id:more-orientation-lock",
        "id:more-lock",
    ] {
        assert!(ui.screen().id(removed).is_err(), "unexpected {removed}");
    }
    for kept in [
        "id:more-end",
        "id:more-timer",
        "id:more-picture",
        "id:more-audio-delay",
        "id:more-time",
        "id:more-stats",
    ] {
        assert!(ui.screen().id(kept).is_ok(), "missing {kept}");
    }
    Ok(())
}

#[test]
fn phone_player_inline_danmaku_exposes_advanced_toggle() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:player-more")?;
    ui.press("id:player-more")?;
    ui.wait_for("id:player-more-tools")?;
    ui.press("id:more-danmaku")?;
    ui.wait_for("id:player-options")?;
    let label = "label:显示高级弹幕";
    let advanced = ui.screen().layout(label)?.ok_or(label)?;
    assert!(!advanced.hidden && !advanced.clipped);
    ui.press("text:更多设置 ›")?;
    ui.wait_for("id:danmaku-settings")?;
    ui.back()?;
    ui.wait_for("id:player-more")?;
    assert!(ui.screen().id("id:settings").is_err());
    Ok(())
}

#[test]
fn phone_short_wide_player_surface_bleeds_across_left_safe_area_keeping_hud_inset()
-> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(915., 412., 412)?;
    ui.set_environment("landscape cutout", |env| {
        env.safe_area = Edges {
            top: px(24.),
            right: px(48.),
            bottom: px(0.),
            left: px(48.),
        };
    })?;
    ui.wait_for("id:detail-player-surface")?;
    ui.wait_for("id:player")?;
    ui.wait_for("id:phone-detail")?;

    let surface = ui
        .screen()
        .layout("id:detail-player-surface")?
        .ok_or("detail-player-surface")?
        .bounds;
    let stage = ui.screen().layout("id:player")?.ok_or("player")?.bounds;
    let inspector = ui
        .screen()
        .layout("id:phone-detail")?
        .ok_or("phone-detail")?
        .bounds;
    let back = ui.screen().layout("label:返回")?.ok_or("back")?.bounds;

    assert!(
        surface.origin.x.0.abs() < 0.5,
        "surface.x={}",
        surface.origin.x.0
    );
    assert!((surface.origin.y.0 - 24.).abs() < 0.5);
    assert!(
        (stage.origin.x.0 - 48.).abs() < 0.5,
        "stage.x={}",
        stage.origin.x.0
    );
    assert!((surface.size.width.0 - (48. + stage.size.width.0)).abs() < 0.5);
    assert!(
        ((surface.origin.x.0 + surface.size.width.0) - inspector.origin.x.0).abs() < 0.5,
        "surface right={} vs inspector left={}",
        surface.origin.x.0 + surface.size.width.0,
        inspector.origin.x.0
    );
    assert!(back.origin.x.0 >= 48., "back.x={}", back.origin.x.0);
    Ok(())
}

fn render_parts_fixture(shell: Shell, video: VideoDetail) -> View {
    let nav = Navigation::new();
    let detail = Arc::new(Detail::upload_fixture(video));
    nav.start(Target::Online(detail.requested.clone()));
    let grid_link: GridLink = stored(Rc::new(|_, _| {}));
    let details = Details::new(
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
    details.get_online.cancel();
    details.online_viewers.set(Some("915".into()));
    details.render()
}

#[component]
fn PhoneWithSectionsAndWarning() -> impl IntoElement {
    crate::with_shell(|shell| {
        reset_layout(shell);
        let bvid = match Bvid::parse("BV1et411b73Z") {
            Some(v) => v,
            None => unreachable!(),
        };
        let second_bvid = match Bvid::parse("BV1xx411c7mD") {
            Some(v) => v,
            None => unreachable!(),
        };
        let video = VideoDetail {
            bvid: bvid.clone(),
            aid: NonZeroU64::new(1002),
            title: "多分P测试视频".into(),
            owner: "测试UP主".into(),
            owner_id: Some(NonZeroU64::MIN),
            owner_avatar: None,
            published_at: None,
            stats: Some(VideoStats {
                views: Some(12_000),
                danmaku: Some(88),
                likes: Some(100),
                replies: Some(12),
                coins: Some(5),
                favorites: Some(20),
                shares: Some(3),
            }),
            staff: vec![],
            supporter: app_core::SupporterAccess::Preview,
            warning: Some("含AI生成内容".into()),
            description: "视频简介".into(),
            cover: None,
            collection: Some(Collection {
                id: NonZeroU64::new(501),
                owner: Some(NonZeroU64::MIN),
                title: "实战合集".into(),
                episodes: vec![
                    Episode {
                        cover: None,
                        link: VideoLink {
                            id: VideoId::Bv(bvid),
                            part: Some(NonZeroU32::MIN),
                            start: None,
                        },
                        cid: NonZeroU64::new(7001),
                        title: "合集第一集".into(),
                        duration: Some(Duration::from_secs(300)),
                    },
                    Episode {
                        cover: None,
                        link: VideoLink {
                            id: VideoId::Bv(second_bvid),
                            part: None,
                            start: None,
                        },
                        cid: NonZeroU64::new(7009),
                        title: "合集第二集".into(),
                        duration: Some(Duration::from_secs(360)),
                    },
                ],
            }),
            interactive: false,
            redirected_episode: None,
            parts: vec![
                VideoPart {
                    number: NonZeroU32::MIN,
                    cid: NonZeroU64::new(7001).unwrap_or(NonZeroU64::MIN),
                    title: "第一话".into(),
                    duration: Some(Duration::from_secs(300)),
                },
                VideoPart {
                    number: NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN),
                    cid: NonZeroU64::new(7002).unwrap_or(NonZeroU64::MIN),
                    title: "第二话".into(),
                    duration: Some(Duration::from_secs(320)),
                },
            ],
            playback: Ok(()),
        };
        render_parts_fixture(shell, video)
    })
}

#[test]
fn phone_collection_keeps_controls_in_one_row_and_reverses_episodes() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithSectionsAndWarning>(320., 740., 320)?;
    ui.wait_for("id:detail-collection")?;
    ui.press("id:detail-collection")?;
    ui.wait_for("id:phone-detail-subheader")?;
    assert!(
        ui.screen()
            .matches("id:phone-detail-subheader >> text:实战合集")?
    );
    let bounds = |ui: &Headless, id: &str| -> Result<_, String> {
        Ok(ui.screen().layout(id)?.ok_or_else(|| id.to_owned())?.bounds)
    };
    let header = bounds(&ui, "id:phone-detail-subheader")?;
    for id in [
        "id:find-episode",
        "id:play-collection",
        "id:collection-order",
    ] {
        let control = bounds(&ui, id)?;
        assert!((control.origin.y.0 - header.origin.y.0).abs() <= 1.);
        assert!(control.origin.x.0 + control.size.width.0 <= 320.);
    }
    let first = bounds(&ui, "text:合集第一集")?;
    let second = bounds(&ui, "text:合集第二集")?;
    assert!(first.origin.y.0 - header.origin.y.0 < 72.);
    assert!((44.0..=70.0).contains(&(second.origin.y.0 - first.origin.y.0)));
    assert!(ui.shows("正序"));
    ui.press("id:collection-order")?;
    ui.wait_for("text:倒序")?;
    assert!(
        bounds(&ui, "text:合集第二集")?.origin.y.0 < bounds(&ui, "text:合集第一集")?.origin.y.0
    );
    assert!(ui.shows("1/2"));
    ui.press("id:find-episode")?;
    ui.wait_for("text:定位当前播放")?;
    assert!(ui.shows("#1   合集第一集") && ui.shows("#2   合集第二集"));
    ui.press("text:定位当前播放")?;
    ui.press("id:collection-order")?;
    ui.wait_for("text:正序")?;
    assert!(
        bounds(&ui, "text:合集第一集")?.origin.y.0 < bounds(&ui, "text:合集第二集")?.origin.y.0
    );
    Ok(())
}

#[test]
fn phone_section_rows_show_full_width_collection_and_parts_info_bars() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithSectionsAndWarning>(390., 844., 390)?;
    ui.wait_for("id:detail-sections")?;
    ui.wait_for("id:detail-collection")?;
    ui.wait_for("id:detail-parts")?;
    ui.wait_for("id:detail-warning")?;
    ui.wait_for("id:detail-supporter")?;
    assert!(ui.shows("充电专属"));
    ui.answer_dialogs_myself();
    ui.press("id:detail-supporter")?;
    ui.wait_until("supporter notice", Duration::from_secs(2), |s| {
        !s.dialogs().is_empty()
    })?;
    ui.answer_dialog(nsh_testing::DialogAnswer::Press("关闭".into()))?;

    let container = ui
        .screen()
        .layout("id:detail-sections")?
        .ok_or("detail-sections")?;
    let collection = ui
        .screen()
        .layout("id:detail-collection")?
        .ok_or("detail-collection")?;
    let parts = ui
        .screen()
        .layout("id:detail-parts")?
        .ok_or("detail-parts")?;
    let collection_style = ui
        .screen()
        .view_style("id:detail-collection")?
        .ok_or("detail-collection style")?;
    let parts_style = ui
        .screen()
        .view_style("id:detail-parts")?
        .ok_or("detail-parts style")?;

    for (name, row, style) in [
        ("collection", collection, collection_style),
        ("parts", parts, parts_style),
    ] {
        assert!(!row.hidden && !row.clipped, "{name}");
        assert!(
            (row.bounds.size.width.0 - container.bounds.size.width.0).abs() <= 1.,
            "{name} width {} vs container {}",
            row.bounds.size.width.0,
            container.bounds.size.width.0
        );
        assert!(
            (row.bounds.size.height.0 - 38.).abs() <= 0.5,
            "{name} height {}",
            row.bounds.size.height.0
        );
        assert_eq!(style.corner_radii, [px(crate::tokens::radius::SM); 4]);
        assert!(style.border_widths.iter().all(|w| w.0 > 0.));
    }
    assert!(collection.bounds.origin.y.0 > parts.bounds.origin.y.0 + 38.);
    assert!(ui.screen().matches("id:detail-collection >> text:合集 ·")?);
    assert!(
        ui.screen()
            .matches("id:detail-collection >> text:实战合集")?
    );
    assert!(ui.screen().matches("id:detail-collection >> text:1/2")?);
    assert!(ui.screen().matches("id:detail-parts >> text:选集 ·")?);
    assert!(ui.screen().matches("id:detail-parts >> text:第一话")?);
    assert!(ui.screen().matches("id:detail-parts >> text:1/2")?);

    ui.press("id:detail-parts")?;
    ui.wait_for("id:phone-detail-subheader")?;
    assert!(ui.shows("第一话") && ui.shows("第二话"));
    Ok(())
}

#[component]
fn AudioBrowser() -> impl IntoElement {
    crate::with_shell(|shell| {
        let nav = Navigation::new();
        let mut data = sample_upload(false);
        let Some(upload) = Arc::get_mut(&mut data) else {
            unreachable!()
        };
        upload.video.parts.push(VideoPart {
            number: NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN),
            cid: NonZeroU64::new(7002).unwrap_or(NonZeroU64::MIN),
            title: "第二话".into(),
            duration: Some(Duration::from_secs(300)),
        });
        nav.listen(
            Target::Online(data.requested.clone()),
            Some(AudioPreview {
                title: data.video.title.clone(),
                cover: None,
            }),
        );
        view()
            .size_full()
            .child(
                list(100, move |at| {
                    view()
                        .h(px(64.))
                        .bind_test_id(move || format!("browse-row-{}", at.index()))
                        .child(text(move || format!("推荐 {}", at.index())))
                })
                .test_id("browse-rows")
                .estimated_item_size(px(64.))
                .flex_1(),
            )
            .child(nav.audio_strip(shell))
            .child(dynamic(move || {
                if !nav.route.with(DetailRoute::is_open) {
                    return None;
                }
                Some(untracked(|| {
                    let d = Details::new(
                        shell,
                        data.clone(),
                        nav,
                        stored(Rc::new(|_, _| {})),
                        None,
                        None,
                        LaunchMode::Fresh {
                            start_audio: true,
                            follow: None,
                            watch_later: false,
                        },
                    );
                    d.render()
                        .absolute()
                        .inset_0()
                        .style_when(move || !nav.is_open(), |s| s.invisible())
                }))
            }))
            .child(nav.audio_queue(shell))
    })
}

#[test]
fn audio_strip_switches_parts_without_replacing_the_browse_list() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<AudioBrowser>(390., 844., 390)?;
    ui.wait_for("id:audio-strip")?;
    assert!(ui.screen().id("id:native-player").is_err());
    ui.scroll("id:browse-rows", px(1500.))?;
    let anchor = "id:browse-row-26";
    ui.wait_for(anchor)?;
    let before = ui.screen().layout(anchor)?.ok_or("browse row")?.bounds;
    ui.press("id:audio-strip-list")?;
    ui.wait_for("id:audio-episode-1")?;
    ui.back()?;
    assert!(ui.screen().id("id:audio-queue").is_err());
    ui.press("id:audio-strip-list")?;
    ui.press("id:audio-episode-1")?;
    ui.wait_for("id:audio-strip-resume")?;
    assert!(
        ui.screen()
            .texts()
            .iter()
            .any(|title| title.contains("P2 · 第二话"))
    );
    assert!(ui.screen().id("id:audio-queue").is_err());
    assert_eq!(
        ui.screen().layout(anchor)?.ok_or("browse row")?.bounds,
        before
    );
    ui.press("id:audio-strip-resume")?;
    assert!(ui.screen().id("id:audio-strip").is_err());
    ui.wait_for("id:native-player")?;
    let player = ui.screen().id("id:native-player")?;
    ui.back()?;
    ui.wait_for("id:audio-strip")?;
    ui.press("id:audio-strip-resume")?;
    assert!(ui.screen().id("id:audio-strip").is_err());
    assert_eq!(ui.screen().id("id:native-player")?, player);
    ui.back()?;
    ui.press("id:audio-strip-close")?;
    assert!(ui.screen().id("id:audio-strip").is_err());
    assert!(ui.screen().id("id:native-player").is_err());
    Ok(())
}

#[component]
fn PendingAudioStrip() -> impl IntoElement {
    crate::with_shell(|shell| {
        let nav = Navigation::new();
        let target = Target::Online(sample_upload(false).requested.clone());
        let first = target.clone();
        let second = target.clone();
        view()
            .size_full()
            .child(
                view()
                    .test_id("start-audio")
                    .role(AccessibilityRole::Button)
                    .on_press(move || {
                        nav.listen(
                            first.clone(),
                            Some(AudioPreview {
                                title: "第一条视频".into(),
                                cover: None,
                            }),
                        );
                    })
                    .child(text("开始听视频")),
            )
            .child(
                view()
                    .test_id("fail-audio")
                    .role(AccessibilityRole::Button)
                    .on_press(move || {
                        if let Some(strip) = nav.audio.get_untracked() {
                            nav.audio.set(Some(strip::Strip::Failed {
                                preview: strip.preview().cloned(),
                            }));
                        }
                    })
                    .child(text("触发失败")),
            )
            .child(
                view()
                    .test_id("replace-audio")
                    .role(AccessibilityRole::Button)
                    .on_press(move || {
                        nav.listen(
                            second.clone(),
                            Some(AudioPreview {
                                title: "第二条视频".into(),
                                cover: None,
                            }),
                        );
                    })
                    .child(text("切另一条")),
            )
            .child(nav.audio_strip(shell))
            .child(dynamic(move || {
                if !nav.is_open() {
                    return None;
                }
                Some(view().test_id("expanded-detail").child(text("详情页")))
            }))
    })
}

#[test]
fn listen_starts_in_audio_strip_with_loading_preview_and_failure_fallback() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PendingAudioStrip>(390., 844., 390)?;
    ui.wait_for("id:start-audio")?;
    assert!(ui.screen().id("id:audio-strip").is_err());
    assert!(ui.screen().id("id:expanded-detail").is_err());
    ui.press("id:start-audio")?;
    ui.wait_for("id:audio-strip")?;
    assert!(ui.screen().id("id:expanded-detail").is_err());
    assert!(ui.shows("第一条视频"));
    assert!(ui.shows("正在加载音频…"));
    ui.press("id:fail-audio")?;
    ui.wait_for("text:加载失败，点此查看")?;
    assert!(ui.shows("第一条视频"));
    assert!(ui.screen().id("id:expanded-detail").is_err());
    ui.press("id:replace-audio")?;
    ui.wait_for("text:第二条视频")?;
    assert!(ui.shows("正在加载音频…"));
    assert!(ui.screen().id("id:expanded-detail").is_err());
    ui.press("id:audio-strip-resume")?;
    ui.wait_for("id:expanded-detail")?;
    assert!(ui.screen().id("id:audio-strip").is_err());
    Ok(())
}

#[test]
fn tablet_sidebar_shows_current_parts_and_expands_the_description() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithSectionsAndWarning>(1280., 800., 800)?;
    ui.wait_for("id:detail-action-bar")?;
    assert!(ui.shows("展开"));
    assert!(!ui.shows("视频简介"));
    assert!(ui.shows("含AI生成内容"));
    assert!(
        ui.screen()
            .matches("id:detail-stats-line >> text:1.2万 播放 · 88 弹幕 · 第 1 P")?
    );
    assert!(
        ui.screen()
            .matches("id:detail-stats-line >> id:detail-warning")?
    );
    let first = "id:detail-preview-0";
    let second = "id:detail-preview-1";
    assert!(ui.screen().accessibility_state(first)?.selected);
    assert!(!ui.screen().accessibility_state(second)?.selected);
    assert!(ui.screen().matches("id:detail-preview-1 >> text:第二话")?);
    assert!(ui.screen().matches("id:detail-preview-1 >> text:05:20")?);
    let bounds = |ui: &Headless, id: &str| ui.screen().layout(id).unwrap().unwrap().bounds;
    let stage = bounds(&ui, "id:player-stage");
    let actions = bounds(&ui, "id:detail-action-bar");
    assert!(ui.screen().id("id:detail-duration").is_err());
    ui.press("id:detail-intro-toggle")?;
    ui.wait_for("id:detail-inline-description")?;
    assert!(ui.shows("收起"));
    assert!(ui.shows("视频简介"));
    assert!(
        ui.screen()
            .matches("id:detail-inline-description >> id:detail-duration")?
    );
    assert_eq!(bounds(&ui, "id:player-stage"), stage);
    assert!(bounds(&ui, "id:detail-action-bar").origin.y > actions.origin.y);
    ui.press("id:detail-intro-toggle")?;
    ui.press("id:detail-intro-toggle")?;
    ui.set_environment("reduce motion", |env| env.reduce_motion = true)?;
    ui.press("id:detail-intro-toggle")?;
    ui.wait_until("collapsed action bar", Duration::from_secs(2), |screen| {
        screen
            .layout("id:detail-action-bar")
            .is_ok_and(|row| row.is_some_and(|row| row.bounds == actions))
    })?;
    assert!(ui.screen().id("id:detail-inline-description").is_err());
    ui.press(second)?;
    ui.wait_until("selected part", Duration::from_secs(2), |s| {
        s.accessibility_state(second).is_ok_and(|row| row.selected)
    })?;
    assert!(ui.shows("2/2"));
    ui.set_viewport(Size::new(px(740.), px(1060.)))?;
    assert!(ui.screen().id(second).is_err());
    ui.set_viewport(Size::new(px(1060.), px(740.)))?;
    ui.wait_for(second)?;
    assert!(ui.screen().accessibility_state(second)?.selected);
    ui.press("id:detail-overview-parts")?;
    assert!(ui.screen().accessibility_state("id:detail-parts")?.selected);
    Ok(())
}

#[component]
fn TabletLongParts() -> impl IntoElement {
    crate::with_shell(|shell| {
        reset_layout(shell);
        let mut video = sample_upload(true).video.clone();
        video.parts = (1..=30)
            .map(|i| VideoPart {
                number: NonZeroU32::new(i).unwrap_or(NonZeroU32::MIN),
                cid: NonZeroU64::new(7000 + u64::from(i)).unwrap_or(NonZeroU64::MIN),
                title: format!("第 {i} 集 {}", "很长的标题".repeat(10)),
                duration: Some(Duration::from_secs(300 + u64::from(i))),
            })
            .collect();
        render_parts_fixture(shell, video)
    })
}

#[test]
fn tablet_compact_list_scrolls_to_and_plays_a_recycled_row() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<TabletLongParts>(1280., 800., 800)?;
    let list = "id:detail-compact-episodes";
    ui.wait_for(list)?;
    let last = "id:detail-preview-29";
    let height = |id| {
        ui.screen()
            .layout(id)
            .ok()
            .flatten()
            .map(|v| v.bounds.size.height.0)
    };
    assert_eq!(height(list), height("id:detail-preview-0").map(|h| h * 5.));
    ui.scroll(list, px(1500.))?;
    ui.wait_for(last)?;
    assert!(ui.screen().matches("id:detail-preview-29 >> text:05:30")?);
    ui.press(last)?;
    ui.wait_until("last part selected", Duration::from_secs(2), |s| {
        s.accessibility_state(last).is_ok_and(|row| row.selected)
    })?;
    assert!(ui.shows("30/30"));
    ui.set_viewport(Size::new(px(740.), px(1060.)))?;
    ui.set_viewport(Size::new(px(1280.), px(800.)))?;
    ui.wait_until(
        "last part visible after rotation",
        Duration::from_secs(2),
        |s| {
            s.layout(last)
                .is_ok_and(|v| v.is_some_and(|row| !row.clipped && !row.hidden))
        },
    )?;
    Ok(())
}

#[component]
fn HoldTripleFixture() -> impl IntoElement {
    let started = signal(0u32);
    let completed = signal(0u32);
    let triple = widgets::TripleMotion::default();
    let mark = move |button| {
        triple.icon(
            button,
            22.,
            move || completed.get() > 0,
            || crate::tokens::MUTED.rgba(),
            || crate::tokens::ACCENT.rgba(),
        )
    };
    view()
        .size_full()
        .child(
            view()
                .flex_row()
                .items_center()
                .child(
                    triple.hold(
                        view()
                            .test_id("like-btn")
                            .size(px(80.))
                            .child(mark(widgets::Action::Like)),
                        move || {
                            started.update(|n| *n += 1);
                            Some(())
                        },
                        move |()| {
                            completed.update(|n| *n += 1);
                        },
                    ),
                )
                .child(mark(widgets::Action::Coin))
                .child(mark(widgets::Action::Favorite)),
        )
        .child(
            view()
                .test_id("confirm-triple")
                .size(px(44.))
                .on_press(move || triple.finish(true, 1, true)),
        )
        .child(
            text(move || format!("started:{} done:{}", started.get(), completed.get()))
                .test_id("triple-count"),
        )
}

fn charging_triple() -> Result<Headless, String> {
    let mut cfg = EngineConfig::new(windowed_root::<HoldTripleFixture>());
    cfg.clock = nsh_engine::Clock::manual(std::time::SystemTime::UNIX_EPOCH);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size::new(px(320.), px(200.));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.pause_clock()?;

    ui.drag_and_hold(
        "id:like-btn",
        point(px(0.), px(0.)),
        DragOptions::default().hold(Duration::from_millis(600)),
    )?;
    Ok(ui)
}

#[test]
fn hold_to_triple_stops_in_background() -> Result<(), String> {
    let mut ui = charging_triple()?;
    ui.set_environment("background", |e| e.lifecycle = Lifecycle::Background)?;
    ui.run_for(Duration::from_millis(1200))?;
    assert!(ui.shows("started:1 done:0"));
    assert!(ui.screen().id("id:triple-coin-ring").is_err());
    Ok(())
}

#[test]
fn hold_to_triple_cancels_when_released_before_full_charge() -> Result<(), String> {
    let mut ui = charging_triple()?;
    assert!(ui.shows("started:1 done:0"));
    for id in [
        "id:triple-like-ring",
        "id:triple-coin-ring",
        "id:triple-favorite-ring",
    ] {
        ui.screen().id(id)?;
    }
    ui.drop_held()?;
    ui.run_for(Duration::from_millis(220))?;
    assert!(ui.screen().id("id:triple-like-ring").is_err());
    ui.run_for(Duration::from_millis(1100))?;
    assert!(ui.shows("started:1 done:0"));
    Ok(())
}

#[test]
fn hold_to_triple_waits_for_confirmation_and_only_submits_once() -> Result<(), String> {
    let mut ui = charging_triple()?;
    ui.run_for(Duration::from_millis(1200))?;
    assert!(ui.shows("started:1 done:1"));
    ui.drop_held()?;
    ui.screen().id("id:triple-favorite-ring")?;
    ui.press("id:confirm-triple")?;
    ui.run_for(Duration::from_millis(160))?;
    assert!(ui.screen().id("id:triple-favorite-ring").is_err());
    assert!(ui.shows("+1"));
    ui.run_for(Duration::from_millis(600))?;
    assert!(!ui.shows("+1"));
    assert!(ui.shows("started:1 done:1"));
    Ok(())
}

#[test]
fn bottom_fullscreen_button_fits_and_restores_inline_playback() -> Result<(), String> {
    for (w, h, device) in [
        (320., 690., 320),
        (390., 844., 390),
        (540., 300., 320),
        (1280., 800., 800),
    ] {
        let (_dir, mut ui) = start_fixture::<PhoneWithSectionsAndWarning>(w, h, device)?;
        ui.wait_for("id:player-bottom-bar")?;
        let stage = ui.screen().layout("id:player-stage")?.unwrap().bounds;
        for (id, full) in [
            ("id:player-fullscreen", false),
            ("id:player-collapse", true),
        ] {
            let button = ui.screen().layout(id)?.ok_or(id)?;
            let sound = ui.screen().layout("id:player-mute")?.ok_or("mute")?;
            assert!(!sound.hidden && !sound.clipped);
            assert!(sound.bounds.size.width.0 >= 44.);
            let row = ui.screen().layout("id:player-bottom-bar")?.unwrap().bounds;
            assert!(!button.hidden && !button.clipped);
            assert!(button.bounds.size.width.0 >= 44. && button.bounds.size.height.0 >= 44.);
            assert!(
                button.bounds.origin.x.0 + button.bounds.size.width.0
                    <= row.origin.x.0 + row.size.width.0 + 1.
            );
            assert_eq!(ui.screen().id("id:player-exit-fullscreen").is_ok(), full);
            assert!(
                ui.screen()
                    .layout("id:player-time")?
                    .unwrap()
                    .bounds
                    .size
                    .width
                    .0
                    >= 44.,
                "{w}×{h} fullscreen={full}"
            );
            if full && w == 320. {
                ui.press("id:player-more")?;
                ui.wait_for("id:more-episodes")?;
                ui.screen().id("id:more-quality")?;
                send_key(&mut ui, "back")?;
                ui.wait_for_gone("id:player-more-tools", Duration::from_secs(2))?;
            }
            ui.press(id)?;
        }
        assert_eq!(
            ui.screen().layout("id:player-stage")?.unwrap().bounds,
            stage
        );
    }
    Ok(())
}

#[test]
fn player_stage_pinch_controls_fullscreen_and_crop_on_phone_and_tablet() -> Result<(), String> {
    use media_core::playback::PictureFit;
    use nsh_core::geometry::point;
    use nsh_testing::{TouchAction, TouchPointer};

    fn picture_fit(ui: &Headless) -> Result<u64, String> {
        ui.screen()
            .native_component("id:native-player")?
            .and_then(|player| player.props.get("pictureFit")?.as_u64())
            .ok_or_else(|| "missing pictureFit".to_owned())
    }

    fn pinch(ui: &mut Headless, spread: bool) -> Result<(), String> {
        let stage = "id:player-stage";
        let bounds = ui
            .screen()
            .layout(stage)?
            .ok_or("missing player-stage")?
            .bounds;
        let cx = bounds.size.width.0 * 0.5;
        let cy = bounds.size.height.0 * 0.5;
        let (start, end) = if spread { (40., 120.) } else { (120., 40.) };
        ui.touch(&[
            TouchPointer::new(
                1,
                vec![
                    TouchAction::Down {
                        target: stage.into(),
                        position: Some(point(px(cx - start), px(cy))),
                    },
                    TouchAction::Move {
                        position: point(px(cx - end), px(cy)),
                    },
                    TouchAction::Up,
                ],
            ),
            TouchPointer::new(
                2,
                vec![
                    TouchAction::Down {
                        target: stage.into(),
                        position: Some(point(px(cx + start), px(cy))),
                    },
                    TouchAction::Move {
                        position: point(px(cx + end), px(cy)),
                    },
                    TouchAction::Up,
                ],
            ),
        ])
    }

    let auto_fit = crate::features::output::fit_index(PictureFit::Auto) as u64;
    let crop_fit = crate::features::output::fit_index(PictureFit::Crop) as u64;

    for (w, h, device) in [(390., 844., 390), (1280., 800., 800)] {
        let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(w, h, device)?;
        ui.wait_for("id:player-stage")?;
        ui.send_host_event("test.active", json!(true))?;
        assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
        assert_eq!(picture_fit(&ui)?, auto_fit);

        pinch(&mut ui, true)?;
        ui.wait_for("id:player-exit-fullscreen")?;
        assert_eq!(picture_fit(&ui)?, auto_fit);

        pinch(&mut ui, true)?;
        assert_eq!(picture_fit(&ui)?, crop_fit);
        assert!(ui.screen().id("id:player-exit-fullscreen").is_ok());

        pinch(&mut ui, false)?;
        assert_eq!(picture_fit(&ui)?, auto_fit);
        assert!(ui.screen().id("id:player-exit-fullscreen").is_ok());

        pinch(&mut ui, false)?;
        assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
        assert_eq!(picture_fit(&ui)?, auto_fit);
    }
    Ok(())
}

#[component]
fn FloatingDetailHost() -> impl IntoElement {
    crate::with_shell(|shell| {
        reset_layout(shell);
        let nav = Navigation::new();
        let detail = sample_upload(true);
        nav.start(Target::Online(detail.requested.clone()));
        view().size_full().child(dynamic(move || {
            if !nav.is_open() {
                return view()
                    .test_id("detail-closed")
                    .child(text("closed"))
                    .into_element();
            }
            let detail = detail.clone();
            untracked(|| {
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
                if let Some(panel) = d.workspace.actions() {
                    panel.set_guest_for_test();
                }
                on_host_event("test.full", move |val| {
                    if let Some(full) = val.as_bool() {
                        d.player.set_full(full);
                    }
                });
                d.render().into_element()
            })
            .into_element()
        }))
    })
}

#[test]
fn android_floating_window_adapts_between_player_only_and_detail_layout() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:detail-tab-1")?;
    ui.press("id:detail-tab-1")?;
    ui.wait_for("id:comment-sort-hot")?;

    let native_id = ui.screen().id("id:native-player")?;
    let portrait_surface = ui
        .screen()
        .layout("id:detail-player-surface")?
        .ok_or("portrait surface")?
        .bounds;
    assert!((portrait_surface.size.width.0 - 390.).abs() <= 1.);
    assert!(portrait_surface.size.height.0 < 300.);
    let portrait_detail = ui
        .screen()
        .layout("id:phone-detail")?
        .ok_or("portrait detail")?;
    assert!(!portrait_detail.hidden);

    ui.send_host_event("giligili.multiWindow", json!(true))?;
    ui.set_viewport(Size::new(px(360.), px(203.)))?;
    let float_surface = ui
        .screen()
        .layout("id:detail-player-surface")?
        .ok_or("floating 16:9 surface")?
        .bounds;
    assert!((float_surface.size.width.0 - 360.).abs() <= 1.);
    assert!((float_surface.size.height.0 - 203.).abs() <= 1.);
    assert!(
        ui.screen()
            .layout("id:phone-detail")?
            .is_none_or(|detail| detail.hidden)
    );
    assert_eq!(ui.screen().id("id:native-player")?, native_id);
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());

    ui.set_viewport(Size::new(px(320.), px(320.)))?;
    let square_surface = ui
        .screen()
        .layout("id:detail-player-surface")?
        .ok_or("floating square surface")?
        .bounds;
    assert!((square_surface.size.width.0 - 320.).abs() <= 1.);
    assert!((square_surface.size.height.0 - 320.).abs() <= 1.);
    assert!(
        ui.screen()
            .layout("id:phone-detail")?
            .is_none_or(|detail| detail.hidden)
    );

    ui.set_viewport(Size::new(px(300.), px(560.)))?;
    let tall_surface = ui
        .screen()
        .layout("id:detail-player-surface")?
        .ok_or("tall floating surface")?
        .bounds;
    assert!((tall_surface.size.width.0 - 300.).abs() <= 1.);
    assert!(tall_surface.size.height.0 < 220.);
    let tall_detail = ui
        .screen()
        .layout("id:phone-detail")?
        .ok_or("tall floating detail")?;
    assert!(!tall_detail.hidden);
    assert!(ui.screen().id("id:comment-sort-hot").is_ok());
    assert_eq!(ui.screen().id("id:native-player")?, native_id);

    ui.set_viewport(Size::new(px(480.), px(270.)))?;
    let landscape_float = ui
        .screen()
        .layout("id:detail-player-surface")?
        .ok_or("landscape floating surface")?
        .bounds;
    assert!((landscape_float.size.width.0 - 480.).abs() <= 1.);
    assert!((landscape_float.size.height.0 - 270.).abs() <= 1.);
    assert!(
        ui.screen()
            .layout("id:phone-detail")?
            .is_none_or(|detail| detail.hidden)
    );

    ui.send_host_event("giligili.multiWindow", json!(false))?;
    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    let restored_surface = ui
        .screen()
        .layout("id:detail-player-surface")?
        .ok_or("restored surface")?
        .bounds;
    assert_eq!(restored_surface, portrait_surface);
    let restored_detail = ui
        .screen()
        .layout("id:phone-detail")?
        .ok_or("restored detail")?;
    assert!(!restored_detail.hidden);
    assert!(ui.screen().id("id:comment-sort-hot").is_ok());
    assert_eq!(ui.screen().id("id:native-player")?, native_id);
    Ok(())
}

#[test]
fn floating_player_only_back_exits_detail_from_inline_subtab_and_fullscreen() -> Result<(), String>
{
    {
        let (_dir, mut ui) = start_fixture::<FloatingDetailHost>(390., 844., 390)?;
        ui.wait_for("id:detail-more")?;
        ui.press("id:detail-more")?;
        ui.wait_for("text:弹幕列表")?;
        ui.press("text:弹幕列表")?;
        ui.wait_for("id:detail-timeline")?;

        ui.send_host_event("giligili.multiWindow", json!(true))?;
        ui.set_viewport(Size::new(px(360.), px(203.)))?;
        assert!(
            ui.screen()
                .layout("id:phone-detail")?
                .is_none_or(|detail| detail.hidden)
        );
        send_key(&mut ui, "back")?;
        ui.wait_for("id:detail-closed")?;
    }

    let (_dir2, mut ui_full) = start_fixture::<FloatingDetailHost>(390., 844., 390)?;
    ui_full.wait_for("id:detail-more")?;
    ui_full.send_host_event("test.full", json!(true))?;
    ui_full.wait_for("id:player-exit-fullscreen")?;
    ui_full.send_host_event("giligili.multiWindow", json!(true))?;
    ui_full.set_viewport(Size::new(px(360.), px(203.)))?;
    send_key(&mut ui_full, "back")?;
    ui_full.wait_for("id:detail-closed")?;
    Ok(())
}

#[test]
fn tablet_floating_window_switches_to_player_only_and_restores_split_and_two_pane()
-> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(1280., 800., 800)?;
    ui.wait_for("id:detail-browser")?;
    assert!(
        !ui.screen()
            .layout("id:detail-browser")?
            .ok_or("two-pane browser")?
            .hidden
    );

    ui.send_host_event("giligili.multiWindow", json!(true))?;
    ui.set_viewport(Size::new(px(480.), px(270.)))?;
    let float_surface = ui
        .screen()
        .layout("id:detail-player-surface")?
        .ok_or("tablet floating surface")?
        .bounds;
    assert!((float_surface.size.width.0 - 480.).abs() <= 1.);
    assert!((float_surface.size.height.0 - 270.).abs() <= 1.);
    assert!(
        ui.screen()
            .layout("id:detail-browser")?
            .is_none_or(|browser| browser.hidden)
    );

    ui.set_viewport(Size::new(px(800.), px(600.)))?;
    assert!(
        !ui.screen()
            .layout("id:detail-browser")?
            .ok_or("tablet split browser")?
            .hidden
    );

    ui.send_host_event("giligili.multiWindow", json!(false))?;
    ui.set_viewport(Size::new(px(1280.), px(800.)))?;
    assert!(
        !ui.screen()
            .layout("id:detail-browser")?
            .ok_or("tablet restored browser")?
            .hidden
    );
    Ok(())
}

#[test]
fn player_remembers_volume_across_reopen_and_unmutes_from_zero() -> Result<(), String> {
    use nsh_core::geometry::point;
    use nsh_testing::{TouchAction, TouchPointer};

    let read_volume = |ui: &Headless| -> Result<f64, String> {
        ui.screen()
            .native_component("id:native-player")?
            .and_then(|player| player.props.get("volume")?.as_f64())
            .ok_or_else(|| "missing player volume".to_owned())
    };
    let wait_saved = |ui: &mut Headless, expected: u16| -> Result<(), String> {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if mobile_client::load_preferences().is_ok_and(|p| p.volume_level == expected) {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                let actual = mobile_client::load_preferences()
                    .map(|p| p.volume_level)
                    .ok();
                return Err(format!(
                    "expected persisted player volume {expected}, got {actual:?}"
                ));
            }
            let _ = ui.wait_until("pump", Duration::from_millis(25), |_| false);
        }
    };
    let drag_volume = |ui: &mut Headless, dy: f32, end: TouchAction| -> Result<(), String> {
        let bounds = ui
            .screen()
            .layout("id:player-stage")?
            .ok_or("missing player-stage")?
            .bounds;
        let x = bounds.size.width.0 * 0.8;
        let y = bounds.size.height.0 * 0.5;
        ui.touch(&[TouchPointer::new(
            1,
            vec![
                TouchAction::Down {
                    target: "id:player-stage".into(),
                    position: Some(point(px(x), px(y))),
                },
                TouchAction::Move {
                    position: point(px(x), px(y + dy)),
                },
                end,
            ],
        )])
    };

    let storage = crate::fixture_root();
    let remembered = {
        let (_dir, mut ui) = start_fixture_in::<PhoneWithOwner>(&storage, 1280., 800., 800)?;
        ui.wait_for("id:player-more")?;
        ui.send_host_event("test.active", json!(true))?;
        assert_eq!(read_volume(&ui)?, 1.);

        let height = ui
            .screen()
            .layout("id:player-stage")?
            .ok_or("stage")?
            .bounds
            .size
            .height
            .0;
        drag_volume(&mut ui, height * 0.35, TouchAction::Up)?;
        let lowered = read_volume(&ui)?;
        assert!(lowered > 0. && lowered < 1.);
        ui.press("id:player-mute")?;
        ui.press("id:player-unmute")?;
        assert_eq!(read_volume(&ui)?, lowered);
        let expected_level = (lowered * 100.).round() as u16;
        wait_saved(&mut ui, expected_level)?;
        lowered
    };

    {
        let (_dir, mut ui) = start_fixture_in::<PhoneWithOwner>(&storage, 390., 844., 390)?;
        ui.wait_for("id:player-more")?;
        ui.send_host_event("test.active", json!(true))?;
        assert_eq!(read_volume(&ui)?, remembered);

        let height = ui
            .screen()
            .layout("id:player-stage")?
            .ok_or("stage")?
            .bounds
            .size
            .height
            .0;
        drag_volume(&mut ui, height, TouchAction::Up)?;
        assert_eq!(read_volume(&ui)?, 0.);
        wait_saved(&mut ui, 0)?;
    }

    {
        let (_dir, mut ui) = start_fixture_in::<PhoneWithOwner>(&storage, 390., 844., 390)?;
        ui.wait_for("id:player-unmute")?;
        ui.send_host_event("test.active", json!(true))?;
        assert_eq!(read_volume(&ui)?, 0.);
        ui.press("id:player-unmute")?;
        assert_eq!(read_volume(&ui)?, 0.25);
        wait_saved(&mut ui, 25)?;

        let height = ui
            .screen()
            .layout("id:player-stage")?
            .ok_or("stage")?
            .bounds
            .size
            .height
            .0;
        ui.press("id:player-mute")?;
        ui.clear_commands();
        drag_volume(&mut ui, -height, TouchAction::Cancel)?;
        ui.screen().id("id:player-unmute")?;
        assert_eq!(read_volume(&ui)?, 0.25);
        drag_volume(&mut ui, -height, TouchAction::Up)?;
        ui.screen().id("id:player-mute")?;
        assert!(ui.screen().commands().iter().any(|(_, cmd)| {
            matches!(cmd, nsh_core::Command::Native { name, args }
                if name.as_ref() == "mute" && args.as_bool() == Some(false))
        }));
        assert_eq!(read_volume(&ui)?, 1.);
        wait_saved(&mut ui, 100)?;
    }

    Ok(())
}

#[test]
fn player_system_brightness_event_clears_override_and_updates_slider() -> Result<(), String> {
    use nsh_core::geometry::point;
    use nsh_testing::{TouchAction, TouchPointer};

    let read_prop = |ui: &Headless, name: &str| -> Result<f64, String> {
        ui.screen()
            .native_component("id:native-player")?
            .and_then(|player| player.props.get(name)?.as_f64())
            .ok_or_else(|| format!("missing player {name}"))
    };

    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:player-more")?;
    ui.send_host_event("test.active", json!(true))?;
    let id = 1;
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id": id,
            "phase": "ready",
            "foreground": true,
            "firstFrame": true,
            "durationMs": 120000,
            "positionMs": 0,
            "systemLight": 60,
            "width": 1920,
            "height": 1080
        }),
    )?;
    assert_eq!(read_prop(&ui, "windowBrightness")?, 0.);

    let bounds = ui
        .screen()
        .layout("id:player-stage")?
        .ok_or("missing player-stage")?
        .bounds;
    let x = bounds.size.width.0 * 0.2;
    let y = bounds.size.height.0 * 0.5;
    ui.touch(&[TouchPointer::new(
        1,
        vec![
            TouchAction::Down {
                target: "id:player-stage".into(),
                position: Some(point(px(x), px(y))),
            },
            TouchAction::Move {
                position: point(px(x), px(y - 70.)),
            },
            TouchAction::Up,
        ],
    )])?;
    assert!(read_prop(&ui, "windowBrightness")? > 60.);

    ui.native_event("id:native-player", "systemBrightness", json!({"level": 35}))?;
    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id": id,
            "phase": "ready",
            "foreground": true,
            "firstFrame": true,
            "durationMs": 120000,
            "positionMs": 0,
            "systemLight": 35,
            "width": 1920,
            "height": 1080
        }),
    )?;
    assert_eq!(read_prop(&ui, "windowBrightness")?, 0.);

    ui.touch(&[TouchPointer::new(
        2,
        vec![
            TouchAction::Down {
                target: "id:player-stage".into(),
                position: Some(point(px(x), px(y))),
            },
            TouchAction::Move {
                position: point(px(x), px(y - 25.)),
            },
            TouchAction::Up,
        ],
    )])?;
    let next = read_prop(&ui, "windowBrightness")?;
    assert!(
        (36.0..60.0).contains(&next),
        "expected brightness drag from updated system level 35, got {next}"
    );
    Ok(())
}

type HostLog = Arc<std::sync::Mutex<Vec<(String, Value)>>>;

fn start_rotatable_fixture<F: Component + 'static>(
    width: f32,
    height: f32,
    smallest_width_dp: u16,
) -> Result<(mobile_client::IsolatedProcessGuard, Headless, HostLog), String>
where
    F::Props: Default,
{
    let private = crate::fixture_root();
    let root = windowed_root::<F>().capabilities_json(
        r#"{"clipboard":true,"picker":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.pipMode","giligili.multiWindow","giligili.secure","test.status","test.danmaku","test.danmaku_liked","test.notes","test.full","test.active"]}"#,
    );
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.environment.clipboard_write_result = true;
    cfg.viewport = Size {
        width: px(width),
        height: px(height),
    };
    cfg.support_dir = Some(private.runtime());
    cfg.data_dir = Some(private.state());
    cfg.host
        .send(
            "giligili.environment",
            json!({
                "tv": false,
                "smallest_width_dp": smallest_width_dp,
                "can_rotate": true,
                "online_audio": true,
                "offline": true,
                "pip": false,
                "secure_storage": true,
                "clipboard": true,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )
        .map_err(|e| e.to_string())?;
    let log: HostLog = Arc::new(std::sync::Mutex::new(Vec::new()));
    let fs_log = log.clone();
    let rot_log = log.clone();
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    cfg.host.handle("giligili.fullscreen", move |call| {
        fs_log
            .lock()
            .unwrap()
            .push(("fullscreen".into(), call.data().clone()));
        call.resolve(Value::Null)
    });
    cfg.host.handle("giligili.rotate", move |call| {
        rot_log
            .lock()
            .unwrap()
            .push(("rotate".into(), call.data().clone()));
        call.resolve(json!(true))
    });
    cfg.host
        .handle("giligili.secure", |call| call.resolve(json!(true)));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    Ok((private, ui, log))
}

#[test]
fn phone_landscape_auto_fullscreen_and_portrait_return_flow() -> Result<(), String> {
    let (_dir, mut ui, log) = start_rotatable_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:player-fullscreen")?;
    ui.send_host_event("test.active", json!(true))?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());

    log.lock().unwrap().clear();
    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    ui.wait_for("id:player-exit-fullscreen")?;
    {
        let calls = log.lock().unwrap();
        assert!(calls.contains(&("fullscreen".into(), json!(true))));
        assert!(
            !calls.contains(&("rotate".into(), json!("landscape"))),
            "entering fullscreen from landscape must not lock landscape orientation: {calls:?}"
        );
    }

    log.lock().unwrap().clear();
    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    ui.wait_for("id:player-fullscreen")?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
    {
        let calls = log.lock().unwrap();
        assert!(calls.contains(&("fullscreen".into(), json!(false))));
        assert!(calls.contains(&("rotate".into(), json!("release"))));
        assert!(!calls.contains(&("rotate".into(), json!("return_portrait"))));
    }

    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    ui.wait_for("id:player-exit-fullscreen")?;

    log.lock().unwrap().clear();
    ui.press("id:player-exit-fullscreen")?;
    ui.wait_for("id:player-fullscreen")?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
    {
        let calls = log.lock().unwrap();
        let ret_idx = calls
            .iter()
            .position(|entry| entry == &("rotate".into(), json!("return_portrait")))
            .ok_or_else(|| format!("missing return_portrait call: {calls:?}"))?;
        let fs_idx = calls
            .iter()
            .position(|entry| entry == &("fullscreen".into(), json!(false)))
            .ok_or_else(|| format!("missing fullscreen false call: {calls:?}"))?;
        assert!(
            ret_idx < fs_idx,
            "return_portrait must precede fullscreen(false): {calls:?}"
        );
    }

    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());

    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    assert!(ui.screen().id("id:player-fullscreen").is_ok());

    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    ui.wait_for("id:player-exit-fullscreen")?;
    Ok(())
}

#[test]
fn phone_opening_in_landscape_starts_fullscreen() -> Result<(), String> {
    let (_dir, mut ui, log) = start_rotatable_fixture::<PhoneWithOwner>(844., 390., 390)?;
    ui.wait_for("id:player-exit-fullscreen")?;
    let calls = log.lock().unwrap();
    assert!(calls.contains(&("fullscreen".into(), json!(true))));
    assert!(!calls.contains(&("rotate".into(), json!("landscape"))));
    Ok(())
}

#[test]
fn phone_landscape_auto_fullscreen_respects_modals_locks_manual_rotate_and_aspect()
-> Result<(), String> {
    let (_dir, mut ui, _log) = start_rotatable_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.wait_for("id:detail-more")?;
    ui.send_host_event("test.active", json!(true))?;
    ui.press("id:detail-more")?;
    ui.wait_for("id:detail-actions-menu")?;

    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    assert!(ui.screen().id("id:detail-actions-menu").is_ok());
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:detail-actions-menu", Duration::from_secs(2))?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());

    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    ui.wait_for("id:player-exit-fullscreen")?;

    ui.press("id:lock-orientation")?;
    ui.wait_until("orientation locked", Duration::from_secs(2), |s| {
        s.accessibility_state("id:lock-orientation")
            .is_ok_and(|state| state.selected)
    })?;
    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_ok());

    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    ui.press("id:lock-orientation")?;
    ui.wait_until("orientation unlocked", Duration::from_secs(2), |s| {
        s.accessibility_state("id:lock-orientation")
            .is_ok_and(|state| !state.selected)
    })?;

    ui.press("id:rotate-screen")?;
    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_ok());

    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    ui.press("id:lock-controls")?;
    ui.wait_for("id:locked-stage")?;
    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    assert!(ui.screen().id("id:locked-stage").is_ok());
    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:locked-stage", Duration::from_secs(2))?;
    send_key(&mut ui, "back")?;
    ui.wait_for("id:player-fullscreen")?;

    ui.native_event(
        "id:native-player",
        "status",
        json!({
            "id": 1,
            "phase": "ready",
            "foreground": true,
            "firstFrame": true,
            "durationMs": 120000,
            "positionMs": 0,
            "width": 1080,
            "height": 1920
        }),
    )?;
    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_err());

    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    ui.press("id:player-fullscreen")?;
    ui.wait_for("id:player-exit-fullscreen")?;
    ui.set_viewport(Size::new(px(844.), px(390.)))?;
    ui.set_viewport(Size::new(px(390.), px(844.)))?;
    assert!(ui.screen().id("id:player-exit-fullscreen").is_ok());
    Ok(())
}

#[test]
fn phone_multi_window_and_tablet_never_auto_fullscreen_on_landscape() -> Result<(), String> {
    {
        let (_dir, mut phone, _log) = start_rotatable_fixture::<PhoneWithOwner>(390., 844., 390)?;
        phone.wait_for("id:player-fullscreen")?;
        phone.send_host_event("test.active", json!(true))?;
        phone.send_host_event("giligili.multiWindow", json!(true))?;
        phone.set_viewport(Size::new(px(844.), px(390.)))?;
        assert!(phone.screen().id("id:player-exit-fullscreen").is_err());
    }

    let (_dir2, mut tablet, _log2) = start_rotatable_fixture::<PhoneWithOwner>(800., 1280., 800)?;
    tablet.wait_for("id:player-fullscreen")?;
    tablet.send_host_event("test.active", json!(true))?;
    tablet.set_viewport(Size::new(px(1280.), px(800.)))?;
    assert!(tablet.screen().id("id:player-exit-fullscreen").is_err());
    assert!(tablet.screen().id("id:detail-browser").is_ok());
    Ok(())
}

#[component]
fn PhoneWithDescriptionLinks() -> impl IntoElement {
    crate::with_shell(|shell| {
        reset_layout(shell);
        let mut video = sample_upload(true).video.clone();
        video.description = "1:33已经替换成正版画面，参考 BV1xx411c7mD".into();
        let detail = Detail::upload_fixture(video.clone());
        assert!(!detail.description.choices.is_empty());
        render_parts_fixture(shell, video)
    })
}

#[test]
fn phone_expanded_description_omits_links_summary_button() -> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithDescriptionLinks>(390., 844., 390)?;
    ui.set_environment("reduce motion", |env| env.reduce_motion = true)?;
    ui.wait_for("id:detail-title")?;
    ui.press("id:detail-title")?;
    ui.wait_for("id:detail-inline-description")?;
    assert!(
        ui.screen()
            .matches("id:detail-inline-description >> text:1:33")?
    );
    assert!(ui.screen().id("id:description-links").is_err());
    assert!(!ui.shows("时间点和链接"));
    Ok(())
}

#[test]
fn phone_coin_popover_anchors_near_trigger_and_handles_balance_limit_and_like_toggle()
-> Result<(), String> {
    let (_dir, mut ui) = start_fixture::<PhoneWithOwner>(390., 844., 390)?;
    ui.set_environment("reduce motion", |env| env.reduce_motion = true)?;
    ui.wait_for("id:detail-coin")?;

    ui.send_host_event("test.status", json!("ready_undisliked"))?;
    let trigger = ui
        .screen()
        .layout("id:detail-coin")?
        .ok_or("detail-coin")?
        .bounds;

    ui.press("id:detail-coin")?;
    ui.wait_for("id:video-coin-popover")?;
    assert!(ui.screen().id("id:detail-actions-menu").is_err());
    assert!(ui.shows("投币支持 UP 主"));
    assert!(ui.screen().matches("id:coin-amount-1 >> text:1 枚")?);
    assert!(ui.screen().matches("id:coin-amount-1 >> text:小小心意")?);
    assert!(ui.screen().matches("id:coin-amount-2 >> text:2 枚")?);
    assert!(
        ui.screen()
            .matches("id:coin-amount-2 >> text:大力支持 · 推荐")?
    );

    let popover = ui
        .screen()
        .layout("id:video-coin-popover")?
        .ok_or("video-coin-popover")?
        .bounds;
    assert!(
        popover.origin.x.0 >= 11.5 && popover.origin.x.0 + popover.size.width.0 <= 378.5,
        "popover should stay within horizontal margins: {:?}",
        popover
    );
    assert!(
        (popover.origin.y.0 - (trigger.origin.y.0 + trigger.size.height.0)).abs() <= 16.,
        "popover should anchor directly below trigger: popover={:?} trigger={:?}",
        popover,
        trigger
    );
    assert!(
        popover.origin.y.0 + popover.size.height.0 < 844. - 100.,
        "popover should not sit at the bottom like a bottom sheet: {:?}",
        popover
    );

    assert_eq!(
        ui.screen()
            .accessibility_state("id:coin-also-like")?
            .checked,
        Some(nsh_core::Checked::True)
    );
    ui.press("id:coin-also-like")?;
    assert_eq!(
        ui.screen()
            .accessibility_state("id:coin-also-like")?
            .checked,
        Some(nsh_core::Checked::False)
    );
    ui.press("id:coin-also-like")?;
    assert_eq!(
        ui.screen()
            .accessibility_state("id:coin-also-like")?
            .checked,
        Some(nsh_core::Checked::True)
    );

    ui.send_host_event("test.status", json!("balance_low"))?;
    ui.wait_for("text:余额 1.5")?;
    assert!(ui.screen().matches("id:coin-amount-2 >> text:余额不足")?);
    ui.press("id:coin-amount-2")?;
    ui.wait_for("text:硬币余额不足。")?;
    assert!(ui.screen().id("id:video-coin-popover").is_ok());

    send_key(&mut ui, "back")?;
    ui.wait_for_gone("id:video-coin-popover", Duration::from_secs(2))?;

    ui.send_host_event("test.status", json!("liked_and_coined"))?;
    ui.press("id:detail-coin")?;
    ui.wait_for("id:video-coin-popover")?;
    ui.send_host_event("test.status", json!("balance_plenty"))?;
    ui.wait_for("text:余额 42")?;
    assert!(ui.screen().id("id:coin-also-like").is_err());
    assert!(
        ui.screen()
            .matches("id:coin-amount-2 >> text:还可补投 1 枚")?
    );
    assert!(
        ui.screen()
            .accessibility_state("id:coin-amount-2")?
            .disabled
    );
    assert!(
        !ui.screen()
            .accessibility_state("id:coin-amount-1")?
            .disabled
    );

    ui.press("id:video-coin-backdrop")?;
    ui.wait_for_gone("id:video-coin-popover", Duration::from_secs(2))?;

    ui.send_host_event("test.status", json!("coined_full"))?;
    ui.press("id:detail-coin")?;
    ui.wait_for("text:已达投币上限")?;
    assert!(ui.screen().id("id:video-coin-popover").is_err());
    Ok(())
}
