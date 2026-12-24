use std::{
    io,
    time::{Duration, Instant},
};

use app_core::links::{Bvid, VideoId, VideoLink};
use app_core::pgc::SeasonLink;
use gpui::{Bounds, MouseButton, Pixels, ScrollHandle, point, px, size};
use gpui_kit::{AsyncWindowContext, Result, WeakEntity};
use media_core::{playback::Phase, playlist::EndBehavior};
use ui_core::{content_links::SeasonOpen, preferences::AppearanceMode};
use ui_detail::playback_test::{RelatedRows, RelatedTarget};

use super::{
    Detail, MainView, Route, VideoOpen, click, click_button, click_with_modifiers, key, other_player,
    playlist_frame as frame,
};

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
    cx.update(|_, cx| cx.set_global(RelatedRows { expected_cards: Some(3), ..Default::default() }))?;
    let cards = compare(&detail, "finished", cx).await?;
    let position = cards[0].1.center();
    hover(position, cx)?;
    compare(&detail, "finished-hover", cx).await?;
    context_menu(&detail, position, "finished-menu", cx).await?;
    let focus = cx.update(|window, cx| window.focused(cx))?;
    key("tab", cx)?;
    compare(&detail, "finished-keyboard", cx).await?;
    if cx.update(|window, cx| window.focused(cx))? == focus {
        return Err(io::Error::other("Tab 未移动片尾推荐焦点").into());
    }
    open_windows(&main, &detail, &cards[0], cx).await?;
    let initial = cx.update(|window, _| window.viewport_size())?;
    let narrow = size(px(560.), initial.height);
    panel_size(&main, narrow, 200, 0, cx).await?;
    compare(&detail, "finished-compact", cx).await?;
    let replay = cx
        .update(|_, cx| cx.global::<RelatedRows>().replay)?
        .ok_or_else(|| io::Error::other("未找到重播按钮"))?;
    let previous = detail
        .read_with(cx, |view, _| view.sample_status().map(|s| s.seek_revision))?
        .ok_or_else(|| io::Error::other("重播前播放状态已丢失"))?;
    click(replay.center(), cx)?;
    finish(&detail, Some(previous), cx).await?;
    panel_size(&main, initial, 100, 3, cx).await?;
    compare(&detail, "finished-replay", cx).await?;
    panel_size(&main, initial, 120, 3, cx).await?;
    compare(&detail, "finished-120", cx).await?;
    enter_theater(&detail, cx).await?;
    panel_size(&main, narrow, 130, 2, cx).await?;
    compare(&detail, "finished-two", cx).await?;
    panel_size(&main, narrow, 200, 1, cx).await?;
    compare(&detail, "finished-one", cx).await?;
    panel_size(&main, initial, 100, 3, cx).await?;
    let cards = compare(&detail, "finished-theater", cx).await?;
    open(&main, &cards[1], true, cx).await?;
    println!("已验证从头重播、再次播完、0 到 3 张片尾推荐和影院模式续播");
    Ok(())
}

async fn panel_size(
    main: &WeakEntity<MainView>,
    size: gpui::Size<Pixels>,
    scale: u16,
    count: usize,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    main.update_in(cx, |main, window, cx| {
        window.resize(size);
        main.edit_settings(window, cx, |settings| settings.scale = scale);
        cx.global_mut::<RelatedRows>().expected_cards = Some(count);
    })?;
    settle(cx).await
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
    let scroll = scroll(&detail, cx)?;
    let (_, bounds) = visible(&rows, &scroll)?;
    hover(bounds.center(), cx)?;
    compare(&detail, "season-hover", cx).await?;
    scroll_list(&scroll, bounds.center(), cx).await?;
    let rows = compare(&detail, "season-scrolled", cx).await?;
    let [first, second, ..] = rows.as_slice() else {
        return Err(io::Error::other("键盘测试需要两行作品").into());
    };
    let RelatedTarget::Season(target) = second.0 else {
        return Err(io::Error::other("作品列表含有普通视频").into());
    };
    click_button(first.1.center(), MouseButton::Right, cx)?;
    frame(cx).await?;
    key("tab", cx)?;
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

async fn settle(cx: &mut AsyncWindowContext) -> Result<()> {
    let start = Instant::now();
    while start.elapsed() < ui_kit::ui::motion::SIDEBAR {
        frame(cx).await?;
    }
    frame(cx).await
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

fn hover(position: gpui::Point<Pixels>, cx: &mut AsyncWindowContext) -> Result<()> {
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }),
            cx,
        );
    })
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
    scroll_list(scroll, position, cx).await?;
    println!("已验证悬停、右键菜单、Escape 焦点恢复、滚轮与触控板");
    Ok(())
}

