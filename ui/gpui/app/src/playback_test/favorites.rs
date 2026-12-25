use std::{
    io,
    num::NonZeroU64,
    time::{Duration, Instant},
};

use app_core::{
    favorites::{FavoriteCategory, Folder, SubscriptionId},
    links::LinkTarget,
    pgc::FollowStatus,
    pgc_browse::BrowseKind,
};
use gpui_kit::{AsyncWindowContext, Entity, Result, WeakEntity, point, px};
use ui_core::{
    accounts::VideoIdentity,
    network::{Priority, ReadExecutor},
    preferences::AppearanceMode,
};
use ui_kit::{
    gallery::probe::{self, RowTarget},
    ui::page::MediaLayout,
};
use ui_library::favorites_view::{DetailOrigin, FavoritesView, Location};

use super::{MainView, click, key, playlist_frame as frame, snapshot};

type Grid = probe::Grid<RowTarget>;
type Item = probe::Item<RowTarget>;

pub(super) async fn categories(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    let view = main
        .update_in(cx, |main, window, cx| {
            cx.set_reduce_motion(true);
            main.open_favorites(Location::Favorites, window, cx);
            main.current_favorites().cloned()
        })?
        .ok_or_else(|| io::Error::other("未打开主账号收藏目录"))?;
    let mut available = Vec::new();
    let mut failures = Vec::new();
    for (name, category) in [
        ("anime", FavoriteCategory::Pgc(BrowseKind::Anime, FollowStatus::Watching)),
        ("films", FavoriteCategory::Pgc(BrowseKind::Film, FollowStatus::Watching)),
        ("articles", FavoriteCategory::Articles),
        ("topics", FavoriteCategory::Topics),
        ("courses", FavoriteCategory::Courses),
    ] {
        match load_category(&view, category, cx).await {
            Ok(0) => println!("收藏分类 {name} 为空"),
            Ok(_) => {
                println!("收藏分类 {name} 有数据");
                available.push((name, category));
            }
            Err(error) => {
                let message = format!("收藏分类 {name} 加载失败，{error}");
                println!("{message}");
                failures.push(message);
            }
        }
    }
    if available.is_empty() && failures.is_empty() {
        return Err(io::Error::other("主账号五个收藏分类均为空，无法验证实际卡片").into());
    }
    let initial = cx.update(|window, _| window.viewport_size())?;
    for (name, category) in available.into_iter().rev() {
        snapshot::hover(point(px(4.), px(4.)), cx)?;
        if load_category(&view, category, cx).await? == 0 {
            return Err(io::Error::other(format!("收藏分类 {name} 再次打开后为空")).into());
        }
        snapshot::settle(cx).await?;
        let name = format!("favorites-{name}");
        let rows = compare(&view, &name, MediaLayout::List, cx).await?;
        let scroll = view.read_with(cx, |view, _| view.content_scroll().clone());
        let (first, center) = snapshot::visible_rail_item(&rows, &scroll)?;
        if !first.target.menu
            || first.target.id != gpui::ElementId::from(("favorite-entry-row", 0usize))
            || scroll.offset().y != px(0.)
        {
            return Err(io::Error::other(format!("{name} 缺少菜单或未从首行显示")).into());
        }
        snapshot::hover(center, cx)?;
        compare(&view, &format!("{name}-hover"), MediaLayout::List, cx).await?;
        snapshot::context_menu(center, &format!("{name}-menu"), cx, async |reference, cx| {
            capture(&view, reference, cx).await
        })
        .await?;
        snapshot::hover(point(px(4.), px(4.)), cx)?;
        cx.update(|window, _| window.resize(gpui::size(px(600.), initial.height)))?;
        snapshot::settle(cx).await?;
        let narrow = compare(&view, &format!("{name}-narrow"), MediaLayout::List, cx).await?;
        let (narrow_first, center) = snapshot::visible_rail_item(&narrow, &scroll)?;
        if narrow_first.target != first.target {
            return Err(io::Error::other(format!("{name} 窄屏首条内容改变")).into());
        }
        if scroll.max_offset().y > px(240.) {
            snapshot::scroll_list(&scroll, center, cx).await?;
            compare(&view, &format!("{name}-scroll"), MediaLayout::List, cx).await?;
        }
        cx.update(|window, _| window.resize(initial))?;
        snapshot::settle(cx).await?;
    }
    if !failures.is_empty() {
        return Err(io::Error::other(failures.join("，")).into());
    }
    Ok(())
}

