mod rows;

use std::{
    io,
    time::{Duration, Instant},
};

use app_core::list::Progress;
use gpui_kit::{AsyncWindowContext, Result, ScrollHandle, WeakEntity, point, px};
use ui_core::preferences::AppearanceMode;
use ui_library::library_view::{LibraryList, PreviewKey};

use super::{MainView, Route, click, playlist_frame as frame, snapshot};
use crate::{
    PageContent,
    navigation::{Library, MineTab, Page},
};

type Grid = ui_kit::gallery::probe::Grid<PreviewKey>;
type Item = ui_kit::gallery::probe::Item<PreviewKey>;

const LISTS: [(LibraryList, Library, &str); 2] = [
    (LibraryList::History, Library::History, "continue"),
    (LibraryList::WatchLater, Library::WatchLater, "later"),
];

pub(super) async fn wait_for_previews(
    main: &WeakEntity<MainView>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let start = Instant::now();
    loop {
        if main.read_with(cx, |main, cx| {
            let Some(PageContent::Media(media)) = main.current_page().map(|page| &page.content) else {
                return false;
            };
            main.mine_profile()
                .is_some_and(|profile| !profile.read(cx).refreshing())
                && LISTS
                    .iter()
                    .all(|(list, _, _)| !media.preview(*list).read(cx).refreshing())
        })? {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other("等待媒体库上方的个人资料和预览列表加载超时").into());
        }
        frame(cx).await?;
    }
}

pub(super) async fn run(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    snapshot::signed_in_browsing(cx)?;
    main.update_in(cx, |main, window, cx| {
        cx.set_reduce_motion(true);
        main.open_page(Page::Mine(MineTab::Media), window, cx);
    })?;
    for (list, page, name) in LISTS {
        snapshot::hover(point(px(4.), px(4.)), cx)?;
        compare(&main, list, name, cx).await?;
        snapshot::covers(cx).await?;
        let cards = compare(&main, list, &format!("{name}-covers"), cx).await?;
        let scroll = preview_scroll(&main, list, cx)?;
        let (_, center) = snapshot::visible_rail_item(&cards, &scroll)?;
        snapshot::hover(center, cx)?;
        compare(&main, list, &format!("{name}-hover"), cx).await?;
        snapshot::context_menu(center, &format!("{name}-menu"), cx, async |reference, cx| {
            capture(&main, list, reference, cx).await
        })
        .await?;
        snapshot::scroll_rail(&scroll, center, cx).await?;
        let shifted = compare(&main, list, &format!("{name}-scroll"), cx).await?;
        let offset = scroll.offset();
        let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
        let area = scroll.bounds();
        click(point(area.right() - px(32.), area.top() - px(16.)), cx)?;
        snapshot::settle(cx).await?;
        let full = main.read_with(cx, |main, _| {
            if !matches!(main.history.current(), Route::List(Page::Mine(MineTab::Library(active)), _) if *active == page) {
                return Err(io::Error::other(format!("{name} 查看全部未打开目标列表")));
            }
            match main.current_page().map(|page| &page.content) {
                Some(PageContent::Library { view, .. }) => Ok(view.clone()),
                _ => Err(io::Error::other("没有找到完整媒体列表")),
            }
        })??;
        rows::verify(&full, name, cx).await?;
        main.update_in(cx, |main, window, cx| main.travel(-1, window, cx))?;
        let restored = compare(&main, list, &format!("{name}-back"), cx).await?;
        if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit
            || preview_scroll(&main, list, cx)?.offset() != offset
            || restored
                .iter()
                .map(|item| &item.target)
                .ne(shifted.iter().map(|item| &item.target))
        {
            return Err(io::Error::other(format!("{name} 返回后位置、进度或视频顺序改变")).into());
        }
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
    for (list, _, name) in LISTS {
        compare(&main, list, &format!("{name}-narrow"), cx).await?;
    }
    let _wallpaper = snapshot::wallpaper(&main, cx).await?;
    snapshot::settle(cx).await?;
    for (list, _, name) in LISTS {
        let items = compare(&main, list, &format!("{name}-wallpaper"), cx).await?;
        if items.iter().any(|item| !item.wallpaper) {
            return Err(io::Error::other(format!("{name} 未使用壁纸配色")).into());
        }
    }
    Ok(())
}

fn preview_scroll(
    main: &WeakEntity<MainView>,
    list: LibraryList,
    cx: &mut AsyncWindowContext,
) -> Result<ScrollHandle> {
    main.read_with(cx, |main, cx| {
        let PageContent::Media(media) = &main.current_page()?.content else {
            return None;
        };
        Some(media.preview(list).read(cx).content_scroll().clone())
    })?
    .ok_or_else(|| io::Error::other("未打开媒体库").into())
}

async fn compare(
    main: &WeakEntity<MainView>,
    list: LibraryList,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    snapshot::compare(name, cx, async |reference, cx| capture(main, list, reference, cx).await).await
}

async fn capture(
    main: &WeakEntity<MainView>,
    list: LibraryList,
    reference: bool,
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Item>> {
    wait_for_previews(main, cx).await?;
    main.update_in(cx, |_, window, cx| {
        Grid::begin_regions(reference, cx);
        window.refresh();
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some((area, items, wrong)) = main.update_in(cx, |main, window, cx| {
            let page = main.current_page()?;
            let PageContent::Media(media) = &page.content else {
                return None;
            };
            let view = media.preview(list).read(cx);
            let area = view.content_scroll().bounds();
            if area.is_empty() || view.refreshing() {
                return None;
            }
            if !page.scroll.bounds().contains(&area.center())
                || area.bottom() > window.viewport_size().height
            {
                let delta = page.scroll.bounds().center().y - area.center().y;
                page.scroll.set_offset(page.scroll.offset() + point(px(0.), delta));
                cx.notify();
                return None;
            }
            let (mut items, wrong) = Grid::take(cx)?;
            items.retain(|item| item.target.0 == list);
            (!items.is_empty()).then_some((area, items, wrong))
        })? {
            if wrong {
                return Err(io::Error::other("媒体库预览未使用指定的渲染路径").into());
            }
            if list == LibraryList::History
                && items.iter().any(
                    |item| !matches!(item.target.2, Some(Progress::Elapsed(time)) if !time.is_zero()),
                )
            {
                return Err(io::Error::other("继续观看包含没有播放进度的卡片").into());
            }
            return Ok(snapshot::Layout { area, items, action: None });
        }
        if start.elapsed() > Duration::from_secs(20) {
            let name = if list == LibraryList::History {
                "继续观看"
            } else {
                "稍后再看"
            };
            return Err(io::Error::other(format!("未找到可比较的{name}卡片")).into());
        }
    }
}
