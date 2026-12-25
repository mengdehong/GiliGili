use std::{io, time::Instant};
use app_core::links::LinkTarget;
use gpui::{Bounds, Pixels, MouseButton, ScrollHandle, point, px};
use super::{MainView, Route, click, click_button, key, playlist_frame as frame};
use gpui_kit::{AsyncWindowContext, Result, WeakEntity};
use ui_kit::gallery::probe::Item;

pub(super) fn signed_in_browsing(cx: &mut AsyncWindowContext) -> Result<()> {
    let signed_in = cx.update(|_, cx| {
        let api = ui_core::services::application(cx);
        ui_core::feed::BrowseIdentity::recommendations(cx)
            .reader(&api)
            .is_ok_and(|reader| reader.uid().is_some())
    })?;
    if !signed_in {
        return Err(io::Error::other("浏览未使用真实推荐账号").into());
    }
    cx.update(|_, cx| {
        cx.global::<ui_core::services::LocalHistory>()
            .update_player_options(|options| options.autoplay = false)
    })?
    .map_err(io::Error::other)?;
    Ok(())
}

pub(super) fn cover(item: &Item<LinkTarget>) -> Result<Bounds<Pixels>> {
    item.bounds
        .get(1)
        .copied()
        .filter(|b| b.size.width > px(80.) && b.size.height > px(60.))
        .ok_or_else(|| io::Error::other("没有找到视频卡片封面").into())
}

pub(super) fn visible_video<'a>(
    items: &'a [Item<LinkTarget>],
    scroll: &ScrollHandle,
) -> Result<&'a Item<LinkTarget>> {
    items
        .iter()
        .find(|item| {
            matches!(item.target, LinkTarget::Video(_))
                && cover(item).is_ok_and(|area| scroll.bounds().contains(&area.center()))
        })
        .ok_or_else(|| io::Error::other("未找到可点击的视频卡片").into())
}

pub(super) async fn open_and_return(
    main: &WeakEntity<MainView>,
    item: &Item<LinkTarget>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    visit_video(main, &item.target, cover(item)?.center(), cx).await
}

pub(super) async fn visit_video(
    main: &WeakEntity<MainView>,
    target: &LinkTarget,
    position: gpui::Point<Pixels>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    click(position, cx)?;
    frame(cx).await?;
    let opened = main.update_in(cx, |main, window, cx| {
        let (LinkTarget::Video(link), Route::Detail { view, .. }) = (target, main.history.current())
        else {
            return false;
        };
        let correct = view.read(cx).sampled_video() == Some(&link.id);
        main.travel(-1, window, cx);
        correct
    })?;
    if !opened {
        return Err(io::Error::other("卡片打开了错误的视频").into());
    }
    settle(cx).await
}

pub(super) fn active<T>(items: &[Item<T>]) -> Result<&Item<T>> {
    let mut selected = items.iter().filter(|item| item.selected);
    let item = selected.next().ok_or_else(|| io::Error::other("网格缺少键盘选中项"))?;
    if selected.next().is_some() {
        return Err(io::Error::other("网格同时选中多项").into());
    }
    Ok(item)
}

#[derive(PartialEq)]
pub(super) struct Layout<T> {
    pub area: Bounds<Pixels>,
    pub action: Option<Bounds<Pixels>>,
    pub items: Vec<T>,
}

pub(super) async fn compare<T: PartialEq>(
    name: &str,
    cx: &mut AsyncWindowContext,
    capture: impl AsyncFn(bool, &mut AsyncWindowContext) -> Result<Layout<T>>,
) -> Result<Vec<T>> {
    for _ in 0..5 {
        let before = capture(true, cx).await?;
        let area = before.area;
        let old = screenshot(area, name, "gpui", cx).await?;
        let after = capture(false, cx).await?;
        if before != after {
            if old.is_some() {
                screenshot(after.area, name, "nsh", cx).await?;
            }
            return Err(io::Error::other(format!("{name} 迁移前后内容目标、操作区或布局不同")).into());
        }
        let Some(old) = old else {
            println!("已验证 {name} 的 {} 项布局相同，未截图", after.items.len());
            return Ok(after.items);
        };
        let new = screenshot(area, name, "nsh", cx).await?;
        if new.as_ref() == Some(&old) {
            println!(
                "已验证 {name} 的 {} 项布局和 {} × {} 像素完全相同",
                after.items.len(),
                old.width(),
                old.height()
            );
            return Ok(after.items);
        }
        capture(true, cx).await?;
        if screenshot(area, name, "gpui", cx).await?.as_ref() == Some(&old) {
            let changed = new
                .iter()
                .flat_map(|image| image.pixels())
                .zip(old.pixels())
                .filter(|(a, b)| a != b)
                .count();
            return Err(io::Error::other(format!("{name} 区域有 {changed} 个像素不同")).into());
        }
    }
    Err(io::Error::other(format!("{name} 原始画面一直变化，无法对比")).into())
}

