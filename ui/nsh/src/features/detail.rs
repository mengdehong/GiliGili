use ui_nsh_widgets::detail::{self as widgets, intro_preview};
mod actions;
mod article;
mod collections;
mod download;
mod large_screen;
mod locator;
mod navigation;
mod notes;
mod phone;
mod queue;
mod timeline;
mod workflow;

use std::sync::Arc;

use app_core::{comments::Sort, pgc::SeasonLink};
use mobile_client::catalog::{self, Card, Detail, Target};
use nsh_core::element::ImageSrc;

use super::*;
use crate::{layouts::detail::Layout, policy::UiFamily};
use comments::{Discussion, Interaction, Tool as CommentTool};
use kit::{
    controls::{action_pill, icon_button},
    focus::{focus_border_width, focus_ring_only, shows_focus},
    media::{VideoCover, VideoRow},
    sheet::{SheetConfig, adaptive_sheet},
    status::Notice,
    tabs::{ScrollableTabs, TabItem, swipe_tabs},
};
use navigation::{Bookmark, GridLink};
pub(super) use navigation::{DetailRoute, LaunchMode, Navigation, ReturnPath};
use player::{FullscreenDrawerTab, Player};
use tokens::{ControlScale, TypeScale};

const PART_HEIGHT: f32 = 40.;

