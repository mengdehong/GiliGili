use std::{
    io,
    time::{Duration, Instant},
};

use app_core::{list::Progress, offline::Key};
use gpui_kit::{AsyncWindowContext, Result, ScrollHandle, WeakEntity, point, px};
use ui_core::preferences::AppearanceMode;

use super::{MainView, click, current, library, playlist_frame as frame, snapshot};
use crate::{
    PageContent, downloads,
    navigation::{MineTab, Page},
};

type Target = (Key, Option<Progress>, bool);
type Grid = ui_kit::gallery::probe::Grid<Target>;
type Item = ui_kit::gallery::probe::Item<Target>;

pub(super) async fn run(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    snapshot::signed_in_browsing(cx)?;
    main.update_in(cx, |main, window, cx| {
        cx.set_reduce_motion(true);
        main.open_page(Page::Mine(MineTab::Media), window, cx);
    })?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    compare(&main, "cached", cx).await?;
    snapshot::settle(cx).await?;
    let items = compare(&main, "cached-covers", cx).await?;
    let rail = scroll(&main, cx)?;
    let (missing, position) = snapshot::visible_rail_item(&items, &rail)?;
    if missing.target.2 || !items.iter().any(|item| item.target.1 == Some(Progress::Completed)) {
        return Err(io::Error::other("未展示缺失文件和已看完状态").into());
    }
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    click(position, cx)?;
    snapshot::settle(cx).await?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit {
        return Err(io::Error::other("点击缺失文件进入了播放页").into());
    }
    snapshot::scroll_rail(&rail, position, cx).await?;
    let items = compare(&main, "cached-scroll", cx).await?;
    let offset = rail.offset().x;
    if offset >= px(0.) {
        return Err(io::Error::other("缓存横向列表没有滚动").into());
    }
    let (playable, center, resume) = items
        .iter()
        .find_map(|item| {
            let center = item.bounds.first()?.center();
            let Some(Progress::Elapsed(time)) = item.target.1 else {
                return None;
            };
            (item.target.2 && rail.bounds().contains(&center) && !time.is_zero())
                .then_some((item, center, time))
        })
        .ok_or_else(|| io::Error::other("没有可续播的缓存视频"))?;
    snapshot::hover(center, cx)?;
    compare(&main, "cached-hover", cx).await?;
    snapshot::context_menu(center, "cached-menu", cx, async |reference, cx| {
        capture(&main, reference, Grid::begin_titles, cx).await
    })
    .await?;
    click(center, cx)?;
    let detail = current(&main, cx)?;
    let started = Instant::now();
    loop {
        frame(cx).await?;
        if let Some(position) = detail.read_with(cx, |view, _| {
            let status = view.sample_status()?;
            (view.sampled_cached() == Some(&playable.target.0)
                && view.sampled_frames() >= 2
                && status.phase == media_core::playback::Phase::Playing)
                .then_some(status.confirmed_position?)
        })? {
            if position.abs_diff(resume) > Duration::from_secs(1) {
                return Err(io::Error::other(format!(
                    "缓存续播位置不符，原进度 {resume:?}，实际 {position:?}"
                ))
                .into());
            }
            println!("已验证缓存分集续播，原进度 {resume:?}，实际 {position:?}");
            break;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(io::Error::other("选中的缓存分集未开始本地播放").into());
        }
    }
    main.update_in(cx, |main, window, cx| main.travel(-1, window, cx))?;
    let back = compare(&main, "cached-back", cx).await?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit
        || scroll(&main, cx)?.offset().x != offset
        || back
            .iter()
            .map(|item| &item.target.0)
            .ne(items.iter().map(|item| &item.target.0))
    {
        return Err(io::Error::other("播放返回后缓存分集顺序或滚动位置发生变化").into());
    }
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    let wide = main.update_in(cx, |main, window, cx| {
        let wide = window.viewport_size();
        window.resize(gpui::size(px(680.), wide.height));
        main.edit_settings(window, cx, |settings| {
            settings.scale = 120;
            settings.theme.set_mode(AppearanceMode::Light);
        });
        wide
    })?;
    snapshot::settle(cx).await?;
    compare(&main, "cached-narrow", cx).await?;
    let _wallpaper = snapshot::wallpaper(&main, cx).await?;
    snapshot::settle(cx).await?;
    if compare(&main, "cached-wallpaper", cx)
        .await?
        .iter()
        .any(|item| !item.wallpaper)
    {
        return Err(io::Error::other("缓存列表未使用壁纸配色").into());
    }
    keep_first(2, cx)?;
    let narrow = compare(&main, "cached-two-narrow", cx).await?;
    let rail = scroll(&main, cx)?;
    let height = rail.bounds().size.height;
    cx.update(|window, _| window.resize(wide))?;
    snapshot::settle(cx).await?;
    let compact = compare_compact(&main, "cached-two-wide", cx).await?;
    if compact.len() != 2
        || rail.bounds().size.height >= height
        || compact
            .iter()
            .map(|item| &item.target)
            .ne(narrow.iter().map(|item| &item.target))
    {
        return Err(io::Error::other("双条缓存没有随窗口切换为紧凑布局并保持内容").into());
    }
    let center = compact[1]
        .bounds
        .first()
        .ok_or_else(|| io::Error::other("缺少紧凑卡片封面"))?
        .center();
    snapshot::hover(center, cx)?;
    snapshot::context_menu(center, "cached-two-menu", cx, async |reference, cx| {
        capture(&main, reference, Grid::begin_regions, cx).await
    })
    .await?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    main.update_in(cx, |main, window, cx| {
        main.edit_settings(window, cx, |settings| {
            settings.wallpaper.path = None;
            settings.scale = 100;
        });
    })?;
    snapshot::settle(cx).await?;
    if compare_compact(&main, "cached-two-plain", cx)
        .await?
        .iter()
        .any(|item| item.wallpaper)
    {
        return Err(io::Error::other("紧凑卡片仍在使用壁纸配色").into());
    }
    keep_first(1, cx)?;
    let single = compare_compact(&main, "cached-one", cx).await?;
    if single.len() != 1 || single[0].target != compact[0].target {
        return Err(io::Error::other("缓存列表缩减后显示的不是保留的分集").into());
    }
    Ok(())
}

