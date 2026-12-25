use std::{
    io,
    time::{Duration, Instant},
};

use app_core::{
    links::{Bvid, LinkTarget, SpaceLink, SpaceSection, VideoId},
    space::content::{ContentKind, SpaceTab},
};
use gpui_kit::{
    AsyncWindowContext, Bounds, Div, Entity, Pixels, Result, ScrollHandle, WeakEntity, point, px, size,
};
use ui_core::{feed::BrowseIdentity, preferences::AppearanceMode};

use super::{MainView, Route, click, playlist_frame as frame, snapshot};
use crate::{
    navigation::Subpage,
    space_view::{SpaceSubpage, SpaceView},
};

type Grid = ui_kit::gallery::probe::Grid<LinkTarget>;
type Item = ui_kit::gallery::probe::Item<LinkTarget>;

#[derive(Default, Clone, Copy)]
struct Pager {
    page: usize,
    button: Option<Bounds<Pixels>>,
}

impl gpui::Global for Pager {}

pub(crate) fn track_pager(pager: Div, page: usize) -> Div {
    pager.on_children_prepainted(move |bounds, _, cx| {
        if cx.has_global::<Pager>() {
            let button = bounds.get(if page == 1 { 2 } else { 0 }).copied();
            cx.set_global(Pager { page, button });
        }
    })
}

pub(super) async fn run(
    main: WeakEntity<MainView>,
    id: Bvid,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    snapshot::signed_in_browsing(cx)?;
    let (api, reader) =
        cx.update(|_, cx| (ui_core::services::application(cx), BrowseIdentity::recommendations(cx)))?;
    let uid = cx
        .background_executor()
        .spawn(async move {
            if api.space_client().ok().and_then(|client| client.uid()).is_none() {
                return Err(io::Error::other("空间未使用已登录的主账号"));
            }
            reader
                .detail(&api, &VideoId::Bv(id))
                .map_err(|error| io::Error::other(error.diagnostic()))?
                .owner_id
                .ok_or_else(|| io::Error::other("视频详情没有作者"))
        })
        .await?;
    main.update_in(cx, |main, window, cx| {
        cx.set_reduce_motion(true);
        main.open_space(SpaceLink { uid, section: SpaceSection::Videos }, window, cx);
    })?;
    let space = current(&main, cx)?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    compare(&space, "space-uploads", cx).await?;
    snapshot::covers(cx).await?;
    let uploads = compare(&space, "space-covers", cx).await?;
    if !uploads.iter().all(|item| item.owner == Some(uid)) {
        return Err(io::Error::other("打开了其他作者的空间").into());
    }
    let scroll = scroll(&space, cx)?;
    let position = snapshot::cover(snapshot::visible_video(&uploads, &scroll)?)?.center();
    snapshot::hover(position, cx)?;
    compare(&space, "space-hover", cx).await?;
    snapshot::context_menu(position, "space-menu", cx, async |reference, cx| {
        capture(&space, reference, cx).await
    })
    .await?;
    snapshot::scroll_list(&scroll, position, cx).await?;
    let scrolled = compare(&space, "space-scroll", cx).await?;
    check_history(&main, &scrolled, cx).await?;
    let space = current(&main, cx)?;
    compare(&space, "space-history", cx).await?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    let second = paginate(&space, (1, 2), "space-next", "space-page-two", cx).await?;
    if same_targets(&uploads, &second) {
        return Err(io::Error::other("点击下一页后没有更新投稿").into());
    }
    let first = paginate(&space, (2, 1), "space-prev", "space-page-one", cx).await?;
    if !same_targets(&uploads, &first) {
        return Err(io::Error::other("点击上一页后投稿顺序改变").into());
    }
    main.update_in(cx, |main, window, cx| {
        main.open_subpage(Subpage::Space(SpaceSubpage::Home), window, cx);
    })?;
    snapshot::settle(cx).await?;
    compare(&space, "space-home", cx).await?;
    let all = SpaceSubpage::Content {
        tab: SpaceTab::Uploads,
        kind: ContentKind::AllUploads,
    };
    main.update_in(cx, |main, window, cx| {
        main.open_subpage(Subpage::Space(all.clone()), window, cx);
    })?;
    snapshot::settle(cx).await?;
    compare(&space, "space-all", cx).await?;
    if space.read_with(cx, |view, cx| view.subpage(cx)) != Some(all) {
        return Err(io::Error::other("未打开全部投稿").into());
    }
    main.update_in(cx, |main, window, cx| {
        window.resize(size(px(660.), window.viewport_size().height));
        main.edit_settings(window, cx, |settings| {
            settings.scale = 120;
            settings.theme.set_mode(AppearanceMode::Light);
        });
    })?;
    snapshot::settle(cx).await?;
    compare(&space, "space-narrow", cx).await?;
    let _wallpaper = snapshot::wallpaper(&main, cx).await?;
    snapshot::settle(cx).await?;
    if !compare(&space, "space-wallpaper", cx)
        .await?
        .iter()
        .all(|item| item.wallpaper)
    {
        return Err(io::Error::other("空间卡片未使用壁纸配色").into());
    }
    Ok(())
}