mod split;
use ui_model::split_sidebar::{SplitSidebar, Tab};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Player,
    Rail { from_back: bool },
    Back,
    Forward,
    Search,
    Refresh,
    Fullscreen,
    Download,
    Author,
    Tab(usize),
    Phone(phone::Item),
    Action(actions::Button),
    Description,
    Notes,
    CommentHeading,
    Editor,
    MainComment(usize),
    CommentAction(usize, Interaction),
    Recommendation(usize),
    CommentTool(CommentTool),
    Row(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RelatedState {
    Idle,
    Loading,
    Ready,
    Failed,
}

#[derive(Clone, Copy)]
struct Details {
    browser: Option<feed::Browser>,
    shell: Shell,
    data: Stored<Arc<Detail>>,
    nav: Navigation,
    grid_link: GridLink,
    player: Player,
    locator: locator::Locator,
    layout: Memo<Layout>,
    inline: Memo<Layout>,
    tabs: Memo<Arc<[Tab]>>,
    tab_strip: ScrollableTabs,
    drawer_strip: ScrollableTabs,
    tab: Signal<Tab>,
    split: split::Panes,
    theater_sidebar: Memo<bool>,
    inspector_open: Signal<bool>,
    lower: bool,
    before_notes: Stored<Tab>,
    about_expanded: Signal<bool>,
    timeline_open: Signal<bool>,
    focus: Signal<Focus>,
    drawer_focus: [Signal<usize>; 4],
    drawer_panel: ElementRef,
    drawer_tool: Signal<Option<CommentTool>>,
    panel: ElementRef,
    main_comments: ElementRef,
    main_offset: Stored<f32>,
    byline_height: Stored<f32>,
    recommendations: ElementRef,
    recommendation_offset: Stored<f32>,
    main_comment_start: Stored<usize>,
    read_comments: Signal<bool>,
    scroll: Stored<ScrollEvent>,
    related: Signal<Vec<Card>>,
    related_state: Signal<RelatedState>,
    get_related: Task,
    discussion: Discussion,
    workspace: Workspace,
    links: rich::Links,
}

#[derive(Clone, Copy)]
enum Workspace {
    Phone(Option<actions::Panel>),
    LargeScreen(Option<notes::Panel>, Option<actions::Panel>),
}

impl Workspace {
    fn phone(self) -> Option<actions::Panel> {
        if let Self::Phone(panel) = self {
            panel
        } else {
            None
        }
    }
    fn actions(self) -> Option<actions::Panel> {
        match self {
            Self::Phone(p) | Self::LargeScreen(_, p) => p,
        }
    }
    fn notes(self) -> Option<notes::Panel> {
        if let Self::LargeScreen(panel, _) = self {
            panel
        } else {
            None
        }
    }
}

pub(super) fn page(
    shell: Shell,
    route: DetailRoute,
    nav: Navigation,
    grid_link: impl Fn(catalog::Browse, ReturnPath) + 'static,
    browser: Option<feed::Browser>,
) -> View {
    let grid_link: GridLink = stored(std::rc::Rc::new(grid_link));
    let (link, launch, skip_progress) = match route {
        DetailRoute::Closed => return view(),
        DetailRoute::Restoring {
            target,
            previous,
            skip_progress,
        } => match previous.take() {
            Some(navigation::Previous::Article(location)) => {
                let source = location.document.source;
                return article::page(shell, source, nav, grid_link, Some(location));
            }
            Some(navigation::Previous::Video(resume)) => {
                let resume = *resume;
                return crate::kit::transition::page(shell.ui_ctx)
                    .absolute()
                    .inset_0()
                    .bg(tokens::BG)
                    .test_id("detail")
                    .child(
                        Details::new(
                            shell,
                            resume.data.clone(),
                            nav,
                            grid_link,
                            browser,
                            Some(resume),
                            LaunchMode::Fresh {
                                start_audio: false,
                                follow: None,
                            },
                        )
                        .render(),
                    );
            }
            None => (
                target,
                LaunchMode::Fresh {
                    start_audio: false,
                    follow: None,
                },
                skip_progress,
            ),
        },
        DetailRoute::Open {
            target,
            launch,
            queue,
            skip_progress,
        } => {
            if let Some(queue) = queue.borrow_mut().take() {
                nav.playlist.queue.replace(Some(queue));
            }
            (target, launch, skip_progress)
        }
    };
    if let Target::Reading(source) = link {
        return article::page(shell, source, nav, grid_link, None);
    }
    let request = Task::new();
    let loading = signal_with(None, SignalEquals::Never);
    let target = stored(link);
    let follow = match &launch {
        LaunchMode::Fresh { follow, .. } => *follow,
        LaunchMode::Transfer(_) => None,
    };
    let advancing = matches!(&launch, LaunchMode::Transfer(slot) if slot.borrow().as_ref().is_some_and(player::Transfer::advancing));
    let launch = stored(Some(launch));
    let load = move || {
        loading.set(None);
        let link = target.get();
        let queue = shell.client.get().downloads();
        let sync = shell.preferences.with_untracked(|p| p.watch_sync);
        let remember = !skip_progress && shell.preferences.with_untracked(|p| p.remember());
        shell.load(
            request,
            Priority::Playback,
            move |app| match link {
                Target::Online(link) | Target::Comment(link, _) => {
                    catalog::detail_with_sync(app, link, remember, sync)
                }
                Target::TimedSeries(link, start) => {
                    catalog::open_season(app, link, Some(start), remember, sync, None)
                }
                Target::Series(link) => {
                    let detail = catalog::open_season(app, link, None, remember, sync, follow)?;
                    if advancing
                        && matches!(link, SeasonLink::Season(_))
                        && detail
                            .series()
                            .is_none_or(|series| !series.info.can_advance())
                    {
                        return Err(RequestError::Unavailable("下一季暂无可连播正片。".into()));
                    }
                    Ok(detail)
                }
                Target::Course(_)
                | Target::Note(_)
                | Target::Reading(_)
                | Target::Live(_)
                | Target::Creator(_)
                | Target::Social(_) => Err(RequestError::Unavailable("请从浏览页打开".into())),
                Target::Offline(key) => {
                    let queue = queue
                        .ok_or_else(|| RequestError::Unavailable("离线存储暂不可用".to_owned()))?;
                    Detail::offline(&queue, key, remember)
                }
            },
            move |result| loading.set(Some(result.map(Arc::new).map_err(|e| describe(&e)))),
        );
    };
    spawn(async move { load() });
    on_back_press(move || {
        if loading.with_untracked(|v| matches!(v, Some(Ok(_)))) {
            return false;
        }
        nav.pop();
        true
    });
    on_host_event("giligili.key", move |e| {
        if !loading.with_untracked(|v| matches!(v, Some(Ok(_)))) {
            match e.as_str() {
                Some("pageUp" | "previous") => {
                    if let Some(target) =
                        nav.playlist.change(mobile_client::playlist::Move::Previous)
                    {
                        nav.replace(target);
                    }
                }
                Some("pageDown" | "next") => {
                    if let Some(target) = nav.playlist.change(mobile_client::playlist::Move::Next) {
                        nav.replace(target);
                    }
                }
                Some("ok") if loading.with_untracked(Option::is_some) => load(),
                Some("back") => nav.pop(),
                _ => {}
            }
        }
    });
    let ctx = shell.ui_ctx;
    crate::kit::transition::page(shell.ui_ctx)
        .absolute()
        .inset_0()
        .bg(tokens::BG)
        .test_id("detail")
        .child(dynamic(move || match loading.get() {
            Some(Ok(data)) => untracked(|| {
                let launch = launch.replace(None).unwrap_or(LaunchMode::Fresh {
                    start_audio: false,
                    follow: None,
                });
                Details::new(shell, data, nav, grid_link, browser, None, launch)
                    .render()
                    .into_element()
            }),
            state => view()
                .size_full()
                .pt(move || px(ctx.get().overscan_padding().top))
                .pb(move || px(ctx.get().overscan_padding().bottom))
                .pl(move || px(ctx.get().overscan_padding().left))
                .pr(move || px(ctx.get().overscan_padding().right))
                .child(icon_button(
                    ctx,
                    BACK,
                    "返回",
                    || false,
                    || false,
                    move || nav.pop(),
                ))
                .child(match state {
                    Some(Err(message)) => Notice::Error
                        .action(ctx, message, "重试", || false, load)
                        .into_element(),
                    _ => Notice::Loading
                        .panel(ctx, "正在加载详情…", None)
                        .into_element(),
                })
                .into_element(),
        }))
}

impl Details {
    pub(super) fn toggle_theater_sidebar(self) {
        let next = !self.inspector_open.get_untracked();
        self.inspector_open.set(next);
        self.shell.sidebars.commit_theater_sidebar(self.shell, next);
    }

    fn toggle_player_sidebar(self) -> bool {
        if !self.shell.policy_untracked().is_tablet() {
            return false;
        }
        if self.player.is_fullscreen_untracked() {
            if self.player.drawer_tab_untracked().is_some() {
                self.player.dismiss_drawer();
            } else if let Some(first) = self.drawer_tabs().into_iter().next() {
                self.player.open_drawer(first);
            } else {
                return false;
            }
            return true;
        }
        if self.player.is_theater_untracked() && untracked(|| self.split_available()) {
            self.toggle_theater_sidebar();
            return true;
        }
        false
    }

    fn listen_for_shortcuts(self) {
        use ui_model::shortcuts::Shortcut;

        on_host_event("giligili.shortcut", move |e| {
            let Some(key) = e.as_str() else { return };
            if self.workspace.actions().is_some_and(|p| p.visible()) {
                return;
            }
            let app_action = self
                .shell
                .preferences
                .with_untracked(|p| p.shortcuts.resolve_app(key));
            if app_action == Some(Shortcut::ToggleSidebar)
                && self.shell.policy_untracked().is_tablet()
                && !untracked(|| {
                    lifecycle() == Lifecycle::Background
                        || self.shell.in_pip.get()
                        || self.links.visible()
                        || self.discussion.in_replies()
                        || self.player.downloading.get()
                        || self.player.selecting()
                        || self.player.fills_window()
                })
                && self.inline.get_untracked().two_pane
            {
                self.shell.sidebars.toggle_navigation(self.shell);
                return;
            }
            let player_action = self
                .shell
                .preferences
                .with_untracked(|p| p.shortcuts.resolve(key));
            if player_action == Some(Shortcut::PlayerSidebar)
                && self.player.is_fullscreen_untracked()
                && self.player.drawer_tab_untracked().is_some()
                && !untracked(|| {
                    lifecycle() == Lifecycle::Background
                        || self.shell.in_pip.get()
                        || self.links.visible()
                        || self.discussion.in_replies()
                        || self.player.downloading.get()
                })
                && self.toggle_player_sidebar()
            {
                return;
            }
            self.player.handle_shortcut(
                key,
                || self.links.visible() || self.discussion.in_replies(),
                |action| match action {
                    Shortcut::Search => {
                        matches!(self.focus.get_untracked(), Focus::Tab(_) | Focus::Row(_))
                            && self.open_locator(true)
                    }
                    Shortcut::Like
                    | Shortcut::Coin
                    | Shortcut::Favorite
                    | Shortcut::ToggleOwnerFollow
                    | Shortcut::WatchLater
                    | Shortcut::ComposeDanmaku => self
                        .workspace
                        .actions()
                        .is_some_and(|panel| panel.shortcut(self, action)),
                    Shortcut::OwnerProfile if self.author().is_some() => {
                        self.open_author();
                        true
                    }
                    Shortcut::Theater if self.shell.policy_untracked().is_tablet() => {
                        self.toggle_theater();
                        true
                    }
                    Shortcut::PlayerSidebar => self.toggle_player_sidebar(),
                    Shortcut::VideoDetails => {
                        self.player.set_theater(false);
                        if self.inline.get_untracked().two_pane && self.data.get().local().is_none()
                        {
                            self.player.set_full(false);
                            self.submit_workspace(Focus::Description);
                            return true;
                        }
                        if let Some(index) = self
                            .tabs
                            .get_untracked()
                            .iter()
                            .position(|&t| t == Tab::About)
                        {
                            if self.player.is_fullscreen_untracked() {
                                self.player.set_full(false);
                            }
                            self.switch(Tab::About);
                            self.focus.set(Focus::Tab(index));
                        }
                        true
                    }
                    _ => false,
                },
            );
        });
    }

    fn new(
        shell: Shell,
        detail: Arc<Detail>,
        nav: Navigation,
        grid_link: GridLink,
        browser: Option<feed::Browser>,
        resume: Option<Bookmark>,
        launch: LaunchMode,
    ) -> Self {
        let data = stored(detail);
        let related = signal_with(Vec::new(), SignalEquals::Never);
        let locator = locator::Locator::new(shell);
        let (start_audio, transfer) = match launch {
            LaunchMode::Fresh { start_audio, .. } => (start_audio, None),
            LaunchMode::Transfer(slot) => (false, slot.borrow_mut().take()),
        };
        let player = Player::new(
            shell,
            data,
            player::Launch {
                playlist: nav.playlist,
                start_audio,
                transfer,
                opened_from_drawer: nav.opened_from_drawer(),
                returning: resume.as_ref().map(|s| s.player.clone()),
                drawer: resume.as_ref().and_then(|s| s.drawer),
            },
            computed(move || locator.visible()),
            move |target, transfer| match transfer {
                Some(transfer) => nav.replace_with_transfer(target, transfer),
                None => nav.replace(target),
            },
            related,
        );
        let workspace = match shell.family {
            UiFamily::Phone => Workspace::Phone(
                data.get()
                    .local()
                    .is_none()
                    .then(|| actions::Panel::new(shell)),
            ),
            UiFamily::LargeScreen => Workspace::LargeScreen(
                (data.get().is_upload() && data.get().video.aid().is_some())
                    .then(|| notes::Panel::new(shell)),
                (data.get().is_upload()
                    || shell.policy_untracked().is_tablet() && data.get().series().is_some())
                .then(|| actions::Panel::new(shell)),
            ),
        };
        let phone = workspace.phone();
        let links = rich::Links::new(shell, data.get().is_upload(), move || {
            player.key("pause");
        });
        let comments_enabled = phone.is_some()
            || shell
                .preferences
                .with_untracked(|p| p.show_comments(data.get().series().is_some()));
        let discussion = Discussion::new(
            shell,
            if !comments_enabled {
                None
            } else if workspace.actions().is_some() {
                mobile_client::replies::Topic::phone_video(&data.get().video)
            } else {
                mobile_client::replies::Topic::video(&data.get().video)
            },
            links,
        )
        .with_video(&data.get().video);
        let focus = signal(Focus::Player);
        let discussion = if data.get().is_upload() {
            discussion.with_sharing(&data.get().video, player.part, move |i| {
                focus.set(Focus::Row(i))
            })
        } else {
            discussion
        };
        let read_comments = signal(false);
        let about_expanded = signal(false);
        let tablet_upload = shell.policy_untracked().is_tablet() && data.get().is_upload();
        let inline = computed(move || {
            let mut policy = shell.policy();
            let ime = (phone.is_some() || policy.is_tablet() || policy.detail_two_pane())
                && !workspace
                    .actions()
                    .is_some_and(|panel| panel.composing.get())
                && keyboard_height().0 > policy.safe_area.bottom;
            if ime && !policy.detail_two_pane() {
                policy.safe_area.bottom = keyboard_height().0;
            }
            let mut layout = Layout::read(policy, false, player.inline_aspect());
            if tablet_upload {
                if layout.two_pane && player.is_theater() {
                    let pad = policy.overscan_padding();
                    let width = layout.panel().2;
                    layout.x = pad.left;
                    layout.y = pad.top + policy.top_bar_height() + 1.;
                    layout.w = policy.viewport.width.0 - pad.horizontal();
                    layout.h = (policy.viewport.height.0 - layout.y - pad.bottom).max(1.);
                    layout.player_w = (layout.w - width).max(1.);
                    layout.player_h = layout.h;
                    layout.summary_h = 0.;
                } else {
                    layout = layout.tablet_upload();
                }
            }
            if ime && layout.two_pane {
                layout.h = (layout.h - (keyboard_height().0 - policy.safe_area.bottom)).max(1.);
            }
            if layout.two_pane
                && !tablet_upload
                && (ime || read_comments.get() || about_expanded.get() || discussion.in_replies())
            {
                layout.player_h = layout.player_h.min(layout.h * 0.35);
                layout.summary_h = layout.h - layout.player_h;
            }
            if ime && !layout.two_pane {
                layout.player_h = layout
                    .player_h
                    .min((layout.h - layout.summary_h - 164.).max(1.));
            }
            layout
        });
        let surface = if data.get().series().is_some() {
            mobile_client::preferences::PlaybackSurface::Bangumi
        } else {
            mobile_client::preferences::PlaybackSurface::Video
        };
        if resume.is_none()
            && shell.policy_untracked().is_tablet()
            && !player.is_fullscreen_untracked()
            && inline.get_untracked().two_pane
            && shell.sidebars.playback_layouts(shell).is_theater(surface)
        {
            player.set_theater(true);
        }
        let inspector_open =
            signal(player.is_theater_untracked() && shell.sidebars.theater_sidebar_open(shell));
        let last_theater = stored(player.is_theater_untracked());
        effect(move || {
            let theater = player.is_theater();
            if last_theater.replace(theater) == theater {
                return;
            }
            if theater {
                inspector_open.set(shell.sidebars.theater_sidebar_open(shell));
            } else {
                inspector_open.set(false);
            }
            if shell.policy_untracked().is_tablet() && inline.get_untracked().two_pane {
                shell.sidebars.commit_theater(shell, surface, theater);
            }
        });
        effect(move || {
            if !inline.get().two_pane && player.is_theater_untracked() {
                player.set_theater(false);
                inspector_open.set(false);
            }
        });
        let theater_sidebar = computed(move || {
            tablet_upload
                && inspector_open.get()
                && inline.get().two_pane
                && player.is_theater()
                && !player.is_fullscreen()
                && !shell.in_pip.get()
                && !player.showing_story()
                && !player.reading()
                && player.drawer_tab().is_none()
        });
        let layout = computed(move || {
            let policy = shell.policy();
            let mut layout = if player.fills_window() {
                Layout::read(policy, true, player.inline_aspect())
            } else {
                inline.get()
            };
            if player.is_theater() && !player.is_fullscreen() && !shell.in_pip.get() {
                if theater_sidebar.get() {
                    return inline.get();
                }
                let pad = policy.overscan_padding();
                layout.x = pad.left;
                layout.y = pad.top + policy.top_bar_height() + 1.;
                layout.player_w = (layout.w - pad.horizontal()).max(1.);
                layout.player_h = (layout.h - layout.y - pad.bottom).max(1.);
            }
            if player.showing_story() {
                layout.story(policy.is_tv())
            } else {
                if (player.drawer_tab().is_some() || player.reading() && player.fills_window())
                    && !shell.in_pip.get()
                {
                    let panel = policy.playback_panel_insets();
                    layout.player_w -= panel.right;
                    layout.player_h -= panel.bottom;
                }
                layout
            }
        });
        let queued = nav.playlist.queued();
        let tabs = computed(move || {
            if phone.is_some() {
                return Arc::<[Tab]>::from(phone::TABS);
            }
            let has_chapters = player.chapter_count() > 0;
            let tabs = Self::tabs_for(&data.get(), queued, has_chapters, shell.family);
            if tablet_upload {
                std::iter::once(Tab::About)
                    .chain(tabs.iter().copied().filter(|t| {
                        !matches!(t, Tab::Related | Tab::About)
                            && (comments_enabled || *t != Tab::Comments)
                            && (*t != Tab::Notes
                                || !inline.get().two_pane
                                || workspace.notes().is_some_and(notes::Panel::available))
                    }))
                    .chain([Tab::Danmaku])
                    .collect()
            } else if inline.get().two_pane && tabs.contains(&Tab::Comments) {
                tabs.iter()
                    .copied()
                    .filter(|t| {
                        !matches!(t, Tab::Comments | Tab::About | Tab::Related | Tab::Notes)
                    })
                    .chain([Tab::Danmaku])
                    .collect()
            } else if data.get().local().is_none() && shell.policy().is_tablet() {
                tabs.iter()
                    .copied()
                    .filter(|t| comments_enabled || *t != Tab::Comments)
                    .chain(data.get().series().map(|_| Tab::Related))
                    .chain([Tab::Danmaku])
                    .collect()
            } else if !comments_enabled {
                tabs.iter()
                    .copied()
                    .filter(|t| *t != Tab::Comments)
                    .collect()
            } else {
                tabs
            }
        });
        let initial_tab = if inline.get_untracked().two_pane && !tablet_upload {
            tabs.get_untracked()
                .iter()
                .copied()
                .find(|tab| matches!(tab, Tab::Queue | Tab::Parts | Tab::Collection))
                .unwrap_or(tabs.get_untracked()[0])
        } else {
            tabs.get_untracked()[0]
        };
        let scroll = stored(ScrollEvent::default());
        let split = split::Panes::new(initial_tab, scroll);
        let this = Self {
            browser,
            shell,
            data,
            nav,
            grid_link,
            player,
            locator,
            layout,
            inline,
            tabs,
            tab_strip: ScrollableTabs::new().leading(shell.policy_untracked().is_tablet()),
            drawer_strip: ScrollableTabs::new(),
            tab: split.top,
            theater_sidebar,
            inspector_open,
            split,
            lower: false,
            before_notes: stored(initial_tab),
            about_expanded,
            timeline_open: signal(resume.as_ref().is_some_and(|b| b.timeline_open)),
            focus,
            drawer_focus: std::array::from_fn(|_| signal(0)),
            drawer_panel: element_ref(),
            drawer_tool: signal(None),
            panel: element_ref(),
            main_comments: element_ref(),
            main_offset: stored(0.),
            byline_height: stored(0.),
            recommendations: element_ref(),
            recommendation_offset: stored(0.),
            main_comment_start: stored(0),
            read_comments,
            scroll,
            related,
            related_state: signal(RelatedState::Idle),
            get_related: Task::new(),
            workspace,
            discussion,
            links,
        };
        if let Some(panel) = workspace.actions() {
            panel.bind(this);
            if shell.family == UiFamily::Phone || shell.policy_untracked().is_tablet() {
                player
                    .compose
                    .replace(Some(std::rc::Rc::new(move || panel.compose(this))));
            }
            if shell.policy_untracked().is_tablet() {
                player
                    .reactions
                    .replace(Some(std::rc::Rc::new(move || panel.reactions(this))));
            }
        }
        if this.player.has_episodes() {
            let tab = FullscreenDrawerTab::Episodes;
            let backing = this.drawer_backing_tab(tab);
            effect(move || {
                this.player.order_changed.get();
                let row = this.active_row(backing);
                this.drawer_row(tab).set(row.unwrap_or(0));
            });
        }
        links.bind(move |action| this.text_action(action));
        player.bind_exit(move || this.back());
        if nav.playlist.queued() {
            this.observe_order();
        }
        // Register departure cleanup unconditionally (fixes tvOS / non-incoming leak).
        this.bind_departure();
        // Auto-hide TV inline player HUD when focus moves off the Player onto tabs/content.
        effect(move || {
            if this.focus.get() == Focus::Player {
                this.player.on_focus_inline();
            } else {
                this.player.on_blur_inline();
            }
        });
        effect(move || {
            if this.player.drawer_tab() == Some(FullscreenDrawerTab::Comments) {
                this.discussion.show();
            }
        });
        let sidebar = resume.as_ref().and_then(|r| r.sidebar);
        if let Some(resume) = resume {
            this.restore(resume);
        } else if comments_enabled
            && let Some(Target::Comment(_, anchor)) = nav.current_target_untracked()
        {
            this.tab.set(Tab::Comments);
            this.focus.set(Focus::Row(0));
            this.discussion.anchor.replace(Some(anchor));
            this.discussion.show();
        } else if phone.is_some() {
            this.tab.set(Tab::About);
            if data
                .get()
                .video
                .stats
                .as_ref()
                .and_then(|s| s.replies)
                .is_none()
            {
                this.discussion.show();
            }
        }
        if tablet_upload {
            this.observe_split(sidebar);
            effect(move || {
                if inline.get().two_pane {
                    untracked(|| this.show_notes());
                }
            });
        }
        if shell.family == UiFamily::LargeScreen && this.data.get().local().is_none() {
            this.observe_workspace();
        }
        effect(move || {
            let list = this.tabs.get();
            let current = this.tab.get_untracked();
            let active = list.iter().position(|&tab| tab == current);
            if phone.is_some()
                && matches!(
                    current,
                    Tab::Queue | Tab::Parts | Tab::Collection | Tab::Chapters | Tab::Seasons
                )
            {
                return;
            }
            if current == Tab::Notes
                && this.inline.get_untracked().two_pane
                && this.workspace.notes().is_some()
            {
                return;
            }
            if active.is_none()
                && let Some(&first) = list.first()
            {
                this.tab.set(first);
            }
            if matches!(this.focus.get_untracked(), Focus::Tab(_))
                || (active.is_none() && matches!(this.focus.get_untracked(), Focus::Row(_)))
            {
                this.focus.set(Focus::Tab(active.unwrap_or_default()));
            }
        });
        if this.data.get().local().is_none() {
            effect(move || {
                let tab = this.tab.get();
                let wants_related = tab == Tab::Related
                    || (this.inline.get().two_pane && !player.fills_window())
                    || ((phone.is_some() || tablet_upload) && tab == Tab::About)
                    || player.drawer_tab() == Some(FullscreenDrawerTab::Related)
                    || player.needs_recommendations()
                    || (shell.policy().is_tablet() && player.ended());
                if wants_related && this.related_state.get_untracked() == RelatedState::Idle {
                    this.load_related();
                }
            });
        }
        on_back_press(move || {
            this.back();
            true
        });
        this.listen_for_shortcuts();
        on_host_event("giligili.key", move |value| {
            if !this.player.downloading.get_untracked()
                && let Some(key) = value.as_str()
            {
                this.key(key);
            }
        });
        this
    }

    fn tabs_for(detail: &Detail, queue: bool, has_chapters: bool, family: UiFamily) -> Arc<[Tab]> {
        if let Some(local) = detail.local() {
            return Self::local_tabs(
                local.key.kind != app_core::offline::Kind::Audio,
                queue,
                has_chapters,
                family,
            );
        }
        let is_series = detail.series().is_some();
        let has_seasons = detail
            .series()
            .is_some_and(|s| s.info.seasons.iter().any(|item| item.id != s.info.id));
        let has_parts = !is_series && !detail.video.interactive && detail.video.parts.len() > 1;
        let has_collection = !is_series
            && detail
                .video
                .collection
                .as_ref()
                .is_some_and(|c| c.episodes.len() > 1);
        let has_notes = detail.is_upload() && detail.video.aid().is_some();
        Self::remote_tabs(
            is_series,
            has_seasons,
            has_parts,
            has_collection,
            !detail.video.interactive && has_chapters,
            has_notes,
            queue,
        )
    }

    fn local_tabs(is_video: bool, queue: bool, has_chapters: bool, family: UiFamily) -> Arc<[Tab]> {
        let mut tabs = vec![];
        if queue {
            tabs.push(Tab::Queue);
        }
        if is_video && has_chapters {
            tabs.push(Tab::Chapters);
        }
        if family == UiFamily::Phone {
            tabs.insert(0, Tab::About)
        } else {
            tabs.push(Tab::About);
            if is_video {
                tabs.push(Tab::Danmaku);
            }
        }
        tabs.into()
    }

    fn remote_tabs(
        is_series: bool,
        has_seasons: bool,
        has_parts: bool,
        has_collection: bool,
        has_chapters: bool,
        has_notes: bool,
        queue: bool,
    ) -> Arc<[Tab]> {
        let mut tabs = Vec::with_capacity(8);
        if queue {
            tabs.push(Tab::Queue);
        }
        if is_series {
            tabs.push(Tab::Parts);
            if has_seasons {
                tabs.push(Tab::Seasons);
            }
        } else {
            tabs.push(Tab::Related);
            if has_parts {
                tabs.push(Tab::Parts);
            }
            if has_collection {
                tabs.push(Tab::Collection);
            }
            if has_chapters {
                tabs.push(Tab::Chapters);
            }
        }
        tabs.extend([Tab::Comments, Tab::About]);
        if has_notes {
            tabs.push(Tab::Notes);
        }
        tabs.into()
    }

    fn load_related(self) {
        self.related_state.set(RelatedState::Loading);
        let data = self.data.get();
        let filters = self
            .shell
            .preferences
            .with_untracked(|p| p.feed.filters.clone());
        self.shell.load(
            self.get_related,
            Priority::Interactive,
            move |app| match data.series() {
                Some(series) => mobile_client::series::related(app, series.info.id),
                None => catalog::related(app, &data.video, &filters),
            },
            move |result| match result {
                Ok(page) => {
                    self.related.set(page.items);
                    self.related_state.set(RelatedState::Ready);
                }
                Err(_) => self.related_state.set(RelatedState::Failed),
            },
        );
    }

    fn switch(self, tab: Tab) {
        if untracked(|| self.split_available()) {
            self.change_split(|layout, _| layout.select(self.lower, tab));
            return;
        }
        if self.workspace.phone().is_some() && tab == Tab::Notes {
            return;
        }
        if tab == Tab::Chapters {
            self.player.retry_chapters();
        }
        if tab == Tab::Comments && self.tab.get_untracked() != tab {
            self.discussion.show();
        }
        if self.tab.get_untracked() != tab {
            if self.tab.get_untracked() == Tab::Comments && !self.split_recommendations() {
                self.discussion.close_replies();
            }
            if let Some(notes) = self.workspace.notes() {
                notes.cancel();
            }
            self.scroll.replace(ScrollEvent::default());
            self.tab.set(tab);
        }
        if tab == Tab::Notes {
            self.show_notes();
        }
    }

    fn back(self) {
        if self.workspace_nav_key("back") {
            return;
        }
        if self
            .workspace
            .actions()
            .is_some_and(|p| p.key(self, "back"))
        {
            return;
        }
        if self.locator.back() || self.links.key("back") {
            return;
        }
        if self.player.drawer_tab_untracked().is_none()
            && self.player.selecting()
            && self.player.back()
        {
            return;
        }
        if self.discussion.key("back") {
            return;
        }
        if let Focus::CommentAction(index, _) = self.focus.get_untracked()
            && !self.player.fills_window()
        {
            self.focus.set(Focus::MainComment(index));
            return;
        }
        if self.tab.get_untracked() == Tab::Notes
            && self.split_recommendations()
            && !self.player.fills_window()
        {
            self.toggle_notes();
            return;
        }
        if self.about_expanded.get_untracked()
            && self.inline.get_untracked().two_pane
            && !self.inspector_hidden()
        {
            self.about_expanded.set(false);
            self.main_comments.scroll_to_offset(px(0.), false);
            self.focus.set(Focus::Description);
            return;
        }
        if self.read_comments.get_untracked() && !self.player.fills_window() {
            self.read_comments.set(false);
            self.main_comments.scroll_to_offset(px(0.), false);
            self.focus.set(Focus::CommentHeading);
            return;
        }
        if self.player.back() {
            return;
        }
        if self.workspace.phone().is_some()
            && !matches!(self.tab.get_untracked(), Tab::About | Tab::Comments)
        {
            self.select_tab(0);
            return;
        }
        self.player.leave();
        self.nav.pop();
    }

    fn count(self) -> usize {
        if untracked(|| self.sidebar_collapsed()) {
            0
        } else {
            self.count_for(self.tab.get_untracked())
        }
    }

    fn count_for(self, tab: Tab) -> usize {
        match tab {
            Tab::Queue => self
                .nav
                .playlist
                .queue_position()
                .map_or(0, |(_, total)| total),
            Tab::Related => self.related.with_untracked(Vec::len),
            Tab::Danmaku => untracked(|| self.player.danmaku_rows().len()),
            Tab::Parts => {
                let detail = self.data.get();
                detail
                    .series()
                    .map_or(detail.video.parts.len(), |s| s.len())
            }
            Tab::Comments => self.discussion.len(),
            Tab::Notes => self.workspace.notes().map_or(0, notes::Panel::count),
            Tab::About => 1,
            Tab::Collection => self
                .data
                .get()
                .video
                .collection
                .as_ref()
                .map_or(0, |c| 1 + c.episodes.len()),
            Tab::Seasons => self.data.get().series().map_or(0, |s| s.info.seasons.len()),
            Tab::Chapters => 1 + untracked(move || self.player.chapter_count()),
        }
    }

    fn choose(self, index: usize) {
        self.choose_in(self.tab.get_untracked(), index);
    }

    fn choose_in(self, tab: Tab, index: usize) {
        match tab {
            Tab::Queue => {
                if self
                    .nav
                    .playlist
                    .queue_position()
                    .is_some_and(|(current, _)| current != index)
                {
                    self.player
                        .step(mobile_client::playlist::Move::Select(index));
                } else {
                    self.focus.set(Focus::Player);
                    self.player.key("play");
                }
            }
            Tab::Comments => {
                self.focus.set(Focus::Row(index));
                self.discussion.open(index);
            }
            Tab::Collection => self.collection_row(index),
            Tab::Seasons => {
                if let Some(series) = self.data.get().series()
                    && let Some(season) = series.info.seasons.get(index)
                {
                    if season.id == series.info.id {
                        self.switch(Tab::Parts);
                        self.focus.set(Focus::Tab(
                            self.tabs
                                .get_untracked()
                                .iter()
                                .position(|t| *t == Tab::Parts)
                                .unwrap_or_default(),
                        ));
                    } else {
                        self.player
                            .select_episode(Target::Series(SeasonLink::Season(season.id)));
                    }
                }
            }
            Tab::Chapters => {
                self.player.jump_to_chapter(index);
                self.focus.set(Focus::Player);
            }
            Tab::Related => {
                if let Some(id) = self
                    .related
                    .with_untracked(|rows| rows.get(index).map(|item| item.target.clone()))
                {
                    self.follow(id, index);
                }
            }
            Tab::Parts => {
                if let Some(series) = self.data.get().series() {
                    if let Some(episode) = series.episode(index)
                        && episode.id != series.selected
                    {
                        let link = SeasonLink::Episode(episode.id);
                        let target = match series.info.viewing.history.status(index) {
                            Some(app_core::list::Progress::Elapsed(time)) => {
                                Target::TimedSeries(link, time)
                            }
                            _ => Target::Series(link),
                        };
                        self.player.select_episode(target);
                    }
                } else if let Some(part) = self.data.get().video.parts.get(index) {
                    self.player.change_part(part.number);
                    self.focus.set(Focus::Player);
                }
            }
            Tab::Notes => self.choose_note(index),
            Tab::Danmaku => {
                if let Some(row) = self.player.danmaku_rows().get(index) {
                    self.player.seek_to(row.time_ms as f64 / 1000.);
                }
            }
            Tab::About => self.about_links(),
        }
    }

    fn can_download(self) -> bool {
        self.shell.offline
            && self
                .data
                .with(|data| data.local().is_none() && !data.video.interactive)
    }

    fn comments_enabled(self) -> bool {
        self.data.with(|data| {
            data.local().is_none()
                && self
                    .shell
                    .preferences
                    .with(|p| p.show_comments(data.series().is_some()))
        })
    }

    fn drawer_tabs(self) -> Vec<FullscreenDrawerTab> {
        let mut list = Vec::new();
        let data = self.data.get();
        if self.player.has_episodes() {
            list.push(FullscreenDrawerTab::Episodes);
        }
        if data.local().is_none() {
            list.push(FullscreenDrawerTab::Related);
        }
        if self.comments_enabled() {
            list.push(FullscreenDrawerTab::Comments);
        }
        if self.shell.family == UiFamily::LargeScreen
            && data
                .local()
                .is_none_or(|local| local.key.kind != app_core::offline::Kind::Audio)
        {
            list.push(FullscreenDrawerTab::Danmaku);
        }
        list
    }

    fn drawer_backing_tab(self, drawer_tab: FullscreenDrawerTab) -> Tab {
        match drawer_tab {
            FullscreenDrawerTab::Episodes => {
                if self.nav.playlist.queued() {
                    Tab::Queue
                } else if self.data.get().series().is_some()
                    || (!self.data.get().video.interactive && self.data.get().video.parts.len() > 1)
                {
                    Tab::Parts
                } else {
                    Tab::Collection
                }
            }
            FullscreenDrawerTab::Related => Tab::Related,
            FullscreenDrawerTab::Comments => Tab::Comments,
            FullscreenDrawerTab::Danmaku => Tab::Danmaku,
        }
    }

    fn drawer_row(self, tab: FullscreenDrawerTab) -> Signal<usize> {
        self.drawer_focus[tab as usize]
    }

    fn choose_drawer(self, current: FullscreenDrawerTab, index: usize) {
        self.drawer_row(current).set(index);
        let backing = self.drawer_backing_tab(current);
        if backing == Tab::Comments {
            self.discussion.open(index);
            return;
        }
        if backing == Tab::Related
            || (backing == Tab::Collection && self.active_row(backing) != Some(index))
        {
            self.choose_in(backing, index);
            return;
        }
        self.player.dismiss_drawer();
        self.choose_in(backing, index);
    }

    fn active_row(self, tab: Tab) -> Option<usize> {
        self.active_episode(tab)
            .map(|row| row + usize::from(tab == Tab::Collection))
    }

    fn drawer_key(self, key: &str, current: FullscreenDrawerTab) {
        if self.discussion.key(key) {
            return;
        }
        let backing = self.drawer_backing_tab(current);
        let count = self.count_for(backing);
        let focus = self.drawer_row(current);
        let at = focus.get_untracked();
        if backing == Tab::Comments {
            if let Some(tool) = self.drawer_tool.get_untracked() {
                match step_key(key, false) {
                    "left" | "right" => {
                        let next = self.discussion.adjacent(tool, key);
                        if next != tool {
                            self.drawer_tool.set(Some(next));
                            return;
                        }
                    }
                    "ok" => return self.comment_tool(tool, true),
                    "down" | "pageDown" if count > 0 => {
                        self.drawer_tool.set(None);
                        focus.set(0);
                        self.drawer_panel.scroll_to_offset(px(0.), false);
                        return;
                    }
                    "up" | "pageUp" => return,
                    _ => {}
                }
            } else if matches!(key, "up" | "shiftTab") && at == 0 {
                self.drawer_tool.set(Some(self.discussion.selected()));
                return;
            }
        }
        let columns = if backing == Tab::Related {
            self.shell.policy_untracked().drawer_related_columns()
        } else {
            1
        };
        let next = match key {
            "left" if columns == 2 && at % 2 == 1 => at - 1,
            "right" if columns == 2 && at.is_multiple_of(2) && at + 1 < count => at + 1,
            "left" | "right" => {
                let tabs = self.drawer_tabs();
                let index = tabs.iter().position(|&t| t == current).unwrap_or(0);
                if key == "left" && index == 0 {
                    self.player.dismiss_drawer();
                } else if let Some(&next) =
                    tabs.get(if key == "left" { index - 1 } else { index + 1 })
                {
                    self.player.open_drawer(next);
                }
                return;
            }
            "toggle" | "pause" | "play" => {
                self.player.key(key);
                return;
            }
            "ok" if count == 0
                && backing == Tab::Related
                && self.related_state.get_untracked() == RelatedState::Failed =>
            {
                return self.load_related();
            }
            "ok" | "down"
                if backing == Tab::Comments
                    && self.discussion.has_failed_untracked()
                    && (count == 0 || (key == "down" && at + 1 == count)) =>
            {
                return self.discussion.retry();
            }
            "ok" if at < count => return self.choose_drawer(current, at),
            _ if count == 0 => return,
            "up" => at.saturating_sub(columns),
            "down" => (at + columns).min(count - 1),
            "tab" => (at + 1).min(count - 1),
            "shiftTab" => at.saturating_sub(1),
            "pageUp" => at.saturating_sub(5 * columns),
            "pageDown" => (at + 5 * columns).min(count - 1),
            _ => return,
        };
        focus.set(next);
        self.drawer_panel
            .scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
    }

    fn key(self, key: &str) {
        if self.shell.in_pip.get_untracked() {
            return;
        }
        self.shell.note_key_event(key);
        if key == "back" {
            self.back();
            return;
        }
        if self.workspace_nav_key(key) {
            return;
        }
        if self.workspace.actions().is_some_and(|p| p.key(self, key)) {
            return;
        }
        if self.locator_key(key) || self.links.key(key) {
            return;
        }
        if let Some(drawer_tab) = self.player.drawer_tab_untracked() {
            return self.drawer_key(key, drawer_tab);
        }
        if self.player.fills_window()
            || self.player.selecting()
            || matches!(
                key,
                "toggle" | "pause" | "play" | "forward" | "rewind" | "previous" | "next"
            )
        {
            self.player.key(key);
            return;
        }
        if self.discussion.key(key) {
            return;
        }
        if (self.inline.get_untracked().two_pane || self.stacked_actions())
            && self.data.get().local().is_none()
            && self.workspace_key(key)
        {
            return;
        }
        if let Some(panel) = self.workspace.actions()
            && (self.workspace.phone().is_some() || self.tablet_upload())
            && self.phone_key(panel, step_key(key, false))
        {
            return;
        }
        if key == "menu"
            && self.tab.get_untracked() == Tab::Comments
            && let Focus::Row(i) = self.focus.get_untracked()
            && self.discussion.more_at(i, move || self.choose(i))
        {
            return;
        }
        if matches!(key, "menu" | "search")
            && matches!(self.focus.get_untracked(), Focus::Tab(_) | Focus::Row(_))
            && self.open_locator(key == "search")
        {
            return;
        }
        if key == "menu"
            && self.tab.get_untracked() == Tab::About
            && self.focus.get_untracked() != Focus::Player
        {
            self.about_links();
            return;
        }
        if key == "menu" {
            self.player.key(key);
            return;
        }
        let key = if self.focus.get_untracked() == Focus::Player {
            key
        } else {
            step_key(key, false)
        };
        let n = self.count();
        let columns = if self.tab.get_untracked() == Tab::Related {
            self.related_columns(false)
        } else {
            1
        };
        let tabs = self.tabs.get_untracked();
        let active = tabs
            .iter()
            .position(|t| *t == self.tab.get_untracked())
            .unwrap_or(0);
        let has_dl = self.can_download();
        let has_author = self.author().is_some();
        let g_cur = self.layout.get_untracked();
        let tv_action_bar = self.shell.policy_untracked().is_tv() && g_cur.summary_h > 0.;
        let first_secondary = if has_dl {
            Focus::Download
        } else if has_author {
            Focus::Author
        } else {
            Focus::Tab(active)
        };
        let next = match (self.focus.get_untracked(), key) {
            (Focus::Fullscreen, "ok") => {
                self.player.set_full(true);
                return;
            }
            (Focus::Fullscreen, "up" | "left") => Focus::Player,
            (Focus::Fullscreen, "right") => first_secondary,
            (Focus::Fullscreen, "down") => Focus::Tab(active),
            (Focus::Author, "ok") => return self.open_author(),
            (Focus::Author, "left") if has_dl => Focus::Download,
            (Focus::Author, "left") if tv_action_bar => Focus::Fullscreen,
            (Focus::Author, "left") => Focus::Player,
            (Focus::Author, "right") => Focus::Tab(active),
            (Focus::Author, "up") if tv_action_bar => Focus::Player,
            (Focus::Author, "down" | "up") => Focus::Tab(active),
            (Focus::Download, "right") if has_author => Focus::Author,
            (Focus::Download, "right") => Focus::Tab(active),
            (Focus::Download, "ok") => return self.player.request_download(),
            (Focus::Download, "up") if tv_action_bar => Focus::Player,
            (Focus::Download, "down") => Focus::Tab(active),
            (Focus::Download, "left") if tv_action_bar => Focus::Fullscreen,
            (Focus::Download, "left" | "up") => Focus::Player,
            (Focus::Tab(_), "up") if self.workspace.phone().is_some() || self.tablet_upload() => {
                Focus::Player
            }
            (Focus::Tab(_), "up") if g_cur.two_pane => Focus::Player,
            (Focus::Tab(_), "up") if tv_action_bar => Focus::Fullscreen,
            (Focus::Tab(_), "up") if self.shell.offline && self.data.get().series().is_some() => {
                Focus::Download
            }
            (Focus::Row(_), "down" | "up" | "pageUp" | "pageDown")
                if self.tab.get_untracked() == Tab::About =>
            {
                let event = self.scroll.get();
                let current = event.offset.y.0;
                let forward = matches!(key, "down" | "pageDown");
                let step = if key.starts_with("page") {
                    event.size.height.0 * 0.8
                } else {
                    85.
                };
                if !forward && current <= 1. {
                    Focus::Tab(active)
                } else {
                    self.panel.scroll_to_offset(
                        px((current + if forward { step } else { -step }).max(0.)),
                        true,
                    );
                    return;
                }
            }
            (Focus::Player, "down" | "right") if g_cur.two_pane => Focus::Tab(active),
            (Focus::Player, _) => {
                if self.player.key(key) {
                    return;
                }
                if key == "left" || key == "up" {
                    return;
                }
                if key == "down" && tv_action_bar {
                    Focus::Fullscreen
                } else {
                    Focus::Tab(active)
                }
            }
            (Focus::Row(i), "left") if !i.is_multiple_of(columns) => Focus::Row(i - 1),
            (Focus::Row(i), "right") if !(i + 1).is_multiple_of(columns) && i + 1 < n => {
                Focus::Row(i + 1)
            }
            (Focus::Tab(0), "left") | (Focus::Tab(_), "up") | (Focus::Row(_), "left") => {
                Focus::Player
            }
            (Focus::Tab(i), "left" | "right") => {
                let dest = if key == "left" {
                    i - 1
                } else {
                    (i + 1).min(tabs.len() - 1)
                };
                if dest != i {
                    self.switch(tabs[dest]);
                }
                Focus::Tab(dest)
            }
            (Focus::Tab(i), "ok") => {
                if !self.open_locator(false) {
                    self.select_tab(i);
                }
                return;
            }
            (Focus::Tab(_), "down") | (Focus::Row(0), "up")
                if self.tab.get_untracked() == Tab::Comments =>
            {
                Focus::CommentTool(self.discussion.selected())
            }
            (Focus::CommentTool(_), "up") => Focus::Tab(active),
            (Focus::CommentTool(tool), "left" | "right") => {
                Focus::CommentTool(self.discussion.adjacent(tool, key))
            }
            (Focus::CommentTool(tool), "ok") => return self.comment_tool(tool, false),
            (Focus::CommentTool(_), "down" | "pageDown") if n > 0 => Focus::Row(0),
            (Focus::CommentTool(_), "down") if self.discussion.has_failed_untracked() => {
                return self.discussion.retry();
            }
            (Focus::Tab(_), "down") if n > 0 => {
                let start = match self.tab.get_untracked() {
                    tab @ (Tab::Queue | Tab::Parts | Tab::Seasons) => {
                        untracked(|| self.active_episode(tab)).unwrap_or_default()
                    }
                    _ => 0,
                };
                Focus::Row(start)
            }
            (Focus::Tab(_), "down") if self.tab.get_untracked() == Tab::Notes => {
                return self.show_notes();
            }
            (Focus::Tab(_), "down")
                if self.tab.get_untracked() == Tab::Related
                    && self.related_state.get_untracked() == RelatedState::Failed =>
            {
                return self.load_related();
            }
            (Focus::Row(i), "ok") => return self.choose(i),
            (Focus::Row(i), "up") if i < columns => Focus::Tab(active),
            (Focus::Row(i), "up") => Focus::Row(i - columns),
            (Focus::Row(i), "down") => Focus::Row((i + columns).min(n.saturating_sub(1))),
            (Focus::Row(i), "pageDown") => Focus::Row((i + 5 * columns).min(n.saturating_sub(1))),
            (Focus::Row(i), "pageUp") => Focus::Row(i.saturating_sub(5 * columns)),
            _ => return,
        };
        self.focus.set(next);
        if let Focus::Row(row) = next
            && self.tab.get_untracked() != Tab::About
        {
            self.panel
                .scroll_to_index(row as u32, Percentage(0.4), px(0.), false);
        }
    }

    fn render(self) -> View {
        let g = self.layout;
        let ctx = self.shell.ui_ctx;
        let tv_inline_card =
            move || !self.player.fills_window() && (ctx.get().is_tv() || g.get().two_pane);
        view()
            .size_full()
            .bg(tokens::BG)
            .child(
                view()
                    .size_full()
                    .accessibility_elements_hidden(move || {
                        self.links.visible()
                            || self.workspace.actions().is_some_and(|p| p.visible())
                            || self.locator.visible()
                            || self.player.downloading.get()
                            || self.player.menu_open()
                            || self.player.showing_story()
                    })
                    .child(
                        view()
                            .absolute()
                            .left(move || px(g.get().x))
                            .top(move || px(g.get().y))
                            .w(move || px(g.get().player_w))
                            .h(move || px(g.get().player_h))
                            .rounded(move || {
                                px(if tv_inline_card() {
                                    tokens::radius::SM
                                } else {
                                    0.
                                })
                            })
                            .border(move || {
                                px(if tv_inline_card() {
                                    if ctx.get().is_tv()
                                        && shows_focus(ctx.get(), self.focus.get() == Focus::Player)
                                    {
                                        focus_border_width(ctx.get())
                                    } else {
                                        1.
                                    }
                                } else {
                                    0.
                                })
                            })
                            .border_color(move || {
                                if tv_inline_card() {
                                    if shows_focus(ctx.get(), self.focus.get() == Focus::Player) {
                                        tokens::FOCUS_RING.rgba()
                                    } else {
                                        tokens::hairline()
                                    }
                                } else {
                                    tokens::transparent()
                                }
                            })
                            .overflow_hidden()
                            .items_center()
                            .bg(rgb(tokens::player::CANVAS))
                            .child(self.player.stage().max_w(move || {
                                let frame = g.get();
                                px(
                                    if frame.two_pane
                                        && !self.player.showing_story()
                                        && !self.tablet_upload()
                                    {
                                        frame.player_h * 16. / 9.
                                    } else {
                                        frame.player_w
                                    },
                                )
                            }))
                            .child(when(
                                move || ctx.get().is_tablet() && self.player.ended(),
                                move || self.finished_panel(),
                            )),
                    )
                    .child(match self.workspace {
                        Workspace::Phone(panel) => self.phone_workspace(panel),
                        Workspace::LargeScreen(..) => self.large_workspace(),
                    }),
            )
            .child(self.fullscreen_drawer_layer())
            .child(self.player.menu_layer())
            .child(self.player.sleep_layer())
            .child(
                self.player
                    .story_layer(move || g.get().panel(), move || self.back()),
            )
            .child(self.links.layer())
            .child(self.locator_layer())
            .child(when(self.player.downloading, move || download::page(self)))
            .children(self.workspace.actions().map(|p| p.layer(self)))
    }

    fn collapsible_timeline(self) -> bool {
        !self.shell.tv && self.split_recommendations() && self.tabs.get().as_ref() == [Tab::Danmaku]
    }

    fn sidebar_collapsed(self) -> bool {
        self.tab.get() == Tab::Danmaku && self.collapsible_timeline() && !self.timeline_open.get()
    }

    fn select_tab(self, index: usize) {
        if let Some(&tab) = self.tabs.get_untracked().get(index) {
            self.focus.set(Focus::Tab(index));
            if tab == Tab::Danmaku && untracked(|| self.collapsible_timeline()) {
                self.timeline_open.update(|open| *open = !*open);
            } else if tab == Tab::Danmaku {
                self.timeline_open.set(true);
            }
            self.switch(tab);
        }
    }

    fn comment_title(self) -> String {
        self.discussion.title("评论")
    }

    fn comment_tool(self, tool: CommentTool, drawer: bool) {
        let panel = if drawer {
            self.drawer_panel
        } else if self.split_recommendations() {
            self.main_comments
        } else {
            self.panel
        };
        if self.discussion.activate(tool, panel) {
            self.drawer_row(FullscreenDrawerTab::Comments).set(0);
            if drawer {
                if self.tab.get_untracked() == Tab::Comments {
                    self.panel.scroll_to_offset(px(0.), false);
                    self.focus.set(Focus::Row(0));
                }
                self.drawer_tool.set(Some(tool));
            } else {
                self.focus.set(Focus::CommentTool(tool));
                self.drawer_tool.set(None);
            }
        }
    }

    fn comment_panel(self, drawer: bool) -> View {
        let tab = FullscreenDrawerTab::Comments;
        let focused = move |i| {
            if drawer {
                self.drawer_tool.get().is_none() && self.drawer_row(tab).get() == i
            } else {
                self.focus.get() == Focus::Row(i)
            }
        };
        let press = move |i| {
            if drawer {
                self.drawer_tool.set(None);
                self.choose_drawer(tab, i);
            } else {
                self.choose(i);
            }
        };
        let content = if !drawer && (self.workspace.phone().is_some() || self.tablet_upload()) {
            self.discussion
                .phone_view(self.panel, focused, press, move || self.action_login())
        } else {
            self.discussion.view(
                if drawer {
                    self.drawer_panel
                } else {
                    self.panel
                },
                |list| {
                    if drawer {
                        self.drawer_list(tab, list)
                    } else {
                        list.element_ref(&self.panel)
                    }
                },
                focused,
                press,
            )
        };
        view()
            .flex_1()
            .min_h_0()
            .child(when(
                move || {
                    (!drawer && (self.tablet_upload() || self.workspace.phone().is_some()))
                        || !self.discussion.in_replies()
                },
                move || {
                    self.discussion.toolbar(
                        move || {
                            if drawer {
                                self.drawer_tool.get()
                            } else if let Focus::CommentTool(tool) = self.focus.get() {
                                Some(tool)
                            } else {
                                None
                            }
                        },
                        move |tool| self.comment_tool(tool, drawer),
                    )
                },
            ))
            .child(content)
    }

    fn detail_tabs(self) -> View {
        let ctx = self.shell.ui_ctx;
        let sidebar = move || !self.shell.tv && self.inline.get().two_pane;
        let indices = computed(move || {
            let tabs = self.tabs.get();
            let mut visible = tabs.iter().copied().enumerate().collect::<Vec<_>>();
            if self.split_available() {
                let group = tabs
                    .iter()
                    .position(|t| matches!(t, Tab::Parts | Tab::Collection))
                    .or_else(|| tabs.iter().position(|t| t.is_section()));
                visible.retain(|&(i, t)| !t.is_section() || Some(i) == group);
            }
            visible
        });
        let visible_index = move |tab: Tab| {
            indices.get().iter().position(|&(_, t)| {
                t == tab || self.split_available() && t.is_section() && tab.is_section()
            })
        };
        let strip = if untracked(|| self.tablet_upload()) {
            self.tab_strip.on_tab_touch(move |i, e| {
                if let Some(&(index, _)) = indices.get_untracked().get(i) {
                    self.drag_tab(index, e)
                }
            })
        } else {
            self.tab_strip
        };
        view()
            .flex_none()
            .w_full()
            .px(move || px(if sidebar() { 0. } else { tokens::space::XS }))
            .py(move || px(if sidebar() { 6. } else { 0. }))
            .border_b_1()
            .border_color(tokens::hairline)
            .flex_row()
            .items_center()
            .child(view().flex_1().min_w_0().child(strip.view(
                ctx,
                move || {
                    indices
                        .get()
                        .iter()
                        .map(|&(i, tab)| {
                            let title = if sidebar() && self.tablet_upload() && tab == Tab::Danmaku
                            {
                                "弹幕".to_owned()
                            } else if sidebar() && self.tablet_upload() && tab.is_section() {
                                "选集".to_owned()
                            } else if tab == Tab::Parts
                                && ctx.get().is_tablet()
                                && self.data.with(|d| d.series().is_none())
                            {
                                format!("分 P ({})", self.count_for(tab))
                            } else if tab == Tab::Parts && ctx.get().is_tablet() {
                                "分集".to_owned()
                            } else {
                                tab.label().to_owned()
                            };
                            TabItem::new(title).with_test_id(if self.lower {
                                format!("detail-bottom-tab-{i}")
                            } else if sidebar() && tab == Tab::About {
                                "detail-info".to_owned()
                            } else if tab == Tab::Parts && ctx.get().is_tablet() {
                                "detail-parts".to_owned()
                            } else {
                                format!("detail-tab-{i}")
                            })
                        })
                        .collect()
                },
                move || visible_index(self.tab.get()).filter(|_| !self.sidebar_collapsed()),
                move || match self.focus.get() {
                    Focus::Tab(i) => self.tabs.get().get(i).copied().and_then(visible_index),
                    _ => None,
                },
                move |i| {
                    self.shell.note_touch_input();
                    if let Some(&(index, _)) = indices.get_untracked().get(i) {
                        self.select_tab(index);
                    }
                },
            )))
            .child(when(
                move || {
                    self.split_available()
                        && self.inline.get().h >= ui_model::split_sidebar::MIN_HEIGHT
                },
                move || self.split_button(),
            ))
            .child(dynamic(move || {
                let g = self.inline.get();
                (!g.two_pane && ctx.get().is_tablet() && g.h < 680. && self.locatable()).then(
                    || {
                        view()
                            .flex_none()
                            .flex_row()
                            .items_center()
                            .child(self.locator_button(true))
                            .child(
                                (self.tab.get() == Tab::Collection)
                                    .then(|| self.collection_style()),
                            )
                    },
                )
            }))
            .child(dynamic(move || {
                (self.shell.tv && self.inline.get().two_pane && self.locatable())
                    .then(|| self.locator_button(true))
            }))
    }

    fn locatable(self) -> bool {
        matches!(self.tab.get(), Tab::Parts | Tab::Collection | Tab::Seasons) && self.count() > 1
    }

    fn browser_body(
        self,
        current: impl Fn(Tab) -> Tab + 'static,
        render: impl Fn(Tab) -> nsh_core::element::AnyElement + 'static,
    ) -> View {
        swipe_tabs(self.shell, move |swipe| {
            if !self.discussion.in_replies()
                && !self.player.reading()
                && !self.inspector_hidden()
                && let Some(i) = swipe.index(
                    &self.tabs.get_untracked(),
                    current(self.tab.get_untracked()),
                )
            {
                self.select_tab(i);
            }
        })
        .flex_1()
        .min_h_0()
        .child(dynamic(move || render(self.tab.get())))
    }

    fn section(self, tab: Tab) -> nsh_core::element::AnyElement {
        match tab {
            Tab::Queue => self.queue_list().into_element(),
            Tab::Collection => self.collection_list().into_element(),
            Tab::Seasons => self.seasons().into_element(),
            Tab::Chapters => self.chapters().into_element(),
            Tab::Danmaku => self.timeline(false).into_element(),
            Tab::Related => self.related_list(false).into_element(),
            Tab::Parts => self.parts_list().into_element(),
            Tab::Comments => self.comment_panel(false).into_element(),
            Tab::Notes => self.note_view().into_element(),
            Tab::About if self.tablet_upload() => match self.workspace.actions() {
                Some(panel) => self.phone_overview(panel).into_element(),
                None => self.about_detail().into_element(),
            },
            Tab::About => self.about_detail().into_element(),
        }
    }

    fn pane(self, tabs: View, body: View) -> View {
        let g = self.inline;
        view()
            .flex_1()
            .flex_col()
            .min_h_0()
            .accessibility_elements_hidden(move || {
                self.discussion.reading()
                    || self.player.reading()
                    || (self.discussion.in_replies()
                        && (self.tablet_upload() || self.workspace.phone().is_some()))
            })
            .child(tabs)
            .child(dynamic(move || {
                if !self.split_available() || !self.tab.get().is_section() {
                    return None;
                }
                let tabs = self.tabs.get();
                let sections = tabs
                    .iter()
                    .copied()
                    .filter(|t| t.is_section())
                    .collect::<Vec<_>>();
                (sections.len() > 1).then(|| {
                    view()
                        .flex_none()
                        .flex_row()
                        .children(sections.into_iter().map(move |tab| {
                            view()
                                .flex_1()
                                .h(px(32.))
                                .items_center()
                                .justify_center()
                                .role(AccessibilityRole::Tab)
                                .label(tab.label())
                                .on_press(move || {
                                    self.shell.note_touch_input();
                                    self.switch(tab);
                                })
                                .child(label(
                                    tab.label(),
                                    13.,
                                    if tab == self.tab.get() {
                                        tokens::INK
                                    } else {
                                        tokens::MUTED
                                    },
                                ))
                        }))
                })
            }))
            .child(dynamic(move || {
                (g.get().two_pane && !self.shell.tv && self.locatable()).then(|| {
                    let ctx = self.shell.ui_ctx;
                    let button = |glyph, name, forward| {
                        crate::kit::controls::sized_icon_button(
                            ctx,
                            glyph,
                            name,
                            32.,
                            || false,
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.player.step(if forward {
                                    mobile_client::playlist::Move::Next
                                } else {
                                    mobile_client::playlist::Move::Previous
                                });
                            },
                        )
                        .opacity(move || {
                            self.player.part.get();
                            if self.player.can_step(forward) {
                                1.
                            } else {
                                0.4_f32
                            }
                        })
                    };
                    view()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .child(self.locator_button(true))
                        .child(view().flex_1())
                        .child((self.tab.get() == Tab::Collection).then(|| self.collection_style()))
                        .when(self.tab.get() != Tab::Seasons, |v| {
                            v.children([
                                button(PREV, "上一集", false).test_id("episode-prev"),
                                button(NEXT, "下一集", true).test_id("episode-next"),
                                crate::kit::controls::sized_icon_button(
                                    ctx,
                                    REPEAT,
                                    "播完后",
                                    32.,
                                    || false,
                                    || false,
                                    move || {
                                        self.shell.note_touch_input();
                                        self.player.end_options();
                                    },
                                )
                                .test_id("episode-order"),
                            ])
                        })
                })
            }))
            .child(dynamic(move || {
                (!g.get().two_pane
                    && self.locatable()
                    && !(self.shell.policy().is_tablet() && g.get().h < 680.))
                    .then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .child(self.locator_button(false).flex_1())
                            .child(
                                (self.tab.get() == Tab::Collection
                                    && self.shell.policy().is_tablet())
                                .then(|| self.collection_style()),
                            )
                    })
            }))
            .child(body)
            .child(when(
                move || self.split_recommendations(),
                move || self.sidebar_recommendations(),
            ))
    }

    fn inspector_hidden(self) -> bool {
        self.player.fills_window() && !self.theater_sidebar.get()
    }

    fn inspector(self, tabs: View, body: View, replies: impl IntoElement) -> View {
        let g = self.inline;
        view()
            .accessibility_elements_hidden(move || self.inspector_hidden())
            .absolute()
            .bg(tokens::BG)
            .flex_col()
            .overflow_hidden()
            .pl(move || {
                px(if g.get().two_pane {
                    self.shell.ui_ctx.get().detail_gap()
                        + if self.shell.tv {
                            0.
                        } else {
                            ui_model::design::SMALL_GAP
                        }
                } else {
                    0.
                })
            })
            .pr(move || {
                px(if g.get().two_pane && !self.shell.tv {
                    ui_model::design::SMALL_GAP
                } else {
                    0.
                })
            })
            .border_color(tokens::hairline)
            .left(move || {
                px(if self.inspector_hidden() {
                    window().width.0 + 1.
                } else {
                    g.get().panel().0
                })
            })
            .top(move || px(g.get().panel().1))
            .w(move || px(g.get().panel().2))
            .h(move || px(g.get().panel().3))
            .child(
                view()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.sidebar_panes(self.pane(tabs, body)))
                    .child(replies),
            )
            .child(when(
                move || {
                    g.get().two_pane && !self.inspector_hidden() && !self.player.showing_story()
                },
                move || {
                    crate::sidebar::Sidebar::Detail.divider_at(self.shell, move || {
                        g.get_untracked().panel().2 - self.shell.policy_untracked().detail_gap()
                    })
                },
            ))
            .child(when(
                move || self.player.reading() && !self.player.fills_window(),
                move || self.player.reader_view(),
            ))
    }

    /// Non-intrusive in-fullscreen Right Drawer on TV (`AdaptiveSheet`) with switchable
    /// Episodes / Related / Comments tabs — 100% Siri Remote navigable over playing video!
    fn fullscreen_drawer_layer(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            if self.shell.in_pip.get() {
                return None;
            }
            if self.player.fills_window() && self.player.reading() {
                let mut config = SheetConfig::new("fullscreen-reader", "字幕列表").without_header();
                config.alongside_video = true;
                return Some(
                    adaptive_sheet(
                        ctx,
                        config,
                        move || self.player.close_reader(),
                        view().flex_1().child(self.player.reader_view()),
                    )
                    .child(when(
                        move || ctx.get().playback_panel_insets().right > 0.,
                        move || crate::sidebar::Sidebar::Fullscreen.divider(self.shell),
                    )),
                );
            }
            let current = self.player.drawer_tab()?;
            let tabs = self.drawer_tabs();
            let backing = self.drawer_backing_tab(current);
            let has_tabs = tabs.len() > 1;
            let mut config =
                SheetConfig::new("player-fullscreen-drawer", current.label()).translucent();
            config.alongside_video = true;
            if has_tabs {
                config = config.without_header();
            }
            let dismiss = move || {
                if !self.discussion.key("back") {
                    self.player.dismiss_drawer();
                }
            };
            let select = move |tab| {
                if tab != current && self.discussion.in_replies() {
                    self.discussion.close_replies();
                }
                self.player.open_drawer(tab);
            };
            let tab_bar = has_tabs.then(|| {
                view()
                    .flex_none()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .min_h(move || px(if ctx.get().is_tv() { 52. } else { 48. }))
                    .pl(move || {
                        px(if ctx.get().is_tv() {
                            tokens::space::XS
                        } else {
                            tokens::space::SM
                        })
                    })
                    .pr(px(tokens::space::XS))
                    .border_b_1()
                    .border_b_color(tokens::hairline)
                    .child(when(
                        move || !ctx.get().is_tv(),
                        move || {
                            view()
                                .size(move || {
                                    px(ControlScale::for_distance(ctx.get().distance).button)
                                })
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .rounded(px(tokens::radius::MD))
                                .role(AccessibilityRole::Button)
                                .label("关闭")
                                .hover(|s| s.bg(tokens::HOVER))
                                .active(|s| s.opacity(0.75))
                                .on_press(move || {
                                    self.shell.note_touch_input();
                                    dismiss();
                                })
                                .child(dynamic(move || {
                                    let size = ControlScale::for_distance(ctx.get().distance).icon;
                                    icon(CLOSE, size, || tokens::INK.rgba())
                                }))
                        },
                    ))
                    .child(self.drawer_strip.view(
                        ctx,
                        move || {
                            self.drawer_tabs()
                                .into_iter()
                                .enumerate()
                                .map(|(i, t)| {
                                    let title = t.label();
                                    TabItem::new(title).with_test_id(format!("drawer-tab-{i}"))
                                })
                                .collect()
                        },
                        move || {
                            let active = self.player.drawer_tab();
                            self.drawer_tabs()
                                .into_iter()
                                .position(|t| Some(t) == active)
                                .unwrap_or(0)
                        },
                        || None,
                        move |idx| {
                            let list = self.drawer_tabs();
                            if let Some(&t) = list.get(idx) {
                                self.shell.note_touch_input();
                                select(t);
                            }
                        },
                    ))
            });

            let content = match backing {
                Tab::Queue | Tab::Parts | Tab::Collection => {
                    self.drawer_episodes_list(backing).into_element()
                }
                Tab::Danmaku => self.timeline(true).into_element(),
                Tab::Related => self.related_list(true).into_element(),
                Tab::Comments => self.comment_panel(true).into_element(),
                _ => Notice::Empty
                    .panel(self.shell.ui_ctx, "暂无内容", None)
                    .into_element(),
            };

            let panel = if has_tabs {
                swipe_tabs(self.shell, move |swipe| {
                    if !self.discussion.in_replies()
                        && let Some(index) = swipe.index(&tabs, current)
                    {
                        select(tabs[index]);
                    }
                })
            } else {
                view()
            };
            let body = view().flex_1().flex_col().children(tab_bar).child(
                view()
                    .flex_1()
                    .child(panel.flex_1().child(content))
                    .children(
                        (backing == Tab::Comments)
                            .then(|| self.discussion.replies(self.drawer_panel)),
                    ),
            );

            Some(adaptive_sheet(ctx, config, dismiss, body).child(when(
                move || ctx.get().playback_panel_insets().right > 0.,
                move || crate::sidebar::Sidebar::Fullscreen.divider(self.shell),
            )))
        })
    }

    fn drawer_episodes_list(self, backing: Tab) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let count = self.count_for(backing);
        let active_idx = untracked(|| self.active_row(backing));
        let focus = self.drawer_row(FullscreenDrawerTab::Episodes);
        let data = self.data;
        let list = list(count, move |at| {
            let label_fn = move || {
                let i = at.index();
                match backing {
                    Tab::Queue => self
                        .nav
                        .playlist
                        .queue
                        .with(|q| {
                            let list = q.as_ref()?.list();
                            let source = ui_model::playlist::playback_position(
                                i,
                                list.entries().len(),
                                list.order(),
                            );
                            list.entries()
                                .get(source)
                                .map(|c| format!("{}  ·  {}", i + 1, c.title()))
                        })
                        .unwrap_or_default(),
                    Tab::Parts => {
                        let d = data.get();
                        if let Some(series) = d.series() {
                            series
                                .episode(i)
                                .map(|e| format!("{}  ·  {}", i + 1, e.title))
                                .unwrap_or_default()
                        } else {
                            d.video
                                .parts
                                .get(i)
                                .map(|p| format!("P{}  ·  {}", p.number, p.title))
                                .unwrap_or_default()
                        }
                    }
                    Tab::Collection => {
                        if i == 0 {
                            data.get().collection_history.continuation().label()
                        } else {
                            data.get()
                                .video
                                .collection
                                .as_ref()
                                .and_then(|c| c.episodes.get(i - 1))
                                .map(|e| format!("{i}  ·  {}", e.title))
                                .unwrap_or_default()
                        }
                    }
                    _ => String::new(),
                }
            };
            let selected = move || active_idx == Some(at.index());
            kit::sheet::sheet_row(
                ctx,
                None,
                label_fn,
                None,
                move || focus.get() == at.index(),
                selected,
                false,
                true,
                move || {
                    self.shell.note_touch_input();
                    self.choose_drawer(FullscreenDrawerTab::Episodes, at.index());
                },
            )
        })
        .flex_1()
        .content_padding(px(tokens::space::SM))
        .row_gap(px(tokens::space::XS))
        .estimated_item_size(px(ctx.get_untracked().sheet_row_height()));
        self.drawer_list(FullscreenDrawerTab::Episodes, list)
    }

    fn drawer_list(self, tab: FullscreenDrawerTab, list: List) -> List {
        let focus = self.drawer_row(tab);
        let initial = focus.get_untracked();
        list.element_ref(&self.drawer_panel)
            .initial_scroll_index(initial)
            .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
            .on_viewable_items_change(move |v: &ViewableItems| {
                if self.shell.policy_untracked().is_touch()
                    && !(tab == FullscreenDrawerTab::Comments && self.discussion.in_replies())
                    && let Some((first, last)) = v.viewable
                    && !(first..=last).contains(&focus.get_untracked())
                {
                    focus.set(first);
                }
            })
    }

    /// Focusable list row helper — strictly guards focus ring via `ctx.shows_focus_ring()`
    /// so touch taps never leave a stuck blue focus border (`detail.rs:1058` fix).
    fn row(self, at: Position) -> View {
        let ctx = self.shell.ui_ctx;
        let base = view()
            .w_full()
            .p(px(tokens::space::SM - 2.))
            .hover(|s| s.bg(tokens::HOVER))
            .on_press(move || {
                self.shell.note_touch_input();
                self.choose(at.index());
            });
        focus_ring_only(
            base,
            ctx,
            move || self.focus.get() == Focus::Row(at.index()),
            tokens::radius::MD,
        )
    }

    fn chapters(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_1()
            .child(
                list(
                    move || self.player.chapter_count() + 1,
                    move |at| {
                        self.row(at).h(px(62.)).justify_center().child(
                            text(move || self.player.chapter_label(at.index()))
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).body)
                                })
                                .text_color(tokens::INK)
                                .number_of_lines(1),
                        )
                    },
                )
                .element_ref(&self.panel)
                .on_scroll(move |event: &ScrollEvent| {
                    self.scroll.replace(*event);
                })
                .estimated_item_size(px(62.))
                .content_padding(px(tokens::space::SM + 2.))
                .flex_1(),
            )
            .child(dynamic(move || {
                self.player.chapter_status().map(|msg| {
                    text(msg)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                        .text_color(tokens::MUTED)
                        .m(px(14.))
                        .on_press(move || self.player.retry_chapters())
                })
            }))
    }

    fn related_cover(self, index: impl Fn() -> usize + Copy + 'static, width: u16) -> VideoCover {
        VideoCover::new(self.shell.ui_ctx, move || {
            self.related.with(|rows| {
                rows.get(index())
                    .map(|card| video_item(card, catalog::thumbnail(card.cover.as_deref(), width)))
                    .unwrap_or_default()
            })
        })
    }

    fn related_card(
        self,
        index: impl Fn() -> usize + Copy + 'static,
        grid_tile: bool,
        drawer: bool,
        secondary: bool,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let cover = self.related_cover(index, if grid_tile { 480 } else { 360 });
        let focused = move || {
            if secondary {
                self.focus.get() == Focus::Recommendation(index())
            } else if drawer {
                self.drawer_row(FullscreenDrawerTab::Related).get() == index()
            } else {
                matches!(self.tab.get(), Tab::Related | Tab::About)
                    && self.focus.get() == Focus::Row(index())
            }
        };
        let open = move || {
            self.shell.note_touch_input();
            if secondary {
                self.focus.set(Focus::Recommendation(index()));
                self.choose_in(Tab::Related, index());
            } else if drawer {
                self.choose_drawer(FullscreenDrawerTab::Related, index());
            } else {
                self.choose_in(Tab::Related, index());
            }
        };
        if !drawer && self.workspace.actions().is_some() {
            let row = VideoRow {
                cover,
                width: computed(move || if ctx.get().is_tv() { 115. } else { 96. }),
            };
            return row.sidebar(index, focused, open, move || {
                self.shell.note_touch_input();
                self.focus.set(if secondary {
                    Focus::Recommendation(index())
                } else {
                    Focus::Row(index())
                });
                self.more_related(index());
            });
        }
        if !grid_tile {
            return VideoRow {
                cover,
                width: computed(move || if ctx.get().is_tv() { 144. } else { 132. }),
            }
            .render(false, focused, || false, open);
        }
        let title = move || {
            self.related.with(|rows| {
                rows.get(index())
                    .map_or_else(String::new, |item| item.title.clone())
            })
        };
        let owner = move || {
            self.related.with(|rows| {
                rows.get(index())
                    .map_or_else(String::new, |item| item.owner.clone())
            })
        };
        let sizes = TypeScale::ARMS_LENGTH;
        let base = ui_nsh_widgets::RelatedStyle::tile(
            cover.thumbnail().w_full(),
            text(title),
            text(owner),
            [tokens::INK, tokens::MUTED],
            tokens::space::SM,
            [sizes.card_title, sizes.meta],
        )
        .label(title)
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .bg(tokens::SURFACE)
        .hover(|s| s.bg(tokens::HOVER))
        .on_press(open)
        .when(self.workspace.actions().is_some(), |v| {
            v.on_context_menu(move |_: &ContextMenuEvent| {
                self.shell.note_touch_input();
                self.more_related(index());
            })
        });
        focus_ring_only(base, ctx, focused, tokens::radius::MD)
    }
    fn related_status(self) -> View {
        let ctx = self.shell.ui_ctx;
        match self.related_state.get() {
            RelatedState::Idle | RelatedState::Loading => {
                Notice::Loading.panel(ctx, "正在加载推荐…", None)
            }
            RelatedState::Failed => Notice::Error.action(
                ctx,
                "推荐加载失败",
                "重试",
                move || self.focus.get() == Focus::Row(0),
                move || self.load_related(),
            ),
            RelatedState::Ready => Notice::Empty.panel(ctx, "暂无相关视频", None),
        }
    }
    fn related_list(self, drawer: bool) -> impl IntoElement {
        self.recommendation_rows(drawer, false)
    }

    fn related_columns(self, drawer: bool) -> usize {
        if drawer {
            self.shell.policy().drawer_related_columns()
        } else if self.shell.policy().is_tablet()
            && !self.inline.get().two_pane
            && self.inline.get().w >= ui_model::design::RELATED_GRID_MIN_WIDTH
        {
            2
        } else {
            1
        }
    }

    fn recommendation_rows(self, drawer: bool, secondary: bool) -> impl IntoElement {
        let columns = computed(move || self.related_columns(drawer));
        dynamic(move || {
            let count = self.related.with(Vec::len);
            if count == 0 {
                return self.related_status().into_element();
            }
            let columns = columns.get();
            let tiles = drawer && columns == 2;
            let list = list(count, move |at| {
                self.related_card(move || at.index(), tiles, drawer, secondary)
                    .bind_test_id(move || {
                        format!(
                            "{}-related-{}",
                            if drawer { "drawer" } else { "detail" },
                            at.index()
                        )
                    })
            })
            .flex_1()
            .columns(columns as u32)
            .column_gap(px(tokens::space::SM))
            .estimated_item_size(px(if tiles {
                270.
            } else if self.shell.tv {
                98.
            } else {
                90.
            }))
            .content_padding(px(if secondary && !self.shell.tv {
                0.
            } else {
                tokens::space::SM
            }))
            .row_gap(px(tokens::space::XS + 2.));
            if drawer {
                self.drawer_list(FullscreenDrawerTab::Related, list)
            } else {
                list.on_scroll(move |event: &ScrollEvent| {
                    self.recommendation_offset.replace(event.offset.y.0.max(0.));
                })
                .element_ref(if secondary {
                    &self.recommendations
                } else {
                    &self.panel
                })
                .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
            }
            .into_element()
        })
    }

    fn parts_list(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let compact = move || !self.shell.tv && self.inline.get().two_pane;
        let items = self.data;
        let selected = items.get().series().map(|s| s.active_index());
        let start = untracked(|| self.active_episode(Tab::Parts)).unwrap_or_default();
        list(self.count(), move |at| {
            let part = move || {
                let data = items.get();
                if let Some(series) = data.series() {
                    let episode = series.episode(at.index())?;
                    let badge = episode
                        .badge
                        .clone()
                        .or_else(|| episode.preview.as_ref().map(|_| "试看".into()))
                        .unwrap_or_else(|| format!("{}", at.index() + 1));
                    let title = series.section_name(at.index()).map_or_else(
                        || episode.title.clone(),
                        |name| format!("{name}  ·  {}", episode.title),
                    );
                    let title =
                        collections::watch_title(&series.info.viewing.history, at.index(), title);
                    Some((badge, title, episode.duration_ms / 1000))
                } else {
                    let part = data.video.parts.get(at.index())?;
                    Some((
                        format!("P{}", part.number),
                        collections::watch_title(
                            &data.part_history,
                            at.index(),
                            part.title.clone(),
                        ),
                        part.duration.map_or(0, |d| d.as_secs()),
                    ))
                }
            };
            let playing = move || match selected {
                Some(active) => active == at.index(),
                None => items
                    .get()
                    .video
                    .parts
                    .get(at.index())
                    .is_some_and(|p| p.number == self.player.part.get()),
            };
            widgets::episode_button(
                self.row(at),
                move || part().map_or_else(String::new, |p| format!("{} {}", p.0, p.1)),
                playing,
            )
            .min_h(move || px(if compact() { PART_HEIGHT } else { 56. }))
            .justify_center()
            .bg(move || {
                if shows_focus(ctx.get(), self.focus.get() == Focus::Row(at.index())) {
                    tokens::FOCUS_FILL.rgba()
                } else if playing() {
                    tokens::SELECTION.rgba()
                } else {
                    transparent()
                }
            })
            .child(dynamic(move || {
                let (number, title, seconds) = part()?;
                Some(
                    widgets::Episode {
                        number,
                        title,
                        duration: (seconds > 0).then(|| clock(seconds)),
                        selected: playing(),
                        lines: if compact() { 1 } else { 2 },
                        font: if compact() {
                            14.
                        } else {
                            TypeScale::for_distance(ctx.get().distance).body
                        },
                        ..Default::default()
                    }
                    .render(),
                )
            }))
        })
        .flex_1()
        .estimated_item_size(move || px(if compact() { PART_HEIGHT } else { 60. }))
        .initial_scroll_index(start)
        .on_scroll(move |event: &ScrollEvent| {
            self.scroll.replace(*event);
        })
        .row_gap(move || px(if compact() { 0. } else { tokens::space::XS }))
        .content_padding(move || {
            px(if compact() {
                4.
            } else {
                tokens::space::SM + 2.
            })
        })
        .element_ref(&self.panel)
        .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
    }

    fn about_links(self) {
        let data = self.data.get();
        self.links.menu(
            &data.description,
            self.author().map(|uid| (uid, data.video.owner.as_str())),
            &[],
        );
    }

    fn credits(self, data: &Detail, font: f32) -> View {
        let staff = &data.video.staff;
        let series = data.series().map(|s| &s.info);
        view()
            .gap(px(6.))
            .child(series.map(|season| {
                let items = [
                    Some(season.title.clone()),
                    season
                        .rating
                        .map(|rating| format!("评分 {:.1}", rating.score)),
                    season.update.clone(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
                widgets::season_info(&items, font / 14.)
            }))
            .child((!staff.is_empty()).then(|| {
                widgets::staff_strip(
                    staff.iter().map(|staff| {
                        let name = if staff.role.is_empty() {
                            staff.name.clone()
                        } else {
                            format!("{} · {}", staff.role, staff.name)
                        };
                        (name, staff.mid.is_some())
                    }),
                    font / 14.,
                    move |index| {
                        if let Some(mid) = self
                            .data
                            .get()
                            .video
                            .staff
                            .get(index)
                            .and_then(|staff| staff.mid)
                        {
                            self.shell.note_touch_input();
                            self.text_action(mobile_client::rich::Action::Open(Target::Creator(
                                mid.into(),
                            )));
                        }
                    },
                )
            }))
            .child(self.workspace.actions().map(|panel| {
                dynamic(move || {
                    let tags = panel.tags.get();
                    (!tags.is_empty()).then(|| {
                        widgets::tags(tags, font / 14., move |index| {
                            if let Some(term) =
                                panel.tags.with_untracked(|tags| tags.get(index).cloned())
                            {
                                self.shell.note_touch_input();
                                self.search_tag(term);
                            }
                        })
                    })
                })
            }))
    }

    fn bvid(self, value: String, font: f32) -> View {
        widgets::identifier(value.clone(), font, self.shell.clipboard, false).when(
            self.shell.clipboard,
            |row| {
                row.role(AccessibilityRole::Button)
                    .label("复制 BV 号")
                    .on_press(move || self.player.copy_text(value.clone(), false, "BV 号已复制"))
            },
        )
    }

    fn about_detail(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        let v = &data.video;
        let mut stats = Vec::new();
        if let Some(s) = &v.stats {
            for (count, name) in [
                (s.views, "播放"),
                (s.likes, "赞"),
                (s.coins, "投币"),
                (s.favorites, "收藏"),
                (s.danmaku, "弹幕"),
                (s.replies, "评论"),
            ] {
                if let Some(value) = count {
                    stats.push(format!("{} {name}", number(value)));
                }
            }
        }
        let mut meta = Vec::new();
        if let Some(date) = v
            .published_at
            .map(mobile_client::rich::posted)
            .filter(|date| !date.is_empty())
        {
            meta.push(date);
        }
        let size = TypeScale::for_distance(ctx.get_untracked().distance).body;
        scroll()
            .flex_1()
            .element_ref(&self.panel)
            .on_scroll(move |event: &ScrollEvent| {
                self.scroll.replace(*event);
            })
            .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
            .border(move || px(focus_border_width(ctx.get())))
            .border_color(move || {
                if shows_focus(ctx.get(), self.focus.get() == Focus::Row(0)) {
                    tokens::FOCUS_RING.rgba()
                } else {
                    transparent()
                }
            })
            .child(
                view()
                    .flex_col()
                    .gap(px(tokens::space::LG))
                    .p(px(tokens::space::LG + 2.))
                    .child(widgets::heading(v.title.clone(), size + 2.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::SM + 2.))
                            .when(self.author().is_some(), |t| {
                                t.role(AccessibilityRole::Button)
                                    .label("打开作者主页")
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        self.open_author();
                                    })
                            })
                            .child(
                                (data.local().is_none())
                                    .then(|| rich::avatar(v.owner_avatar.as_deref(), 38.)),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .gap(px(tokens::space::XS))
                                    .child(label(
                                        if data.local().is_some() {
                                            "已保存到此设备".to_owned()
                                        } else {
                                            v.owner.clone()
                                        },
                                        size,
                                        tokens::ACCENT,
                                    ))
                                    .child(self.bvid(v.bvid.to_string(), size - 2.))
                                    .child((!meta.is_empty()).then(|| {
                                        label(meta.join("  ·  "), size - 2., tokens::MUTED)
                                    })),
                            ),
                    )
                    .child((!stats.is_empty()).then(|| {
                        view()
                            .w_full()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(tokens::space::MD))
                            .children(
                                stats
                                    .into_iter()
                                    .map(|stat| label(stat, size - 1., tokens::MUTED)),
                            )
                    }))
                    .child((!data.description.choices.is_empty()).then(|| {
                        view()
                            .h(px(
                                ControlScale::for_distance(ctx.get_untracked().distance).button
                            ))
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label("打开简介中的时间点和链接")
                            .test_id("description-links")
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.about_links();
                            })
                            .child(label(
                                format!("相关内容  ·  {} 项  ›", data.description.choices.len()),
                                size,
                                tokens::ACCENT,
                            ))
                    }))
                    .child(self.links.prose(&data.description, size))
                    .child(self.credits(&data, size)),
            )
    }
}

