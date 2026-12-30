use super::{
    AsyncWindowContext, Detail, Duration, Instant, MainView, PathBuf, Phase, Route, VideoId, VideoLink,
    WeakEntity, check_controls, current, draw_frame, io, key, open_file,
};

#[derive(Debug, Clone, Copy)]
struct Progress {
    position: Duration,
    frames: usize,
    fullscreen: bool,
    revision: u64,
    duration: f64,
}

async fn playing(
    detail: &Detail,
    step: &str,
    cx: &mut AsyncWindowContext,
    ready: impl Fn(Progress) -> bool,
) -> gpui_kit::Result<Progress> {
    let start = Instant::now();
    loop {
        draw_frame(cx).await?;
        let sample = detail.update_in(cx, |view, window, _| {
            let status = view.sample_status()?;
            if window.is_fullscreen_transitioning() {
                return None;
            }
            (status.phase == Phase::Playing).then_some(Progress {
                position: status.confirmed_position?,
                frames: view.sampled_frames(),
                fullscreen: view.is_player_fullscreen(window),
                revision: status.seek_revision,
                duration: status.duration,
            })
        })?;
        if let Some(p) = sample
            && p.frames > 0
            && ready(p)
        {
            println!("{step}，位置 {:?}，收到 {} 帧", p.position, p.frames);
            return Ok(p);
        }
        if start.elapsed() > Duration::from_secs(5) {
            return Err(io::Error::other(format!("{step}超时，播放状态 {sample:?}")).into());
        }
    }
}

fn stopped(detail: &Detail, cx: &mut AsyncWindowContext) -> gpui_kit::Result<()> {
    if let Some(view) = detail.upgrade()
        && view.read_with(cx, |view, _| view.player_running())
    {
        return Err(io::Error::other("离开页面后旧播放器仍在运行").into());
    }
    Ok(())
}

pub(super) async fn run(
    main: WeakEntity<MainView>,
    first: PathBuf,
    second: PathBuf,
    cx: &mut AsyncWindowContext,
) -> gpui_kit::Result<()> {
    home(&main, cx).await?;
    search(&main, cx).await?;
    let a = open_file(&main, first, cx)?;
    let start = check_controls(&a, cx).await?;
    let jump = Duration::from_secs(media_core::playback::SEEK_SECONDS as u64);
    key("right", cx)?;
    let mut last = playing(&a, "快进", cx, |p| {
        p.revision > 0 && p.position.abs_diff(start + jump) < Duration::from_millis(600)
    })
    .await?;
    for (shortcut, step, fullscreen) in [("f", "进入全屏", true), ("escape", "退出全屏", false)]
    {
        key(shortcut, cx)?;
        last = playing(&a, step, cx, |p| {
            p.fullscreen == fullscreen && p.position > last.position && p.frames > last.frames
        })
        .await?;
    }
    let b = open_file(&main, second, cx)?;
    playing(&b, "切换到 B", cx, |p| {
        p.frames >= 2 && p.position.as_secs() < 2 && (p.duration - 10.).abs() < 0.1
    })
    .await?;
    stopped(&a, cx)?;
    main.update_in(cx, |main, window, cx| main.travel(-1, window, cx))?;
    let restored = current(&main, cx)?;
    let resumed = playing(&restored, "返回续播 A", cx, |p| {
        p.frames >= 2
            && (p.duration - 20.).abs() < 0.1
            && p.position.abs_diff(last.position) < Duration::from_secs(1)
    })
    .await?;
    stopped(&b, cx)?;
    key("left", cx)?;
    playing(&restored, "回退", cx, |p| {
        p.revision > resumed.revision
            && p.position.abs_diff(resumed.position.saturating_sub(jump)) < Duration::from_millis(600)
    })
    .await?;
    super::check_detach(&main, &restored, cx).await
}

#[derive(Default)]
struct Covers(Vec<(VideoId, gpui::Bounds<gpui::Pixels>)>);
impl gpui::Global for Covers {}

pub(crate) fn track_cover(element: gpui::Div, target: &app_core::feed::CardTarget) -> gpui::Div {
    let app_core::feed::CardTarget::Video(id) = target else {
        return element;
    };
    let id = id.clone();
    element.on_children_prepainted(move |bounds, _, cx| {
        if let Some(cover) = bounds.first()
            && cx.has_global::<Covers>()
        {
            cx.global_mut::<Covers>().0.push((id.clone(), *cover));
        }
    })
}

