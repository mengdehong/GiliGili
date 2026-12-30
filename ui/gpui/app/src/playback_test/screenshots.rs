use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui_kit::{
    AsyncWindowContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Result, WeakEntity, component::WindowExt, point, px, size,
};
use gpui::PlatformInput;
use gpui_kit::prelude::*;
use platform::desktop::{Control, window_controls};
use serde_json::json;
use ui_core::navigation::{
    BrowseSubpage, Destination, FilmTab, HomeTab, Library, LiveTab, MineTab, Page, PgcMode,
    SettingsCategory, SettingsSection,
};

use super::{MainView, Route, VideoId, VideoLink, VideoOpen, click, draw_frame, key};
use crate::navigation::Subpage;

async fn settle(ms: u64, cx: &mut AsyncWindowContext) -> Result<()> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms) {
        draw_frame(cx).await?;
    }
    Ok(())
}

fn pointer(position: Point<Pixels>, cx: &mut AsyncWindowContext) -> Result<()> {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }),
            cx,
        );
    })?;
    Ok(())
}

fn leave(cx: &mut AsyncWindowContext) -> Result<()> {
    pointer(point(px(-1000.), px(-1000.)), cx)
}

fn target(label: &str, cx: &mut AsyncWindowContext) -> Result<Option<Control>> {
    Ok(cx.update(|window, _| {
        let size = window.viewport_size();
        window_controls(window).into_iter().find(|node| {
            let b = node.bounds;
            node.enabled
                && b.left() >= px(0.)
                && b.top() >= px(0.)
                && b.right() <= size.width
                && b.bottom() <= size.height
                && if label == "首张卡片" {
                    node.role == "AXButton" && b.size.width > px(100.) && b.size.height > px(120.)
                } else {
                    node.label == label
                }
        })
    })?)
}

fn covers_pending(window: &gpui::Window, controls: &[Control]) -> bool {
    let size = window.viewport_size();
    let scale = window.scale_factor();
    let images = &window.rendered_scene().polychrome_sprites;
    controls.iter().any(|node| {
        let b = node.bounds;
        if node.role != "AXButton"
            || b.size.width <= px(100.)
            || b.size.height <= px(120.)
            || b.left() < px(0.)
            || b.top() < px(0.)
            || b.right() > size.width
            || b.bottom() > size.height
        {
            return false;
        }
        let center = point(
            f32::from(b.center().x) * scale,
            f32::from(b.top() + b.size.height * 0.3) * scale,
        );
        !images.iter().any(|sprite| {
            let r = sprite.bounds;
            r.left().0 <= center.x
                && center.x <= r.right().0
                && r.top().0 <= center.y
                && center.y <= r.bottom().0
        })
    })
}

struct Album {
    profile: bool,
    signed_in: bool,
    fixed: bool,
    targets: Vec<String>,
    routes: Vec<String>,
    root: PathBuf,
    main: WeakEntity<MainView>,
}

impl Album {
    fn wants(&self, path: &str) -> bool {
        self.targets.is_empty() || self.targets.iter().any(|target| target == path)
    }

    fn visits(&self, path: &str) -> bool {
        self.wants(path) || self.routes.iter().any(|route| route == path)
    }

    fn wants_under(&self, prefix: &str) -> bool {
        self.targets.is_empty() || self.targets.iter().any(|target| target.starts_with(prefix))
    }

