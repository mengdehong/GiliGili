use std::{
    io,
    time::{Duration, Instant},
};

use app_core::links::{Bvid, VideoId, VideoLink};
use app_core::pgc::SeasonLink;
use gpui::{Bounds, MouseButton, Pixels, ScrollHandle, point, px, size};
use gpui_kit::{AsyncWindowContext, Result, WeakEntity};
use media_core::{playback::Phase, playlist::EndBehavior};
use ui_core::{
    content_links::SeasonOpen,
    design::finished::{CARD_GAP, HEADER_HEIGHT},
    preferences::AppearanceMode,
};
use ui_detail::playback_test::{RelatedRows, RelatedState, RelatedTarget};

use super::{
    Detail, MainView, Route, VideoOpen, click, click_button, click_with_modifiers, key, other_player,
    playlist_frame as frame,
};

use super::snapshot::{self, hover, settle, scroll_list};

type Row = (RelatedTarget, Bounds<Pixels>);
type Rows = Vec<Row>;

fn open_video(
    main: &WeakEntity<MainView>,
    id: Bvid,
    play_now: bool,
    cx: &mut AsyncWindowContext,
) -> Result<Detail> {
    main.update_in(cx, |main, window, cx| {
        let api = ui_core::services::application(cx);
        if !ui_core::feed::BrowseIdentity::recommendations(cx)
            .reader(&api)
            .is_ok_and(|reader| reader.uid().is_some())
        {
            return Err(io::Error::other("推荐读取未使用已登录账号"));
        }
        if play_now {
            if !api.playback_account().is_ok_and(|account| account.uid.is_some()) {
                return Err(io::Error::other("片尾测试未使用已登录的播放账号"));
            }
            cx.global::<ui_core::services::LocalHistory>()
                .update_player_options(|options| options.end_behavior = Some(EndBehavior::Stop))
                .map_err(io::Error::other)?;
        }
        main.open_detail(
            VideoLink { id: VideoId::Bv(id), part: None, start: None },
            VideoOpen { play_now, ..Default::default() },
            window,
            cx,
        );
        Ok(())
    })??;
    if play_now {
        super::current(main, cx)
    } else {
        current(main, cx)
    }
}

pub(super) async fn run(
    main: WeakEntity<MainView>,
    id: Bvid,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let detail = open_video(&main, id, false, cx)?;
    let rows = compare(&detail, "default", cx).await?;
    tab_order(&detail, cx).await?;
    let scroll = scroll(&detail, cx)?;
    let (_, first) = visible(&rows, &scroll)?;
    pointer(&detail, first, &scroll, cx).await?;
    keyboard(&detail, &rows, cx).await?;
    let constrained = cx.update(|_, cx| ui_core::services::CachePolicy::constrained(cx))?;
    let top = compare(&detail, "returned-to-top", cx).await?;
    open_windows(&main, &detail, &top[0], cx).await?;
    open(&main, &top[0], false, cx).await?;
    main.update_in(cx, |main, window, cx| main.travel(-1, window, cx))?;
    frame(cx).await?;
    let restored = current(&main, cx)?;
    let retained = restored.read_with(cx, |view, cx| !view.sampled_related(cx).0.is_empty())?;
    if !constrained && !retained {
        return Err(io::Error::other("未保留可缓存的推荐数据").into());
    }
    let after = compare(&restored, "history", cx).await?;
    if retained && after.iter().map(|row| &row.0).ne(rows.iter().map(|row| &row.0)) {
        return Err(io::Error::other("返回后丢失推荐顺序").into());
    }
    println!("已验证历史返回，缓存受限 {constrained}，恢复快照 {retained}");
    block_creator(&restored, &after, cx).await?;
    resize(&main, &restored, cx).await?;
    theater(&main, &restored, cx).await
}