async fn context_menu(
    detail: &Detail,
    position: gpui::Point<Pixels>,
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let focus = cx.update(|window, cx| window.focused(cx))?;
    let mut original = None;
    for reference in [true, false] {
        capture(detail, reference, cx).await?;
        cx.update(|window, cx| match &focus {
            Some(focus) => window.focus(focus, cx),
            None => window.blur(cx),
        })?;
        click_button(position, MouseButton::Right, cx)?;
        settle(cx).await?;
        let menu = cx.update(|window, cx| window.focused(cx))?;
        if menu.is_none() || menu == focus {
            return Err(io::Error::other("右键未打开菜单").into());
        }
        if !reference {
            compare(detail, name, cx).await?;
        }
        key("escape", cx)?;
        settle(cx).await?;
        let restored = cx.update(|window, cx| window.focused(cx))?;
        if restored == menu || restored.is_none() {
            return Err(io::Error::other("Escape 未关闭菜单并恢复焦点").into());
        }
        if reference {
            original = restored;
        } else if original != restored {
            return Err(io::Error::other("Escape 关闭菜单后焦点落点与迁移前不同").into());
        }
    }
    Ok(())
}

async fn scroll_list(
    scroll: &ScrollHandle,
    position: gpui::Point<Pixels>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    for (source, delta) in [
        (gpui::ScrollSource::Wheel, gpui::ScrollDelta::Lines(point(0., -3.))),
        (
            gpui::ScrollSource::Trackpad,
            gpui::ScrollDelta::Pixels(point(px(0.), px(-46.))),
        ),
    ] {
        let before = scroll.offset().y;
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
        settle(cx).await?;
        if scroll.offset().y >= before {
            return Err(io::Error::other(format!("推荐列表未响应滚动 {source:?}")).into());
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
        }
    }
    for index in [rows.len() - 1, 0] {
        detail.update_in(cx, |view, window, cx| view.focus_related(index, window, cx))?;
        settle(cx).await?;
        let viewport = scroll(detail, cx)?.bounds();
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
        if index != 0 {
            compare(detail, "scrolled", cx).await?;
        }
    }
    println!("已验证键盘选择与滚动定位");
    Ok(())
}

async fn resize(
    main: &WeakEntity<MainView>,
    detail: &Detail,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let initial = cx.update(|window, _| window.viewport_size())?;
    for (width, columns, name) in [(520., 1, "one-column"), (760., 2, "two-column")] {
        cx.update(|window, _| window.resize(size(px(width), initial.height)))?;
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
        if measured != columns {
            return Err(io::Error::other(format!("窗口宽度 {width} 时推荐列数错误")).into());
        }
    }
    cx.update(|window, _| window.resize(size(px(1280.), initial.height)))?;
    let saved = main.update_in(cx, |main, window, cx| {
        let saved = main.settings.clone();
        main.edit_settings(window, cx, |settings| {
            settings.scale = 120;
            settings.theme.set_mode(AppearanceMode::Light);
        });
        saved
    })?;
    settle(cx).await?;
    if detail.read_with(cx, |view, _| view.sampled_palette().is_dark())?
        || main.read_with(cx, |main, _| main.settings.scale != 120)?
    {
        return Err(io::Error::other("浅色主题或 120% 缩放未生效").into());
    }
    compare(detail, "light-120", cx).await?;
    let background = cx
        .background_executor()
        .spawn(async {
            let file = tempfile::Builder::new().suffix(".png").tempfile()?;
            image::RgbImage::from_pixel(64, 64, image::Rgb([86, 123, 169])).save(file.path())?;
            Ok::<_, image::ImageError>(file)
        })
        .await?;
    main.update_in(cx, |main, window, cx| {
        main.edit_settings(window, cx, |settings| {
            settings.theme.set_mode(AppearanceMode::Dark);
            settings.wallpaper.path = Some(background.path().to_owned());
        });
        main.settings_view(window, cx);
    })?;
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
    open(main, visible(&drawer, &scroll(detail, cx)?)?, true, cx).await?;
    println!("已验证播放器侧栏推荐跳转");
    Ok(())
}

