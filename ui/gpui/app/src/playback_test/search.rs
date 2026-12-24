use std::{
    io,
    time::{Duration, Instant},
};

use app_core::links::LinkTarget;
use gpui_kit::{
    AsyncWindowContext, Bounds, Entity, Pixels, Result, ScrollHandle, WeakEntity, point, px, size,
};
use ui_core::preferences::AppearanceMode;
use ui_search::SearchView;

use super::{MainView, Route, click, key, playlist_frame as frame, snapshot};

type Grid = ui_kit::gallery::probe::Grid<LinkTarget>;
type Item = ui_kit::gallery::probe::Item<LinkTarget>;

const QUERY: &str = "Rust 编程";

pub(super) async fn run(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    snapshot::signed_in_browsing(cx)?;
    let search = main
        .update_in(cx, |main, window, cx| {
            cx.set_reduce_motion(true);
            main.open_search(window, cx);
            main.current_search().cloned()
        })?
        .ok_or_else(|| io::Error::other("未进入搜索页面"))?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    search.update_in(cx, |view, window, cx| view.search_text(QUERY, window, cx))?;
    compare(&search, "search", cx).await?;
    snapshot::covers(cx).await?;
    let original = compare(&search, "search-covers", cx).await?;
    let scroll = search
        .read_with(cx, |view, _| view.results_scroll().cloned())
        .ok_or_else(|| io::Error::other("搜索结果没有滚动区域"))?;
    let first = visible(&original, &scroll)?;
    key("right", cx)?;
    frame(cx).await?;
    key("right", cx)?;
    let right = compare(&search, "search-right", cx).await?;
    let selected = snapshot::active(&right)?;
    if cover(selected)?.left() <= cover(first)?.left() {
        return Err(io::Error::other("搜索方向键未切换到右侧卡片").into());
    }
    key("down", cx)?;
    let down = compare(&search, "search-down", cx).await?;
    let below = snapshot::active(&down)?;
    if cover(below)?.left() != cover(selected)?.left() || cover(below)?.top() <= cover(selected)?.top() {
        return Err(io::Error::other("搜索方向键未移动到同列下一张卡片").into());
    }
    let position = cover(first)?.center();
    snapshot::hover(position, cx)?;
    compare(&search, "search-hover", cx).await?;
    snapshot::context_menu(position, "search-menu", cx, async |reference, cx| {
        capture(&search, reference, cx).await
    })
    .await?;
    snapshot::scroll_list(&scroll, position, cx).await?;
    let scrolled = compare(&search, "search-scroll", cx).await?;
    let item = visible(&scrolled, &scroll)?;
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let offset = scroll.offset();
    click(cover(item)?.center(), cx)?;
    frame(cx).await?;
    let opened = main.update_in(cx, |main, window, cx| {
        let (LinkTarget::Video(link), Route::Detail { view, .. }) =
            (&item.target, main.history.current())
        else {
            return false;
        };
        let correct = view.read(cx).sampled_video() == Some(&link.id);
        main.travel(-1, window, cx);
        correct
    })?;
    if !opened {
        return Err(io::Error::other("搜索卡片打开了错误的视频").into());
    }
    snapshot::settle(cx).await?;
    let search = main
        .read_with(cx, |main, _| main.current_search().cloned())?
        .ok_or_else(|| io::Error::other("历史返回后未恢复搜索结果"))?;
    let restored = compare(&search, "search-history", cx).await?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit
        || search.read_with(cx, |view, _| view.results_scroll().map(ScrollHandle::offset))
            != Some(offset)
        || restored
            .iter()
            .map(|item| &item.target)
            .ne(scrolled.iter().map(|item| &item.target))
    {
        return Err(io::Error::other("搜索历史返回改变了位置或卡片顺序").into());
    }
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    restore_session(&search, &scrolled, cx).await?;
    main.update_in(cx, |main, window, cx| {
        window.resize(size(px(660.), window.viewport_size().height));
        main.edit_settings(window, cx, |settings| {
            settings.scale = 120;
            settings.theme.set_mode(AppearanceMode::Light);
        });
    })?;
    snapshot::settle(cx).await?;
    compare(&search, "search-narrow", cx).await?;
    let _background = snapshot::wallpaper(&main, cx).await?;
    snapshot::settle(cx).await?;
    if !compare(&search, "search-wallpaper", cx)
        .await?
        .iter()
        .all(|item| item.wallpaper)
    {
        return Err(io::Error::other("搜索卡片未使用壁纸配色").into());
    }
    Ok(())
}

fn cover(item: &Item) -> Result<Bounds<Pixels>> {
    item.bounds
        .get(1)
        .copied()
        .filter(|b| b.size.width > px(80.) && b.size.height > px(60.))
        .ok_or_else(|| io::Error::other("没有找到搜索结果封面").into())
}

fn visible<'a>(items: &'a [Item], scroll: &ScrollHandle) -> Result<&'a Item> {
    items
        .iter()
        .find(|item| {
            matches!(item.target, LinkTarget::Video(_))
                && cover(item).is_ok_and(|area| scroll.bounds().contains(&area.center()))
        })
        .ok_or_else(|| io::Error::other("未找到可点击的搜索视频").into())
}

async fn restore_session(
    search: &Entity<SearchView>,
    expected: &[Item],
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let saved = search
        .read_with(cx, |view, cx| view.save_session(cx))
        .ok_or_else(|| io::Error::other("搜索结果无法保存"))?;
    let saved = cx
        .background_executor()
        .spawn(async move {
            let snapshot = serde_json::to_value(saved)?;
            if !snapshot["items"].as_array().is_some_and(|items| {
                !items.is_empty()
                    && items.iter().all(|item| {
                        item.get("title").is_some()
                            && item.get("target").is_some()
                            && item.get("tile").is_none()
                            && item.get("card").is_none()
                    })
            }) {
                return Err(io::Error::other("搜索快照与旧版数据结构不兼容"));
            }
            Ok::<ui_search::SavedSearch, io::Error>(serde_json::from_value(snapshot)?)
        })
        .await?;
    search.update_in(cx, |view, window, cx| view.resume(saved, window, cx))?;
    snapshot::settle(cx).await?;
    let actual = compare(search, "search-session", cx).await?;
    if actual
        .iter()
        .map(|item| &item.target)
        .ne(expected.iter().map(|item| &item.target))
    {
        return Err(io::Error::other("搜索快照恢复后卡片发生变化").into());
    }
    Ok(())
}

async fn compare(
    search: &Entity<SearchView>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    snapshot::compare(name, cx, async |reference, cx| capture(search, reference, cx).await).await
}

async fn capture(
    search: &Entity<SearchView>,
    reference: bool,
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Item>> {
    search.update_in(cx, |_, _, cx| {
        Grid::begin(reference, cx);
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some((area, items, wrong)) = search.update_in(cx, |view, _, cx| {
            let (items, wrong) = Grid::take(cx)?;
            let (query, count) = view.sampled_results()?;
            if query != QUERY || count == 0 {
                return None;
            }
            Some((view.results_scroll()?.bounds(), items, wrong))
        })? {
            if wrong {
                return Err(io::Error::other(if reference {
                    "搜索未渲染旧版视频卡片"
                } else {
                    "搜索未渲染 NSH 视频卡片"
                })
                .into());
            }
            return Ok(snapshot::Layout { area, items, action: None });
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err(io::Error::other("未显示登录账号的搜索视频卡片").into());
        }
    }
}
