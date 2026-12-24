use std::{
    io,
    time::{Duration, Instant},
};

use app_core::links::{Bvid, VideoId, VideoLink};
use gpui::{Bounds, MouseButton, Pixels, ScrollHandle, point, px, size};
use gpui_kit::{AsyncWindowContext, Result, WeakEntity};
use ui_core::preferences::AppearanceMode;
use ui_detail::playback_test::RelatedRows;

use super::{
    Detail, MainView, Route, VideoOpen, click, click_button, click_with_modifiers, key, other_player,
    playlist_frame as frame,
};

type Rows = Vec<(Bvid, Bounds<Pixels>)>;

pub(super) async fn run(
    main: WeakEntity<MainView>,
    id: Bvid,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    main.update_in(cx, |main, window, cx| {
        let api = ui_core::services::application(cx);
        if !ui_core::feed::BrowseIdentity::recommendations(cx)
            .reader(&api)
            .is_ok_and(|reader| reader.uid().is_some())
        {
            return Err(io::Error::other("推荐读取未使用已登录账号"));
        }
        main.open_detail(
            VideoLink { id: VideoId::Bv(id), part: None, start: None },
            VideoOpen::default(),
            window,
            cx,
        );
        Ok(())
    })??;
    let detail = current(&main, cx)?;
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

fn visible<'a>(rows: &'a Rows, scroll: &ScrollHandle) -> Result<&'a (Bvid, Bounds<Pixels>)> {
    Ok(rows
        .iter()
        .find(|(_, row)| scroll.bounds().contains(&row.center()))
        .ok_or_else(|| io::Error::other("没有可见的推荐项"))?)
}

async fn open(
    main: &WeakEntity<MainView>,
    (target, bounds): &(Bvid, Bounds<Pixels>),
    theater: bool,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    click(bounds.center(), cx)?;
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
    (id, bounds): &(Bvid, Bounds<Pixels>),
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let secondary = cx.update(|_, cx| gpui::Modifiers::secondary_key(cx))?;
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

async fn pointer(
    detail: &Detail,
    row: &Bounds<Pixels>,
    scroll: &ScrollHandle,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let position = row.center();
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }),
            cx,
        );
    })?;
    compare(detail, "hover", cx).await?;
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
            compare(detail, "context-menu", cx).await?;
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
    println!("已验证悬停、右键菜单、Escape 焦点恢复、滚轮与触控板");
    Ok(())
}

async fn block_creator(detail: &Detail, rows: &Rows, cx: &mut AsyncWindowContext) -> Result<()> {
    let (id, bounds) = visible(rows, &scroll(detail, cx)?)?;
    let (creator, expected) = detail
        .read_with(cx, |view, cx| {
            let cards = view.sampled_related(cx).0;
            let creator = cards.iter().find(|card| card.bvid == *id)?.owner_id?;
            let expected = cards
                .iter()
                .filter(|card| card.owner_id != Some(creator))
                .map(|card| card.bvid.clone())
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
        let first = capture(detail, false, cx).await?[0].1;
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

async fn theater(
    main: &WeakEntity<MainView>,
    detail: &Detail,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    detail.update_in(cx, |view, window, cx| window.focus(view.keyboard_focus(), cx))?;
    frame(cx).await?;
    key("t", cx)?;
    frame(cx).await?;
    if !detail.update_in(cx, |view, window, _| view.is_theater(window))? {
        return Err(io::Error::other("未进入影院模式").into());
    }
    key("b", cx)?;
    settle(cx).await?;
    let tab = cx
        .update(|_, cx| cx.global::<RelatedRows>().player_tab)?
        .ok_or_else(|| io::Error::other("未发现播放器侧栏推荐标签"))?;
    click(tab.center(), cx)?;
    settle(cx).await?;
    let drawer = compare(detail, "player-sidebar", cx).await?;
    open(main, visible(&drawer, &scroll(detail, cx)?)?, true, cx).await?;
    println!("已验证推荐跳转保持影院模式");
    Ok(())
}

async fn capture(detail: &Detail, reference: bool, cx: &mut AsyncWindowContext) -> Result<Rows> {
    detail.update_in(cx, |_, _, cx| {
        cx.set_global(RelatedRows { reference, ..Default::default() });
        cx.notify();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        let (count, sample) = detail.read_with(cx, |view, cx| {
            (view.sampled_related(cx).0.len(), cx.global::<RelatedRows>().clone())
        })?;
        if count >= 2 && sample.rows.len() == count {
            if sample.mounted == reference {
                return Err(io::Error::other(if reference {
                    "未渲染旧版推荐行"
                } else {
                    "未渲染 NSH 推荐行"
                })
                .into());
            }
            return Ok(sample.rows);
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
        let scroll = scroll(detail, cx)?;
        let area = scroll.bounds();
        visible(&before, &scroll)?;
        let old = screenshot(area, name, "gpui", cx).await?;
        let after = capture(detail, false, cx).await?;
        if before != after {
            return Err(io::Error::other(format!("{name} 迁移前后推荐项或逐行位置不同")).into());
        }
        let Some(old) = old else {
            println!("已验证 {name} 的 {} 行布局相同，未截图", after.len());
            return Ok(after);
        };
        let new = screenshot(area, name, "nsh", cx).await?;
        if new.as_ref() == Some(&old) {
            println!(
                "已验证 {name} 的 {} 行布局和 {} × {} 像素完全相同",
                after.len(),
                old.width(),
                old.height()
            );
            return Ok(after);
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