    async fn shot(&self, path: &str, ms: u64, cx: &mut AsyncWindowContext) -> Result<()> {
        if self.fixed && !path.ends_with("/悬停") && !path.ends_with("/按下") {
            leave(cx)?;
        }
        settle(ms, cx).await?;
        if !self.wants(path) {
            return Ok(());
        }
        if self.fixed && (path.starts_with("设置展开/") || path.ends_with("/切换后")) {
            settle(1250, cx).await?;
        }
        let active = self.main.read_with(cx, |main, cx| {
            main.account_view
                .read(cx)
                .snapshot()
                .ok()
                .and_then(|saved| saved.selected_account(app_core::accounts::Purpose::Main))
                .is_some()
        })?;
        if active != (self.signed_in || self.profile) {
            return Err(io::Error::other("实际登录状态与采集环境不一致").into());
        }
        let (image, nodes, scale, pending, paint) = cx.update(|window, _| {
            let image = window.render_to_image();
            let nodes = window_controls(window);
            let pending = covers_pending(window, &nodes);
            let scale = window.scale_factor();
            let paint = window.rendered_scene().quads.iter().filter_map(|q| {
                let b = q.bounds;
                if b.size.width.0 < 12. * scale || b.size.height.0 < 10. * scale { return None; }
                let r = q.corner_radii;
                let color = |c: gpui::Hsla| format!("#{:08X}", u32::from(c.to_rgb()));
                Some(json!({
                    "rect":[b.left().0,b.top().0,b.size.width.0,b.size.height.0],
                    "radius":([r.top_left.0,r.top_right.0,r.bottom_right.0,r.bottom_left.0].map(|v|v/scale)),
                    "fill":q.background.as_solid().map(color),
                    "stroke":color(q.border_color),
                    "border":q.border_widths.top.0/scale,
                }))
            }).collect::<Vec<_>>();
            (image, nodes, scale, pending, paint)
        })?;
        let image = image?;
        let (w, h) = image.dimensions();
        let home = dirs::home_dir();
        let controls = nodes
            .into_iter()
            .filter_map(|node| {
                let b = node.bounds;
                let rect =
                    [b.left(), b.top(), b.size.width, b.size.height].map(|p| f32::from(p) * scale);
                let [x, y, width, height] = rect;
                if x < 0.
                    || y < 0.
                    || width <= 0.
                    || height <= 0.
                    || x + width > w as f32
                    || y + height > h as f32
                    || node.role == "AXGroup"
                {
                    return None;
                }
                let label = match home.as_ref().and_then(|dir| dir.to_str()) {
                    Some(path) if !path.is_empty() => node.label.replace(path, "~"),
                    _ => node.label,
                };
                Some(json!({
                    "role": node.role.trim_start_matches("AX"),
                    "label": label,
                    "enabled": node.enabled,
                    "selected": node.selected,
                    "rect": rect
                }))
            })
            .collect::<Vec<_>>();
        let refreshing = self.main.read_with(cx, |main, cx| main.page_refreshing(cx))?;
        let frame = json!({"path": path, "fixed":self.fixed, "paint":paint, "signed_in":self.signed_in, "sample_account":self.profile, "refreshing": refreshing, "pending_covers": pending, "width": w, "height": h, "scale": scale, "controls": controls});
        let file = self.root.join(format!("{path}.png"));
        let index = self.root.join("frames.jsonl");
        cx.background_executor()
            .spawn(async move {
                fs::create_dir_all(file.parent().unwrap())?;
                image.save(file)?;
                let mut index = OpenOptions::new().append(true).create(true).open(index)?;
                writeln!(index, "{frame}")?;
                Result::<()>::Ok(())
            })
            .await?;
        println!("已截图 {path}");
        Ok(())
    }

    async fn page(&self, path: &str, cx: &mut AsyncWindowContext) -> Result<()> {
        if self.wait_for_content(cx).await? {
            self.shot(path, 200, cx).await
        } else {
            self.shot(&format!("{path} · 加载超时"), 0, cx).await
        }
    }

    async fn wait_for_content(&self, cx: &mut AsyncWindowContext) -> Result<bool> {
        let start = Instant::now();
        let mut changed = start;
        let mut images = 0;
        loop {
            draw_frame(cx).await?;
            let visible = cx.update(|window, _| window.rendered_scene().polychrome_sprites.len())?;
            if images != visible || self.main.read_with(cx, |main, cx| main.page_refreshing(cx))? {
                images = visible;
                changed = Instant::now();
            }
            if changed.elapsed() > Duration::from_millis(900) {
                if start.elapsed() > Duration::from_secs(9)
                    || !cx.update(|window, _| covers_pending(window, &window_controls(window)))?
                {
                    return Ok(true);
                }
                changed = Instant::now();
            }
            if start.elapsed() > Duration::from_secs(12) {
                return Ok(false);
            }
        }
    }

    async fn hover(&self, path: &str, label: &str, cx: &mut AsyncWindowContext) -> Result<()> {
        if !self.wants_under(path) {
            return Ok(());
        }
        if let Some(node) = target(label, cx)? {
            pointer(node.bounds.center(), cx)?;
            self.shot(&format!("{path}/悬停"), 160, cx).await?;
            leave(cx)?;
            settle(100, cx).await?;
        } else {
            eprintln!("未找到悬停目标 {path} / {label}");
        }
        Ok(())
    }