async fn check_history(
    main: &WeakEntity<MainView>,
    before: &[Item],
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let start = scroll(&current(main, cx)?, cx)?.offset();
    let mut baseline = None;
    for reference in [true, false] {
        let space = current(main, cx)?;
        let handle = scroll(&space, cx)?;
        if !reference {
            space.update_in(cx, |_, _, cx| {
                handle.set_offset(start);
                cx.notify();
            })?;
            snapshot::settle(cx).await?;
        }
        let from = capture(&space, reference, cx).await?;
        if handle.offset() != start || from.items != before {
            return Err(io::Error::other("点击前空间两版的投稿或滚动位置不同").into());
        }
        let item = snapshot::visible_video(&from.items, &handle)?;
        let pressure = cx.update(|_, cx| ui_core::services::CachePolicy::constrained(cx))?;
        snapshot::open_and_return(main, item, cx).await?;
        let restored = current(main, cx)?;
        let after = capture(&restored, reference, cx).await?;
        if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit {
            return Err(io::Error::other("空间返回到了其他历史记录").into());
        }
        if !same_targets(&after.items, before) {
            return Err(io::Error::other("空间返回后投稿顺序改变").into());
        }
        let retained = restored == space;
        let offset = scroll(&restored, cx)?.offset();
        let renderer = if reference { "GPUI" } else { "NSH" };
        println!(
            "已验证 {renderer} 空间历史记录和投稿顺序，缓存受限 {pressure}，保留视图 {retained}，滚动 {start:?} → {offset:?}"
        );
        if retained && offset != start {
            return Err(io::Error::other("未重建的空间页丢失了滚动位置").into());
        }
        let result = (retained, offset, after);
        if let Some(old) = &baseline {
            if old != &result {
                return Err(io::Error::other("空间返回后两版的视图保留、滚动位置或卡片布局不同").into());
            }
        } else {
            baseline = Some(result);
        }
    }
    Ok(())
}

fn same_targets(left: &[Item], right: &[Item]) -> bool {
    left.iter()
        .map(|item| &item.target)
        .eq(right.iter().map(|item| &item.target))
}

fn scroll(space: &Entity<SpaceView>, cx: &mut AsyncWindowContext) -> Result<ScrollHandle> {
    space
        .read_with(cx, |view, _| view.content_scroll().cloned())
        .ok_or_else(|| io::Error::other("空间没有滚动区域").into())
}

async fn paginate(
    space: &Entity<SpaceView>,
    (page, target): (usize, usize),
    before: &str,
    after: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    let scroll = scroll(space, cx)?;
    space.update_in(cx, |_, _, cx| {
        scroll.set_offset(point(px(0.), -scroll.max_offset().y));
        cx.notify();
    })?;
    snapshot::settle(cx).await?;
    compare(space, before, cx).await?;
    let pager = cx.update(|_, cx| *cx.global::<Pager>())?;
    let center = pager
        .button
        .filter(|button| pager.page == page && scroll.bounds().contains(&button.center()))
        .ok_or_else(|| io::Error::other("空间翻页按钮不可见或页码不正确"))?
        .center();
    click(center, cx)?;
    frame(cx).await?;
    let items = compare(space, after, cx).await?;
    if scroll.offset().y != px(0.) || cx.update(|_, cx| cx.global::<Pager>().page)? != target {
        return Err(io::Error::other("空间翻页后没有显示目标页顶部").into());
    }
    Ok(items)
}

fn current(main: &WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<Entity<SpaceView>> {
    main.read_with(cx, |main, _| match main.history.current() {
        Route::Space { view, .. } => Some(view.clone()),
        _ => None,
    })?
    .ok_or_else(|| io::Error::other("未进入作者空间").into())
}

async fn compare(
    space: &Entity<SpaceView>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    snapshot::compare(name, cx, async |reference, cx| capture(space, reference, cx).await).await
}

async fn capture(
    space: &Entity<SpaceView>,
    reference: bool,
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Item>> {
    space.update_in(cx, |view, _, cx| {
        if view.has_plain_video_titles() {
            Grid::begin_titles(reference, cx);
        } else {
            Grid::begin_regions(reference, cx);
        }
        cx.set_global(Pager::default());
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some((area, items, wrong, action)) = space.update_in(cx, |view, _, cx| {
            let regions = Grid::region_count(cx);
            let (items, wrong) = Grid::take(cx)?;
            if view.refreshing() {
                return None;
            }
            let wrong = wrong
                || match (reference, view.subpage(cx)) {
                    (true, _) => regions != 0,
                    (false, Some(SpaceSubpage::Home)) => regions == 0,
                    (false, _) => regions != 1,
                };
            Some((view.content_scroll()?.bounds(), items, wrong, cx.global::<Pager>().button))
        })? {
            if wrong {
                return Err(io::Error::other(if reference {
                    "空间未渲染旧版视频卡片"
                } else {
                    "空间视频网格未按区域使用 NSH AppView"
                })
                .into());
            }
            return Ok(snapshot::Layout { area, items, action });
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other("未显示空间视频投稿").into());
        }
    }
}