pub(super) async fn finished(
    main: WeakEntity<MainView>,
    id: Bvid,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let detail = open_video(&main, id, true, cx)?;
    finish(&detail, None, cx).await?;
    let panel = finished_panel(&detail, 3, "finished", cx).await?;
    let position = panel.cards[0].1.center();
    hover(position, cx)?;
    if finished_panel(&detail, 3, "finished-hover", cx).await? != panel {
        return Err(io::Error::other("悬停后片尾卡片或布局改变").into());
    }
    let focus = cx.update(|window, cx| window.focused(cx))?;
    let (_, restored) = snapshot::menu_snapshot(
        position,
        MouseButton::Right,
        panel.area,
        "finished-menu",
        "nsh",
        &focus,
        cx,
    )
    .await?;
    let trigger = detail.read_with(cx, |view, _| view.sampled_related_focus(&panel.cards[0].0))?;
    if trigger.is_none()
        || restored != trigger
        || cx.update(|window, _| window.context_stack().iter().any(|c| c.contains("PopupMenu")))?
    {
        return Err(io::Error::other("片尾菜单关闭后焦点未落在触发卡片上").into());
    }
    key("tab", cx)?;
    frame(cx).await?;
    if cx
        .update(|window, cx| window.focused(cx))?
        .is_none_or(|focus| Some(focus) == restored)
    {
        return Err(io::Error::other("菜单关闭后 Tab 未移动片尾焦点").into());
    }
    key("shift-tab", cx)?;
    frame(cx).await?;
    if cx.update(|window, cx| window.focused(cx))? != restored {
        return Err(io::Error::other("菜单关闭后 Shift-Tab 未恢复原焦点").into());
    }
    if finished_panel(&detail, 3, "finished-card-focus", cx).await? != panel {
        return Err(io::Error::other("片尾卡片聚焦后布局或宿主改变").into());
    }
    finished_keyboard(&detail, &panel, cx).await?;
    open_windows(&main, &detail, &panel.cards[0], cx).await?;
    let initial = cx.update(|window, _| window.viewport_size())?;
    let narrow = size(px(560.), initial.height);
    panel_size(&main, narrow, 200, cx).await?;
    let replay = finished_panel(&detail, 0, "finished-compact", cx).await?.replay;
    let previous = detail
        .read_with(cx, |view, _| view.sample_status().map(|s| s.seek_revision))?
        .ok_or_else(|| io::Error::other("重播前播放状态已丢失"))?;
    click(replay.center(), cx)?;
    finish(&detail, Some(previous), cx).await?;
    panel_size(&main, initial, 100, cx).await?;
    finished_panel(&detail, 3, "finished-replay", cx).await?;
    panel_size(&main, initial, 120, cx).await?;
    finished_panel(&detail, 3, "finished-120", cx).await?;
    enter_theater(&detail, cx).await?;
    panel_size(&main, narrow, 130, cx).await?;
    finished_panel(&detail, 2, "finished-two", cx).await?;
    panel_size(&main, narrow, 200, cx).await?;
    finished_panel(&detail, 1, "finished-one", cx).await?;
    panel_size(&main, initial, 100, cx).await?;
    let theater = finished_panel(&detail, 3, "finished-theater", cx).await?;
    open(&main, &theater.cards[1], true, cx).await?;
    println!("已验证从头重播、再次播完、0 到 3 张片尾推荐和影院模式续播");
    Ok(())
}

async fn panel_size(
    main: &WeakEntity<MainView>,
    size: gpui::Size<Pixels>,
    scale: u16,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    main.update_in(cx, |main, window, cx| {
        window.resize(size);
        main.edit_settings(window, cx, |settings| settings.scale = scale);
    })?;
    settle(cx).await
}

#[derive(PartialEq)]
struct FinishedPanel {
    host: gpui::EntityId,
    area: Bounds<Pixels>,
    replay: Bounds<Pixels>,
    cards: Rows,
}

impl FinishedPanel {
    fn aligned(&self, scale: f32, density: f32) -> bool {
        let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1. / density);
        let gap = px(CARD_GAP * scale);
        if self.area.is_empty()
            || self.replay.is_empty()
            || !near(self.replay.size.height, px(HEADER_HEIGHT * scale))
            || !near(self.replay.top(), self.area.top())
            || !near(self.replay.right(), self.area.right())
        {
            return false;
        }
        let Some((_, first)) = self.cards.first() else {
            return self.area == self.replay;
        };
        let mut left = self.area.left();
        for (_, card) in &self.cards {
            if card.is_empty()
                || !near(card.left(), left)
                || !near(card.size.width, first.size.width)
                || !near(card.top() - self.replay.bottom(), gap)
                || !near(card.bottom(), self.area.bottom())
            {
                return false;
            }
            left = card.right() + gap;
        }
        near(left - gap, self.area.right())
    }
}