async fn capture(detail: &Detail, reference: bool, cx: &mut AsyncWindowContext) -> Result<RelatedRows> {
    detail.update_in(cx, |_, _, cx| {
        let expected_cards = cx.try_global::<RelatedRows>().and_then(|sample| sample.expected_cards);
        cx.set_global(RelatedRows { reference, expected_cards, ..Default::default() });
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        let (count, sample) = detail.read_with(cx, |view, cx| {
            (view.sampled_recommendation_count(), cx.global::<RelatedRows>().clone())
        })?;
        let count = sample.expected_cards.unwrap_or(count);
        if (sample.expected_cards.is_some() || count >= 2) && sample.rows.len() == count {
            if sample.wrong_renderer {
                return Err(io::Error::other(if reference {
                    "未渲染旧版推荐行"
                } else {
                    "未渲染 NSH 推荐行"
                })
                .into());
            }
            if sample.expected_cards.is_some()
                && !detail.read_with(cx, |view, cx| {
                    sample.overlay.is_some()
                        && sample.replay.is_some()
                        && view
                            .sampled_related(cx)
                            .0
                            .iter()
                            .take(count)
                            .map(|card| RelatedTarget::Finished(card.bvid.clone()))
                            .eq(sample.rows.iter().map(|row| row.0.clone()))
                })?
            {
                return Err(io::Error::other("片尾面板不完整或推荐顺序错误").into());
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

async fn compare(detail: &Detail, name: &str, cx: &mut AsyncWindowContext) -> Result<Rows> {
    for _ in 0..5 {
        let before = capture(detail, true, cx).await?;
        let area = if let Some(overlay) = before.overlay {
            overlay
        } else {
            let scroll = scroll(detail, cx)?;
            visible(&before.rows, &scroll)?;
            scroll.bounds()
        };
        let old = screenshot(area, name, "gpui", cx).await?;
        let after = capture(detail, false, cx).await?;
        if before.rows != after.rows || before.overlay != after.overlay || before.replay != after.replay
        {
            return Err(io::Error::other(format!("{name} 迁移前后推荐项或逐行位置不同")).into());
        }
        let Some(old) = old else {
            println!("已验证 {name} 的 {} 行布局相同，未截图", after.rows.len());
            return Ok(after.rows);
        };
        let new = screenshot(area, name, "nsh", cx).await?;
        if new.as_ref() == Some(&old) {
            println!(
                "已验证 {name} 的 {} 行布局和 {} × {} 像素完全相同",
                after.rows.len(),
                old.width(),
                old.height()
            );
            return Ok(after.rows);
        }
        capture(detail, true, cx).await?;
        if screenshot(area, name, "gpui", cx).await?.as_ref() == Some(&old) {
            let changed = new
                .iter()
                .flat_map(|image| image.pixels())
                .zip(old.pixels())
                .filter(|(a, b)| a != b)
                .count();
            return Err(io::Error::other(format!("{name} 推荐区域有 {changed} 个像素不同")).into());
        }
    }
    Err(io::Error::other(format!("{name} 原始画面一直变化，无法对比")).into())
}

async fn screenshot(
    area: Bounds<Pixels>,
    name: &str,
    kind: &str,
    cx: &mut AsyncWindowContext,
) -> Result<Option<image::RgbaImage>> {
    let output = std::env::var_os("GILIGILI_PLAYBACK_OUTPUT");
    if !cfg!(target_os = "macos") && output.is_none() {
        return Ok(None);
    }
    let rect = cx.update(|window, _| {
        let to_px = |n: Pixels| (f32::from(n) * window.scale_factor()).round() as u32;
        [area.left(), area.top(), area.size.width, area.size.height].map(to_px)
    })?;
    let shot = capture_pixels(rect, cx).await?;
    let path = output.map(|output| std::path::Path::new(&output).join(format!("{name}-{kind}.png")));
    cx.background_executor()
        .spawn(async move {
            if shot.width() != rect[2]
                || shot.height() != rect[3]
                || shot.pixels().all(|p| p == shot.get_pixel(0, 0))
            {
                return Err(io::Error::other("推荐截图为空或范围不完整").into());
            }
            if let Some(path) = path {
                shot.save(path)?;
            }
            Ok(Some(shot))
        })
        .await
}

#[cfg(target_os = "macos")]
async fn capture_pixels(
    [x, y, w, h]: [u32; 4],
    cx: &mut AsyncWindowContext,
) -> Result<image::RgbaImage> {
    cx.update(|window, _| {
        Ok(image::imageops::crop_imm(&window.render_to_image()?, x, y, w, h).to_image())
    })?
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
async fn capture_pixels(_: [u32; 4], _: &mut AsyncWindowContext) -> Result<image::RgbaImage> {
    Err(io::Error::other("当前平台不支持截图").into())
}

#[cfg(target_os = "linux")]
async fn capture_pixels(
    [x, y, w, h]: [u32; 4],
    cx: &mut AsyncWindowContext,
) -> Result<image::RgbaImage> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let xid = cx.update(|window, _| -> Result<Option<u32>> {
        window.refresh();
        match HasWindowHandle::window_handle(window)?.as_raw() {
            RawWindowHandle::Xcb(handle) => Ok(Some(handle.window.get())),
            RawWindowHandle::Wayland(_) => Ok(None),
            _ => Err(io::Error::other("截图需要 X11 或无头 Weston").into()),
        }
    })??;
    cx.background_executor().timer(Duration::from_millis(100)).await;
    cx.background_executor()
        .spawn(async move {
            match xid {
                Some(id) => capture_x11(id, x, y, w, h),
                None => capture_weston(x, y, w, h),
            }
        })
        .await
}

#[cfg(target_os = "linux")]
fn capture_x11(window: u32, x: u32, y: u32, w: u32, h: u32) -> Result<image::RgbaImage> {
    use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};
    let (connection, _) = x11rb::connect(None)?;
    let snapshot = connection
        .get_image(
            ImageFormat::Z_PIXMAP,
            window,
            x.try_into()?,
            y.try_into()?,
            w.try_into()?,
            h.try_into()?,
            u32::MAX,
        )?
        .reply()?;
    let mut pixels = snapshot.data;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    image::RgbaImage::from_raw(w, h, pixels).ok_or_else(|| io::Error::other("X11 需要 32 位像素").into())
}

#[cfg(target_os = "linux")]
fn capture_weston(x: u32, y: u32, w: u32, h: u32) -> Result<image::RgbaImage> {
    use std::process::Command;
    let graph = Command::new("weston-debug").arg("scene-graph").output()?;
    let graph = std::str::from_utf8(&graph.stdout)?;
    if !graph.contains("Output 0 (headless):") || graph.contains("Output 1 (") {
        return Err(io::Error::other("Wayland 截图测试只支持单屏无头 Weston --debug").into());
    }
    let pid = format!("PID {},", std::process::id());
    let mut lines = graph.lines();
    let position = lines
        .find(|line| line.contains("role xdg_toplevel,") && line.contains(&pid))
        .and_then(|_| lines.next())
        .and_then(|line| line.trim().strip_prefix("position: ("))
        .and_then(|line| line.split_once(')'))
        .and_then(|(start, _)| start.split_once(", "))
        .ok_or_else(|| io::Error::other("无法定位 Weston 测试窗口"))?;
    let left = u32::try_from(i64::from(position.0.parse::<i32>()?) + i64::from(x))?;
    let top = u32::try_from(i64::from(position.1.parse::<i32>()?) + i64::from(y))?;
    let dir = tempfile::tempdir()?;
    let status = Command::new("weston-screenshooter").current_dir(dir.path()).status()?;
    if !status.success() {
        return Err(io::Error::other("无法截取 Weston 画面").into());
    }
    let path = std::fs::read_dir(dir.path())?
        .next()
        .ok_or_else(|| io::Error::other("未找到 Weston 截图"))??
        .path();
    Ok(image::open(path)?.crop_imm(left, top, w, h).into_rgba8())
}