async fn load_category(
    view: &Entity<FavoritesView>,
    category: FavoriteCategory,
    cx: &mut AsyncWindowContext,
) -> Result<usize> {
    view.update_in(cx, |view, _, cx| view.sample_category(category, cx))?
        .map_err(io::Error::other)?;
    let start = Instant::now();
    while view.read_with(cx, |view, _| view.refreshing()) {
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other("等待收藏分类超时").into());
        }
        frame(cx).await?;
    }
    Ok(view
        .read_with(cx, |view, _| view.sampled_entries(category))
        .map_err(io::Error::other)?)
}

pub(super) async fn run(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    cx.update(|_, cx| {
        cx.global::<ui_core::services::LocalHistory>()
            .update_player_options(|options| options.autoplay = false)
    })?
    .map_err(io::Error::other)?;
    let (view, folder) = open(&main, cx).await?;
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    snapshot::covers(cx).await?;
    let grid = compare(&view, "favorites-grid", MediaLayout::Grid, cx).await?;
    let (first, center, _) = video(&view, &grid, cx)?;
    if !first.target.menu {
        return Err(io::Error::other("收藏视频缺少菜单").into());
    }
    snapshot::hover(center, cx)?;
    compare(&view, "favorites-grid-hover", MediaLayout::Grid, cx).await?;
    snapshot::context_menu(center, "favorites-menu", cx, async |reference, cx| {
        capture(&view, reference, cx).await
    })
    .await?;
    view.update_in(cx, |view, _, cx| view.set_resource_layout(MediaLayout::List, cx))?;
    snapshot::settle(cx).await?;
    let list = compare(&view, "favorites-list", MediaLayout::List, cx).await?;
    let (row, _, _) = video(&view, &list, cx)?;
    if row.target.id != first.target.id || row.target.title != first.target.title {
        return Err(io::Error::other("收藏夹切换布局后视频顺序变化").into());
    }
    batch(&view, cx).await?;
    let rows = compare(&view, "favorites-exit", MediaLayout::List, cx).await?;
    let (row, center, _) = video(&view, &rows, cx)?;
    if !row.target.menu || rows.iter().any(|item| item.selected) {
        return Err(io::Error::other("退出批量管理后未恢复视频操作").into());
    }
    let scroll = view.read_with(cx, |view, _| view.content_scroll().clone());
    if scroll.max_offset().y > px(240.) {
        snapshot::scroll_list(&scroll, center, cx).await?;
    } else {
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: center,
                    source: gpui::ScrollSource::Trackpad,
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-46.))),
                    ..Default::default()
                }),
                cx,
            );
        })?;
        snapshot::settle(cx).await?;
        if (scroll.max_offset().y > px(0.)) != (scroll.offset().y < px(0.)) {
            return Err(io::Error::other("收藏夹短列表滚动位置错误").into());
        }
    }
    let shifted = compare(&view, "favorites-scroll", MediaLayout::List, cx).await?;
    let offset = scroll.offset();
    let mut view = view;
    let mut restored = None;
    for reference in [true, false] {
        view.update_in(cx, |view, _, cx| {
            view.content_scroll().set_offset(offset);
            cx.notify();
        })?;
        let source = capture(&view, reference, cx).await?;
        if source.items != shifted
            || view.read_with(cx, |view, _| view.content_scroll().offset()) != offset
        {
            return Err(io::Error::other("收藏夹跳转前的对照位置或内容不同").into());
        }
        let (_, center, target) = video(&view, &source.items, cx)?;
        snapshot::visit_video(&main, &target, center, cx).await?;
        let returned = main
            .read_with(cx, |main, _| {
                (main.history.current_visit_id() == visit)
                    .then(|| main.current_favorites().cloned())
                    .flatten()
            })?
            .ok_or_else(|| io::Error::other("视频返回未恢复收藏夹访问记录"))?;
        let after = capture(&returned, reference, cx).await?;
        let (id, position, constrained) = returned.read_with(cx, |view, cx| {
            (
                view.sampled_resources().map(|(id, _)| id),
                view.content_scroll().offset(),
                ui_core::services::CachePolicy::constrained(cx),
            )
        });
        let renderer = if reference { "GPUI" } else { "NSH" };
        let retained = view == returned;
        println!(
            "已验证 {renderer} 收藏夹返回，保留页面 {retained}，缓存受限 {constrained}，纵向位置 {:?} → {:?}",
            offset.y, position.y
        );
        if id != Ok(folder) || after.items.iter().any(|i| i.target.layout != MediaLayout::List) {
            return Err(io::Error::other("视频返回后收藏夹或布局改变").into());
        }
        if reference {
            restored = Some((position, after.items));
        } else if restored != Some((position, after.items)) {
            return Err(io::Error::other("视频返回后收藏夹内容或位置与原版不一致").into());
        }
        view = returned;
    }
    compare(&view, "favorites-return", MediaLayout::List, cx).await?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    main.update_in(cx, |main, window, cx| {
        window.resize(gpui::size(px(680.), window.viewport_size().height));
        main.edit_settings(window, cx, |settings| {
            settings.scale = 120;
            settings.theme.set_mode(AppearanceMode::Light);
        });
    })?;
    snapshot::settle(cx).await?;
    compare(&view, "favorites-narrow-list", MediaLayout::List, cx).await?;
    view.update_in(cx, |view, _, cx| view.set_resource_layout(MediaLayout::Grid, cx))?;
    snapshot::settle(cx).await?;
    compare(&view, "favorites-narrow-grid", MediaLayout::Grid, cx).await?;
    let _wallpaper = snapshot::wallpaper(&main, cx).await?;
    snapshot::settle(cx).await?;
    let cards = compare(&view, "favorites-wallpaper", MediaLayout::Grid, cx).await?;
    if cards.iter().any(|item| !item.wallpaper) {
        return Err(io::Error::other("收藏夹未使用壁纸配色").into());
    }
    Ok(())
}