pub(super) async fn settle(cx: &mut AsyncWindowContext) -> Result<()> {
    let start = Instant::now();
    while start.elapsed() < ui_kit::ui::motion::SIDEBAR {
        frame(cx).await?;
    }
    frame(cx).await
}

pub(super) async fn covers(cx: &mut AsyncWindowContext) -> Result<()> {
    cx.update(|window, cx| {
        ui_kit::ui::take_painted_covers(cx);
        window.refresh();
    })?;
    let start = Instant::now();
    loop {
        frame(cx).await?;
        let count = cx.update(|_, cx| ui_kit::ui::take_painted_covers(cx).len())?;
        if count > 0 {
            println!("已确认 {count} 个封面完成绘制");
            return settle(cx).await;
        }
        if start.elapsed() > std::time::Duration::from_secs(15) {
            return Err(io::Error::other("可见封面未完成绘制").into());
        }
    }
}

pub(super) async fn wallpaper(
    main: &gpui_kit::WeakEntity<super::MainView>,
    cx: &mut AsyncWindowContext,
) -> Result<tempfile::NamedTempFile> {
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
            settings.theme.set_mode(ui_core::preferences::AppearanceMode::Dark);
            settings.wallpaper.path = Some(background.path().to_owned());
        });
        main.settings_view(window, cx);
    })?;
    let start = Instant::now();
    while !main.read_with(cx, |main, cx| {
        main.settings_panel
            .view()
            .is_some_and(|view| view.read(cx).wallpaper(cx).is_some())
    })? {
        if start.elapsed() > std::time::Duration::from_secs(4) {
            return Err(io::Error::other("壁纸主题未生效").into());
        }
        frame(cx).await?;
    }
    Ok(background)
}

pub(super) fn hover(position: gpui::Point<Pixels>, cx: &mut AsyncWindowContext) -> Result<()> {
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }),
            cx,
        );
    })
}

pub(super) async fn context_menu<T: PartialEq>(
    position: gpui::Point<Pixels>,
    name: &str,
    cx: &mut AsyncWindowContext,
    capture: impl AsyncFn(bool, &mut AsyncWindowContext) -> Result<Layout<T>>,
) -> Result<()> {
    menu(position, MouseButton::Right, name, cx, capture).await
}

pub(super) async fn menu<T: PartialEq>(
    position: gpui::Point<Pixels>,
    button: MouseButton,
    name: &str,
    cx: &mut AsyncWindowContext,
    capture: impl AsyncFn(bool, &mut AsyncWindowContext) -> Result<Layout<T>>,
) -> Result<()> {
    let focus = cx.update(|window, cx| window.focused(cx))?;
    let mut original = None;
    for reference in [true, false] {
        let layout = capture(reference, cx).await?;
        cx.update(|window, cx| match &focus {
            Some(focus) => window.focus(focus, cx),
            None => window.blur(cx),
        })?;
        let kind = if reference { "gpui" } else { "nsh" };
        let (pixels, restored) =
            menu_snapshot(position, button, layout.area, name, kind, &focus, cx).await?;
        if reference {
            original = Some((layout, pixels, restored));
        } else if let Some((before, old, focus)) = original.take() {
            if before != layout || old != pixels {
                return Err(io::Error::other(format!("{name} 打开时的布局或画面不同")).into());
            }
            if focus != restored {
                return Err(io::Error::other("Escape 关闭菜单后焦点落点与迁移前不同").into());
            }
            println!("已验证 {name} 的布局、菜单和 Escape 焦点恢复");
        }
    }
    Ok(())
}

pub(super) async fn menu_snapshot(
    position: gpui::Point<Pixels>,
    button: MouseButton,
    area: Bounds<Pixels>,
    name: &str,
    kind: &str,
    focus: &Option<gpui::FocusHandle>,
    cx: &mut AsyncWindowContext,
) -> Result<(Option<image::RgbaImage>, Option<gpui::FocusHandle>)> {
    click_button(position, button, cx)?;
    settle(cx).await?;
    let menu = cx.update(|window, cx| window.focused(cx))?;
    if menu.is_none()
        || menu == *focus
        || !cx.update(|window, _| window.context_stack().iter().any(|c| c.contains("PopupMenu")))?
    {
        return Err(io::Error::other(format!("{name} 未打开菜单")).into());
    }
    let pixels = screenshot(area, name, kind, cx).await?;
    if cx.update(|window, cx| window.focused(cx))? != menu {
        return Err(io::Error::other("截图期间菜单丢失焦点").into());
    }
    key("escape", cx)?;
    settle(cx).await?;
    let restored = cx.update(|window, cx| window.focused(cx))?;
    if restored == menu || restored.is_none() {
        return Err(io::Error::other("Escape 未关闭菜单并恢复焦点").into());
    }
    Ok((pixels, restored))
}

