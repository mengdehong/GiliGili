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
use ui_detail::playback_test::{RelatedRows, RelatedSite, RelatedState, RelatedTarget};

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
    let detail = open_video(&main, id.clone(), false, cx)?;
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let rows = record(&detail, "default", cx).await?;
    tab_order(&detail, RelatedSite::PageSidebar, &rows, cx)?;
    let scroll = scroll(&detail, cx)?;
    pointer(&detail, visible(&rows, &scroll)?, &scroll, cx).await?;
    keyboard(&detail, &rows, cx).await?;
    let constrained = cx.update(|_, cx| ui_core::services::CachePolicy::constrained(cx))?;
    let top = record(&detail, "returned-to-top", cx).await?;
    open_windows(&main, &detail, &top[0], cx).await?;
    open(&main, &top[0], false, cx).await?;
    main.update_in(cx, |main, window, cx| main.travel(-1, window, cx))?;
    frame(cx).await?;
    let restored = current(&main, cx)?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit
        || !restored.read_with(cx, |view, _| view.sampled_video() == Some(&VideoId::Bv(id)))?
    {
        return Err(io::Error::other("历史返回未恢复原视频").into());
    }
    let retained = restored.read_with(cx, |view, cx| !view.sampled_related(cx).0.is_empty())?;
    if !constrained && !retained {
        return Err(io::Error::other("未保留可缓存的推荐数据").into());
    }
    let after = record(&restored, "history", cx).await?;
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
        if sample.wrong_renderer || sample.expected_cards != Some(count) {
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
    let visit = main.read_with(cx, |main, _| main.history.current_visit_id())?;
    let rows = record(&detail, "season", cx).await?;
    tab_order(&detail, RelatedSite::PageSidebar, &rows, cx)?;
    let scroll = scroll(&detail, cx)?;
    let (_, bounds) = visible(&rows, &scroll)?;
    hover(bounds.center(), cx)?;
    record(&detail, "season-hover", cx).await?;
    check_scroll(&detail, &scroll, bounds.center(), cx).await?;
    let rows = record(&detail, "season-scrolled", cx).await?;
    let [first, second] = rows
        .array_windows::<2>()
        .find(|pair| {
            pair.iter()
                .all(|(_, bounds)| scroll.bounds().contains(&bounds.center()))
        })
        .ok_or_else(|| io::Error::other("键盘测试需要两行可见作品"))?;
    let RelatedTarget::Season(target) = second.0 else {
        return Err(io::Error::other("作品列表含有普通视频").into());
    };
    click_button(first.1.center(), MouseButton::Right, cx)?;
    frame(cx).await?;
    for (key_name, expected) in [("tab", second), ("shift-tab", first), ("tab", second)] {
        key(key_name, cx)?;
        frame(cx).await?;
        if !detail.update_in(cx, |view, window, _| {
            view.sampled_related_focus(&expected.0)
                .is_some_and(|handle| handle.is_focused(window))
        })? {
            return Err(io::Error::other(format!("作品列表的 {key_name} 焦点落点错误")).into());
        }
    }
    record(&detail, "season-keyboard", cx).await?;
    key("enter", cx)?;
    wait_season(&main, SeasonLink::Season(target), cx).await?;
    main.update_in(cx, |main, window, cx| main.travel(-1, window, cx))?;
    let restored = wait_season(&main, link, cx).await?;
    if main.read_with(cx, |main, _| main.history.current_visit_id())? != visit {
        return Err(io::Error::other("历史返回未恢复原作品").into());
    }
    record(&restored, "season-history", cx).await?;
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
            let season = wait_season(main, SeasonLink::Season(*id), cx).await?;
            if season.update_in(cx, |view, window, _| view.is_theater(window))? {
                return Err(io::Error::other("从播放器侧栏打开作品后未回到默认播放模式").into());
            }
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

fn tab_order(
    detail: &Detail,
    site: RelatedSite,
    rows: &Rows,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    if rows.len() < 2 {
        return Err(io::Error::other("验证推荐 Tab 顺序至少需要两项").into());
    }
    let handles = detail
        .read_with(cx, |view, cx| {
            if view.sampled_related_site(cx) != site {
                return None;
            }
            rows.iter()
                .map(|(id, _)| {
                    if site == RelatedSite::PlayerSidebar {
                        view.sampled_player_related_focus(id)
                    } else {
                        view.sampled_related_focus(id)
                    }
                })
                .collect::<Option<Vec<_>>>()
        })?
        .ok_or_else(|| io::Error::other(format!("{site:?} 推荐项缺少本站点的焦点")))?;
    let valid = cx.update(|window, cx| {
        let saved = window.focused(cx);
        window.focus(&handles[0], cx);
        let mut visited = vec![handles[0].clone()];
        let forward = handles.windows(2).zip(rows).all(|(pair, (target, _))| {
            if matches!(target, RelatedTarget::Video(_)) {
                for _ in 0..2 {
                    window.focus_next(cx);
                    let Some(focus) = window.focused(cx) else {
                        return false;
                    };
                    if !pair[0].contains_focused(window, cx) || visited.contains(&focus) {
                        return false;
                    }
                    visited.push(focus);
                }
            }
            window.focus_next(cx);
            visited.push(pair[1].clone());
            pair[1].is_focused(window)
        });
        let backward = forward
            && visited.iter().rev().skip(1).all(|expected| {
                window.focus_prev(cx);
                expected.is_focused(window)
            });
        match saved {
            Some(focus) => window.focus(&focus, cx),
            None => window.blur(cx),
        }
        backward
    })?;
    if !valid {
        return Err(io::Error::other(format!("{site:?} 推荐卡片或子控件的正反向 Tab 顺序错误")).into());
    }
    println!("已验证 {site:?} 推荐列表包含离屏控件的正反向 Tab 顺序");
    Ok(())
}

async fn pointer(
    detail: &Detail,
    (target, row): &Row,
    scroll: &ScrollHandle,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let position = row.center();
    hover(position, cx)?;
    record(detail, "hover", cx).await?;
    let inset = cx.update(|window, _| ui_kit::ui::rem(10.).to_pixels(window.rem_size()))?;
    let more = point(row.right() - inset, row.bottom() - inset);
    let trigger = detail
        .read_with(cx, |view, _| view.sampled_related_focus(target))?
        .ok_or_else(|| io::Error::other("找不到推荐菜单的触发卡片"))?;
    for (anchor, button, name) in [
        (position, MouseButton::Right, "context-menu"),
        (more, MouseButton::Left, "more-menu"),
    ] {
        let focus = cx.update(|window, cx| window.focused(cx))?;
        snapshot::menu_snapshot(anchor, button, scroll.bounds(), name, "nsh", &focus, cx).await?;
        if !cx.update(|window, cx| {
            trigger.contains_focused(window, cx)
                && !window.context_stack().iter().any(|ctx| ctx.contains("PopupMenu"))
        })? {
            return Err(io::Error::other(format!("{name} 关闭后焦点未回到触发卡片")).into());
        }
    }
    check_scroll(detail, scroll, position, cx).await?;
    println!("已验证悬停、右键菜单、Escape 焦点恢复、滚轮与触控板");
    Ok(())
}

async fn check_scroll(
    detail: &Detail,
    scroll: &ScrollHandle,
    position: gpui::Point<Pixels>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let before = capture(detail, None, cx).await?;
    let start = scroll.offset();
    let available = scroll.max_offset().y + start.y;
    let [(immediate, wheel), (touch, trackpad)] = scroll_list(scroll, position, cx).await?;
    let after = capture(detail, None, cx).await?;
    let moved = start.y - scroll.offset().y;
    let (pixel, line) = cx.update(|window, cx| {
        let scale = cx.global::<ui_core::services::CurrentSettings>().0.scale();
        (px(1. / window.scale_factor()), px(22. * scale))
    })?;
    if before.app_views != after.app_views || before.site != after.site || before.frame == after.frame {
        return Err(io::Error::other("滚动后推荐区域被重挂载或未刷新").into());
    }
    if immediate < px(0.)
        || immediate > wheel + pixel
        || (wheel - (line * 3.).min(available)).abs() > pixel
        || (touch - trackpad).abs() > pixel
        || (trackpad - px(46.).min(available - wheel)).abs() > pixel
        || (moved - wheel - trackpad).abs() > pixel
        || before.rows.len() != after.rows.len()
        || before.rows.iter().zip(&after.rows).any(|((a, old), (b, new))| {
            a != b || old.left() != new.left() || (old.top() - new.top() - moved).abs() > pixel
        })
    {
        return Err(io::Error::other("滚轮及触控板滚动后推荐项与视口的位移不符").into());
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
    let after = record(detail, "filtered", cx).await?;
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
            record(detail, "keyboard", cx).await?;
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
            record(detail, "keyboard-hints", cx).await?;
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
        detail.update_in(cx, |view, window, cx| view.focus_related(index, window, cx))?;
        settle(cx).await?;
        let sample = capture(detail, None, cx).await?;
        if sample
            .rows
            .get(index)
            .is_none_or(|(id, bounds)| *id != rows[index].0 || !list.bounds().contains(&bounds.center()))
            || detail
                .update_in(cx, |view, window, _| view.selected_related(window))?
                .map(RelatedTarget::Video)
                .as_ref()
                != Some(&rows[index].0)
        {
            return Err(io::Error::other("焦点没有滚动到对应的推荐行").into());
        }
        if index == 0 {
            continue;
        }
        let (initial, focus) = cx.update(|window, cx| (window.viewport_size(), window.focused(cx)))?;
        let mut offset = list.offset().y;
        for width in [initial.width + px(80.), initial.width] {
            cx.update(|window, _| window.resize(size(width, initial.height)))?;
            settle(cx).await?;
            let resized = capture(detail, None, cx).await?;
            let stable = detail.update_in(cx, |view, window, cx| {
                window.viewport_size().width == width
                    && focus.is_some()
                    && focus == window.focused(cx)
                    && view.selected_related(window).map(RelatedTarget::Video).as_ref()
                        == Some(&rows[index].0)
            })?;
            offset = offset.clamp(-list.max_offset().y, px(0.));
            if !stable
                || resized.site != sample.site
                || resized.rows.get(index).is_none_or(|(id, _)| *id != rows[index].0)
                || list.offset().y != offset
            {
                return Err(io::Error::other(format!(
                    "调整窗口宽度后推荐选择、焦点或滚动位置改变，期望 {offset:?}，实际 {:?}",
                    list.offset().y
                ))
                .into());
            }
        }
        record(detail, "scrolled", cx).await?;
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
    use RelatedSite::{PageContent, PageSidebar};
    for (width, scale, site, columns, name) in [
        (520., 100, PageContent, 1, "one-column"),
        (760., 100, PageContent, 2, "two-column"),
        (1100., 50, PageSidebar, 1, "scale-50"),
        (1100., 120, PageContent, 2, "two-column-120"),
        (1100., 150, PageContent, 2, "two-column-150"),
        (1100., 200, PageContent, 1, "scale-200"),
    ] {
        main.update_in(cx, |main, window, cx| {
            window.resize(size(px(width), initial.height));
            if main.settings.scale != scale {
                main.edit_settings(window, cx, |settings| settings.scale = scale);
            }
        })?;
        detail.update_in(cx, |view, window, cx| view.narrow_recommendations(window, cx))?;
        settle(cx).await?;
        let first = capture(detail, None, cx).await?.rows[0].1;
        detail.update_in(cx, |view, _, cx| {
            let (_, scroll) = view.sampled_related(cx);
            let offset = scroll.offset();
            scroll.set_offset(point(offset.x, offset.y + scroll.bounds().top() - first.top()));
            cx.notify();
        })?;
        settle(cx).await?;
        record_at(detail, name, site, columns, cx).await?;
        if main.read_with(cx, |main, _| main.settings.scale != scale)? {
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
    record(detail, "light-120", cx).await?;
    let _wallpaper = snapshot::wallpaper(main, cx).await?;
    let start = Instant::now();
    while !detail.read_with(cx, |view, _| view.sampled_palette().has_wallpaper())? {
        if start.elapsed() > Duration::from_secs(4) {
            return Err(io::Error::other("推荐区壁纸主题未生效").into());
        }
        frame(cx).await?;
    }
    record(detail, "wallpaper-120", cx).await?;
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
        settle(cx).await?;
        let sample = capture(detail, Some(state), cx).await?;
        let bounds = sample
            .status
            .ok_or_else(|| io::Error::other(format!("{name} 缺少状态区域")))?;
        let viewport = scroll(detail, cx)?.bounds();
        if sample.site != Some(RelatedSite::PageSidebar)
            || !viewport.intersects(&bounds)
            || bounds.is_empty()
            || sample.retry.is_some() != matches!(state, RelatedState::Failed)
            || sample.retry.is_some_and(|button| {
                button.is_empty()
                    || !viewport.contains(&button.center())
                    || !bounds.contains(&button.center())
            })
        {
            return Err(io::Error::other(format!("{name} 状态或重试按钮异常")).into());
        }
        snapshot::nsh(viewport, name, cx).await?;
    }
    let retry = cx
        .update(|_, cx| cx.global::<RelatedRows>().retry)?
        .ok_or_else(|| io::Error::other("找不到推荐重试按钮"))?;
    click(retry.center(), cx)?;
    record(detail, "retried", cx).await?;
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
    let site = RelatedSite::PlayerSidebar;
    let drawer = record_at(detail, "player-sidebar", site, 1, cx).await?;
    tab_order(detail, site, &drawer, cx)?;
    let scroll = scroll(detail, cx)?;
    let first = visible(&drawer, &scroll)?;
    check_scroll(detail, &scroll, first.1.center(), cx).await?;
    let drawer = record_at(detail, "player-sidebar-scrolled", site, 1, cx).await?;
    open(main, visible(&drawer, &scroll)?, true, cx).await?;
    println!("已验证播放器侧栏推荐跳转");
    Ok(())
}

async fn capture(
    detail: &Detail,
    state: Option<RelatedState>,
    cx: &mut AsyncWindowContext,
) -> Result<RelatedRows> {
    let previous = detail.update_in(cx, |_, window, cx| {
        cx.set_global(RelatedRows::default());
        window.refresh();
        cx.notify();
        window.frame_time()
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        let (sample, site, targets, now) = detail.update_in(cx, |view, window, cx| {
            (
                cx.global::<RelatedRows>().clone(),
                view.sampled_related_site(cx),
                view.sampled_related_targets(),
                window.frame_time(),
            )
        })?;
        if sample.frame.is_some_and(|seen| seen > previous && seen <= now) {
            if sample.site != Some(site) || sample.wrong_renderer || sample.app_views.len() != 1 {
                return Err(io::Error::other(format!(
                    "{site:?} 推荐区域未由单个真实 NSH 面板渲染，实际 {:?}，AppView {}，内容异常 {}",
                    sample.site,
                    sample.app_views.len(),
                    sample.wrong_renderer
                ))
                .into());
            }
            if state.is_some() || (!targets.is_empty() && sample.status.is_none()) {
                if sample.expected_cards.is_some()
                    || sample.status.is_some() != state.is_some()
                    || targets.is_empty() != state.is_some()
                    || sample.rows.iter().map(|row| &row.0).ne(&targets)
                    || sample.rows.iter().any(|row| row.1.is_empty())
                    || state.is_none() && sample.retry.is_some()
                {
                    return Err(io::Error::other(format!(
                        "{site:?} 推荐状态或真实内容顺序不符，数据 {} 项，布局 {} 项",
                        targets.len(),
                        sample.rows.len()
                    ))
                    .into());
                }
                return Ok(sample);
            }
        }
        if start.elapsed() > Duration::from_secs(12) {
            return Err(io::Error::other(format!(
                "{site:?} 推荐数据或新帧未就绪，数据 {} 项，布局 {} 项，AppView {}",
                targets.len(),
                sample.rows.len(),
                sample.app_views.len()
            ))
            .into());
        }
    }
}

async fn record(detail: &Detail, name: &str, cx: &mut AsyncWindowContext) -> Result<Rows> {
    record_at(detail, name, RelatedSite::PageSidebar, 1, cx).await
}

async fn record_at(
    detail: &Detail,
    name: &str,
    site: RelatedSite,
    columns: usize,
    cx: &mut AsyncWindowContext,
) -> Result<Rows> {
    let sample = capture(detail, None, cx).await?;
    let scroll = scroll(detail, cx)?;
    visible(&sample.rows, &scroll)?;
    let pixel = cx.update(|window, _| px(1. / window.scale_factor()))?;
    let first = sample.rows[0].1;
    let mut bottom = None;
    for row in sample.rows.chunks(columns) {
        let left = row[0].1;
        if sample.site != Some(site)
            || (left.left() - first.left()).abs() > pixel
            || bottom.is_some_and(|y| y >= left.top())
            || row.iter().any(|(_, card)| {
                (card.top() - left.top()).abs() > pixel
                    || (card.size.width - first.size.width).abs() > pixel
            })
            || row.windows(2).any(|pair| pair[0].1.right() >= pair[1].1.left())
        {
            return Err(
                io::Error::other(format!("{name} 推荐布局未匹配 {site:?} 的 {columns} 列")).into()
            );
        }
        bottom = row.iter().map(|(_, card)| card.bottom()).max();
    }
    snapshot::nsh(scroll.bounds(), name, cx).await?;
    Ok(sample.rows)
}