async fn home(main: &WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> gpui_kit::Result<()> {
    use gpui::px;
    let deadline = Instant::now() + Duration::from_secs(5);
    cx.update(|_, cx| cx.set_global(Covers::default()))?;
    let (visit, offset, id, position, hovered, pointer) = loop {
        draw_frame(cx).await?;
        let card = main.update_in(cx, |main, _, cx| {
            let page = main.current_page()?;
            let bounds = page.scroll.bounds();
            if page.scroll.max_offset().y < px(240.) {
                return None;
            }
            if page.scroll.offset().y == px(0.) {
                cx.global_mut::<Covers>().0.clear();
                page.scroll.set_offset(gpui::point(px(0.), px(-240.)));
                cx.notify();
                return None;
            }
            let mut visible = cx.global::<Covers>().0.iter().filter_map(|(id, cover)| {
                let area = cover.intersect(&bounds);
                (area.size.width >= px(80.) && area.size.height >= px(80.)).then(|| (id, area.center()))
            });
            let (id, pos) = visible.next()?;
            let (hovered, pointer) = visible.find(|(other, p)| *other != id && p.y > pos.y)?;
            Some((
                main.history.current_visit_id(),
                page.scroll.offset(),
                id.clone(),
                pos,
                hovered.clone(),
                pointer,
            ))
        })?;
        if let Some(card) = card {
            break card;
        }
        if Instant::now() > deadline {
            return Err(io::Error::other("首页未显示测试卡片").into());
        }
    };
    cx.update(|_, cx| cx.remove_global::<Covers>())?;
    super::click(position, cx)?;
    draw_frame(cx).await?;
    main.update_in(cx, |main, window, cx| {
        let Route::Detail { view, .. } = main.history.current() else {
            return Err(io::Error::other(format!("点击 {position:?} 未进入视频页")));
        };
        if view.read(cx).sampled_video() != Some(&id) {
            return Err(io::Error::other(format!("点击 {position:?} 未打开 {id:?}")));
        }
        main.travel(-1, window, cx);
        Ok(())
    })??;
    draw_frame(cx).await?;
    main.update_in(cx, |main, _, _| {
        if main.history.current_visit_id() != visit
            || !main.current_page().is_some_and(|p| p.scroll.offset() == offset)
        {
            return Err(io::Error::other("首页滚动位置未恢复"));
        }
        Ok(())
    })??;
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: pointer,
                ..Default::default()
            }),
            cx,
        );
    })?;
    draw_frame(cx).await?;
    key("shift-enter", cx)?;
    let start = Instant::now();
    loop {
        draw_frame(cx).await?;
        if let Some(handle) =
            super::other_player(cx, |detail, _| detail.sampled_video() == Some(&hovered))?
        {
            cx.update(|_, cx| {
                handle.update(cx, |_, window, cx| crate::desktop::Desktop::close_window(window, cx))
            })??;
            break;
        }
        if start.elapsed() > Duration::from_secs(3) {
            return Err(io::Error::other(format!(
                "返回后 Shift+Enter 未在新窗口打开悬浮卡片 {hovered:?}"
            ))
            .into());
        }
    }
    if !main.read_with(cx, |view, _| {
        view.history.current_visit_id() == visit
            && view.current_page().is_some_and(|p| p.scroll.offset() == offset)
    })? {
        return Err(io::Error::other("新窗口打开后首页或滚动位置改变").into());
    }
    println!("首页点击 {id:?} 并返回，Shift+Enter 打开悬浮卡片 {hovered:?}，保留 {offset:?}");
    Ok(())
}