async fn open(
    main: &WeakEntity<MainView>,
    cx: &mut AsyncWindowContext,
) -> Result<(Entity<FavoritesView>, NonZeroU64)> {
    let api = cx.update(|_, cx| ui_core::services::application(cx))?;
    let folders = cx
        .background_executor()
        .spawn_read(Priority::Interactive, async move {
            let identity = VideoIdentity::selected(&api)
                .map_err(|_| io::Error::other("读取主账号失败"))?
                .ok_or_else(|| io::Error::other("收藏夹需要已登录的主账号"))?;
            let account = identity.account();
            let mut folders = api
                .favorites()
                .owned_favorite_folders(account.mid, account.cookie)
                .map_err(|_| io::Error::other("读取主账号收藏夹失败"))?;
            folders.retain(|folder| {
                folder.owner.is_none_or(|owner| owner == account.mid) && folder.media_count > 0
            });
            folders.sort_by_key(|folder| std::cmp::Reverse(folder.media_count));
            Ok::<_, io::Error>(folders)
        })
        .await?;
    for Folder { id, title, .. } in folders {
        let view = main
            .update_in(cx, |main, window, cx| {
                cx.set_reduce_motion(true);
                main.open_favorites(
                    Location::Detail {
                        id: SubscriptionId::Folder(id),
                        title,
                        origin: DetailOrigin::Folder,
                    },
                    window,
                    cx,
                );
                main.current_favorites().cloned()
            })?
            .ok_or_else(|| io::Error::other("未打开收藏夹详情"))?;
        let start = Instant::now();
        while view.read_with(cx, |view, _| view.refreshing()) {
            if start.elapsed() > Duration::from_secs(20) {
                return Err(io::Error::other("等待收藏夹资源超时").into());
            }
            frame(cx).await?;
        }
        let (actual, count) = view
            .read_with(cx, |view, _| view.sampled_resources())
            .map_err(io::Error::other)?;
        if actual != id {
            return Err(io::Error::other("收藏夹详情与选择的目录不一致").into());
        }
        if view.read_with(cx, |view, _| {
            (0..count.min(3))
                .any(|i| matches!(view.resource_at(i), Some((true, Some(LinkTarget::Video(_))))))
        }) {
            return Ok((view, id));
        }
    }
    Err(io::Error::other("主账号没有包含可选视频的非空收藏夹").into())
}

