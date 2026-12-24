use std::{
    io,
    time::{Duration, Instant},
};

use app_core::feed::CardTarget;
use gpui::{Bounds, Div, Pixels, ScrollHandle, px, point, size};
use gpui_kit::{AsyncWindowContext, Result, WeakEntity};

use super::{MainView, Route, click, key, playlist_frame as frame, snapshot};
use crate::navigation::{HomeTab, Page};
use ui_core::preferences::AppearanceMode;

#[derive(PartialEq)]
struct Item {
    target: CardTarget,
    owner: Option<std::num::NonZeroU64>,
    wallpaper: bool,
    bounds: Vec<Bounds<Pixels>>,
    selected: bool,
}

#[derive(Default)]
struct Grid {
    reference: bool,
    wrong_renderer: bool,
    frame: Option<Instant>,
    items: Vec<Item>,
}

impl gpui::Global for Grid {}

#[cfg(feature = "nsh")]
pub(crate) fn home_reference(cx: &gpui::App) -> bool {
    cx.try_global::<Grid>().is_some_and(|grid| grid.reference)
}

pub(crate) fn track_card(
    element: Div,
    card: &app_core::feed::Card,
    wallpaper: bool,
    selected: bool,
    mounted: bool,
    cx: &gpui::App,
) -> Div {
    if !cx.has_global::<Grid>() {
        return element;
    }
    let target = card.target.clone();
    let owner = card.owner_id;
    element.on_children_prepainted(move |bounds, window, cx| {
        let grid = cx.global_mut::<Grid>();
        if grid.frame.replace(window.frame_time()) != Some(window.frame_time()) {
            grid.items.clear();
            grid.wrong_renderer = false;
        }
        grid.wrong_renderer |= grid.reference == mounted;
        grid.items.push(Item {
            target: target.clone(),
            owner,
            wallpaper,
            bounds: bounds.to_vec(),
            selected,
        });
    })
}