fn keep_first(count: usize, cx: &mut AsyncWindowContext) -> Result<()> {
    let root = std::env::current_dir()?.join("test-episodes");
    cx.update(|_, cx| {
        downloads::global(cx).update(cx, |queue, cx| {
            let entries = queue.entries().map_err(io::Error::other)?;
            if entries.iter().any(|entry| !entry.directory().starts_with(&root)) {
                return Err(io::Error::other("只能操作临时测试分集"));
            }
            let keys = entries.iter().skip(count).map(|entry| entry.key()).collect();
            queue.remove(keys, cx);
            Ok(())
        })
    })??;
    Ok(())
}

fn scroll(main: &WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<ScrollHandle> {
    main.read_with(cx, |main, _| {
        let PageContent::Media(media) = &main.current_page()?.content else {
            return None;
        };
        Some(media.cached_scroll())
    })?
    .ok_or_else(|| io::Error::other("未打开媒体库").into())
}

async fn compare(
    main: &WeakEntity<MainView>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    snapshot::compare(name, cx, async |reference, cx| {
        capture(main, reference, Grid::begin_titles, cx).await
    })
    .await
}

async fn compare_compact(
    main: &WeakEntity<MainView>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    snapshot::compare(name, cx, async |reference, cx| {
        capture(main, reference, Grid::begin_regions, cx).await
    })
    .await
}

async fn capture(
    main: &WeakEntity<MainView>,
    reference: bool,
    begin: fn(bool, &mut gpui_kit::App),
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Item>> {
    library::wait_for_previews(main, cx).await?;
    main.update_in(cx, |_, window, cx| {
        begin(reference, cx);
        window.refresh();
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some((area, items, wrong, regions)) = main.update_in(cx, |main, _, cx| {
            let page = main.current_page()?;
            let PageContent::Media(media) = &page.content else {
                return None;
            };
            if downloads::global(cx).read(cx).checking_media() {
                return None;
            }
            if page.scroll.offset().y > -page.scroll.max_offset().y {
                page.scroll.set_offset(point(px(0.), -page.scroll.max_offset().y));
                cx.notify();
                return None;
            }
            let area = media.cached_scroll().bounds();
            let (items, wrong) = Grid::take(cx)?;
            Some((area, items, wrong, Grid::region_count(cx)))
        })? {
            if wrong || regions != usize::from(!reference) {
                return Err(io::Error::other(format!(
                    "离线缓存卡片未使用指定的渲染路径，预期 {} 个 AppView，实际 {regions} 个",
                    usize::from(!reference)
                ))
                .into());
            }
            return Ok(snapshot::Layout { area, items, action: None });
        }
        if start.elapsed() > Duration::from_secs(20) {
            let state = main.update_in(cx, |main, _, cx| {
                let Some(page) = main.current_page() else {
                    return "未打开列表".to_owned();
                };
                let PageContent::Media(media) = &page.content else {
                    return "未进入媒体库".to_owned();
                };
                let queue = downloads::global(cx);
                let queue = queue.read(cx);
                format!(
                    "条目 {:?}，检查中 {}，纵向偏移 {:?}/{:?}，缓存区域 {:?}",
                    queue.entries().ok().map(<[_]>::len),
                    queue.checking_media(),
                    page.scroll.offset().y,
                    page.scroll.max_offset().y,
                    media.cached_scroll().bounds(),
                )
            })?;
            return Err(io::Error::other(format!("未找到离线缓存卡片，{state}")).into());
        }
    }
}
