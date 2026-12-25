use std::{
    io,
    time::{Duration, Instant},
};

use gpui_kit::{AsyncWindowContext, Entity, Result, point, px};
use ui_kit::{
    gallery::probe::{self, LibraryTools, RowTarget},
    ui::page::MediaLayout,
};
use ui_library::library_view::LibraryView;

use super::{click, frame, snapshot};

type Grid = probe::Grid<RowTarget>;
type Item = probe::Item<RowTarget>;

pub(super) async fn verify(
    view: &Entity<LibraryView>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    let grid = compare(view, &format!("{name}-grid"), cx).await?;
    if grid.iter().any(|item| item.target.layout != MediaLayout::Grid) {
        return Err(io::Error::other("完整媒体列表未默认展示网格").into());
    }
    let scroll = view.read_with(cx, |view, _| view.content_scroll().clone());
    let (first, center) = snapshot::visible_rail_item(&grid, &scroll)?;
    snapshot::hover(center, cx)?;
    compare(view, &format!("{name}-grid-hover"), cx).await?;
    snapshot::context_menu(center, &format!("{name}-grid-menu"), cx, async |reference, cx| {
        capture(view, reference, cx).await
    })
    .await?;
    let list = controls(cx)?.list.ok_or_else(|| io::Error::other("未找到布局开关"))?;
    click(list.center(), cx)?;
    snapshot::settle(cx).await?;
    let list = compare(view, &format!("{name}-list"), cx).await?;
    let (row, center) = snapshot::visible_rail_item(&list, &scroll)?;
    if list.iter().any(|item| item.target.layout != MediaLayout::List)
        || row.target.id != first.target.id
        || row.target.title != first.target.title
    {
        return Err(io::Error::other("切换列表后首条内容发生变化或布局未切换").into());
    }
    snapshot::hover(center, cx)?;
    compare(view, &format!("{name}-list-hover"), cx).await?;
    snapshot::context_menu(center, &format!("{name}-list-menu"), cx, async |reference, cx| {
        capture(view, reference, cx).await
    })
    .await?;
    let batch = controls(cx)?
        .batch
        .ok_or_else(|| io::Error::other("未找到批量管理按钮"))?;
    click(batch.center(), cx)?;
    snapshot::settle(cx).await?;
    let selecting = compare(view, &format!("{name}-select"), cx).await?;
    if view.read_with(cx, |view, _| view.sampled_selection()) != Some(0)
        || selecting.iter().any(|item| item.target.menu)
    {
        return Err(io::Error::other("批量管理未隐藏单条操作").into());
    }
    let targets = selecting
        .iter()
        .filter_map(|item| {
            let (row, center) = snapshot::visible_rail_item(std::slice::from_ref(item), &scroll).ok()?;
            Some((&row.target.id, center))
        })
        .take(2)
        .collect::<Vec<_>>();
    if targets.is_empty() {
        return Err(io::Error::other("没有可选的媒体条目").into());
    }
    for checked in [true, false] {
        for (index, (_, center)) in targets.iter().enumerate() {
            click(*center, cx)?;
            snapshot::settle(cx).await?;
            let expected = if checked {
                index + 1
            } else {
                targets.len() - index - 1
            };
            if view.read_with(cx, |view, _| view.sampled_selection()) != Some(expected) {
                return Err(io::Error::other("点击条目未按预期切换选中状态").into());
            }
        }
        let count = if checked { targets.len() } else { 0 };
        let rows = compare(view, &format!("{name}-selected-{count}"), cx).await?;
        if rows
            .iter()
            .filter(|item| item.selected)
            .map(|item| &item.target.id)
            .ne(targets.iter().take(count).map(|(id, _)| *id))
        {
            return Err(io::Error::other("媒体列表选中的条目与点击目标不同").into());
        }
    }
    let batch = controls(cx)?
        .batch
        .ok_or_else(|| io::Error::other("未找到退出批量管理按钮"))?;
    click(batch.center(), cx)?;
    snapshot::settle(cx).await?;
    if view.read_with(cx, |view, _| view.sampled_selection()).is_some() {
        return Err(io::Error::other("未退出批量管理").into());
    }
    if scroll.max_offset().y > px(240.) {
        snapshot::scroll_list(&scroll, center, cx).await?;
        compare(view, &format!("{name}-list-scroll"), cx).await?;
    }
    Ok(())
}

fn controls(cx: &mut AsyncWindowContext) -> Result<LibraryTools> {
    cx.update(|_, cx| *cx.global::<LibraryTools>())
}

async fn compare(
    view: &Entity<LibraryView>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    snapshot::compare(name, cx, async |reference, cx| capture(view, reference, cx).await).await
}

async fn capture(
    view: &Entity<LibraryView>,
    reference: bool,
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Item>> {
    view.update_in(cx, |_, window, cx| {
        Grid::begin_regions(reference, cx);
        cx.set_global(LibraryTools::default());
        window.refresh();
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some((area, items, wrong)) = view.update_in(cx, |view, _, cx| {
            if view.refreshing() {
                return None;
            }
            let (items, wrong) = Grid::take(cx)?;
            Some((view.content_scroll().bounds(), items, wrong))
        })? {
            if wrong {
                return Err(io::Error::other("完整媒体列表未使用指定的卡片渲染路径").into());
            }
            return Ok(snapshot::Layout { area, items, action: controls(cx)?.batch });
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other("等待完整媒体列表卡片超时").into());
        }
    }
}