pub(super) async fn run(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    let signed_in = cx.update(|_, cx| {
        let api = ui_core::services::application(cx);
        ui_core::feed::BrowseIdentity::recommendations(cx)
            .reader(&api)
            .is_ok_and(|reader| reader.uid().is_some())
    })?;
    if !signed_in {
        return Err(io::Error::other("首页推荐未使用真实账号").into());
    }
    cx.update(|_, cx| {
        cx.global::<ui_core::services::LocalHistory>()
            .update_player_options(|options| options.autoplay = false)
    })?
    .map_err(io::Error::other)?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    let original = compare(&main, "home", cx).await?;
    let scroll = scroll(&main, cx)?;
    let first = visible(&original, &scroll)?;
    let position = play(first)?.center();
    key("right", cx)?;
    frame(cx).await?;
    key("right", cx)?;
    let right = compare(&main, "home-right", cx).await?;
    let selected = active(&right)?;
    if play(selected)?.left() <= play(&original[0])?.left() {
        return Err(io::Error::other("方向键未移到右侧卡片").into());
    }
    key("down", cx)?;
    let down = compare(&main, "home-down", cx).await?;
    let below = active(&down)?;
    if play(below)?.left() != play(selected)?.left() || play(below)?.top() <= play(selected)?.top() {
        return Err(io::Error::other("方向键未移到同列下一张卡片").into());
    }
    cx.update(|_, cx| cx.set_reduce_motion(true))?;
    snapshot::hover(position, cx)?;
    compare(&main, "home-hover", cx).await?;
    snapshot::context_menu(position, "home-menu", cx, async |reference, cx| {
        capture(&main, reference, cx).await
    })
    .await?;
    snapshot::scroll_list(&scroll, position, cx).await?;
    let scrolled = compare(&main, "home-scroll", cx).await?;
    let item = visible(&scrolled, &scroll)?;
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let offset = scroll.offset();
    click(play(item)?.center(), cx)?;
    frame(cx).await?;
    let opened = main.update_in(cx, |main, window, cx| {
        let (CardTarget::Video(id), Route::Detail { view, .. }) = (&item.target, main.history.current())
        else {
            return false;
        };
        let correct = view.read(cx).sampled_video() == Some(id);
        main.travel(-1, window, cx);
        correct
    })?;
    if !opened {
        return Err(io::Error::other("首页卡片打开了错误的视频").into());
    }
    snapshot::settle(cx).await?;
    let restored = compare(&main, "home-history", cx).await?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit
        || scroll.offset() != offset
        || restored
            .iter()
            .map(|i| &i.target)
            .ne(scrolled.iter().map(|i| &i.target))
    {
        return Err(io::Error::other("历史返回后卡片顺序或滚动位置错误").into());
    }
    creator(&main, &scroll, cx).await?;
    println!("已验证首页方向键、菜单、滚动、打开视频和作者空间以及历史返回");
    let initial = cx.update(|window, _| window.viewport_size())?;
    snapshot::hover(point(px(4.), px(4.)), cx)?;
    let settings = main.update_in(cx, |main, window, cx| {
        let old = main.settings.clone();
        scroll.set_offset(Default::default());
        window.resize(size(px(620.), initial.height));
        main.edit_settings(window, cx, |s| {
            s.scale = 120;
            s.theme.set_mode(AppearanceMode::Light);
        });
        old
    })?;
    snapshot::settle(cx).await?;
    if main.update_in(cx, |main, window, _| {
        main.settings.scale != 120 || main.palette(window).is_dark()
    })? {
        return Err(io::Error::other("首页浅色主题或 120% 缩放未生效").into());
    }
    let narrow = compare(&main, "home-narrow", cx).await?;
    let _wallpaper = snapshot::wallpaper(&main, cx).await?;
    snapshot::settle(cx).await?;
    if !compare(&main, "home-wallpaper", cx)
        .await?
        .iter()
        .all(|item| item.wallpaper)
    {
        return Err(io::Error::other("首页卡片未使用壁纸配色").into());
    }
    main.update_in(cx, |main, window, cx| {
        main.edit_settings(window, cx, |s| s.scale = 50);
    })?;
    snapshot::settle(cx).await?;
    let compact = compare(&main, "home-compact", cx).await?;
    if main.read_with(cx, |main, _| main.settings.scale != 50)?
        || play(&compact[0])?.size.width >= play(&narrow[0])?.size.width
    {
        return Err(io::Error::other("首页卡片未随缩放重新排列").into());
    }
    main.update_in(cx, |main, window, cx| {
        window.resize(initial);
        main.edit_settings(window, cx, |s| *s = settings);
    })?;
    snapshot::settle(cx).await?;
    let started = main.update_in(cx, |main, _, cx| {
        main.refresh_home_tab(HomeTab::Recommend, cx);
        main.sampled_home_pending(HomeTab::Recommend)
    })?;
    if !started {
        return Err(io::Error::other("首页未发起刷新请求").into());
    }
    let start = Instant::now();
    while main.read_with(cx, |main, _| {
        main.current_page()
            .is_some_and(|page| MainView::home_refreshing(page, HomeTab::Recommend))
    })? {
        if start.elapsed() > Duration::from_secs(14) {
            return Err(io::Error::other("首页刷新超时").into());
        }
        frame(cx).await?;
    }
    snapshot::settle(cx).await?;
    compare(&main, "home-refresh", cx).await?;
    for (tab, name) in [
        (HomeTab::Popular, "home-popular"),
        (HomeTab::Ranking, "home-ranking"),
        (HomeTab::Weekly, "home-weekly"),
        (HomeTab::Classics, "home-classics"),
    ] {
        main.update_in(cx, |main, window, cx| main.open_page(Page::Home(tab), window, cx))?;
        snapshot::settle(cx).await?;
        if !main.read_with(cx, |main, _| {
            matches!(main.history.current(), Route::List(Page::Home(current), _) if *current == tab)
        })? {
            return Err(io::Error::other(format!("未进入{}", tab.label())).into());
        }
        compare(&main, name, cx).await?;
    }
    Ok(())
}