async fn search(main: &WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> gpui_kit::Result<()> {
    use ui_core::network::{Priority, ReadExecutor};
    use app_core::search::{SearchPage, SearchItem, SearchKind};
    use std::num::NonZeroU64;
    let (send, requests) = async_channel::bounded(1);
    let executor = cx.background_executor().clone();
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    let (back, forward) = if cfg!(target_os = "macos") {
        ("cmd-[", "cmd-]")
    } else {
        ("alt-left", "alt-right")
    };
    let (visit, offset, focus) = main.update_in(cx, |main, window, cx| {
        let page = main.current_page().ok_or_else(|| io::Error::other("搜索前未在首页"))?;
        Ok::<_, io::Error>((main.history.current_visit_id(), page.scroll.offset(), window.focused(cx)))
    })??;
    let at_origin = |main: &MainView| {
        main.history.current_visit_id() == visit
            && main.current_page().is_some_and(|page| page.scroll.offset() == offset)
    };
    key(find, cx)?;
    draw_frame(cx).await?;
    if !main.update_in(cx, |main, window, _| {
        at_origin(main)
            && main.active_prompt().is_some()
            && ui_core::shortcuts::has_context(window, "Input")
    })? {
        return Err(io::Error::other("打开搜索浮层后页面变化或输入框未获得焦点").into());
    }
    key("escape", cx)?;
    draw_frame(cx).await?;
    if !main.update_in(cx, |main, window, cx| {
        at_origin(main)
            && main.active_prompt().is_none()
            && (focus.is_none() || window.focused(cx) == focus)
    })? {
        return Err(io::Error::other("Esc 未关闭搜索浮层并恢复原页面、滚动位置与焦点").into());
    }
    cx.update(|_, cx| {
        cx.set_global(ui_search::SearchFixture(Box::new(move |term, _| {
            let (reply, rx) = async_channel::bounded(1);
            let _ = send.try_send((term.to_owned(), reply));
            executor.spawn_read(Priority::Interactive, async move {
                rx.recv()
                    .await
                    .map_err(|_| app_core::RequestError::Unavailable("测试请求已关闭".into()))
            })
        })));
    })?;
    key(find, cx)?;
    draw_frame(cx).await?;
    for letter in ["a", "l", "p", "h", "a"] {
        key(letter, cx)?;
    }
    key("enter", cx)?;
    draw_frame(cx).await?;
    let search = main.read_with(cx, |main, cx| {
        main.current_search()
            .filter(|search| {
                main.active_prompt().is_none()
                    && main.history.current_visit_id() != visit
                    && search.read(cx).keyword() == Some("alpha")
            })
            .cloned()
            .ok_or_else(|| io::Error::other("回车提交 alpha 后未关闭浮层并进入搜索结果页"))
    })??;
    let input = main
        .read_with(cx, |main, cx| {
            Some(main.search_bar.as_ref()?.prompt.read(cx).input_bounds(cx))
        })?
        .filter(|bounds| !bounds.is_empty())
        .ok_or_else(|| io::Error::other("搜索结果页未显示搜索框"))?;
    super::click(input.center(), cx)?;
    draw_frame(cx).await?;
    if !main.read_with(cx, |main, _| main.active_prompt().is_some())? {
        return Err(io::Error::other("点击结果页搜索框未打开浮层").into());
    }
    key(
        if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        },
        cx,
    )?;
    key("backspace", cx)?;
    draw_frame(cx).await?;
    key("escape", cx)?;
    draw_frame(cx).await?;
    if !main.read_with(cx, |main, cx| {
        main.active_prompt().is_none()
            && main.current_search() == Some(&search)
            && search.read(cx).keyword() == Some("alpha")
    })? {
        return Err(io::Error::other("取消搜索草稿后未保留已提交的搜索").into());
    }
    let mut pending = Vec::new();
    for (i, word) in ["alpha", "beta", "gamma"].into_iter().enumerate() {
        if i > 0 {
            cx.update(|window, cx| search.update(cx, |view, cx| view.search_text(word, window, cx)))?;
        }
        let (term, reply) = requests.try_recv()?;
        if term != word {
            return Err(io::Error::other("搜索请求关键词错误").into());
        }
        let item = SearchItem {
            target: app_core::links::LinkTarget::Video(VideoLink {
                id: VideoId::Av(NonZeroU64::MIN.saturating_add(i as u64)),
                part: None,
                start: None,
            }),
            title: format!("{term} 视频"),
            kind: SearchKind::Video(app_core::search::SearchVideo {
                author: None,
                duration: None,
                views: None,
                published: None,
            }),
            cover: None,
            uid: None,
        };
        pending.push((reply, SearchPage { items: vec![item], has_next: false }));
    }
    let latest = || io::Error::other("搜索结果未保留最后的关键词和卡片");
    let (reply, page) = pending.pop().ok_or_else(latest)?;
    reply.try_send(page).map_err(|_| latest())?;
    let valid = |cx: &mut AsyncWindowContext| {
        cx.update(|_, cx| {
            matches!(search.read(cx).completed_search(), Some(("gamma", [item])) if item.title == "gamma 视频")
        })
    };
    let start = Instant::now();
    while !valid(cx)? {
        if start.elapsed() > Duration::from_secs(3) {
            return Err(latest().into());
        }
        draw_frame(cx).await?;
    }
    for (reply, page) in pending.into_iter().rev() {
        let stale = reply.try_send(page);
        draw_frame(cx).await?;
        if stale.is_ok() || !valid(cx)? {
            return Err(latest().into());
        }
    }
    cx.update(|_, cx| cx.remove_global::<ui_search::SearchFixture>())?;
    for shortcut in ["enter", forward] {
        key(shortcut, cx)?;
        draw_frame(cx).await?;
        if !main.read_with(cx, |main, cx| {
            let Route::Detail { view, .. } = main.history.current() else {
                return false;
            };
            main.search_bar.is_none() && view.read(cx).playback_title() == "gamma 视频"
        })? {
            return Err(io::Error::other(format!("{shortcut} 打开搜索结果后未显示视频标题")).into());
        }
        key(back, cx)?;
        draw_frame(cx).await?;
        if !main.read_with(cx, |main, cx| {
            main.search_bar.is_some()
                && main.active_prompt().is_none()
                && main
                    .current_search()
                    .is_some_and(|view| matches!(view.read(cx).completed_search(), Some(("gamma", [_]))))
        })? {
            return Err(io::Error::other("从视频返回后未恢复搜索框和搜索结果").into());
        }
    }
    key(back, cx)?;
    draw_frame(cx).await?;
    if !main.read_with(cx, |main, _| at_origin(main) && main.active_prompt().is_none())? {
        return Err(io::Error::other("从搜索结果后退未恢复原页面与滚动位置").into());
    }
    println!("搜索浮层 Esc 恢复焦点，回车提交 alpha，连续搜索仅保留 gamma，后退恢复首页位置");
    Ok(())
}
