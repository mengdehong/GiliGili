use nsh_core::{platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use std::time::Duration;
use ui_nsh::{
    kit::{
        media::{
            MediaRail, TileMetrics, TileState, Video, VideoCover, VideoRow, VideoTile,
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
                    None::<fn()>,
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
    ui.press("id:card-more-0")?;
    assert!(ui.shows("菜单") && ui.shows("读取失败"));
    ui.press("role:button[重试]")?;
    assert!(ui.shows("空列表"));
    ui.press("id:item-0")?;
    assert!(ui.shows("请登录"));
    ui.set_viewport(Size {
        width: px(320.),
        height: px(840.),
    })?;
    ui.press("id:related-1")?;
    assert!(ui.shows("关联播放"));
    ui.press("id:related-more-1")?;
    assert!(ui.shows("关联菜单"));
    ui.press("id:row")?;
    assert!(ui.shows("新标题"));
    assert!(ui.screen().accessibility_state("id:row")?.selected);
    assert!(
        ui.screen()
            .layout("id:card-more-0")?
            .is_some_and(|l| !l.clipped && !l.hidden)
    );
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
    ui.press("id:detail-related-menu-4")?;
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