async fn finished_panel(
    detail: &Detail,
    count: usize,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<FinishedPanel> {
    detail.update_in(cx, |_, window, cx| {
        cx.set_global(RelatedRows { expected_cards: Some(count), ..Default::default() });
        window.refresh();
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        let (sample, ordered, scale, density) = detail.update_in(cx, |view, window, cx| {
            let sample = cx.global::<RelatedRows>().clone();
            let ordered = view
                .sampled_related(cx)
                .0
                .iter()
                .take(count)
                .map(|card| RelatedTarget::Finished(card.bvid.clone()))
                .eq(sample.rows.iter().map(|row| row.0.clone()));
            let scale = cx.global::<ui_core::services::CurrentSettings>().0.scale();
            (sample, ordered, scale, window.scale_factor())
        })?;
        if sample.reference || sample.wrong_renderer || sample.expected_cards != Some(count) {
            return Err(io::Error::other(format!("{name} 未命中完整的 NSH 片尾组件")).into());
        }
        if sample.rows.len() == count
            && let ([host], Some(area), Some(replay)) =
                (sample.app_views.as_slice(), sample.overlay, sample.replay)
        {
            if !ordered {
                return Err(io::Error::other("片尾推荐顺序与真实视频数据不同").into());
            }
            let panel = FinishedPanel { host: *host, area, replay, cards: sample.rows };
            if !panel.aligned(scale, density) {
                return Err(io::Error::other(format!(
                    "{name} 片尾面板布局不符，区域 {area:?}，重播 {replay:?}，卡片 {:?}",
                    panel.cards.iter().map(|row| row.1).collect::<Vec<_>>()
                ))
                .into());
            }
            snapshot::nsh(area, name, cx).await?;
            return Ok(panel);
        }
        if start.elapsed() > Duration::from_secs(12) {
            return Err(io::Error::other(format!(
                "{name} 等待 NSH 片尾面板超时，AppView {}，预期 {count} 张，实际 {} 张",
                sample.app_views.len(),
                sample.rows.len()
            ))
            .into());
        }
    }
}

async fn finished_keyboard(
    detail: &Detail,
    panel: &FinishedPanel,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let handles = detail
        .read_with(cx, |view, _| {
            panel
                .cards
                .iter()
                .map(|(id, _)| view.sampled_related_focus(id))
                .collect::<Option<Vec<_>>>()
        })?
        .ok_or_else(|| io::Error::other("片尾卡片缺少焦点"))?;
    let first = &handles[0];
    cx.update(|window, cx| first.focus(window, cx))?;
    frame(cx).await?;
    let mut visited = vec![first.clone()];
    for pair in handles.windows(2) {
        for (target, card) in [(&pair[0], false), (&pair[0], false), (&pair[1], true)] {
            key("tab", cx)?;
            frame(cx).await?;
            let focus = cx
                .update(|window, cx| {
                    window.focused(cx).filter(|focus| {
                        target.contains_focused(window, cx)
                            && target.is_focused(window) == card
                            && !visited.contains(focus)
                    })
                })?
                .ok_or_else(|| io::Error::other(format!("片尾 Tab 第 {} 步落点错误", visited.len())))?;
            visited.push(focus);
        }
    }
    for expected in visited.iter().rev().skip(1) {
        key("shift-tab", cx)?;
        frame(cx).await?;
        if !cx.update(|window, _| expected.is_focused(window))? {
            return Err(io::Error::other("片尾 Shift-Tab 未原路返回").into());
        }
    }
    key("tab", cx)?;
    frame(cx).await?;
    if !cx.update(|window, _| visited[1].is_focused(window))? {
        return Err(io::Error::other("片尾再次 Tab 落点不一致").into());
    }
    if finished_panel(detail, panel.cards.len(), "finished-keyboard", cx).await? != *panel {
        return Err(io::Error::other("键盘导航后片尾卡片或布局改变").into());
    }
    println!("已验证 NSH 片尾正反向键盘焦点，共 {} 步", visited.len() - 1);
    Ok(())
}

async fn finish(detail: &Detail, replay: Option<u64>, cx: &mut AsyncWindowContext) -> Result<()> {
    let start = Instant::now();
    let mut sought = false;
    loop {
        frame(cx).await?;
        if !sought {
            sought = detail.update_in(cx, |view, _, cx| view.seek_to_last_second(replay, cx))?;
        } else if detail
            .read_with(cx, |view, _| view.sample_status().is_some_and(|s| s.phase == Phase::Ended))?
        {
            println!("已验证播放器实际到达片尾");
            return settle(cx).await;
        }
        if start.elapsed() > Duration::from_secs(22) {
            return Err(io::Error::other(if sought {
                "跳转后未到达片尾"
            } else if replay.is_some() {
                "重播未从开头恢复"
            } else {
                "未能播放并跳转到片尾"
            })
            .into());
        }
    }
}

pub(super) async fn season(
    main: WeakEntity<MainView>,
    link: SeasonLink,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    main.update_in(cx, |main, window, cx| {
        let api = ui_core::services::application(cx);
        if !api.playback_account().is_ok_and(|account| account.uid.is_some()) {
            return Err(io::Error::other("剧集推荐未使用已登录的播放账号"));
        }
        cx.global::<ui_core::services::LocalHistory>()
            .update_player_options(|options| options.autoplay = false)
            .map_err(io::Error::other)?;
        main.load_season(link, None, SeasonOpen::Default, window, cx);
        Ok(())
    })??;
    let detail = wait_season(&main, link, cx).await?;
    let rows = compare(&detail, "season", cx).await?;
    tab_order(&detail, cx).await?;
    let scroll = scroll(&detail, cx)?;
    let (_, bounds) = visible(&rows, &scroll)?;
    hover(bounds.center(), cx)?;
    compare(&detail, "season-hover", cx).await?;
    compare_scroll(&detail, &scroll, bounds.center(), cx).await?;
    let rows = compare(&detail, "season-scrolled", cx).await?;
    let [first, second, ..] = rows.as_slice() else {
        return Err(io::Error::other("键盘测试需要两行作品").into());
    };
    let RelatedTarget::Season(target) = second.0 else {
        return Err(io::Error::other("作品列表含有普通视频").into());
    };
    for reference in [true, false] {
        capture(&detail, reference, cx).await?;
        click_button(first.1.center(), MouseButton::Right, cx)?;
        frame(cx).await?;
        for (key_name, expected) in [("tab", 1), ("shift-tab", 0), ("tab", 1)] {
            key(key_name, cx)?;
            frame(cx).await?;
            let focused = detail.update_in(cx, |view, window, _| {
                rows.iter().position(|(id, _)| {
                    view.sampled_related_focus(id)
                        .is_some_and(|handle| handle.is_focused(window))
                })
            })?;
            if focused != Some(expected) {
                let renderer = if reference { "GPUI" } else { "NSH" };
                return Err(io::Error::other(format!(
                    "{renderer} 作品列表的 {key_name} 焦点不正确，期望 {expected}，实际 {focused:?}"
                ))
                .into());
            }
        }
    }
    compare(&detail, "season-keyboard", cx).await?;
    key("enter", cx)?;
    wait_season(&main, SeasonLink::Season(target), cx).await?;
    main.update_in(cx, |main, window, cx| main.travel(-1, window, cx))?;
    let restored = wait_season(&main, link, cx).await?;
    compare(&restored, "season-history", cx).await?;
    println!("已验证剧集推荐 Tab、回车打开目标作品和历史返回");
    resize(&main, &restored, cx).await?;
    theater(&main, &restored, cx).await
}

async fn wait_season(
    main: &WeakEntity<MainView>,
    link: SeasonLink,
    cx: &mut AsyncWindowContext,
) -> Result<Detail> {
    let start = Instant::now();
    loop {
        frame(cx).await?;
        if let Some(detail) = main.read_with(cx, |main, cx| {
            let Route::Detail { view, .. } = main.history.current() else {
                return None;
            };
            let kind = view.read(cx).sampled_season(link)?;
            println!("已验证作品类型 {kind:?} 和目标编号");
            Some(view.downgrade())
        })? {
            return Ok(detail);
        }
        if start.elapsed() > Duration::from_secs(12) {
            return Err(io::Error::other("未打开指定分集或作品").into());
        }
    }
}

fn current(main: &WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<Detail> {
    Ok(main.update_in(cx, |main, _, cx| {
        let Route::Detail { view, .. } = main.history.current() else {
            return Err(io::Error::other("未进入播放页"));
        };
        view.update(cx, |view, _| view.pause_autoplay());
        Ok(view.downgrade())
    })??)
}

fn scroll(detail: &Detail, cx: &mut AsyncWindowContext) -> Result<ScrollHandle> {
    detail.read_with(cx, |view, cx| view.sampled_related(cx).1)
}

fn visible<'a>(rows: &'a Rows, scroll: &ScrollHandle) -> Result<&'a Row> {
    Ok(rows
        .iter()
        .find(|(_, row)| scroll.bounds().contains(&row.center()))
        .ok_or_else(|| io::Error::other("没有可见的推荐项"))?)
}

async fn open(
    main: &WeakEntity<MainView>,
    (target, bounds): &Row,
    theater: bool,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    click(bounds.center(), cx)?;
    let target = match target {
        RelatedTarget::Video(target) | RelatedTarget::Finished(target) => target,
        RelatedTarget::Season(id) => {
            wait_season(main, SeasonLink::Season(*id), cx).await?;
            return Ok(());
        }
    };
    frame(cx).await?;
    main.update_in(cx, |main, window, cx| {
        if !matches!(main.history.current(), Route::Detail { view, .. }
            if view.read(cx).sampled_video() == Some(&VideoId::Bv(target.clone()))
                && view.read(cx).is_theater(window) == theater)
        {
            return Err(io::Error::other("推荐跳转的视频或播放模式不符"));
        }
        Ok(())
    })??;
    Ok(())
}

async fn open_windows(
    main: &WeakEntity<MainView>,
    detail: &Detail,
    (id, bounds): &Row,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let secondary = cx.update(|_, cx| gpui::Modifiers::secondary_key(cx))?;
    let (RelatedTarget::Video(id) | RelatedTarget::Finished(id)) = id else {
        return Err(io::Error::other("新窗口测试需要普通视频").into());
    };
    let target = VideoId::Bv(id.clone());
    for (button, modifiers) in [
        (MouseButton::Middle, gpui::Modifiers::default()),
        (MouseButton::Left, secondary),
    ] {
        click_with_modifiers(bounds.center(), button, modifiers, cx)?;
        let start = Instant::now();
        loop {
            frame(cx).await?;
            if let Some(handle) = other_player(cx, |copy, _| copy.sampled_video() == Some(&target))? {
                cx.update(|_, cx| {
                    handle.update(cx, |_, window, cx| crate::desktop::Desktop::close_window(window, cx))
                })??;
                break;
            }
            if start.elapsed() > Duration::from_secs(5) {
                return Err(io::Error::other(format!("推荐项 {button:?} 未打开正确的新窗口")).into());
            }
        }
        frame(cx).await?;
        if current(main, cx)? != *detail {
            return Err(io::Error::other("推荐项新窗口改动了原播放页").into());
        }
    }
    println!("已验证中键和修饰键点击在新窗口打开，原播放页保持不变");
    Ok(())
}

async fn tab_order(detail: &Detail, cx: &mut AsyncWindowContext) -> Result<()> {
    let mut original = None;
    for reference in [true, false] {
        let sample = capture(detail, reference, cx).await?;
        let handles = detail
            .read_with(cx, |view, _| {
                sample
                    .rows
                    .iter()
                    .map(|(id, _)| view.sampled_related_focus(id))
                    .collect::<Option<Vec<_>>>()
            })?
            .ok_or_else(|| io::Error::other("有推荐项缺少焦点"))?;
        let order = cx.update(|window, cx| {
            let saved = window.focused(cx);
            let mut order = vec![];
            window.focus(&handles[0], cx);
            for _ in 0..handles.len() * 5 {
                window.focus_next(cx);
                let index = handles.iter().position(|handle| handle.is_focused(window));
                order.push(index);
                if index == Some(handles.len() - 1) || index == Some(0) {
                    break;
                }
            }
            match saved {
                Some(focus) => window.focus(&focus, cx),
                None => window.blur(cx),
            }
            order
        })?;
        if reference {
            if order.iter().flatten().copied().ne(1..handles.len()) {
                return Err(io::Error::other("原版推荐项的 Tab 顺序与列表顺序不一致").into());
            }
            original = Some(order);
        } else if original.as_ref() != Some(&order) {
            return Err(io::Error::other(format!(
                "推荐项 Tab 顺序不同，{}/{} 行可达",
                1 + order.iter().flatten().count(),
                handles.len()
            ))
            .into());
        }
    }
    println!("已验证推荐列表包含离屏控件的 Tab 顺序");
    Ok(())
}

async fn pointer(
    detail: &Detail,
    row: &Bounds<Pixels>,
    scroll: &ScrollHandle,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let position = row.center();
    hover(position, cx)?;
    compare(detail, "hover", cx).await?;
    context_menu(detail, position, "context-menu", cx).await?;
    let inset = cx.update(|window, _| ui_kit::ui::rem(10.).to_pixels(window.rem_size()))?;
    let more = point(row.right() - inset, row.bottom() - inset);
    snapshot::menu(more, MouseButton::Left, "more-menu", cx, async |reference, cx| {
        layout(detail, reference, cx).await
    })
    .await?;
    compare_scroll(detail, scroll, position, cx).await?;
    println!("已验证悬停、右键菜单、Escape 焦点恢复、滚轮与触控板");
    Ok(())
}

async fn compare_scroll(
    detail: &Detail,
    scroll: &ScrollHandle,
    position: gpui::Point<Pixels>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let start = scroll.offset();
    let mut previous = None;
    for reference in [true, false] {
        scroll.set_offset(start);
        let mounted = capture(detail, reference, cx).await?.app_views;
        settle(cx).await?;
        if scroll.offset() != start {
            return Err(io::Error::other("切换推荐区域时滚动起点发生变化").into());
        }
        let distances = scroll_list(scroll, position, cx).await?;
        if cx.update(|_, cx| cx.global::<RelatedRows>().app_views != mounted)? {
            return Err(io::Error::other("滚动时重新挂载了推荐区域").into());
        }
        if let Some(before) = previous.replace(distances)
            && before != distances
        {
            return Err(io::Error::other(format!(
                "滚轮或触控板的滚动距离不同，原版 {before:?}，NSH {distances:?}"
            ))
            .into());
        }
    }
    Ok(())
}

async fn block_creator(detail: &Detail, rows: &Rows, cx: &mut AsyncWindowContext) -> Result<()> {
    let (id, bounds) = visible(rows, &scroll(detail, cx)?)?;
    let RelatedTarget::Video(id) = id else {
        return Err(io::Error::other("需要普通视频").into());
    };
    let (creator, expected) = detail
        .read_with(cx, |view, cx| {
            let cards = view.sampled_related(cx).0;
            let creator = cards.iter().find(|card| card.bvid == *id)?.owner_id?;
            let expected = cards
                .iter()
                .filter(|card| card.owner_id != Some(creator))
                .map(|card| RelatedTarget::Video(card.bvid.clone()))
                .collect::<Vec<_>>();
            Some((creator, expected))
        })?
        .ok_or_else(|| io::Error::other("找不到推荐项的 UP 主"))?;
    click_button(bounds.center(), MouseButton::Right, cx)?;
    settle(cx).await?;
    key("up", cx)?;
    frame(cx).await?;
    key("enter", cx)?;
    settle(cx).await?;
    if !cx.update(|_, cx| {
        ui_core::feed::local_blocks(cx).is_ok_and(|blocks| blocks.contains_key(&creator))
    })? {
        return Err(io::Error::other("菜单操作未写入隔离的本地屏蔽列表").into());
    }
    let after = compare(detail, "filtered", cx).await?;
    if after.iter().map(|row| &row.0).ne(&expected) {
        return Err(io::Error::other("本地屏蔽后推荐列表和预期不符").into());
    }
    println!("已验证本地屏蔽移除同一 UP 主的全部推荐且保留其余顺序");
    Ok(())
}

async fn keyboard(detail: &Detail, rows: &Rows, cx: &mut AsyncWindowContext) -> Result<()> {
    #[cfg(target_os = "linux")]
    snapshot::focus_xvfb(cx).await?;
    #[cfg(target_os = "macos")]
    cx.update(|window, cx| {
        cx.activate(true);
        window.activate_window();
    })?;
    let start = Instant::now();
    while !cx.update(|window, _| window.is_window_active())? {
        if start.elapsed() > Duration::from_secs(5) {
            return Err(io::Error::other("推荐键盘测试窗口没有激活").into());
        }
        frame(cx).await?;
    }
    detail.update_in(cx, |view, window, cx| view.focus_related(0, window, cx))?;
    frame(cx).await?;
    for (command, index) in [("down", 1), ("up", 0)] {
        key(command, cx)?;
        frame(cx).await?;
        if detail
            .update_in(cx, |view, window, _| view.selected_related(window))?
            .map(RelatedTarget::Video)
            .as_ref()
            != Some(&rows[index].0)
        {
            return Err(io::Error::other("键盘选中的推荐视频不匹配").into());
        }
        if index == 1 {
            compare(detail, "keyboard", cx).await?;
            let keystroke = gpui::Keystroke::parse("shift-/")?;
            let handled = cx.update(|window, cx| window.dispatch_keystroke(keystroke.clone(), cx))?;
            let start = Instant::now();
            while !detail.read_with(cx, |view, _| view.related_open_hint())? {
                if start.elapsed() > Duration::from_secs(3) {
                    return Err(io::Error::other(format!(
                        "推荐行未显示键盘提示，快捷键已处理 {handled}"
                    ))
                    .into());
                }
                frame(cx).await?;
            }
            compare(detail, "keyboard-hints", cx).await?;
            cx.update(|window, cx| {
                window.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }), cx);
            })?;
            frame(cx).await?;
            if detail.read_with(cx, |view, _| view.related_open_hint())? {
                return Err(io::Error::other("松开快捷键后推荐行的提示仍然可见").into());
            }
        }
    }
    for index in [rows.len() - 1, 0] {
        let list = scroll(detail, cx)?;
        let start = list.offset();
        let mut target = None;
        let mut resized = None;
        for reference in [true, false] {
            capture(detail, reference, cx).await?;
            list.set_offset(start);
            detail.update_in(cx, |view, window, cx| view.focus_related(index, window, cx))?;
            settle(cx).await?;
            let viewport = list.bounds();
            let revealed = cx.update(|_, cx| {
                cx.global::<RelatedRows>().rows.get(index).is_some_and(|(id, bounds)| {
                    *id == rows[index].0
                        && bounds.size.height > px(0.)
                        && viewport.contains(&bounds.center())
                })
            })?;
            if !revealed {
                return Err(io::Error::other("焦点没有滚动到对应的推荐行").into());
            }
            let offset = list.offset();
            if let Some(before) = target.replace(offset)
                && before != offset
            {
                return Err(io::Error::other(format!(
                    "推荐行 {index} 的键盘滚动位置不同，原版 {before:?}，NSH {offset:?}"
                ))
                .into());
            }
            if index != 0 {
                let initial = cx.update(|window, _| window.viewport_size())?;
                let mut positions = Vec::new();
                for width in [initial.width + px(80.), initial.width] {
                    cx.update(|window, _| window.resize(size(width, initial.height)))?;
                    settle(cx).await?;
                    let state = detail.update_in(cx, |view, window, cx| {
                        let selected = view.selected_related(window).map(RelatedTarget::Video);
                        let row = cx.global::<RelatedRows>().rows.get(index).cloned();
                        (window.viewport_size(), window.focused(cx), selected, row)
                    })?;
                    let (actual, focus, selected, row) = state;
                    if actual.width != width
                        || focus.is_none()
                        || selected.as_ref() != Some(&rows[index].0)
                        || row.as_ref().map(|row| &row.0) != selected.as_ref()
                    {
                        return Err(io::Error::other("调整窗口宽度后推荐选择丢失或尺寸未生效").into());
                    }
                    positions.push((focus, row, list.offset(), list.max_offset()));
                }
                if reference {
                    resized = Some(positions);
                } else if resized.as_ref() != Some(&positions) {
                    return Err(io::Error::other("调整窗口宽度后的推荐焦点或滚动位置不同").into());
                }
            }
        }
        if index != 0 {
            compare(detail, "scrolled", cx).await?;
        }
    }
    println!("已验证键盘选择、滚动定位和调整窗口宽度后的焦点");
    Ok(())
}

