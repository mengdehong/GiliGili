use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use std::time::Duration;
use ui_nsh::{
    kit::{
        media::{
            MediaRail, RowState, TileMetrics, TileState, Video, VideoCover, VideoRow, VideoTile,
            WatchProgress,
        },
        status::Notice,
    },
    policy::{DeviceKind, reactive_context},
};

fn video() -> Video {
    Video {
        title: "山川".into(),
        owner: "小林".into(),
        duration: Some(Duration::from_secs(120)),
        progress: Some(WatchProgress::Elapsed(Duration::from_secs(30))),
        views: Some(333),
        published: Some("昨天".into()),
        ..Default::default()
    }
}

#[test]
fn video_progress_handles_missing_duration_and_clips_overrun() {
    let mut item = video();
    assert_eq!(item.fraction(), 0.25);
    assert_eq!(item.metadata(), "小林  ·  333 播放");
    item.views = None;
    assert_eq!(item.metadata(), "小林");
    item.owner.clear();
    assert_eq!(item.metadata(), "");
    item.duration = None;
    assert_eq!(item.fraction(), 0.);
    item.duration = Some(Duration::ZERO);
    assert_eq!(item.fraction(), 0.);
    item.duration = Some(Duration::from_secs(1));
    assert_eq!(item.fraction(), 1.);
    item.progress = Some(WatchProgress::Completed);
    assert_eq!(item.fraction(), 1.);
    assert!(item.summary().contains("已看完"));
}

#[component]
fn MediaFixture() -> impl IntoElement {
    let keyboard = signal(true);
    let ctx = reactive_context(DeviceKind::Handheld, keyboard, Some(720.));
    let pressed = signal("初始");
    let selected = signal(false);
    let metrics =
        computed(move || TileMetrics::new(ctx.get(), ctx.get().viewport.width.0.min(320.), false));
    let cover = VideoCover::new(ctx, move || {
        let mut item = video();
        item.danmaku = Some(573);
        if selected.get() {
            item.title = "新标题".to_owned();
            item.progress = Some(WatchProgress::Completed);
        }
        item
    });
    let rail = MediaRail::new(ctx);
    view()
        .size_full()
        .child(
            view()
                .w(move || px(metrics.get().width))
                .child(VideoTile { cover, metrics }.grid(
                    || 0,
                    || TileState {
                        focused: true,
                        ranked: true,
                        editing: false,
                        has_menu: true,
                        creator: true,
                        single_line: false,
                    },
                    move || pressed.set("播放"),
                    move || pressed.set("菜单"),
                    move || pressed.set("作者"),
                )),
        )
        .child(
            VideoRow {
                cover,
                width: computed(|| 112.),
            }
            .render(
                false,
                || false,
                move || selected.get(),
                move || selected.set(true),
            )
            .test_id("row"),
        )
        .child(rail.row(
            "rail",
            0.,
            |_| {},
            || {},
            (0..4).map(move |i| {
                rail.item(
                    &format!("item-{i}"),
                    video(),
                    Some(move || pressed.set("横架菜单")),
                    || false,
                    move || pressed.set("横架"),
                )
            }),
        ))
        .child(
            VideoRow {
                cover,
                width: computed(|| 110.),
            }
            .compact(
                || 1,
                || false,
                move || pressed.set("关联播放"),
                move || pressed.set("关联菜单"),
            ),
        )
        .child(text(move || pressed.get()))
        .child(dynamic(move || match pressed.get() {
            "播放" => Notice::Loading.panel(ctx, "加载中", None),
            "横架" => Notice::SignIn.panel(ctx, "请登录", None),
            "完成" => Notice::Empty.panel(ctx, "空列表", None),
            _ => Notice::Error.action(
                ctx,
                "读取失败",
                "重试",
                || true,
                move || pressed.set("完成"),
            ),
        }))
}

#[test]
fn media_targets_react_independently_at_tablet_and_split_widths() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<MediaFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(800.),
        height: px(980.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let card = ui
        .screen()
        .accessibility(Some("id:video-card-0"))?
        .ok_or("missing tile")?;
    assert!(card.selected && card.name.contains("第 1 名") && card.name.contains("333 次播放"));
    assert!(ui.shows("333") && ui.shows("573") && ui.shows("· 昨天"));
    ui.press("id:video-card-0")?;
    assert!(ui.shows("加载中"));
    ui.press("id:card-owner-0")?;
    assert!(ui.shows("作者"));
    assert!(ui.screen().id("id:card-more-0").is_err());
    ui.long_press("id:video-card-0")?;
    assert!(ui.shows("菜单") && ui.shows("读取失败"));
    ui.press("role:button[重试]")?;
    assert!(ui.shows("空列表"));
    assert!(ui.screen().id("id:item-0-more").is_err());
    ui.long_press("id:item-0")?;
    assert!(ui.shows("横架菜单"));
    ui.press("id:item-0")?;
    assert!(ui.shows("请登录"));
    ui.set_viewport(Size {
        width: px(320.),
        height: px(840.),
    })?;
    ui.press("id:related-1")?;
    assert!(ui.shows("关联播放"));
    assert!(ui.screen().id("id:related-more-1").is_err());
    ui.long_press("id:related-1")?;
    assert!(ui.shows("关联菜单"));
    ui.press("id:row")?;
    assert!(ui.shows("新标题"));
    assert!(ui.screen().accessibility_state("id:row")?.selected);
    assert!(ui.screen().id("id:card-more-0").is_err());
    Ok(())
}