/// Format the compact stats summary (`播放 · 赞 · 收藏 · 弹幕`) shown below Detail titles.
fn format_stats_line(stats: Option<&app_core::video::VideoStats>) -> String {
    let Some(s) = stats else {
        return String::new();
    };
    let mut parts = Vec::with_capacity(4);
    for (count, unit) in [
        (s.views, "播放"),
        (s.likes, "赞"),
        (s.favorites, "收藏"),
        (s.danmaku, "弹幕"),
    ] {
        if let Some(value) = count {
            parts.push(format!("{} {unit}", number(value)));
        }
    }
    parts.join("  ·  ")
}

#[cfg(test)]
mod tests {
    use super::{Details, Layout, Tab, UiFamily, format_stats_line, intro_preview};
    use crate::policy::{DeviceKind, InputMode, Inset, UiContext};
    use nsh_core::prelude::{Size, px};

    fn make_ctx(
        device: DeviceKind,
        input: InputMode,
        w: f32,
        h: f32,
        safe: Inset,
        sw: Option<f32>,
    ) -> UiContext {
        UiContext::from_metrics(
            device,
            input,
            Size {
                width: px(w),
                height: px(h),
            },
            safe,
            sw,
        )
    }

    #[test]
    fn portrait_video_uses_more_space_without_hiding_the_details() {
        let height = |aspect| Layout::inline_height(400., 800., aspect);
        assert_eq!(height(16. / 9.), 225.);
        assert_eq!(height(4. / 3.), 300.);
        assert_eq!(height(9. / 16.), 488.);
        assert_eq!(height(2.4), 225.);
        assert_eq!(height(f32::NAN), 225.);
        assert_eq!(Layout::inline_height(400., 460., 9. / 16.), 240.);
        assert_eq!(
            Layout::inline_height(400., 320., 9. / 16.),
            Layout::inline_height(400., 320., 16. / 9.)
        );
    }