async fn resize(
    main: &WeakEntity<MainView>,
    detail: &Detail,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let initial = cx.update(|window, _| window.viewport_size())?;
    let saved = main.read_with(cx, |main, _| main.settings.clone())?;
    for (width, scale, columns, name) in [
        (520., 100, 1, "one-column"),
        (760., 100, 2, "two-column"),
        (1100., 50, 1, "scale-50"),
        (1100., 120, 2, "two-column-120"),
        (1100., 150, 2, "two-column-150"),
        (1100., 200, 1, "scale-200"),
    ] {
        main.update_in(cx, |main, window, cx| {
            window.resize(size(px(width), initial.height));
            if main.settings.scale != scale {
                main.edit_settings(window, cx, |settings| settings.scale = scale);
            }
        })?;
        detail.update_in(cx, |view, window, cx| view.narrow_recommendations(window, cx))?;
        settle(cx).await?;
        let first = capture(detail, false, cx).await?.rows[0].1;
        detail.update_in(cx, |view, _, cx| {
            let (_, scroll) = view.sampled_related(cx);
            let offset = scroll.offset();
            scroll.set_offset(point(offset.x, offset.y + scroll.bounds().top() - first.top()));
            cx.notify();
        })?;
        settle(cx).await?;
        let rows = compare(detail, name, cx).await?;
        let measured = if rows[0].1.top() == rows[1].1.top() { 2 } else { 1 };
        if measured != columns || main.read_with(cx, |main, _| main.settings.scale != scale)? {
            return Err(
                io::Error::other(format!("窗口宽度 {width} 时推荐列数或缩放 {scale}% 错误")).into()
            );
        }
    }
    cx.update(|window, _| window.resize(size(px(1280.), initial.height)))?;
    main.update_in(cx, |main, window, cx| {
        main.edit_settings(window, cx, |settings| {
            settings.scale = 120;
            settings.theme.set_mode(AppearanceMode::Light);
        });
    })?;
    settle(cx).await?;
    if detail.read_with(cx, |view, _| view.sampled_palette().is_dark())?
        || main.read_with(cx, |main, _| main.settings.scale != 120)?
    {
        return Err(io::Error::other("浅色主题或 120% 缩放未生效").into());
    }
    compare(detail, "light-120", cx).await?;
    let _wallpaper = snapshot::wallpaper(main, cx).await?;
    let start = Instant::now();
    while !detail.read_with(cx, |view, _| view.sampled_palette().has_wallpaper())? {
        if start.elapsed() > Duration::from_secs(4) {
            return Err(io::Error::other("推荐区壁纸主题未生效").into());
        }
        frame(cx).await?;
    }
    compare(detail, "wallpaper-120", cx).await?;
    main.update_in(cx, |main, window, cx| {
        main.edit_settings(window, cx, |settings| *settings = saved);
        window.resize(initial);
    })?;
    settle(cx).await?;
    states(detail, cx).await
}

