use std::{
    io,
    time::{Duration, Instant},
};

use app_core::{
    links::LinkTarget,
    space::content::{ContentKind, SpaceTab},
};
use gpui_kit::{AsyncWindowContext, Bounds, Div, Pixels, Result, ScrollHandle, WeakEntity, point, px};

use super::{MainView, Route, click, playlist_frame as frame, snapshot};
use crate::{
    navigation::{MineTab, Page},
    space_view::SpaceSubpage,
};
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
struct Probe {
    activity: Option<Activity>,
    all: Option<Bounds<Pixels>>,
}

impl gpui::Global for Probe {}

pub(crate) fn track_activity(
    heading: impl FnOnce(Div) -> Div,
    actions: Div,
    kind: ContentKind,
    scroll: ScrollHandle,
) -> Div {
    let actions = actions.on_children_prepainted(|bounds, _, cx| {
        if cx.has_global::<Probe>() {
            cx.global_mut::<Probe>().all = bounds.last().copied();
        }
    });
    heading(actions).on_children_prepainted(move |bounds, _, cx| {
        if cx.has_global::<Probe>()
            && let Some(&tabs) = bounds.first()
        {
            cx.global_mut::<Probe>().activity = Some(Activity { kind, scroll: scroll.clone(), tabs });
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
    let (_, center) = snapshot::visible_rail_item(&items, &original.scroll)?;
    snapshot::hover(center, cx)?;
    compare(&main, "mine-hover", cx).await?;
    snapshot::context_menu(center, "mine-menu", cx, async |reference, cx| {
        capture(&main, reference, cx).await
    })
    .await?;
    snapshot::scroll_rail(&original.scroll, center, cx).await?;
    let shifted = compare(&main, "mine-scroll", cx).await?;
    let (item, center) = snapshot::visible_rail_item(&shifted, &original.scroll)?;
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
    check_grid(&main, &original, cx).await?;
    let other = switch_tab(&main, "mine-other", cx).await?;
    if other.kind == original.kind {
        return Err(io::Error::other("未切换最近投币和点赞").into());
    }
    check_grid(&main, &other, cx).await?;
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
    cx.update(|_, cx| cx.global::<Probe>().activity.clone())?
        .ok_or_else(|| io::Error::other("未显示最近投币和点赞").into())
}

async fn check_grid(
    main: &WeakEntity<MainView>,
    preview: &Activity,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let kind = preview.kind;
    let name = if kind == ContentKind::RecentCoins {
        "mine-coins"
    } else {
        "mine-likes"
    };
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let offset = preview.scroll.offset();
    let all = cx
        .update(|_, cx| cx.global::<Probe>().all)?
        .ok_or_else(|| io::Error::other("未找到查看全部按钮"))?;
    click(all.center(), cx)?;
    snapshot::settle(cx).await?;
    let capture =
        async |reference, cx: &mut AsyncWindowContext| capture_grid(main, kind, reference, cx).await;
    let cards = snapshot::compare(name, cx, &capture).await?;
    let grid_visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let handle = grid_scroll(main, cx)?;
    if handle.max_offset().y > handle.bounds().size.height {
        snapshot::scroll_list(
            &handle,
            snapshot::cover(snapshot::visible_video(&cards, &handle)?)?.center(),
            cx,
        )
        .await?;
    }
    let cards = snapshot::compare(&format!("{name}-cards"), cx, &capture).await?;
    let (item, title) = cards
        .iter()
        .find_map(|item| {
            let title = item.bounds.get(2)?;
            (!title.is_empty() && handle.bounds().contains(&title.center()))
                .then_some((item, title.center()))
        })
        .ok_or_else(|| io::Error::other("没有可见的视频标题"))?;
    snapshot::hover(title, cx)?;
    snapshot::compare(&format!("{name}-hover"), cx, &capture).await?;
    snapshot::context_menu(title, &format!("{name}-menu"), cx, &capture).await?;
    let start = handle.offset();
    snapshot::visit_video(main, &item.target, title, cx).await?;
    let restored = snapshot::compare(&format!("{name}-history"), cx, &capture).await?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != grid_visit
        || grid_scroll(main, cx)?.offset() != start
        || restored != cards
    {
        return Err(io::Error::other("视频返回后完整网格的卡片或位置发生变化").into());
    }
    main.update_in(cx, |main, window, cx| main.travel(-1, window, cx))?;
    snapshot::settle(cx).await?;
    compare(main, &format!("{name}-preview"), cx).await?;
    let back = activity(cx)?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit
        || back.kind != kind
        || back.scroll.offset() != offset
    {
        return Err(io::Error::other("查看全部返回后预览分区或位置发生变化").into());
    }
    Ok(())
}

fn grid_scroll(main: &WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<ScrollHandle> {
    main.read_with(cx, |main, cx| main.mine_profile()?.read(cx).content_scroll().cloned())?
        .ok_or_else(|| io::Error::other("未找到个人空间完整网格").into())
}

async fn capture_grid(
    main: &WeakEntity<MainView>,
    kind: ContentKind,
    reference: bool,
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Item>> {
    main.update_in(cx, |_, _, cx| {
        Grid::begin_owners(reference, cx);
        cx.notify();
    })?;
    let expected = SpaceSubpage::Content { tab: SpaceTab::Home, kind };
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some((area, items, wrong)) = main.update_in(cx, |main, _, cx| {
            let Route::List(Page::Mine(MineTab::Media), _) = main.history.current() else {
                return None;
            };
            let profile = main.mine_profile()?;
            let view = profile.read(cx);
            if view.subpage(cx).as_ref() != Some(&expected) || view.refreshing() {
                return None;
            }
            let area = view.content_scroll()?.bounds();
            let regions = Grid::region_count(cx);
            let (items, wrong) = Grid::take(cx)?;
            Some((area, items, wrong || regions != usize::from(!reference)))
        })? {
            if wrong {
                return Err(io::Error::other(if reference {
                    "个人空间完整网格未使用原始 GPUI 视频卡"
                } else {
                    "个人空间完整网格未在单个 NSH AppView 绘制视频标题和作者"
                })
                .into());
            }
            return Ok(snapshot::Layout { area, items, action: None });
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other(format!("未打开{}", kind.label())).into());
        }
    }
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
    super::library::wait_for_previews(main, cx).await?;
    main.update_in(cx, |_, _, cx| {
        Grid::begin_titles(reference, cx);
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
            let activity = cx.global::<Probe>().activity.clone()?;
            let all = cx.global::<Probe>().all?;
            let area = activity.scroll.bounds().union(&activity.tabs).union(&all);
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
            let regions = Grid::region_count(cx);
            let (items, wrong) = Grid::take(cx)?;
            let wrong = wrong || regions != usize::from(!reference);
            Some((area, items, wrong, Some(activity.tabs)))
        })? {
            if wrong {
                return Err(io::Error::other(if reference {
                    "未显示原有横向卡片"
                } else {
                    "最近投币和点赞未使用单个 NSH AppView"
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