    async fn toggle(&self, path: &str, label: &str, cx: &mut AsyncWindowContext) -> Result<()> {
        if !self.wants_under(path) {
            return Ok(());
        }
        let Some(node) = target(label, cx)?.filter(|node| node.role == "AXCheckBox") else {
            eprintln!("未找到开关 {label}");
            return Ok(());
        };
        let position = node.bounds.center();
        pointer(position, cx)?;
        self.shot(&format!("{path}/悬停"), 150, cx).await?;
        let press = MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        };
        cx.update(|window, cx| window.dispatch_event(PlatformInput::MouseDown(press), cx))?;
        self.shot(&format!("{path}/按下"), 100, cx).await?;
        let release = MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        };
        cx.update(|window, cx| window.dispatch_event(PlatformInput::MouseUp(release), cx))?;
        leave(cx)?;
        settle(350, cx).await?;
        if let Some(next) = target(label, cx)?.filter(|next| next.selected != node.selected) {
            self.shot(&format!("{path}/切换后"), 100, cx).await?;
            click(next.bounds.center(), cx)?;
            leave(cx)?;
            settle(300, cx).await?;
        } else {
            eprintln!("未确认切换状态 {label}");
        }
        Ok(())
    }

    async fn popup(&self, path: &str, label: &str, cx: &mut AsyncWindowContext) -> Result<()> {
        if !self.wants(path) {
            return Ok(());
        }
        if let Some(node) = target(label, cx)? {
            click(node.bounds.center(), cx)?;
            leave(cx)?;
            if path == "菜单/评论表情" {
                self.page(path, cx).await?;
            } else {
                self.shot(path, 420, cx).await?;
            }
            key("escape", cx)?;
            settle(300, cx).await?;
        } else {
            eprintln!("未找到弹层入口 {label}");
        }
        Ok(())
    }

    async fn settings(&self, path: &str, cx: &mut AsyncWindowContext) -> Result<()> {
        self.shot(path, 550, cx).await?;
        if !self.wants_under(&format!("{path} · ")) {
            return Ok(());
        }
        let scroll = self
            .main
            .read_with(cx, |main, _| {
                main.current_settings_visit()
                    .map(|visit| visit.content_scroll().clone())
            })?
            .ok_or_else(|| io::Error::other(format!("未进入设置页 {path}")))?;
        let step = scroll.bounds().size.height * 0.85;
        let bottom = scroll.max_offset().y;
        let mut y = px(0.);
        let mut page = 1;
        while step > px(0.) && y < bottom {
            y = (y + step).min(bottom);
            page += 1;
            scroll.set_offset(point(px(0.), -y));
            cx.update(|window, _| window.refresh())?;
            self.shot(&format!("{path} · {page:02}"), 180, cx).await?;
        }
        if page > 1 {
            scroll.set_offset(Default::default());
            cx.update(|window, _| window.refresh())?;
            settle(200, cx).await?;
        }
        Ok(())
    }

    async fn account_menu(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        self.hover("交互/账号操作", "账号操作", cx).await?;
        self.popup("菜单/账号操作", "账号操作", cx).await?;
        if self.wants("账号/分场景指定账号")
            && let Some(node) = target("分场景指定账号", cx)?
        {
            click(node.bounds.center(), cx)?;
            leave(cx)?;
            self.shot("账号/分场景指定账号", 450, cx).await?;
            click(node.bounds.center(), cx)?;
            leave(cx)?;
            settle(250, cx).await?;
        }
        Ok(())
    }

    async fn profile(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        if self.wants_under("账号/") || self.wants("菜单/账号操作") || self.wants("交互/账号操作/悬停")
        {
            self.main.update_in(cx, |view, window, cx| {
                view.open_page(Page::Settings(SettingsSection::Accounts), window, cx)
            })?;
            self.shot("账号/离线账号", 850, cx).await?;
            self.account_menu(cx).await?;
        }
        if self.wants("动态/关注内容") {
            self.main
                .update_in(cx, |view, window, cx| view.navigate(Destination::Dynamics, window, cx))?;
            self.page("动态/关注内容", cx).await?;
        }
        if self.wants("消息/会话正文") {
            self.main
                .update_in(cx, |view, window, cx| view.navigate(Destination::Messages, window, cx))?;
            settle(650, cx).await?;
            self.main.update_in(cx, |main, window, cx| {
                if let Some(messages) = main.current_messages() {
                    messages.update(cx, |view, cx| view.sample_chat(window, cx))
                }
            })?;
            self.shot("消息/会话正文", 550, cx).await?;
        }
        Ok(())
    }

    async fn options(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        use SettingsSection::*;
        for category in SettingsCategory::ALL {
            let tabs = category.tabs();
            let single = [category.target(SettingsSection::default())];
            for &section in if tabs.is_empty() { &single[..] } else { tabs } {
                if !self.visits(&format!("设置/{}", section.label())) {
                    continue;
                }
                self.main.update_in(cx, |main, window, cx| {
                    main.open_page(Page::Settings(section), window, cx)
                })?;
                self.settings(&format!("设置/{}", section.label()), cx).await?;
                match section {
                    Accounts => {
                        if self.signed_in {
                            self.account_menu(cx).await?;
                        } else if self.fixed && self.wants("账号/登录二维码") {
                            let add = target("添加账号", cx)?
                                .ok_or_else(|| io::Error::other("未找到添加账号"))?;
                            click(add.bounds.center(), cx)?;
                            leave(cx)?;
                            self.shot("账号/登录二维码", 900, cx).await?;
                            cx.update(|window, cx| window.close_dialog(cx))?;
                            settle(350, cx).await?;
                        }
                        self.hover("交互/添加账号", "添加账号", cx).await?;
                        self.toggle("交互/未读提醒", "私信", cx).await?;
                    }
                    Appearance => {
                        self.hover("交互/主题分段", "跟随系统", cx).await?;
                        self.hover("交互/高度滑块", "顶部栏高度", cx).await?;
                        self.popup("设置展开/启动页列表", "默认启动页", cx).await?;
                    }
                    Playback => {
                        self.hover("交互/默认画质", "默认画质", cx).await?;
                        self.popup("设置展开/画质列表", "默认画质", cx).await?;
                    }
                    Danmaku => self.toggle("交互/弹幕类型", "显示滚动弹幕", cx).await?,
                    Content => {
                        self.toggle("交互/搜索记录", "记录搜索历史", cx).await?;
                        self.toggle("交互/评论信息", "显示评论 IP 属地", cx).await?;
                        self.popup("设置展开/评论折叠行数", "长评论", cx).await?;
                    }
                    General => {
                        self.hover("交互/复制信息", "复制信息", cx).await?;
                        self.hover("交互/检查更新", "检查更新", cx).await?;
                        self.hover("交互/仓库链接", "在 GitHub 上点 Star", cx).await?;
                        self.hover("交互/详情入口", "运行与错误日志", cx).await?;
                    }
                    Shortcuts => self.hover("交互/快捷键分类", "播放器", cx).await?,
                    NetworkData => self.popup("设置展开/目录操作", "目录操作", cx).await?,
                    Subtitles => self.toggle("交互/字幕拖拽", "允许拖拽字幕", cx).await?,
                }
            }
        }
        if !self.wants_under("设置搜索/") {
            return Ok(());
        }
        self.main
            .update_in(cx, |main, window, cx| main.focus_settings_search(window, cx))?;
        self.shot("设置搜索/输入焦点", 350, cx).await?;
        for (name, query) in [("匹配结果", "弹幕"), ("无匹配", "不存在的设置项")] {
            self.main.update_in(cx, |main, window, cx| {
                if let Some(visit) = main.current_settings_visit() {
                    visit.restore_search(query.into(), window, cx);
                    cx.notify();
                }
            })?;
            self.shot(&format!("设置搜索/{name}"), 450, cx).await?;
        }
        self.main
            .update_in(cx, |main, window, cx| main.close_settings_search(window, cx))?;
        Ok(())
    }

    async fn samples(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        use gpui_kit::{div, component::Sizable};
        use ui_kit::ui;
        if self.wants_under("控件样本/") {
            let focus = self.main.update_in(cx, |main, window, cx| {
                let palette = main.palette(window);
                let focus = cx.focus_handle().tab_stop(true);
                let button = focus.clone();
                window.open_dialog(cx, move |dialog, _, _| {
                    let badges = div().flex().gap_3().items_center().children(
                        [
                            ("已关注", None),
                            ("直播中", Some(palette.danger)),
                            ("主账号", Some(palette.author_badge)),
                            ("已完成", Some(palette.success)),
                            ("限时", Some(palette.warning)),
                        ]
                        .map(|(title, tone)| {
                            ui::badge(palette, title, tone, title == "主账号")
                                .id(title)
                                .role(gpui_kit::Role::Image)
                                .aria_label(title)
                        }),
                    );
                    dialog.centered().title("控件样本").width(px(520.)).child(badges).child(
                        div()
                            .flex()
                            .gap_3()
                            .items_center()
                            .child(
                                ui::submit_button("enabled", "发送回复", false)
                                    .small()
                                    .accessibility_label("可发送")
                                    .track_focus(&button),
                            )
                            .child(
                                ui::submit_button("disabled", "发送回复", true)
                                    .small()
                                    .accessibility_label("不可发送"),
                            ),
                    )
                });
                focus
            })?;
            self.shot("控件样本/默认", 500, cx).await?;
            key("tab", cx)?;
            cx.update(|window, cx| window.focus(&focus, cx))?;
            self.shot("控件样本/键盘焦点", 300, cx).await?;
            if let Some(node) = target("可发送", cx)? {
                let position = node.bounds.center();
                pointer(position, cx)?;
                self.shot("控件样本/悬停", 140, cx).await?;
                cx.update(|window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    )
                })?;
                self.shot("控件样本/按下", 110, cx).await?;
                cx.update(|window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    )
                })?;
            }
            leave(cx)?;
            cx.update(|window, cx| window.close_dialog(cx))?;
            settle(300, cx).await?;
        }
        if !self.wants("设置搜索/长文本") {
            return Ok(());
        }
        self.main.update_in(cx, |main, window, cx| {
            main.open_page(Page::Settings(SettingsSection::Shortcuts), window, cx)
        })?;
        self.main
            .update_in(cx, |main, window, cx| main.focus_settings_search(window, cx))?;
        self.main.update_in(cx, |main, window, cx| {
            if let Some(visit) = main.current_settings_visit() {
                visit.restore_search(
                    "播放器界面缩放、自定义快捷键与弹幕显示区域设置 · 长文本输入测试".into(),
                    window,
                    cx,
                );
                cx.notify();
            }
        })?;
        self.shot("设置搜索/长文本", 400, cx).await?;
        self.main
            .update_in(cx, |main, window, cx| main.close_settings_search(window, cx))?;
        Ok(())
    }

    async fn browse(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        for tab in HomeTab::ALL {
            if !self.visits(&format!("首页/{}", tab.label())) {
                continue;
            }
            self.main
                .update_in(cx, |main, window, cx| main.open_page(Page::Home(tab), window, cx))?;
            if tab == HomeTab::Popular && self.main.read_with(cx, |main, cx| main.page_refreshing(cx))? {
                cx.update(|window, cx| window.draw(cx).clear(cx))?;
                self.shot("首页/热门 · 加载中", 0, cx).await?;
            }
            self.page(&format!("首页/{}", tab.label()), cx).await?;
            if tab == HomeTab::Popular {
                self.hover("交互/视频卡片", "首张卡片", cx).await?;
                self.popup("菜单/视频卡片", "更多卡片操作", cx).await?;
            }
        }
        for (tab, name) in LiveTab::TABS
            .map(|(tab, name)| (BrowseSubpage::Live(tab), name))
            .into_iter()
            .chain(PgcMode::ANIME_TABS.map(|(tab, name)| (BrowseSubpage::Anime(tab), name)))
            .chain(
                FilmTab::tabs(FilmTab::DEFAULT_CATEGORY)
                    .map(|(tab, name)| (BrowseSubpage::Film(tab), name)),
            )
        {
            let target = tab.page();
            if !self.visits(&format!("{}/{name}", target.destination().label())) {
                continue;
            }
            self.main.update_in(cx, |main, window, cx| {
                main.open_page_with_subpage(target, Subpage::Browse(tab), window, cx)
            })?;
            self.page(&format!("{}/{name}", target.destination().label()), cx)
                .await?;
            if matches!(
                tab,
                BrowseSubpage::Live(LiveTab::Hot)
                    | BrowseSubpage::Anime(PgcMode::Cards(
                        crate::browse_nav::PgcCardList::Recommendations
                    ))
                    | BrowseSubpage::Film(FilmTab::Featured)
            ) {
                self.hover(&format!("交互/{}卡片", target.destination().label()), "首张卡片", cx)
                    .await?;
            }
        }
        if !self.wants_under("动态/") {
            return Ok(());
        }
        self.main
            .update_in(cx, |main, window, cx| main.navigate(Destination::Dynamics, window, cx))?;
        self.page(
            if self.signed_in {
                "动态/关注内容"
            } else {
                "动态/游客"
            },
            cx,
        )
        .await
    }

    async fn search(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        if self.fixed {
            use ui_core::network::{Priority, ReadExecutor};
            use app_core::search::{SearchItem, SearchKind, SearchPage, SearchVideo};
            cx.update(|_, cx| {
                let executor = cx.background_executor().clone();
                cx.set_global(ui_search::SearchFixture(Box::new(move |_, category| {
                    executor.spawn_read(Priority::Interactive, async move {
                        let items = (1..=16)
                            .filter_map(std::num::NonZeroU64::new)
                            .map(|id| {
                                use app_core::{
                                    pgc_browse::BrowseKind,
                                    search::{Category, SearchLive, SearchSeason, SearchUser},
                                };
                                let (kind, title, url) = match category {
                                    Category::All => (
                                        SearchKind::Video(SearchVideo {
                                            author: Some("星空读书会".into()),
                                            duration: Some(Duration::from_secs(630)),
                                            views: Some(12468),
                                            published: None,
                                        }),
                                        format!("三体 · 阅读与讨论 第 {id:02} 集"),
                                        None,
                                    ),
                                    Category::Film | Category::Bangumi => {
                                        let film = category == Category::Film;
                                        (
                                            SearchKind::Season(SearchSeason {
                                                category: if film {
                                                    BrowseKind::Film
                                                } else {
                                                    BrowseKind::Anime
                                                },
                                                kind: Some(if film { "纪录片" } else { "动画" }.into()),
                                                episodes: Some("全 12 集".into()),
                                                synopsis: Some(
                                                    "从山海走向星辰，探索遥远的宇宙。".into(),
                                                ),
                                                score: Some(9.2),
                                                year: Some(2024),
                                            }),
                                            format!("三体 · 宇宙观测 {id:02}"),
                                            Some(format!(
                                                "https://www.bilibili.com/bangumi/play/ss{id}"
                                            )),
                                        )
                                    }
                                    Category::Live => (
                                        SearchKind::Live(SearchLive {
                                            room: id,
                                            is_live: Some(true),
                                            viewers: Some(1250),
                                            author: Some("星空读书会".into()),
                                            category: Some("知识".into()),
                                        }),
                                        format!("三体共读 · 第 {id:02} 期"),
                                        Some(format!("https://live.bilibili.com/{id}")),
                                    ),
                                    Category::User => (
                                        SearchKind::User(SearchUser {
                                            followers: Some(15600),
                                            videos: Some(128),
                                            bio: Some("分享星空摄影和读书笔记".into()),
                                        }),
                                        format!("三体观测员 {id:02}"),
                                        Some(format!("https://space.bilibili.com/{id}")),
                                    ),
                                    Category::Article => (
                                        SearchKind::Article {
                                            subtitle: "星空读书会 · 1.2 万阅读".into(),
                                        },
                                        format!("三体阅读笔记 · 第 {id:02} 篇"),
                                        Some(format!("https://www.bilibili.com/read/cv{id}")),
                                    ),
                                };
                                let target = url
                                    .map(|url| app_core::links::LinkTarget::Page(url.parse().unwrap()))
                                    .unwrap_or(app_core::links::LinkTarget::Video(VideoLink {
                                        id: VideoId::Av(id),
                                        part: None,
                                        start: None,
                                    }));
                                SearchItem {
                                    title,
                                    kind,
                                    target,
                                    cover: Some(format!("https://i0.hdslb.com/bfs/archive/{id}.jpg")),
                                    uid: Some(id),
                                }
                            })
                            .collect();
                        Ok(SearchPage { items, has_next: false })
                    })
                })));
            })?;
        }
        if self.wants("搜索/发现") {
            self.main
                .update_in(cx, |main, window, cx| main.navigate(Destination::Home, window, cx))?;
            draw_frame(cx).await?;
            self.main
                .update_in(cx, |main, window, cx| main.open_search(window, cx))?;
            settle(1800, cx).await?;
            self.page("搜索/发现", cx).await?;
            if self.targets.len() == 1 {
                return Ok(());
            }
        }
        self.main.update_in(cx, |main, window, cx| {
            main.search_text("三体", window, cx);
            if main.current_search().is_none() {
                return Err(io::Error::other("提交关键词后未进入搜索页"));
            }
            Ok(())
        })??;
        for category in app_core::search::Category::ALL {
            if !self.visits(&format!("搜索/{}", category.label())) {
                continue;
            }
            self.main.update_in(cx, |main, window, cx| {
                main.open_subpage(Subpage::Search(category), window, cx)
            })?;
            self.page(&format!("搜索/{}", category.label()), cx).await?;
            if category == app_core::search::Category::All {
                self.popup("菜单/搜索时长", "视频时长 · 全部时长", cx).await?;
                self.popup("菜单/搜索排序", "排序 · 默认排序", cx).await?;
            }
        }
        Ok(())
    }

    async fn library(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        cx.update(|_, cx| crate::downloads::start(cx))?;
        if !self.signed_in && self.wants("消息/收件箱") {
            self.main
                .update_in(cx, |main, window, cx| main.navigate(Destination::Messages, window, cx))?;
            self.page("消息/收件箱", cx).await?;
        }
        for tab in [
            MineTab::Media,
            MineTab::Profile,
            MineTab::Connections,
            MineTab::Blacklist,
        ]
        .into_iter()
        .chain(Library::ALL.map(MineTab::Library))
        {
            if !self.visits(&format!("我的/{}", tab.label())) {
                continue;
            }
            self.main
                .update_in(cx, |main, window, cx| main.open_page(Page::Mine(tab), window, cx))?;
            self.page(&format!("我的/{}", tab.label()), cx).await?;
        }
        Ok(())
    }

    async fn comments(&self, cx: &mut AsyncWindowContext) -> Result<Option<gpui_kit::ScrollHandle>> {
        let start = Instant::now();
        loop {
            draw_frame(cx).await?;
            let scroll = self.main.read_with(cx, |main, cx| match main.history.current() {
                Route::Detail { view, .. } => view.read(cx).sampled_comments(cx),
                _ => None,
            })?;
            if scroll.is_some() || start.elapsed() > Duration::from_secs(10) {
                return Ok(scroll);
            }
        }
    }

    async fn media(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        let detail = super::open_file(
            &self.main,
            PathBuf::from(std::env::var("GILIGILI_SCREENSHOT_VIDEO")?),
            cx,
        )?;
        let start = Instant::now();
        while !detail.read_with(cx, |view, _| {
            view.sampled_frames() > 5
                && view.sample_status().is_some_and(|status| {
                    status.phase == media_core::playback::Phase::Playing && status.position > 1.
                })
        })? {
            if start.elapsed() > Duration::from_secs(12) {
                return Err(io::Error::other("本地视频未交帧").into());
            }
            draw_frame(cx).await?;
        }
        self.shot("播放/实际播放帧", 120, cx).await?;
        if self.wants("播放/系统全屏") {
            for entering in [true, false] {
                detail.update_in(cx, |view, window, cx| view.toggle_fullscreen(window, cx))?;
                let start = Instant::now();
                while !cx.update(|window, _| {
                    !window.is_fullscreen_transitioning() && window.is_fullscreen() == entering
                })? {
                    if start.elapsed() > Duration::from_secs(8) {
                        return Err(io::Error::other("未完成系统全屏切换").into());
                    }
                    draw_frame(cx).await?;
                }
                if entering {
                    self.shot("播放/系统全屏", 300, cx).await?;
                }
            }
        }
        if self.wants("播放/画中画") || self.wants("播放/画中画/悬停") {
            let start = Instant::now();
            let handle = loop {
                if let Some(handle) =
                    detail.update_in(cx, |view, window, cx| view.sample_pip(window, cx))?
                {
                    break handle;
                }
                if start.elapsed() > Duration::from_secs(6) {
                    return Err(io::Error::other("未进入画中画").into());
                }
                draw_frame(cx).await?;
            };
            let mut mini =
                cx.update(|_, cx| handle.update(cx, |_, window, cx| window.to_async(cx)))??;
            self.shot("播放/画中画", 700, &mut mini).await?;
            let center = mini.update(|window, _| window.viewport_size() / 2.)?;
            pointer(point(center.width, center.height), &mut mini)?;
            self.shot("播放/画中画/悬停", 180, &mut mini).await?;
        }
        Ok(())
    }

    async fn player(&self, cx: &mut AsyncWindowContext) -> Result<()> {
        cx.update(|_, cx| {
            cx.global::<ui_core::services::LocalHistory>()
                .update_player_options(|options| options.autoplay = false)
        })?
        .map_err(io::Error::other)?;
        if self.visits("播放/番剧") {
            let season = app_core::pgc::SeasonLink::Season("26281".parse()?);
            self.main.update_in(cx, |main, window, cx| {
                main.load_season(season, None, Default::default(), window, cx)
            })?;
            let start = Instant::now();
            while self.main.read_with(cx, |main, _| main.link_request.is_some())?
                && start.elapsed() < Duration::from_secs(12)
            {
                draw_frame(cx).await?;
            }
            if self
                .main
                .read_with(cx, |main, _| matches!(main.history.current(), Route::Detail { .. }))?
            {
                self.comments(cx).await?;
                self.page("播放/番剧", cx).await?;
                self.hover("交互/分集排序", "正序", cx).await?;
                self.popup(
                    "菜单/切换季度",
                    if self.fixed {
                        "沿海旅行手记（共 3 季）"
                    } else {
                        "约定的梦幻岛（共 3 季）"
                    },
                    cx,
                )
                .await?;
            } else {
                self.shot("播放/番剧 · 加载失败", 300, cx).await?;
            }
        }
        if !self.visits("播放/视频") {
            return Ok(());
        }
        let id = if self.fixed {
            VideoId::Av(std::num::NonZeroU64::MIN)
        } else {
            VideoId::Bv(
                app_core::links::Bvid::parse("BV1Xs41117XN")
                    .ok_or_else(|| io::Error::other("BV 号无效"))?,
            )
        };
        self.main.update_in(cx, |main, window, cx| {
            main.open_detail(VideoLink { id, part: None, start: None }, VideoOpen::default(), window, cx)
        })?;
        let scroll = self.comments(cx).await?;
        self.page("播放/视频", cx).await?;
        self.hover("交互/分享", "分享", cx).await?;
        self.popup("菜单/视频更多", "更多操作", cx).await?;
        self.popup("菜单/播放器工具", "本场播放工具", cx).await?;
        self.popup("菜单/弹幕设置", "弹幕设置", cx).await?;
        if self.wants("播放/展开详情")
            && let Some(node) = target("详情", cx)?
        {
            click(node.bounds.center(), cx)?;
            leave(cx)?;
            self.shot("播放/展开详情", 480, cx).await?;
            if let Some(close) = target("收起详情", cx)? {
                click(close.bounds.center(), cx)?;
                leave(cx)?;
                settle(350, cx).await?;
            }
        }
        if self.wants("播放/影院模式")
            && let Some(node) = target("影院模式", cx)?
        {
            click(node.bounds.center(), cx)?;
            leave(cx)?;
            self.shot("播放/影院模式", 650, cx).await?;
            key("escape", cx)?;
            settle(450, cx).await?;
        }
        if !self.visits("评论/列表") {
            return Ok(());
        }
        let Some(scroll) = scroll else { return Ok(()) };
        scroll.set_offset(point(px(0.), -scroll.bounds().size.height * 0.55));
        cx.update(|window, _| window.refresh())?;
        self.shot("评论/列表", 550, cx).await?;
        if self.fixed && self.wants("评论/作者 UP 徽标") {
            self.shot("评论/作者 UP 徽标", 100, cx).await?;
        }
        self.hover("交互/评论回复", "回复", cx).await?;
        if self.visits("评论/回复")
            && let Some(reply) = target("回复", cx)?.filter(|node| node.role == "AXButton")
        {
            click(reply.bounds.center(), cx)?;
            leave(cx)?;
            settle(380, cx).await?;
            if target("取消回复", cx)?.is_some() {
                self.shot("评论/回复", 150, cx).await?;
                self.hover("交互/取消回复", "取消回复", cx).await?;
                self.hover("交互/发送回复", "发送回复", cx).await?;
                self.popup("菜单/评论表情", "表情", cx).await?;
            }
        }
        if self.fixed && self.wants("评论/发布结果") {
            if let Some(cancel) = target("取消回复", cx)? {
                click(cancel.bounds.center(), cx)?;
                leave(cx)?;
            }
            let visible = self.main.update_in(cx, |main, _, cx| {
                let Route::Detail { view, .. } = main.history.current() else {
                    return false;
                };
                let comments = view.read(cx).sampled_comment_view();
                comments.is_some_and(|comments| {
                    comments.update(cx, |view, cx| view.sample_posted_comment(cx))
                })
            })?;
            if visible {
                self.shot("评论/发布结果", 450, cx).await?;
            }
        }
        Ok(())
    }
}

