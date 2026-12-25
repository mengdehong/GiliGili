use std::{
    io,
    time::{Duration, Instant},
};

use app_core::offline::{Key, MediaAvailability, State};
use gpui_kit::{AsyncWindowContext, ListState, Result, WeakEntity, point, px, size};
use ui_kit::{
    gallery::probe::{self, LibraryTools, RowTarget},
    ui::page::MediaLayout,
};

use super::{MainView, PageContent, click, downloads, frame, snapshot};
use crate::{
    navigation::{Library, MineTab, Page},
    offline_view::OfflineTab,
    playback_test::{click_button, key},
};

type Grid = probe::Grid<RowTarget>;
type Item = probe::Item<RowTarget>;

pub(in crate::playback_test) async fn run(
    main: WeakEntity<MainView>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    snapshot::signed_in_browsing(cx)?;
    main.update_in(cx, |main, window, cx| {
        cx.set_reduce_motion(true);
        main.open_page(Page::Mine(MineTab::Library(Library::Offline)), window, cx);
    })?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    let (rows, _) = state(&main, cx)?;
    let mut first = None;
    for (layout, name) in [(MediaLayout::Grid, "grid"), (MediaLayout::List, "list")] {
        if layout == MediaLayout::List {
            switch_to_list(cx).await?;
        }
        let items = compare(&main, &format!("cached-full-{name}"), cx).await?;
        if items
            .iter()
            .any(|item| item.target.layout != layout || !item.target.menu)
        {
            return Err(io::Error::other("缓存布局或条目菜单异常").into());
        }
        let (id, position) = target(&items, &rows)?;
        if first.replace(id.clone()).is_some_and(|previous| previous != *id) {
            return Err(io::Error::other("缓存布局切换后首项改变").into());
        }
        snapshot::hover(position, cx)?;
        compare(&main, &format!("cached-full-{name}-hover"), cx).await?;
        snapshot::context_menu(
            position,
            &format!("cached-full-{name}-menu"),
            cx,
            async |reference, cx| capture(&main, reference, cx).await,
        )
        .await?;
        keyboard(&main, &format!("cached-full-{name}-keyboard"), cx).await?;
    }
    batch(cx).await?;
    let selecting = compare(&main, "cached-full-select", cx).await?;
    if state(&main, cx)?.1 != Some(0) || selecting.iter().any(|item| item.target.menu) {
        return Err(io::Error::other("缓存批量管理未生效").into());
    }
    let (id, position) = target(&selecting, &rows)?;
    for (count, name) in [(1, "selected"), (0, "deselected")] {
        click(position, cx)?;
        snapshot::settle(cx).await?;
        let items = compare(&main, &format!("cached-full-{name}"), cx).await?;
        if state(&main, cx)?.1 != Some(count)
            || items
                .iter()
                .filter(|item| item.selected)
                .map(|item| &item.target.id)
                .ne(std::iter::repeat_n(id, count))
        {
            return Err(io::Error::other("缓存选中条目与点击目标不同").into());
        }
    }
    batch(cx).await?;
    if state(&main, cx)?.1.is_some() {
        return Err(io::Error::other("未退出缓存批量管理").into());
    }
    cx.update(|window, _| window.resize(size(px(660.), px(560.))))?;
    snapshot::settle(cx).await?;
    let narrow = compare(&main, "cached-full-narrow", cx).await?;
    let (_, position) = target(&narrow, &rows)?;
    for (source, delta) in [
        (gpui::ScrollSource::Wheel, gpui::ScrollDelta::Lines(point(0., -3.))),
        (
            gpui::ScrollSource::Trackpad,
            gpui::ScrollDelta::Pixels(point(px(0.), px(-46.))),
        ),
    ] {
        let before = rows.scroll_px_offset_for_scrollbar().y;
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position,
                    delta,
                    source,
                    ..Default::default()
                }),
                cx,
            );
        })?;
        snapshot::settle(cx).await?;
        if rows.scroll_px_offset_for_scrollbar().y >= before {
            return Err(io::Error::other(format!("缓存列表未响应滚动 {source:?}")).into());
        }
    }
    compare(&main, "cached-full-scroll", cx).await?;
    playback(&main, rows.logical_scroll_top(), cx).await
}