    #[test]
    fn detail_layout_adapts_across_all_six_form_factors() {
        let tablet = |w, h| {
            make_ctx(
                DeviceKind::Handheld,
                InputMode::Touch,
                w,
                h,
                Inset::ZERO,
                Some(800.),
            )
        };
        for (width, height) in [
            (380., 720.),
            (800., 600.),
            (800., 1280.),
            (1280., 800.),
            (1200., 390.),
        ] {
            let ctx = tablet(width, height);
            let layout = Layout::read(ctx, false, 16. / 9.);
            assert_eq!(ctx.family(), UiFamily::LargeScreen);
            let (x, y, w, h) = layout.panel();
            assert!(layout.summary_h >= 44.);
            assert!(w > 220. && h > 120. && x + w <= width + 0.1 && y + h <= height + 0.1);
            if layout.two_pane {
                assert!(x >= layout.player_w);
                assert_eq!(layout.player_h, Layout::read(ctx, false, 9. / 16.).player_h);
            } else {
                assert_eq!(y, layout.player_h + layout.summary_h);
            }
            let full = Layout::read(ctx, true, 9. / 16.);
            assert_eq!(
                (full.player_w, full.player_h, full.summary_h),
                (width, height, 0.)
            );
        }
        for height in [720., 800.] {
            for safe in [Inset::new(24., 0., 56., 0.), Inset::new(32., 48., 16., 8.)] {
                let ctx = make_ctx(
                    DeviceKind::Handheld,
                    InputMode::Touch,
                    1280.,
                    height,
                    safe,
                    Some(800.),
                );
                let frame = Layout::read(ctx, false, 16. / 9.).tablet_upload();
                let (x, y, w, h) = frame.panel();
                assert!(frame.two_pane);
                assert_eq!(y, frame.y);
                assert!(y > safe.top + ctx.top_bar_height());
                assert!(x + w <= 1280. - safe.right);
                assert!(y + h <= height - safe.bottom);
            }
        }
        let wide = tablet(1280., 800.);
        let upload = Layout::read(wide, false, 16. / 9.).tablet_upload();
        let share = upload.player_w / (upload.w - wide.detail_gap());
        assert!((0.68..=0.71).contains(&share));
        let landscape = tablet(1280., 720.);
        let upload = Layout::read(landscape, false, 16. / 9.).tablet_upload();
        assert_eq!(upload.summary_h, 0.);
        assert_eq!(upload.player_h, upload.h);
        let portrait = tablet(800., 1200.);
        let overview = Layout::read(portrait, false, 16. / 9.).tablet_upload();
        assert_eq!(overview.panel().1, 450.);
        let mut short = tablet(1440., 720.);
        let auto = Layout::read(short, false, 16. / 9.);
        assert!((auto.player_w / auto.player_h - 16. / 9.).abs() < 0.01);
        assert!(auto.panel().2 > 320. + short.detail_gap());
        short.sidebars.detail = Some(260);
        let manual = Layout::read(short, false, 16. / 9.);
        assert_eq!(manual.panel().2, 260. + short.detail_gap());
        let tv = make_ctx(
            DeviceKind::AndroidTv,
            InputMode::DpadRemote,
            960.,
            540.,
            Inset::ZERO,
            Some(540.),
        );
        let layout = Layout::read(tv, false, 16. / 9.);
        assert!(layout.two_pane && layout.summary_h > 150.);
        assert_eq!((layout.x, layout.y), (92., 73.));
        assert!((layout.player_w / layout.player_h - 16. / 9.).abs() < 0.01);
        for (width, height) in [(412., 915.), (915., 412.), (985., 600.)] {
            let ctx = make_ctx(
                DeviceKind::Handheld,
                InputMode::Touch,
                width,
                height,
                Inset::ZERO,
                Some(412.),
            );
            let layout = Layout::read(ctx, false, 16. / 9.);
            assert!(!layout.two_pane);
            assert_eq!(layout.summary_h, 0.);
            assert_eq!(layout.player_w, width);
        }
    }