pub(super) async fn run(
    main: WeakEntity<MainView>,
    root: PathBuf,
    group: &str,
    cx: &mut AsyncWindowContext,
) -> Result<()> {
    let include = |category: &str| group == "all" || group.split(',').any(|g| g == category);
    let width = if std::env::var_os("GILIGILI_SCREENSHOT_NARROW").is_some() {
        900.
    } else {
        1360.
    };
    cx.update(|window, _| window.resize(size(px(width), px(900.))))?;
    let mode = if std::env::var_os("GILIGILI_SCREENSHOT_LIGHT").is_some() {
        crate::AppearanceMode::Light
    } else {
        crate::AppearanceMode::Dark
    };
    main.update_in(cx, |main, window, cx| {
        main.edit_settings(window, cx, |settings| settings.theme.set_mode(mode))
    })?;
    leave(cx)?;
    cx.update(|window, _| window_controls(window))?;
    settle(350, cx).await?;
    leave(cx)?;
    let selected = |name| -> Result<Vec<String>> {
        Ok(serde_json::from_str(&std::env::var(name).unwrap_or_else(|_| "[]".into()))?)
    };
    let album = Album {
        profile: group == "profile" && std::env::var_os("GILIGILI_SCREENSHOT_FIXED").is_some(),
        targets: selected("GILIGILI_SCREENSHOT_TARGETS")?,
        routes: selected("GILIGILI_SCREENSHOT_ROUTES")?,
        main,
        root,
        fixed: std::env::var_os("GILIGILI_SCREENSHOT_FIXED").is_some(),
        signed_in: std::env::var_os("GILIGILI_SCREENSHOT_ACCOUNT").is_some(),
    };
    if album.profile {
        return album.profile(cx).await;
    }
    if album.fixed && group == "history" {
        album.main.update_in(cx, |main, window, cx| {
            main.open_page(Page::Mine(MineTab::Library(Library::History)), window, cx)
        })?;
        return album.page("我的/观看记录有数据", cx).await;
    }
    if album.fixed && group == "room" {
        album
            .main
            .update_in(cx, |main, window, cx| main.open_live(std::num::NonZeroU64::MIN, window, cx))?;
        let start = Instant::now();
        loop {
            draw_frame(cx).await?;
            let ready = album.main.read_with(cx, |main, cx| {
                let Route::Live { view, .. } = main.history.current() else {
                    return false;
                };
                view.read(cx).sample_room_ready(cx)
            })?;
            if ready && target("首张卡片", cx)?.is_some() {
                return album.page("直播/直播间", cx).await;
            }
            if start.elapsed() > Duration::from_secs(20) {
                let message = if ready {
                    "直播推荐列表未就绪"
                } else {
                    "直播画面或聊天未就绪"
                };
                return Err(io::Error::other(message).into());
            }
        }
    }
    if album.fixed && group == "installed" {
        album.main.update_in(cx, |main, window, cx| {
            main.open_page(Page::Settings(SettingsSection::General), window, cx)
        })?;
        album.shot("设置/安装版更新与卸载", 850, cx).await?;
        let detail = ui_settings::SettingsDetail::Uninstall;
        album.main.update_in(cx, |main, window, cx| {
            main.open_page_with_subpage(
                Page::Settings(detail.section()),
                Subpage::Settings(detail),
                window,
                cx,
            )
        })?;
        return album.shot("设置详情/安装版卸载", 850, cx).await;
    }
    if group == "media" && album.fixed {
        return album.media(cx).await;
    }
    if include("settings") {
        album.options(cx).await?;
    }
    if include("details") {
        if album.fixed && !album.wait_for_content(cx).await? {
            return Err(io::Error::other("固定样本初始缓存未就绪").into());
        }
        for (detail, name) in ui_settings::SettingsDetail::screenshot_pages() {
            if !album.visits(&format!("设置详情/{name}")) {
                continue;
            }
            if album.signed_in && matches!(detail, ui_settings::SettingsDetail::Messages(_)) {
                continue;
            }
            album.main.update_in(cx, |main, window, cx| {
                main.open_page_with_subpage(
                    Page::Settings(detail.section()),
                    Subpage::Settings(detail),
                    window,
                    cx,
                )
            })?;
            album.settings(&format!("设置详情/{name}"), cx).await?;
        }
    }
    if include("dialogs") {
        for (name, command) in [
            (
                "命令面板",
                MainView::open_command_palette
                    as fn(&MainView, &mut gpui::Window, &mut gpui::Context<MainView>),
            ),
            ("快捷键速查", MainView::open_shortcut_help),
        ] {
            if !album.wants(&format!("弹窗/{name}")) {
                continue;
            }
            album.main.update_in(cx, |main, window, cx| command(main, window, cx))?;
            album.shot(&format!("弹窗/{name}"), 420, cx).await?;
            cx.update(|window, cx| window.close_dialog(cx))?;
            settle(240, cx).await?;
        }
    }
    if include("samples") {
        album.samples(cx).await?;
    }
    if group == "offline" {
        album.main.update_in(cx, |main, window, cx| {
            main.open_page(Page::Home(HomeTab::Popular), window, cx)
        })?;
        album.page("异常状态/首页请求失败", cx).await?;
        album
            .main
            .update_in(cx, |main, window, cx| main.navigate(Destination::Live, window, cx))?;
        album.page("异常状态/直播请求失败", cx).await?;
    }
    if include("player") {
        album.player(cx).await?;
    }
    if include("browse") {
        album.browse(cx).await?;
    }
    if include("search") {
        album.search(cx).await?;
    }
    if include("library") {
        album.library(cx).await?;
    }
    Ok(())
}