#[test]
fn ios_keeps_the_card_menu_button() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<MediaFixture>());
    cfg.environment.os = Os::Ios;
    cfg.viewport = Size::new(px(800.), px(980.));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    ui.press("id:card-more-0")?;
    assert!(ui.shows("菜单"));
    ui.press("id:item-0-more")?;
    assert!(ui.shows("横架菜单"));
    ui.press("id:related-more-1")?;
    assert!(ui.shows("关联菜单"));
    Ok(())
}

#[component]
fn PhoneGridFixture() -> impl IntoElement {
    let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(360.));
    let cover = VideoCover::new(ctx, || Video {
        title: "长标题".repeat(24),
        owner: "很长的作者昵称需要保留".into(),
        views: Some(85_000_000),
        danmaku: Some(95_000_000),
        ..Default::default()
    });
    let metrics =
        computed(move || TileMetrics::new(ctx.get(), ctx.get().viewport.width.0 / 2., false));
    let menu = signal(false);
    view()
        .size_full()
        .child(
            view()
                .w(move || px(metrics.get().width))
                .child(VideoTile { cover, metrics }.grid(
                    || 0,
                    || TileState {
                        has_menu: true,
                        ..Default::default()
                    },
                    || {},
                    move || menu.set(true),
                    || {},
                )),
        )
        .child(when(move || menu.get(), || text("已打开菜单")))
}

#[test]
fn android_grid_prioritizes_the_author_and_reflows_counts_on_rotation() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<PhoneGridFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size::new(px(204.), px(600.));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    assert!(ui.screen().id("id:card-more-0").is_err());
    let author = |ui: &Headless| -> Result<f32, String> {
        let label = ui
            .screen()
            .layout("text:很长的作者昵称需要保留")?
            .ok_or("missing owner")?;
        Ok(label.bounds.size.width.0)
    };
    assert!(author(&ui)? >= 55.);
    assert!(!ui.shows("8500万") && !ui.shows("9500万"));
    let card = ui
        .screen()
        .accessibility(Some("id:video-card-0"))?
        .ok_or("missing card")?;
    assert!(card.name.contains("8500万") && card.name.contains("9500万"));
    ui.long_press("id:video-card-0")?;
    assert!(ui.shows("已打开菜单"));
    ui.set_viewport(Size::new(px(320.), px(720.)))?;
    assert!(author(&ui)? >= 55.);
    assert!(ui.shows("8500万") && !ui.shows("9500万"));
    ui.set_viewport(Size::new(px(640.), px(360.)))?;
    assert!(author(&ui)? >= 60.);
    assert!(ui.shows("8500万") && ui.shows("9500万"));
    Ok(())
}

#[component]
fn PhoneCreatorFixture() -> impl IntoElement {
    let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(390.));
    let cover = VideoCover::new(ctx, || Video {
        title: "是谁在圣诞节许愿要一只咕嘎的？".into(),
        owner: "咕咕嘎画".into(),
        views: Some(443_000),
        danmaku: Some(194),
        duration: Some(Duration::from_secs(139)),
        ..Default::default()
    });
    let metrics =
        computed(move || TileMetrics::new(ctx.get(), ctx.get().viewport.width.0 / 2., false));
    let action = signal("初始");
    view()
        .size_full()
        .child(
            view()
                .w(move || px(metrics.get().width))
                .child(VideoTile { cover, metrics }.grid(
                    || 0,
                    || TileState {
                        has_menu: true,
                        creator: true,
                        ..Default::default()
                    },
                    move || action.set("播放卡片"),
                    move || action.set("卡片菜单"),
                    move || action.set("卡片作者"),
                )),
        )
        .child(
            VideoRow {
                cover,
                width: computed(|| 112.),
            }
            .render_with_creator(
                || 2,
                || RowState {
                    creator: true,
                    ..Default::default()
                },
                move || action.set("播放列表项"),
                move || action.set("列表项菜单"),
                move || action.set("列表项作者"),
            )
            .test_id("row-creator"),
        )
        .child(text(move || action.get()))
}