async fn switch_to_list(cx: &mut AsyncWindowContext) -> Result<()> {
    let list = cx
        .update(|_, cx| cx.global::<LibraryTools>().list)?
        .ok_or_else(|| io::Error::other("找不到缓存列表开关"))?;
    click(list.center(), cx)?;
    snapshot::settle(cx).await
}

fn resumable(
    layout: &snapshot::Layout<Item>,
    cx: &mut AsyncWindowContext,
) -> Result<(Key, gpui::Point<gpui::Pixels>, Duration)> {
    cx.update(|_, cx| {
        let queue = downloads::global(cx).read(cx);
        queue.entries().ok()?.iter().find_map(|entry| {
            let key = entry.key();
            if entry.position_ms == 0
                || entry.position_ms >= entry.episode.duration_ms
                || !matches!(queue.media_availability(&key), Some(MediaAvailability::Available { .. }))
            {
                return None;
            }
            let id = gpui::ElementId::from(format!("{}-{}-{:?}", key.bvid, key.cid, key.kind));
            let center = layout
                .items
                .iter()
                .find(|item| item.target.id == id)?
                .bounds
                .first()?
                .center();
            layout.area.contains(&center).then_some((
                key,
                center,
                Duration::from_millis(entry.position_ms),
            ))
        })
    })?
    .ok_or_else(|| io::Error::other("视口内没有可续播的缓存分集").into())
}

async fn playback(
    main: &WeakEntity<MainView>,
    offset: gpui::ListOffset,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let mut original = None;
    for reference in [true, false] {
        if !reference {
            switch_to_list(cx).await?;
            state(main, cx)?.0.scroll_to(offset);
        }
        let before = capture(main, reference, cx).await?;
        if before.items.iter().any(|i| i.target.layout != MediaLayout::List)
            || state(main, cx)?.0.logical_scroll_top() != offset
        {
            return Err(io::Error::other("缓存续播前布局或滚动位置不同").into());
        }
        let (key, center, resume) = resumable(&before, cx)?;
        super::resume_and_return(main, &key, center, resume, cx).await?;
        if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit {
            return Err(io::Error::other("未返回已缓存页面").into());
        }
        let after = capture(main, reference, cx).await?;
        let restored = state(main, cx)?.0.logical_scroll_top();
        let rows = after
            .items
            .into_iter()
            .map(|item| (item.target.id, item.target.layout, item.bounds))
            .collect::<Vec<_>>();
        let renderer = if reference { "GPUI" } else { "NSH" };
        println!("已验证 {renderer} 缓存续播返回，原位置 {offset:?}，返回位置 {restored:?}");
        let result = (key, center, restored, rows);
        if reference {
            original = Some(result);
        } else if original != Some(result) {
            return Err(io::Error::other("缓存续播分集、返回位置或内容与原版不一致").into());
        }
    }
    compare(main, "cached-full-return", cx).await?;
    Ok(())
}

async fn keyboard(main: &WeakEntity<MainView>, name: &str, cx: &mut AsyncWindowContext) -> Result<()> {
    snapshot::compare(name, cx, async |reference, cx| {
        let layout = capture(main, reference, cx).await?;
        let (_, position, _) = resumable(&layout, cx)?;
        click_button(position, gpui::MouseButton::Right, cx)?;
        snapshot::settle(cx).await?;
        if !cx.update(|window, _| window.context_stack().iter().any(|c| c.contains("PopupMenu")))? {
            return Err(io::Error::other("未打开可播放分集菜单").into());
        }
        key("escape", cx)?;
        snapshot::hover(point(px(4.), px(4.)), cx)?;
        snapshot::settle(cx).await?;
        let start = cx
            .update(|window, cx| window.focused(cx))?
            .ok_or_else(|| io::Error::other("关闭分集菜单后没有焦点"))?;
        key("tab", cx)?;
        frame(cx).await?;
        let next = cx
            .update(|window, cx| window.focused(cx))?
            .filter(|focus| *focus != start)
            .ok_or_else(|| io::Error::other("Tab 未移动缓存焦点"))?;
        key("shift-tab", cx)?;
        frame(cx).await?;
        if !cx.update(|window, _| start.is_focused(window))? {
            return Err(io::Error::other("Shift-Tab 未恢复缓存焦点").into());
        }
        key("tab", cx)?;
        frame(cx).await?;
        if !cx.update(|window, _| next.is_focused(window))? {
            return Err(io::Error::other("再次 Tab 后缓存焦点位置变化").into());
        }
        Ok(layout)
    })
    .await?;
    Ok(())
}