fn video<'a>(
    view: &Entity<FavoritesView>,
    items: &'a [Item],
    cx: &mut AsyncWindowContext,
) -> Result<(&'a Item, gpui::Point<gpui::Pixels>, LinkTarget)> {
    view.read_with(cx, |view, _| {
        let (_, count) = view.sampled_resources().ok()?;
        items.iter().find_map(|item| {
            let (_, center) =
                snapshot::visible_rail_item(std::slice::from_ref(item), view.content_scroll()).ok()?;
            let index = (0..count)
                .find(|&i| item.target.id == gpui::ElementId::from(("favorite-resource", i)))?;
            let (true, Some(target @ LinkTarget::Video(_))) = view.resource_at(index)? else {
                return None;
            };
            Some((item, center, target))
        })
    })
    .ok_or_else(|| io::Error::other("收藏夹可见区域缺少可选视频").into())
}

async fn batch(view: &Entity<FavoritesView>, cx: &mut AsyncWindowContext) -> Result<()> {
    view.update_in(cx, |view, _, cx| view.begin_batch(cx))?;
    snapshot::settle(cx).await?;
    let rows = compare(view, "favorites-batch", MediaLayout::List, cx).await?;
    if view.read_with(cx, |view, _| view.sampled_selection()) != Some(0)
        || rows.iter().any(|item| item.target.menu || item.selected)
    {
        return Err(io::Error::other("收藏夹批量选择未就绪").into());
    }
    let (row, center, _) = video(view, &rows, cx)?;
    for (checked, name) in [(true, "favorites-selected"), (false, "favorites-deselected")] {
        click(center, cx)?;
        snapshot::settle(cx).await?;
        let items = compare(view, name, MediaLayout::List, cx).await?;
        if view.read_with(cx, |view, _| view.sampled_selection()) != Some(usize::from(checked))
            || items
                .iter()
                .filter(|item| item.selected)
                .map(|item| &item.target.id)
                .ne(checked.then_some(&row.target.id))
            || items.iter().any(|item| item.target.menu)
        {
            return Err(io::Error::other("收藏夹批量选择与点击目标不同").into());
        }
    }
    key("escape", cx)?;
    snapshot::settle(cx).await?;
    if view.read_with(cx, |view, _| view.sampled_selection()).is_some() {
        return Err(io::Error::other("Esc 未退出收藏夹批量管理").into());
    }
    Ok(())
}

async fn compare(
    view: &Entity<FavoritesView>,
    name: &str,
    layout: MediaLayout,
    cx: &mut AsyncWindowContext,
) -> Result<Vec<Item>> {
    let items =
        snapshot::compare(name, cx, async |reference, cx| capture(view, reference, cx).await).await?;
    if items.iter().any(|item| item.target.layout != layout)
        || !items.iter().any(|item| !item.target.title.trim().is_empty())
    {
        return Err(io::Error::other(format!("{name} 收藏夹布局错误或缺少标题")).into());
    }
    Ok(items)
}

async fn capture(
    view: &Entity<FavoritesView>,
    reference: bool,
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Item>> {
    view.update_in(cx, |_, window, cx| {
        Grid::begin_titles(reference, cx);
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
            let regions = Grid::region_count(cx);
            let (items, wrong) = Grid::take(cx)?;
            Some((
                view.content_scroll().bounds(),
                items,
                wrong || regions != usize::from(!reference),
            ))
        })? {
            if wrong {
                return Err(io::Error::other("收藏卡片未使用指定的整区标题渲染路径").into());
            }
            return Ok(snapshot::Layout { area, items, action: None });
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other("等待收藏夹卡片超时").into());
        }
    }
}