    #[test]
    fn browsing_tabs_are_independent_of_workspace_width() {
        assert!(
            Details::remote_tabs(false, false, true, false, false, true, false).as_ref()
                == [
                    Tab::Related,
                    Tab::Parts,
                    Tab::Comments,
                    Tab::About,
                    Tab::Notes
                ]
        );
        assert!(
            Details::remote_tabs(true, true, false, false, false, false, true).as_ref()
                == [
                    Tab::Queue,
                    Tab::Parts,
                    Tab::Seasons,
                    Tab::Comments,
                    Tab::About
                ]
        );
        assert!(
            Details::local_tabs(true, true, true, UiFamily::LargeScreen).as_ref()
                == [Tab::Queue, Tab::Chapters, Tab::About, Tab::Danmaku]
        );
        assert!(
            Details::local_tabs(true, true, true, UiFamily::Phone).as_ref()
                == [Tab::About, Tab::Queue, Tab::Chapters]
        );
        assert!(
            Details::local_tabs(false, false, false, UiFamily::LargeScreen).as_ref()
                == [Tab::About]
        );
        assert_eq!(intro_preview(" 第一行\n 第二行"), "第一行 第二行");
    }

    #[test]
    fn detail_stats_format_cleanly() {
        let stats = app_core::video::VideoStats {
            views: Some(12_300),
            likes: Some(456),
            favorites: Some(78),
            danmaku: Some(90),
            replies: None,
            coins: None,
            shares: None,
        };
        let line = format_stats_line(Some(&stats));
        assert!(
            line.contains("播放")
                && line.contains("赞")
                && line.contains("收藏")
                && line.contains("弹幕")
        );
        assert_eq!(format_stats_line(None), "");
    }
}