fn scroll(main: &WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<ScrollHandle> {
    Ok(main.read_with(cx, |main, _| match main.history.current() {
        Route::List(Page::Home(HomeTab::Recommend), page) => Ok(page.scroll.clone()),
        _ => Err(io::Error::other("未进入首页推荐")),
    })??)
}

fn play(item: &Item) -> Result<Bounds<Pixels>> {
    item.bounds
        .get(1)
        .copied()
        .filter(|b| b.size.width > px(80.) && b.size.height > px(80.))
        .ok_or_else(|| io::Error::other("未找到首页封面和标题按钮").into())
}

async fn creator(
    main: &WeakEntity<MainView>,
    scroll: &ScrollHandle,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let offset = scroll.offset();
    let mut previous = None;
    for reference in [true, false] {
        let layout = capture(main, reference, cx).await?;
        let (uid, position) = layout
            .items
            .iter()
            .find_map(|item| {
                let owner = item.owner?;
                let button = play(item).ok()?;
                let row = item.bounds.iter().find(|area| {
                    area.top() >= button.bottom() - px(1.)
                        && area.size.width >= button.size.width - px(1.)
                        && area.size.height > px(12.)
                })?;
                let position = point(row.left() + px(6.), row.center().y);
                scroll.bounds().contains(&position).then_some((owner, position))
            })
            .ok_or_else(|| io::Error::other("首页没有可点击的作者"))?;
        if previous
            .replace((uid, position))
            .is_some_and(|old| old != (uid, position))
        {
            return Err(io::Error::other("作者入口或位置发生变化").into());
        }
        click(position, cx)?;
        frame(cx).await?;
        let opened = main.update_in(cx, |main, window, cx| {
            let Route::Space { view, .. } = main.history.current() else {
                return false;
            };
            let correct = view.read(cx).link().uid == uid;
            main.travel(-1, window, cx);
            correct
        })?;
        snapshot::settle(cx).await?;
        if !opened
            || main.read_with(cx, |main, _| main.history.current_visit_id())? != visit
            || scroll.offset() != offset
        {
            return Err(io::Error::other("首页作者入口或空间返回不正确").into());
        }
    }
    Ok(())
}

fn active(items: &[Item]) -> Result<&Item> {
    let mut selected = items.iter().filter(|item| item.selected);
    let item = selected.next().ok_or_else(|| io::Error::other("首页缺少键盘选中项"))?;
    if selected.next().is_some() {
        return Err(io::Error::other("首页同时选中多项").into());
    }
    Ok(item)
}

fn visible<'a>(items: &'a [Item], scroll: &ScrollHandle) -> Result<&'a Item> {
    items
        .iter()
        .find(|item| {
            matches!(item.target, CardTarget::Video(_))
                && play(item).is_ok_and(|play| scroll.bounds().contains(&play.center()))
        })
        .ok_or_else(|| io::Error::other("首页没有可点击的视频").into())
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
        cx.set_global(Grid { reference, ..Default::default() });
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some((area, items, wrong)) = main.update_in(cx, |main, _, cx| {
            let Route::List(Page::Home(tab), page) = main.history.current() else {
                return None;
            };
            if main.sampled_home_pending(*tab) {
                let grid = cx.global_mut::<Grid>();
                grid.items.clear();
                grid.wrong_renderer = false;
                cx.notify();
                return None;
            }
            let area = page.scroll.bounds();
            let grid = cx.global_mut::<Grid>();
            (!grid.items.is_empty())
                .then(|| (area, std::mem::take(&mut grid.items), grid.wrong_renderer))
        })? {
            if wrong {
                return Err(io::Error::other(if reference {
                    "首页未渲染旧版卡片"
                } else {
                    "首页未渲染 NSH 卡片"
                })
                .into());
            }
            return Ok(snapshot::Layout { area, items, action: None });
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err(io::Error::other("首页未显示推荐卡片").into());
        }
    }
}

pub(super) async fn preview(
    main: WeakEntity<MainView>,
    id: app_core::links::Bvid,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let id = app_core::links::VideoId::Bv(id);
    let outside = point(px(6.), px(6.));
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.activate_window();
    })?;
    snapshot::hover(outside, cx)?;
    let cards = compare(&main, "home-cached", cx).await?;
    let [item] = cards.as_slice() else {
        return Err(io::Error::other("未加载指定视频的首页快照").into());
    };
    if item.target != CardTarget::Video(id.clone()) {
        return Err(io::Error::other("首页快照绑定到了其他视频").into());
    }
    let position = play(item)?.center();
    #[cfg(target_os = "linux")]
    snapshot::focus_xvfb(cx).await?;
    #[cfg(target_os = "macos")]
    cx.update(|window, cx| {
        cx.activate(true);
        window.activate_window();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        let (active, hovered) =
            cx.update(|window, _| (window.is_window_active(), window.is_window_hovered()))?;
        if active && hovered {
            break;
        }
        if start.elapsed() > Duration::from_secs(5) {
            return Err(
                io::Error::other(format!("预览窗口未就绪，激活 {active}，悬停 {hovered}")).into()
            );
        }
    }
    for reference in [true, false] {
        for reduce in [true, false] {
            cx.update(|_, cx| cx.set_reduce_motion(reduce))?;
            capture(&main, reference, cx).await?;
            snapshot::hover(position, cx)?;
            let start = Instant::now();
            loop {
                frame(cx).await?;
                if cx.update(|window, _| window.mouse_position() != position)? {
                    return Err(io::Error::other("测试期间指针移出了预览位置").into());
                }
                if main.read_with(cx, |main, cx| {
                    main.sampled_preview(cx).is_some_and(|(target, running, rendered)| {
                        target == &id
                            && if reduce {
                                !running && !rendered
                            } else {
                                running && rendered
                            }
                    })
                })? && (!reduce || start.elapsed() >= Duration::from_millis(600))
                {
                    break;
                }
                if start.elapsed() > Duration::from_secs(10) {
                    return Err(io::Error::other(if reduce {
                        "减少动态效果时未能保持静止预览"
                    } else {
                        "首页悬停预览未出帧"
                    })
                    .into());
                }
            }
            snapshot::hover(outside, cx)?;
            snapshot::settle(cx).await?;
            if main.read_with(cx, |main, cx| main.sampled_preview(cx).is_some())? {
                return Err(io::Error::other("指针移出后仍在预览").into());
            }
        }
    }
    compare(&main, "home-after-preview", cx).await?;
    println!("已验证首页缓存、原版和 NSH 悬停预览出帧、移出停止与减少动态效果");
    Ok(())
}