#[test]
fn phone_cards_open_creator_and_keep_card_press_and_menu_separate() -> Result<(), String> {
    for os in [Os::Android, Os::Ios] {
        let mut cfg = EngineConfig::new(windowed_root::<PhoneCreatorFixture>());
        cfg.environment.os = os;
        cfg.viewport = Size::new(px(390.), px(844.));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;

        ui.press("id:card-owner-0")?;
        assert!(ui.shows("卡片作者"));
        ui.press("id:video-card-0")?;
        assert!(ui.shows("播放卡片"));
        ui.long_press("id:card-owner-0")?;
        assert!(ui.shows("卡片菜单"));

        ui.press("id:card-owner-2")?;
        assert!(ui.shows("列表项作者"));
        ui.press("id:row-creator")?;
        assert!(ui.shows("播放列表项"));
        ui.long_press("id:card-owner-2")?;
        assert!(ui.shows("列表项菜单"));
    }
    Ok(())
}

#[component]
fn RelatedFixture() -> impl IntoElement {
    related_fixture_for_device(DeviceKind::Handheld)
}

#[component]
fn TvRelatedFixture() -> impl IntoElement {
    related_fixture_for_device(DeviceKind::AppleTv)
}

fn related_fixture_for_device(device: DeviceKind) -> impl IntoElement {
    let ctx = reactive_context(device, signal(true), Some(720.));
    let opened = signal(false);
    let menu = signal(false);
    let cover = VideoCover::new(ctx, move || {
        let mut card = video();
        if opened.get() {
            card.title = "下一条推荐".into();
            card.owner = "新作者".into();
        }
        card
    });
    let row = VideoRow {
        cover,
        width: computed(move || if ctx.get().is_tv() { 115. } else { 96. }),
    };
    view()
        .size_full()
        .child(row.sidebar(
            || 4,
            move || opened.get(),
            move || opened.set(true),
            move || menu.set(true),
        ))
        .child(text(move || if menu.get() { "已打开更多" } else { "" }))
}

#[test]
fn sidebar_updates_both_labels_and_keeps_the_menu_independent() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<RelatedFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size::new(px(320.), px(200.));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    assert!(ui.shows("山川") && ui.shows("小林"));
    assert!(ui.screen().id("id:detail-related-menu-4").is_err());
    ui.long_press("text:山川")?;
    assert!(ui.shows("已打开更多") && !ui.shows("下一条推荐"));
    ui.press("text:山川")?;
    assert!(ui.shows("下一条推荐") && ui.shows("新作者"));
    assert!(!ui.shows("山川") && !ui.shows("小林"));
    Ok(())
}

#[test]
fn tv_sidebar_only_shows_more_on_focus_and_long_press_does_not_play() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<TvRelatedFixture>());
    cfg.environment.os = Os::Ios;
    cfg.viewport = Size::new(px(360.), px(200.));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let menu = "id:detail-related-menu-4";
    assert!(ui.screen().id(menu).is_err());
    ui.long_press("text:山川")?;
    assert!(ui.shows("已打开更多") && ui.shows("山川"));
    assert!(ui.screen().id(menu).is_err());
    ui.press("text:山川")?;
    assert!(ui.shows("下一条推荐") && ui.shows("新作者"));
    assert!(
        ui.screen()
            .layout(menu)?
            .is_some_and(|l| !l.hidden && !l.clipped)
    );
    Ok(())
}

#[component]
fn HistoryRowFixture() -> impl IntoElement {
    let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(360.));
    let done = signal(false);
    let editing = signal(false);
    let cover = VideoCover::new(ctx, move || Video {
        history: true,
        views: None,
        badge: Some("昨天 20:14".into()),
        owner: "名字很长的创作者".repeat(4),
        progress: Some(if done.get() {
            WatchProgress::Completed
        } else {
            WatchProgress::Elapsed(Duration::from_secs(30))
        }),
        ..video()
    });
    view().size_full().child(
        VideoRow {
            cover,
            width: computed(|| 112.),
        }
        .render_with_creator(
            || 0,
            move || RowState {
                creator: !editing.get(),
                history_actions: !editing.get(),
                ..Default::default()
            },
            move || done.set(true),
            move || editing.set(true),
            || {},
        )
        .test_id("history-video"),
    )
}

#[test]
fn history_actions_keep_the_resume_point_separate_from_the_menu() -> Result<(), String> {
    let mut cfg = EngineConfig::new(windowed_root::<HistoryRowFixture>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size::new(px(320.), px(640.));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.first_render()?;
    let action = ui.screen().layout("text:继续 00:30")?.ok_or("resume")?;
    let options = ui.screen().layout("id:history-more-0")?.ok_or("menu")?;
    assert!(!action.clipped && !options.clipped);
    assert!(action.bounds.origin.x.0 + action.bounds.size.width.0 <= options.bounds.origin.x.0);
    ui.press("id:history-video")?;
    assert!(ui.shows("已看完") && ui.shows("重新播放"));
    ui.set_viewport(Size::new(px(768.), px(680.)))?;
    ui.press("id:history-more-0")?;
    assert!(!ui.shows("重新播放"));
    assert!(ui.screen().id("id:history-more-0").is_err());
    Ok(())
}