async fn states(detail: &Detail, cx: &mut AsyncWindowContext) -> Result<()> {
    for (name, state) in [
        ("loading", RelatedState::Loading),
        ("empty", RelatedState::Empty),
        ("restricted", RelatedState::Restricted),
        ("failure", RelatedState::Failed),
    ] {
        detail.update_in(cx, |view, _, cx| view.sample_related_state(state, cx))?;
        snapshot::compare(name, cx, async |reference, cx| {
            detail.update_in(cx, |_, _, cx| {
                cx.set_global(RelatedRows { reference, ..Default::default() });
                cx.notify();
            })?;
            settle(cx).await?;
            let sample = cx.update(|_, cx| cx.global::<RelatedRows>().clone())?;
            if sample.app_views.len() != usize::from(!reference) {
                return Err(io::Error::other(format!("{name} 没有使用预期的推荐区域渲染器")).into());
            }
            let bounds = sample
                .status
                .ok_or_else(|| io::Error::other(format!("{name} 缺少状态区域")))?;
            let viewport = scroll(detail, cx)?.bounds();
            if !viewport.intersects(&bounds)
                || bounds.is_empty()
                || sample.retry.is_some() != matches!(state, RelatedState::Failed)
                || sample.retry.is_some_and(|button| !viewport.contains(&button.center()))
            {
                return Err(io::Error::other(format!("{name} 状态或重试按钮异常")).into());
            }
            Ok(snapshot::Layout {
                area: viewport,
                items: vec![bounds],
                action: sample.retry,
            })
        })
        .await?;
    }
    let retry = cx
        .update(|_, cx| cx.global::<RelatedRows>().retry)?
        .ok_or_else(|| io::Error::other("找不到推荐重试按钮"))?;
    click(retry.center(), cx)?;
    compare(detail, "retried", cx).await?;
    Ok(())
}

