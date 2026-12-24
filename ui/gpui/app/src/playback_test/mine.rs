use std::{
    io,
    time::{Duration, Instant},
};

use app_core::{links::LinkTarget, space::content::ContentKind};
use gpui_kit::{AsyncWindowContext, Bounds, Div, Pixels, Result, ScrollHandle, WeakEntity, point, px};

use super::{MainView, Route, click, playlist_frame as frame, snapshot};
use crate::navigation::{MineTab, Page};
use ui_core::preferences::AppearanceMode;

type Grid = ui_kit::gallery::probe::Grid<LinkTarget>;
type Item = ui_kit::gallery::probe::Item<LinkTarget>;

#[derive(Clone)]
struct Activity {
    kind: ContentKind,
    scroll: ScrollHandle,
    tabs: Bounds<Pixels>,
}

#[derive(Default)]
struct Probe(Option<Activity>);

impl gpui::Global for Probe {}

pub(crate) fn track_activity(heading: Div, kind: ContentKind, scroll: ScrollHandle) -> Div {
    heading.on_children_prepainted(move |bounds, _, cx| {
        if cx.has_global::<Probe>()
            && let Some(&tabs) = bounds.first()
        {
            cx.set_global(Probe(Some(Activity { kind, scroll: scroll.clone(), tabs })));
        }
    })
}

pub(super) async fn run(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    snapshot::signed_in_browsing(cx)?;
    main.update_in(cx, |main, window, cx| {
        cx.set_reduce_motion(true);
        main.open_page(Page::Mine(MineTab::Media), window, cx);
    })?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    compare(&main, "mine-recent", cx).await?;
    snapshot::covers(cx).await?;
    let items = compare(&main, "mine-covers", cx).await?;
    let original = activity(cx)?;
    let (_, center) = visible(&items, &original)?;
    snapshot::hover(center, cx)?;
    compare(&main, "mine-hover", cx).await?;
    snapshot::context_menu(center, "mine-menu", cx, async |reference, cx| {
        capture(&main, reference, cx).await
    })
    .await?;
    if original.scroll.max_offset().x > px(0.) {
        for (source, delta) in [
            (gpui::ScrollSource::Wheel, point(px(0.), px(-64.))),
            (gpui::ScrollSource::Trackpad, point(px(-80.), px(0.))),
        ] {
            let before = original.scroll.offset().x;
            cx.update(|window, cx| {
                window.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: center,
                        delta: gpui::ScrollDelta::Pixels(delta),
                        source,
                        ..Default::default()
                    }),
                    cx,
                );
            })?;
            snapshot::settle(cx).await?;
            if original.scroll.offset().x >= before {
                return Err(io::Error::other(format!("横向列表未响应 {source:?}")).into());
            }
        }
    }
    let shifted = compare(&main, "mine-scroll", cx).await?;
    let (item, center) = visible(&shifted, &original)?;
    let offset = original.scroll.offset();
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    snapshot::visit_video(&main, &item.target, center, cx).await?;
    let restored = compare(&main, "mine-history", cx).await?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit
        || activity(cx)?.scroll.offset() != offset
        || restored
            .iter()
            .map(|item| &item.target)
            .ne(shifted.iter().map(|item| &item.target))
    {
        return Err(io::Error::other("返回后横向列表位置或顺序发生变化").into());
    }
    let other = switch_tab(&main, "mine-other", cx).await?;
    if other.kind == original.kind {
        return Err(io::Error::other("未切换最近投币和点赞").into());
    }
    let back = switch_tab(&main, "mine-back", cx).await?;
    if back.kind != original.kind || back.scroll.offset() != offset {
        return Err(io::Error::other("切换投币和点赞后未恢复原有位置").into());
    }
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    main.update_in(cx, |main, window, cx| {
        window.resize(gpui::size(px(680.), window.viewport_size().height));
        main.edit_settings(window, cx, |settings| {
            settings.scale = 120;
            settings.theme.set_mode(AppearanceMode::Light);
        });
    })?;
    snapshot::settle(cx).await?;
    compare(&main, "mine-narrow", cx).await?;
    let _wallpaper = snapshot::wallpaper(&main, cx).await?;
    snapshot::settle(cx).await?;
    if !compare(&main, "mine-wallpaper", cx)
        .await?
        .iter()
        .all(|item| item.wallpaper)
    {
        return Err(io::Error::other("横向卡片未使用壁纸配色").into());
    }
    Ok(())
}

fn activity(cx: &mut AsyncWindowContext) -> Result<Activity> {
    cx.update(|_, cx| cx.global::<Probe>().0.clone())?
        .ok_or_else(|| io::Error::other("未显示最近投币和点赞").into())
}

fn visible<'a>(items: &'a [Item], rail: &Activity) -> Result<(&'a Item, gpui::Point<Pixels>)> {
    items
        .iter()
        .find_map(|item| {
            let cover = item.bounds.first()?;
            let center = cover.center();
            (cover.size.width > px(80.) && rail.scroll.bounds().contains(&center))
                .then_some((item, center))
        })
        .ok_or_else(|| io::Error::other("未找到可点击的横向卡片").into())
}

async fn switch_tab(
    main: &WeakEntity<MainView>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Activity> {
    let current = activity(cx)?;
    let fraction = if current.kind == ContentKind::RecentCoins {
        0.75
    } else {
        0.25
    };
    click(
        point(
            current.tabs.left() + current.tabs.size.width * fraction,
            current.tabs.center().y,
        ),
        cx,
    )?;
    snapshot::settle(cx).await?;
    compare(main, name, cx).await?;
    activity(cx)
}

async fn compare(
    main: &WeakEntity<MainView>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    snapshot::compare(name, cx, async |reference, cx| capture(main, reference, cx).await).await
}

async fn capture(
    main: &WeakEntity<MainView>,
    reference: bool,
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Item>> {
    main.update_in(cx, |_, _, cx| {
        Grid::begin(reference, cx);
        cx.set_global(Probe::default());
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some((area, items, wrong, action)) = main.update_in(cx, |main, window, cx| {
            let Route::List(Page::Mine(MineTab::Media), page) = main.history.current() else {
                return None;
            };
            let activity = cx.global::<Probe>().0.clone()?;
            let area = activity.scroll.bounds().union(&activity.tabs);
            if area.bottom() > window.viewport_size().height
                && page.scroll.offset().y > -page.scroll.max_offset().y
            {
                page.scroll.set_offset(point(px(0.), -page.scroll.max_offset().y));
                cx.notify();
                return None;
            }
            if main.mine_profile()?.read(cx).refreshing() {
                return None;
            }
            let (items, wrong) = Grid::take(cx)?;
            Some((area, items, wrong, Some(activity.tabs)))
        })? {
            if wrong {
                return Err(io::Error::other(if reference {
                    "未显示原有横向卡片"
                } else {
                    "未显示 NSH 横向卡片"
                })
                .into());
            }
            return Ok(snapshot::Layout { area, items, action });
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other("未找到主账号最近投币或点赞的视频").into());
        }
    }
}