pub(super) async fn nsh(area: Bounds<Pixels>, name: &str, cx: &mut AsyncWindowContext) -> Result<()> {
    if let Some(shot) = screenshot(area, name, "nsh", cx).await? {
        println!("已验证 {name} 的 NSH 布局并截图 {} × {}", shot.width(), shot.height());
    } else {
        println!("已验证 {name} 的 NSH 布局，未截图");
    }
    Ok(())
}

pub(super) fn visible_rail_item<'a, T>(
    items: &'a [Item<T>],
    scroll: &ScrollHandle,
) -> Result<(&'a Item<T>, gpui::Point<Pixels>)> {
    items
        .iter()
        .find_map(|item| {
            let cover = item.bounds.first()?;
            let center = cover.center();
            (cover.size.width > px(80.) && scroll.bounds().contains(&center)).then_some((item, center))
        })
        .ok_or_else(|| io::Error::other("未找到可点击的横向卡片").into())
}

pub(super) async fn scroll_rail(
    scroll: &ScrollHandle,
    center: gpui::Point<Pixels>,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    if scroll.max_offset().x > px(0.) {
        for (source, delta) in [
            (gpui::ScrollSource::Wheel, point(px(0.), px(-64.))),
            (gpui::ScrollSource::Trackpad, point(px(-80.), px(0.))),
        ] {
            let before = scroll.offset().x;
            cx.update(|window, cx| {
                window.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: center,
                        delta: gpui::ScrollDelta::Pixels(delta),
                        source,
                        ..Default::default()
                    }),
                    cx,
                );
            })?;
            settle(cx).await?;
            if scroll.offset().x >= before {
                return Err(io::Error::other(format!("横向列表未响应 {source:?}")).into());
            }
        }
    }
    Ok(())
}

pub(super) async fn scroll_list(
    scroll: &ScrollHandle,
    position: gpui::Point<Pixels>,
    cx: &mut AsyncWindowContext,
) -> Result<[(Pixels, Pixels); 2]> {
    let mut distances = [(px(0.), px(0.)); 2];
    for (distance, (source, delta)) in distances.iter_mut().zip([
        (gpui::ScrollSource::Wheel, gpui::ScrollDelta::Lines(point(0., -3.))),
        (
            gpui::ScrollSource::Trackpad,
            gpui::ScrollDelta::Pixels(point(px(0.), px(-46.))),
        ),
    ]) {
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
        let immediate = before - scroll.offset().y;
        let start = Instant::now();
        let mut stable = 0;
        while stable < 3 {
            let previous = scroll.offset().y;
            frame(cx).await?;
            stable = if previous == scroll.offset().y {
                stable + 1
            } else {
                0
            };
            if start.elapsed() > std::time::Duration::from_secs(2) {
                return Err(io::Error::other(format!("推荐列表滚动未停止 {source:?}")).into());
            }
        }
        if scroll.offset().y >= before {
            return Err(io::Error::other(format!("推荐列表未响应滚动 {source:?}")).into());
        }
        *distance = (immediate, before - scroll.offset().y);
    }
    Ok(distances)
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
                return Err(io::Error::other("截图为空或范围不完整").into());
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
fn x11_window(cx: &mut AsyncWindowContext) -> Result<Option<u32>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    cx.update(|window, _| -> Result<Option<u32>> {
        match HasWindowHandle::window_handle(window)?.as_raw() {
            RawWindowHandle::Xcb(handle) => Ok(Some(handle.window.get())),
            RawWindowHandle::Wayland(_) => Ok(None),
            _ => Err(io::Error::other("截图需要 X11 或无头 Weston").into()),
        }
    })?
}

#[cfg(target_os = "linux")]
pub(super) async fn focus_xvfb(cx: &mut AsyncWindowContext) -> Result<()> {
    if std::env::var_os("GILIGILI_TEST_XVFB").is_none() {
        return Ok(());
    }
    let Some(id) = x11_window(cx)? else {
        return Ok(());
    };
    cx.background_executor()
        .spawn(async move {
            use x11rb::protocol::xproto::{ConnectionExt, InputFocus};
            let (connection, _) = x11rb::connect(None)?;
            connection
                .set_input_focus(InputFocus::PARENT, id, x11rb::CURRENT_TIME)?
                .check()?;
            Ok(())
        })
        .await
}

#[cfg(target_os = "linux")]
async fn capture_pixels(
    [x, y, w, h]: [u32; 4],
    cx: &mut AsyncWindowContext,
) -> Result<image::RgbaImage> {
    cx.update(|window, _| window.refresh())?;
    let xid = x11_window(cx)?;
    cx.background_executor()
        .timer(std::time::Duration::from_millis(100))
        .await;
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