async fn enter_theater(detail: &Detail, cx: &mut AsyncWindowContext) -> Result<()> {
    detail.update_in(cx, |view, window, cx| window.focus(view.keyboard_focus(), cx))?;
    frame(cx).await?;
    key("t", cx)?;
    frame(cx).await?;
    if !detail.update_in(cx, |view, window, _| view.is_theater(window))? {
        return Err(io::Error::other("未进入影院模式").into());
    }
    Ok(())
}

async fn theater(
    main: &WeakEntity<MainView>,
    detail: &Detail,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    enter_theater(detail, cx).await?;
    key("b", cx)?;
    settle(cx).await?;
    let tab = cx
        .update(|_, cx| cx.global::<RelatedRows>().player_tab)?
        .ok_or_else(|| io::Error::other("未发现播放器侧栏推荐标签"))?;
    click(tab.center(), cx)?;
    settle(cx).await?;
    let drawer = compare(detail, "player-sidebar", cx).await?;
    let scroll = scroll(detail, cx)?;
    let first = visible(&drawer, &scroll)?;
    compare_scroll(detail, &scroll, first.1.center(), cx).await?;
    let drawer = compare(detail, "player-sidebar-scrolled", cx).await?;
    open(main, visible(&drawer, &scroll)?, true, cx).await?;
    println!("已验证播放器侧栏推荐跳转");
    Ok(())
}