fn state(
    main: &WeakEntity<MainView>,
    cx: &mut AsyncWindowContext,
) -> Result<(ListState, Option<usize>)> {
    main.read_with(cx, |main, _| {
        let PageContent::Offline(cache) = &main.current_page()?.content else {
            return None;
        };
        let cache = cache.borrow();
        let (rows, selection) = cache.sampled_list();
        (cache.tab() == OfflineTab::Cached).then(|| (rows.clone(), selection))
    })?
    .ok_or_else(|| io::Error::other("未打开已缓存页面").into())
}

fn target<'a>(
    items: &'a [Item],
    rows: &ListState,
) -> Result<(&'a gpui::ElementId, gpui::Point<gpui::Pixels>)> {
    let viewport = rows.viewport_bounds();
    items
        .iter()
        .find_map(|item| {
            let center = item.bounds.first()?.center();
            viewport.contains(&center).then_some((&item.target.id, center))
        })
        .ok_or_else(|| io::Error::other("缓存列表没有可点击的标题").into())
}

async fn batch(cx: &mut AsyncWindowContext) -> Result<()> {
    let button = cx
        .update(|_, cx| cx.global::<LibraryTools>().batch)?
        .ok_or_else(|| io::Error::other("找不到缓存批量管理按钮"))?;
    click(button.center(), cx)?;
    snapshot::settle(cx).await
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
    main.update_in(cx, |_, window, cx| {
        Grid::begin_titles(reference, cx);
        cx.set_global(LibraryTools::default());
        window.refresh();
        cx.notify();
    })?;
    let start = Instant::now();
    let root = std::env::current_dir()?.join("test-episodes");
    loop {
        frame(cx).await?;
        if let Some((layout, wrong, regions, painted, valid)) = main.update_in(cx, |main, _, cx| {
            let PageContent::Offline(cache) = &main.current_page()?.content else {
                return None;
            };
            let cache = cache.borrow();
            let (items, wrong) = Grid::take(cx)?;
            let queue = downloads::global(cx).read(cx);
            if queue.checking_media() || cache.tab() != OfflineTab::Cached {
                return None;
            }
            let entries = queue.entries().ok()?;
            let visible = cache.sampled_visible(entries);
            let valid = entries.len() >= 12
                && entries.iter().all(|entry| {
                    entry.directory().starts_with(&root) && matches!(entry.state, State::Complete)
                });
            let area = cache.sampled_list().0.viewport_bounds();
            let complete = !visible.is_empty()
                && visible.iter().all(|(id, title)| {
                    items
                        .iter()
                        .any(|item| item.target.id == *id && item.target.title == *title)
                });
            let action = cx.global::<LibraryTools>().batch;
            Some((
                snapshot::Layout { area, action, items },
                wrong,
                Grid::region_count(cx),
                Grid::painted_title_count(cx),
                valid && complete,
            ))
        })? {
            let titles = layout
                .items
                .iter()
                .filter(|item| item.bounds.first().is_some_and(|b| b.intersects(&layout.area)))
                .count();
            if !valid
                || titles == 0
                || wrong
                || regions != usize::from(!reference)
                || (if reference {
                    painted != 0
                } else {
                    painted < titles || painted > layout.items.len()
                })
            {
                return Err(io::Error::other(format!("完整缓存页校验失败，原版 {reference}，分集匹配 {valid}，路径异常 {wrong}，AppView {regions}，可见标题 {titles}，NSH 绘制 {painted}，预绘制 {}",layout.items.len())).into());
            }
            return Ok(layout);
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other("等待完整已缓存列表超时").into());
        }
    }
}