async fn capture(detail: &Detail, reference: bool, cx: &mut AsyncWindowContext) -> Result<RelatedRows> {
    detail.update_in(cx, |_, _, cx| {
        cx.set_global(RelatedRows { reference, ..Default::default() });
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        let (count, sample) = detail.read_with(cx, |view, cx| {
            (view.sampled_recommendation_count(), cx.global::<RelatedRows>().clone())
        })?;
        if count >= 2 && sample.rows.len() == count {
            let expect_surface = !reference;
            if sample.app_views.len() != usize::from(expect_surface) {
                return Err(io::Error::other(format!(
                    "相关推荐区域 AppView 数量错误，应为 {}，实测 {}",
                    usize::from(expect_surface),
                    sample.app_views.len()
                ))
                .into());
            }
            if sample.wrong_renderer {
                return Err(io::Error::other(if reference {
                    "未渲染旧版推荐行"
                } else {
                    "未渲染 NSH 推荐行"
                })
                .into());
            }
            return Ok(sample);
        }
        if start.elapsed() > Duration::from_secs(12) {
            return Err(io::Error::other(format!(
                "推荐数据或布局未就绪，数据 {count} 行，布局 {} 行",
                sample.rows.len()
            ))
            .into());
        }
    }
}

async fn layout(
    detail: &Detail,
    reference: bool,
    cx: &mut AsyncWindowContext,
) -> Result<snapshot::Layout<Row>> {
    let sample = capture(detail, reference, cx).await?;
    let scroll = scroll(detail, cx)?;
    visible(&sample.rows, &scroll)?;
    Ok(snapshot::Layout {
        area: scroll.bounds(),
        action: None,
        items: sample.rows,
    })
}

async fn compare(detail: &Detail, name: &str, cx: &mut AsyncWindowContext) -> Result<Rows> {
    snapshot::compare(name, cx, async |reference, cx| layout(detail, reference, cx).await).await
}

async fn context_menu(
    detail: &Detail,
    position: gpui::Point<Pixels>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    snapshot::context_menu(position, name, cx, async |reference, cx| layout(detail, reference, cx).await)
        .await
}
