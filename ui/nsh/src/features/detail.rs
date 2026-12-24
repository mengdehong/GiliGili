mod article;
mod collections;
mod download;
mod locator;
mod navigation;
mod notes;
mod phone;
mod queue;
mod saved;

use std::sync::Arc;

use app_core::{comments::Sort, pgc::SeasonLink};
use mobile_client::catalog::{self, Card, Detail, Target};
use nsh_core::element::ImageSrc;

use super::*;
use crate::layouts::detail::Layout;
use comments::Discussion;
use kit::{
    controls::{action_pill, cover_scrim, divider, icon_button},
    focus::{focus_border_width, focus_ring_only, shows_focus},
    sheet::{SheetConfig, adaptive_sheet},
    tabs::{ScrollableTabs, TabItem, swipe_tabs},
};
use navigation::{Bookmark, GridLink};
pub(super) use navigation::{Navigation, ReturnPath};
use player::{FullscreenDrawerTab, Player};
use tokens::{ControlScale, TypeScale};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Queue,
    Related,
    Parts,
    Comments,
    Notes,
    About,
    Chapters,
    Collection,
    Seasons,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::Queue => "队列",
            Self::Related => "推荐",
            Self::Parts => "选集",
            Self::Comments => "评论",
            Self::Notes => "笔记",
            Self::About => "简介",
            Self::Chapters => "章节",
            Self::Collection => "合集",
            Self::Seasons => "系列",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Player,
    Fullscreen,
    Save,
    Download,
    Author,
    Tab(usize),
    Phone(phone::Item),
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
    shell: Shell,
    data: Stored<Arc<Detail>>,
    nav: Navigation,
    grid_link: GridLink,
    player: Player,
    locator: locator::Locator,
    layout: Memo<Layout>,
    tabs: Memo<Arc<[Tab]>>,
    tab_strip: ScrollableTabs,
    drawer_strip: ScrollableTabs,
    tab: Signal<Tab>,
    about_expanded: Signal<bool>,
    focus: Signal<Focus>,
    drawer_focus: [Signal<usize>; 3],
    drawer_panel: ElementRef,
    panel: ElementRef,
    scroll: Stored<ScrollEvent>,
    related: Signal<Vec<Card>>,
    related_state: Signal<RelatedState>,
    get_related: Task,
    discussion: Discussion,
    notes: Option<notes::Panel>,
    phone: Option<phone::Panel>,
    links: rich::Links,
    saved: saved::Button,
}

pub(super) fn page(
    shell: Shell,
    link: Target,
    nav: Navigation,
    grid_link: impl Fn(catalog::Browse, ReturnPath) + 'static,
) -> View {
    let grid_link: GridLink = stored(std::rc::Rc::new(grid_link));
    let previous = nav.take();
    if let Target::Reading(source) = link {
        let restore = match previous {
            Some(navigation::Previous::Article(location)) => Some(location),
            _ => None,
        };
        return article::page(shell, source, nav, grid_link, restore);
    }
    if let Some(navigation::Previous::Video(resume)) = previous {
        let resume = *resume;
        return view()
            .absolute()
            .inset_0()
            .bg(rgb(tokens::BG))
            .test_id("detail")
            .child(
                Details::new(shell, resume.data.clone(), nav, grid_link, Some(resume)).render(),
            );
    }
    let request = Task::new();
    let loading = signal_with(None, SignalEquals::Never);
    let target = stored(link);
    let load = move || {
        loading.set(None);
        let link = target.get();
        let queue = shell.client.get().downloads();
        let remember = !nav.skip_progress() && shell.preferences.with_untracked(|p| p.remember());
        shell.load(
            request,
            Priority::Playback,
            move |app| match link {
                Target::Online(link) | Target::Comment(link, _) => {
                    catalog::detail(app, link, remember)
                }
                Target::Series(link) => catalog::season(app, link, None, remember),
                Target::Reading(_) | Target::Live(_) | Target::Creator(_) | Target::Social(_) => {
                    Err(RequestError::Unavailable("请从浏览页打开".into()))
                }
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
    on_host_event("lab.key", move |e| {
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
    view()
        .absolute()
        .inset_0()
        .bg(rgb(tokens::BG))
        .test_id("detail")
        .child(dynamic(move || match loading.get() {
            Some(Ok(data)) => untracked(|| {
                Details::new(shell, data, nav, grid_link, None)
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
                    Some(Err(message)) => notice(message, Some(("重试", load))).into_element(),
                    _ => waiting("正在加载详情…").into_element(),
                })
                .into_element(),
        }))
}

fn inline_layout(
    mut policy: crate::policy::UiContext,
    full: bool,
    aspect: f32,
    phone: bool,
) -> Layout {
    if phone && !full && keyboard_height().0 > policy.safe_area.bottom {
        policy.safe_area.bottom = keyboard_height().0;
        let mut layout = Layout::read(policy, false, aspect);
        if !layout.two_pane {
            layout.player_h = layout.player_h.min((layout.h - 164.).max(1.));
        }
        layout
    } else {
        Layout::read(policy, full, aspect)
    }
}

impl Details {
    fn listen_for_shortcuts(self) {
        use ui_model::shortcuts::Shortcut;

        on_host_event("lab.shortcut", move |e| {
            let Some(key) = e.as_str() else { return };
            if self.phone.is_some_and(|p| p.visible()) {
                return;
            }
            self.player.handle_shortcut(
                key,
                || self.links.visible() || self.discussion.in_replies() || self.saved.confirming(),
                |action| match action {
                    Shortcut::Search => {
                        matches!(self.focus.get_untracked(), Focus::Tab(_) | Focus::Row(_))
                            && self.open_locator(true)
                    }
                    Shortcut::OwnerProfile if self.author().is_some() => {
                        self.open_author();
                        true
                    }
                    Shortcut::VideoDetails => {
                        if let Some(index) = self
                            .tabs
                            .get_untracked()
                            .iter()
                            .position(|&t| t == Tab::About)
                        {
                            if self.player.full.get_untracked() {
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
        resume: Option<Bookmark>,
    ) -> Self {
        let data = stored(detail);
        let related = signal_with(Vec::new(), SignalEquals::Never);
        let locator = locator::Locator::new(shell.tv);
        let player = Player::new(
            shell,
            data,
            player::Launch {
                playlist: nav.playlist,
                start_audio: nav.take_audio_start(),
                opened_from_drawer: nav.opened_from_drawer(),
                returning: resume.as_ref().map(|s| s.player.clone()),
                drawer: resume.as_ref().and_then(|s| s.drawer),
            },
            computed(move || locator.visible()),
            move |target| nav.replace(target),
            related,
        );
        let phone = (shell.phone_navigation && data.get().local().is_none())
            .then(|| phone::Panel::new(shell));
        let layout = computed(move || {
            let policy = shell.policy();
            let mut layout = inline_layout(
                policy,
                player.fills_window(),
                player.inline_aspect(),
                phone.is_some(),
            );
            if player.showing_story() {
                layout.story(policy.is_tv())
            } else {
                if player.drawer.get().is_some() && !shell.in_pip.get() {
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
            let embeds_overview = shell.policy().detail_embeds_info_in_overview();
            Self::tabs_for(&data.get(), queued, has_chapters, embeds_overview)
        });
        let embeds_overview = shell.policy_untracked().detail_embeds_info_in_overview();
        let initial_tab = if embeds_overview {
            Tab::About
        } else {
            Tab::Related
        };
        let links = rich::Links::new(shell, data.get().is_upload(), move || {
            player.key("pause");
        });
        let this = Self {
            shell,
            data,
            nav,
            grid_link,
            player,
            locator,
            layout,
            tabs,
            tab_strip: ScrollableTabs::new(),
            drawer_strip: ScrollableTabs::new(),
            tab: signal(initial_tab),
            about_expanded: signal(false),
            focus: signal(Focus::Player),
            drawer_focus: std::array::from_fn(|_| signal(0)),
            drawer_panel: element_ref(),
            panel: element_ref(),
            scroll: stored(ScrollEvent::default()),
            related,
            related_state: signal(RelatedState::Idle),
            get_related: Task::new(),
            notes: phone.is_none().then(|| notes::Panel::new(shell)),
            phone,
            discussion: Discussion::new(
                shell,
                if phone.is_some() {
                    mobile_client::replies::Topic::phone_video(&data.get().video)
                } else {
                    mobile_client::replies::Topic::video(&data.get().video)
                },
                links,
            ),
            links,
            saved: saved::Button::new(shell, data),
        };
        if let Some(panel) = phone {
            panel.bind(this);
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
            if this.player.drawer.get() == Some(FullscreenDrawerTab::Comments) {
                this.discussion.show();
            }
        });
        if let Some(resume) = resume {
            this.restore(resume);
        } else if let Some(Target::Comment(_, anchor)) = nav.current.get_untracked() {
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
        } else if nav.playlist.queued() {
            this.tab.set(Tab::Queue);
        } else if embeds_overview {
            this.tab.set(Tab::About);
        } else if this.data.get().series().is_some() {
            this.tab.set(Tab::Parts);
        } else if this.data.get().local().is_some() {
            this.tab.set(this.tabs.get_untracked()[0]);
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
        if this.data.get().is_upload() {
            effect(move || {
                let embeds = this.shell.policy().detail_embeds_info_in_overview();
                let tab = this.tab.get();
                let wants_related = tab == Tab::Related
                    || ((phone.is_some() || embeds) && tab == Tab::About)
                    || player.drawer.get() == Some(FullscreenDrawerTab::Related)
                    || player.needs_recommendations();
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
        on_host_event("lab.key", move |value| {
            if !this.player.downloading.get_untracked()
                && let Some(key) = value.as_str()
            {
                this.key(key);
            }
        });
        this
    }

    fn tabs_for(
        detail: &Detail,
        queue: bool,
        has_chapters: bool,
        embeds_overview: bool,
    ) -> Arc<[Tab]> {
        if let Some(local) = detail.local() {
            return Self::local_tabs(
                local.key.kind != app_core::offline::Kind::Audio,
                queue,
                has_chapters,
                embeds_overview,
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
            embeds_overview,
        )
    }

    fn local_tabs(
        is_video: bool,
        queue: bool,
        has_chapters: bool,
        embeds_overview: bool,
    ) -> Arc<[Tab]> {
        let mut tabs = Vec::with_capacity(3);
        if embeds_overview {
            tabs.push(Tab::About);
            if queue {
                tabs.push(Tab::Queue);
            }
            if is_video && has_chapters {
                tabs.push(Tab::Chapters);
            }
        } else {
            if queue {
                tabs.push(Tab::Queue);
            }
            if is_video && has_chapters {
                tabs.push(Tab::Chapters);
            }
            tabs.push(Tab::About);
        }
        tabs.into()
    }

    #[allow(clippy::too_many_arguments)]
    fn remote_tabs(
        is_series: bool,
        has_seasons: bool,
        has_parts: bool,
        has_collection: bool,
        has_chapters: bool,
        has_notes: bool,
        queue: bool,
        embeds_overview: bool,
    ) -> Arc<[Tab]> {
        let mut tabs = Vec::with_capacity(8);
        if embeds_overview {
            tabs.push(Tab::About);
            if queue {
                tabs.push(Tab::Queue);
            }
            if is_series {
                tabs.push(Tab::Parts);
                if has_seasons {
                    tabs.push(Tab::Seasons);
                }
            } else {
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
            tabs.push(Tab::Comments);
            if has_notes {
                tabs.push(Tab::Notes);
            }
            return tabs.into();
        }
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
            move |app| catalog::related(app, &data.video, &filters),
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
        if self.phone.is_some() && tab == Tab::Notes {
            return;
        }
        if tab == Tab::Chapters {
            self.player.retry_chapters();
        }
        if tab == Tab::Comments {
            if self.tab.get_untracked() == tab {
                self.drawer_row(FullscreenDrawerTab::Comments).set(0);
                if self.phone.is_none() {
                    self.discussion.toggle_sort(self.panel);
                }
            } else {
                self.discussion.show();
            }
        }
        if self.tab.get_untracked() != tab {
            if let Some(notes) = self.notes {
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
        if self.phone.is_some_and(|p| p.key(self, "back")) {
            return;
        }
        if self.locator.back() || self.links.key("back") {
            return;
        }
        if self.saved.dismiss() {
            return;
        }
        if self.discussion.key("back") {
            return;
        }
        if self.player.back() {
            return;
        }
        if self.phone.is_some() && !matches!(self.tab.get_untracked(), Tab::About | Tab::Comments) {
            self.select_tab(0);
            return;
        }
        self.player.leave();
        self.nav.pop();
    }

    fn count(self) -> usize {
        self.count_for(self.tab.get_untracked())
    }

    fn count_for(self, tab: Tab) -> usize {
        match tab {
            Tab::Queue => self
                .nav
                .playlist
                .queue_position()
                .map_or(0, |(_, total)| total),
            Tab::Related => self.related.with_untracked(Vec::len),
            Tab::Parts => {
                let detail = self.data.get();
                detail
                    .series()
                    .map_or(detail.video.parts.len(), |s| s.len())
            }
            Tab::Comments => self.discussion.len(),
            Tab::Notes => self.notes.map_or(0, notes::Panel::count),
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
                        self.player
                            .select_episode(Target::Series(SeasonLink::Episode(episode.id)));
                    }
                } else if let Some(part) = self.data.get().video.parts.get(index) {
                    self.player.change_part(part.number);
                    self.focus.set(Focus::Player);
                }
            }
            Tab::Notes => self.choose_note(index),
            Tab::About => self.about_links(),
        }
    }

    fn can_download(self) -> bool {
        self.shell.offline
            && self
                .data
                .with(|data| data.local().is_none() && !data.video.interactive)
    }

    fn drawer_tabs(self) -> Vec<FullscreenDrawerTab> {
        let mut list = Vec::new();
        let data = self.data.get();
        if self.player.has_episodes() {
            list.push(FullscreenDrawerTab::Episodes);
        }
        if data.local().is_none() && data.series().is_none() {
            list.push(FullscreenDrawerTab::Related);
        }
        if data.local().is_none() {
            list.push(FullscreenDrawerTab::Comments);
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
                    self.player.drawer.set(Some(next));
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
                    && self.discussion.failed.get_untracked()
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
        if self.phone.is_some_and(|p| p.key(self, key)) {
            return;
        }
        if self.locator_key(key) || self.links.key(key) {
            return;
        }
        if self.saved.key(self, key) {
            return;
        }
        if let Some(drawer_tab) = self.player.drawer.get_untracked() {
            return self.drawer_key(key, drawer_tab);
        }
        if self.player.full.get_untracked()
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
        if let Some(panel) = self.phone
            && self.phone_key(panel, step_key(key, false))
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
        let tabs = self.tabs.get_untracked();
        let active = tabs
            .iter()
            .position(|t| *t == self.tab.get_untracked())
            .unwrap_or(0);
        let has_save = self.phone.is_none() && self.data.get().is_upload();
        let has_dl = self.can_download();
        let has_author = self.author().is_some();
        let g_cur = self.layout.get_untracked();
        let tv_action_bar =
            self.shell.policy_untracked().is_tv() && g_cur.two_pane && g_cur.left_info_h > 0.;
        let first_secondary = if has_save {
            Focus::Save
        } else if has_dl {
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
            (Focus::Save, "ok") => return self.saved.activate(self),
            (Focus::Save, "left") if tv_action_bar => Focus::Fullscreen,
            (Focus::Save, "left") => Focus::Player,
            (Focus::Save, "right") if has_dl => Focus::Download,
            (Focus::Save, "right") if has_author => Focus::Author,
            (Focus::Save, "right") => Focus::Tab(active),
            (Focus::Save, "up") if tv_action_bar => Focus::Player,
            (Focus::Save, "down" | "up") => Focus::Tab(active),
            (Focus::Author, "ok") => return self.open_author(),
            (Focus::Author, "left") if has_dl => Focus::Download,
            (Focus::Author, "left") if has_save => Focus::Save,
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
            (Focus::Download, "left") if has_save => Focus::Save,
            (Focus::Download, "left") if tv_action_bar => Focus::Fullscreen,
            (Focus::Download, "left" | "up") => Focus::Player,
            (Focus::Tab(_), "up") if self.phone.is_some() => Focus::Player,
            (Focus::Tab(_), "up") if tv_action_bar => Focus::Fullscreen,
            (Focus::Tab(_), "up") if has_save => Focus::Save,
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
                    self.switch(tabs[i]);
                }
                return;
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
                if self.tab.get_untracked() == Tab::Comments
                    && self.discussion.failed.get_untracked() =>
            {
                return self.discussion.retry();
            }
            (Focus::Tab(_), "down")
                if self.tab.get_untracked() == Tab::Related
                    && self.related_state.get_untracked() == RelatedState::Failed =>
            {
                return self.load_related();
            }
            (Focus::Row(i), "ok") => return self.choose(i),
            (Focus::Row(0), "up") => Focus::Tab(active),
            (Focus::Row(i), "up") => Focus::Row(i - 1),
            (Focus::Row(i), "down") => Focus::Row((i + 1).min(n.saturating_sub(1))),
            (Focus::Row(i), "pageDown") => Focus::Row((i + 5).min(n.saturating_sub(1))),
            (Focus::Row(i), "pageUp") => Focus::Row(i.saturating_sub(5)),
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
        let tv_inline_card = move || !self.player.fills_window() && ctx.get().is_tv();
        view()
            .size_full()
            .bg(rgb(tokens::BG))
            .child(
                view()
                    .size_full()
                    .accessibility_elements_hidden(move || {
                        self.links.visible()
                            || self.phone.is_some_and(|p| p.visible())
                            || self.locator.visible()
                            || self.player.downloading.get()
                            || self.player.menu_open()
                            || self.player.showing_story()
                    })
                    .child(when(
                        move || g.get().shows_top_header,
                        move || self.header(),
                    ))
                    .child(
                        view()
                            .absolute()
                            .left(move || px(g.get().x))
                            .top(move || px(g.get().y + g.get().header))
                            .w(move || px(g.get().player_w))
                            .h(move || px(g.get().player_h))
                            .rounded(move || {
                                px(if tv_inline_card() {
                                    tokens::radius::XL
                                } else {
                                    0.
                                })
                            })
                            .border(move || {
                                px(if tv_inline_card() {
                                    if shows_focus(ctx.get(), self.focus.get() == Focus::Player) {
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
                                        rgb(tokens::FOCUS_RING)
                                    } else {
                                        tokens::hairline()
                                    }
                                } else {
                                    tokens::transparent()
                                }
                            })
                            .overflow_hidden()
                            .child(self.player.stage()),
                    )
                    // Left-column Video Title, Author, Stats & Actions directly below the 16:9
                    // player in Two-Pane Detail (Landscape Tablet & TV), eliminating letterbox void!
                    .child(when(
                        move || {
                            let layout = g.get();
                            !self.player.fills_window()
                                && layout.two_pane
                                && layout.left_info_h > 0.
                        },
                        move || self.left_info_pane(g),
                    ))
                    .child(self.sidebar())
                    .child(self.saved.confirmation(self)),
            )
            .child(self.fullscreen_drawer_layer())
            .child(self.player.menu_layer())
            .child(self.player.sleep_layer())
            .child(
                self.player
                    .story_layer(move || g.get().story_panel(), move || self.back()),
            )
            .child(self.links.layer())
            .child(self.locator_layer())
            .child(when(self.player.downloading, move || download::page(self)))
            .children(self.phone.map(|p| p.layer(self)))
    }

    /// Edge-to-edge chrome header bar with overscan-safe inner padding (Tablet & TV).
    /// Omitted on Portrait Phone (`!ctx.detail_shows_top_header()`) where floating Back reclaims 54dp.
    fn header(self) -> View {
        let g = self.layout;
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        view()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(move || px(g.get().y + g.get().header))
            .bg(rgb(tokens::CHROME))
            .border_b_1()
            .border_color(rgb(tokens::BORDER))
            .pt(move || px(g.get().y))
            .pl(move || px(ctx.get().overscan_padding().left + tokens::space::XS))
            .pr(move || px(ctx.get().overscan_padding().right + tokens::space::SM))
            .flex_row()
            .items_center()
            .gap(px(tokens::space::SM))
            .child(icon_button(
                ctx,
                BACK,
                "返回",
                || false,
                || false,
                move || {
                    self.shell.note_touch_input();
                    self.back();
                },
            ))
            .child(
                text(move || self.player.display_title())
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(rgb(tokens::INK))
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1)
                    .flex_1()
                    .min_w_0(),
            )
            .child(data.is_upload().then(|| self.saved.view(self)))
            .child(self.can_download().then(|| {
                icon_button(
                    ctx,
                    DOWNLOAD,
                    "选择离线分集",
                    move || self.focus.get() == Focus::Download,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.player.request_download();
                    },
                )
                .test_id("download-open")
            }))
            .child(self.author().map(|_| {
                icon_button(
                    ctx,
                    PROFILE,
                    "UP 主空间",
                    move || self.focus.get() == Focus::Author,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.open_author();
                    },
                )
                .test_id("detail-creator")
            }))
    }

    /// Left-column info & labeled action bar directly below the 16:9 player on
    /// Landscape Tablet & TV Detail (video title printed ONCE across the whole screen).
    fn left_info_pane(self, g: Memo<Layout>) -> View {
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        let v = &data.video;
        let stats_line = format_stats_line(v.stats.as_ref());
        let owner_text = if data.local().is_some() {
            "离线播放".to_owned()
        } else {
            v.owner.clone()
        };
        let has_upload = data.is_upload();
        let has_download = self.can_download();
        let has_author = self.author().is_some();

        let fullscreen_cta = move || {
            let focused = move || shows_focus(ctx.get(), self.focus.get() == Focus::Fullscreen);
            view()
                .test_id("detail-play-fullscreen")
                .h(move || px(ControlScale::for_distance(ctx.get().distance).pill_height))
                .px(px(tokens::space::LG))
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(tokens::space::SM))
                .rounded_full()
                .bg(rgb(tokens::ACCENT))
                .border(move || px(focus_border_width(ctx.get())))
                .border_color(move || {
                    if focused() {
                        rgb(tokens::INK)
                    } else {
                        tokens::transparent()
                    }
                })
                .hover(|s| s.bg(rgb(tokens::ACCENT_HOVER)))
                .active(|s| s.bg(rgb(tokens::ACCENT_ACTIVE)))
                .role(AccessibilityRole::Button)
                .label("全屏播放")
                .accessibility_state(move || selection(focused()))
                .on_press(move || {
                    self.shell.note_touch_input();
                    self.player.set_full(true);
                })
                .child(icon(PLAY, 16., || rgb(tokens::ON_ACCENT)))
                .child(
                    text("全屏播放")
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                        .text_color(rgb(tokens::ON_ACCENT))
                        .font_weight(FontWeight::SEMIBOLD)
                        .number_of_lines(1),
                )
        };

        let download_pill = move || {
            action_pill(
                ctx,
                DOWNLOAD,
                "下载",
                || false,
                move || self.focus.get() == Focus::Download,
                move || {
                    self.shell.note_touch_input();
                    self.player.request_download();
                },
            )
            .test_id("download-open")
        };

        let share_pill = move || {
            action_pill(
                ctx,
                COPY,
                "分享",
                || false,
                || false,
                move || {
                    self.shell.note_touch_input();
                    self.player.open_time_menu();
                },
            )
            .test_id("detail-share")
        };

        let author_pill = move || {
            action_pill(
                ctx,
                PROFILE,
                "UP主页",
                || false,
                move || self.focus.get() == Focus::Author,
                move || {
                    self.shell.note_touch_input();
                    self.open_author();
                },
            )
            .test_id("detail-creator")
        };
        let intro_snippet = intro_preview(&v.description);

        view()
            .test_id("detail-left-info")
            .absolute()
            .left(move || px(g.get().x))
            .top(move || px(g.get().y + g.get().header + g.get().player_h))
            .w(move || px(g.get().player_w))
            .h(move || px(g.get().left_info_h))
            .bg(rgb(tokens::BG))
            .border_t(move || px(if ctx.get().is_tv() { 0. } else { 1. }))
            .border_color(tokens::hairline())
            .px(move || {
                px(if ctx.get().is_tv() {
                    tokens::space::XS
                } else {
                    tokens::space::LG
                })
            })
            .pt(px(tokens::space::MD))
            .pb(px(tokens::space::SM))
            .flex_col()
            .gap(px(tokens::space::SM))
            .overflow_hidden()
            .child(
                text(move || self.player.display_title())
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(rgb(tokens::INK))
                    .font_weight(FontWeight::SEMIBOLD)
                    .number_of_lines(2),
            )
            // TV: UP avatar/name + stats line, then dedicated focusable Action Bar.
            .child(when(move || ctx.get().is_tv(), {
                let avatar_url = v.owner_avatar.clone();
                let is_local = data.local().is_some();
                let owner = owner_text.clone();
                let stats = stats_line.clone();
                move || {
                    view()
                        .flex_col()
                        .gap(px(tokens::space::MD))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(tokens::space::MD))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(tokens::space::SM))
                                        .child(
                                            (!is_local)
                                                .then(|| rich::avatar(avatar_url.as_deref(), 26.)),
                                        )
                                        .child(
                                            text(owner.clone())
                                                .text_size(px(TypeScale::TEN_FOOT.meta))
                                                .text_color(rgb(tokens::INK))
                                                .font_weight(FontWeight::MEDIUM)
                                                .number_of_lines(1),
                                        ),
                                )
                                .child((!stats.is_empty()).then(|| {
                                    text(stats.clone())
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(TypeScale::TEN_FOOT.meta))
                                        .text_color(rgb(tokens::MUTED))
                                        .number_of_lines(1)
                                })),
                        )
                        .child(
                            view()
                                .test_id("detail-action-bar")
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(tokens::space::SM))
                                .child(fullscreen_cta())
                                .child(has_upload.then(|| self.saved.view(self)))
                                .child(has_download.then(download_pill))
                                .child(has_author.then(author_pill)),
                        )
                }
            }))
            .child(when(move || !ctx.get().is_tv(), {
                let avatar_url = v.owner_avatar.clone();
                let is_local = data.local().is_some();
                let owner = owner_text.clone();
                let stats = stats_line.clone();
                let intro = intro_snippet.clone();
                move || {
                    view()
                        .flex_col()
                        .gap(px(tokens::space::SM))
                        .child(
                            view()
                                .test_id("detail-action-bar")
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(tokens::space::SM))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(120.))
                                        .flex_row()
                                        .items_center()
                                        .gap(px(tokens::space::SM))
                                        .when(has_author, |el| {
                                            el.role(AccessibilityRole::Button)
                                                .label("UP 主空间")
                                                .on_press(move || {
                                                    self.shell.note_touch_input();
                                                    self.open_author();
                                                })
                                        })
                                        .child(
                                            (!is_local)
                                                .then(|| rich::avatar(avatar_url.as_deref(), 28.)),
                                        )
                                        .child(
                                            text(owner.clone())
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(TypeScale::ARMS_LENGTH.label))
                                                .text_color(rgb(tokens::ACCENT))
                                                .font_weight(FontWeight::MEDIUM)
                                                .number_of_lines(1),
                                        ),
                                )
                                .child(has_upload.then(|| self.saved.view(self)))
                                .child(has_download.then(download_pill))
                                .child(share_pill())
                                .child(has_author.then(author_pill)),
                        )
                        .child((!stats.is_empty()).then(|| {
                            text(stats.clone())
                                .test_id("detail-stats-line")
                                .text_size(px(TypeScale::ARMS_LENGTH.meta))
                                .text_color(rgb(tokens::MUTED))
                                .number_of_lines(1)
                        }))
                        .child((!intro.is_empty()).then(|| {
                            text(intro.clone())
                                .test_id("detail-intro-preview")
                                .text_size(px(TypeScale::ARMS_LENGTH.meta))
                                .line_height(px(TypeScale::ARMS_LENGTH.meta * 1.45))
                                .text_color(rgb(tokens::MUTED))
                                .number_of_lines(2)
                        }))
                }
            }))
    }

    fn select_tab(self, index: usize) {
        if let Some(&tab) = self.tabs.get_untracked().get(index) {
            self.focus.set(Focus::Tab(index));
            self.switch(tab);
        }
    }

    fn sidebar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let g = computed(move || {
            inline_layout(
                ctx.get(),
                false,
                self.player.inline_aspect(),
                self.phone.is_some(),
            )
        });
        view()
            .accessibility_elements_hidden(move || self.player.fills_window())
            .absolute()
            .bg(rgb(tokens::BG))
            .flex_col()
            .overflow_hidden()
            .border_l(move || px(if g.get().two_pane { 1. } else { 0. }))
            .border_color(tokens::hairline())
            .left(move || {
                if self.player.fills_window() {
                    return px(window().width.0 + 1.);
                }
                let layout = g.get();
                px(layout.x + if layout.two_pane { layout.player_w } else { 0. })
            })
            .top(move || {
                let layout = g.get();
                px(layout.y + layout.header + if layout.two_pane { 0. } else { layout.player_h })
            })
            .w(move || {
                let layout = g.get();
                px(if layout.two_pane {
                    layout.w - layout.player_w
                } else {
                    layout.w
                })
            })
            .h(move || {
                let layout = g.get();
                px(layout.h - layout.header - if layout.two_pane { 0. } else { layout.player_h })
            })
            .child(
                view()
                    .flex_1()
                    .flex_col()
                    .accessibility_elements_hidden(move || {
                        self.discussion.in_replies() || self.player.reading()
                    })
                    .child(if self.phone.is_some() {
                        self.phone_tabs()
                    } else {
                        view()
                            .flex_none()
                            .w_full()
                            .px(px(tokens::space::XS))
                            .border_b_1()
                            .border_color(tokens::hairline())
                            .child(self.tab_strip.view(
                                ctx,
                                move || {
                                    let active_tab = self.tab.get();
                                    let sort = self.discussion.sort.get();
                                    self.tabs
                                        .get()
                                        .iter()
                                        .copied()
                                        .enumerate()
                                        .map(|(i, tab)| {
                                            let title = if tab == Tab::Comments && active_tab == tab
                                            {
                                                match sort {
                                                    Sort::Hot => "热评",
                                                    Sort::New => "最新",
                                                }
                                            } else {
                                                tab.label()
                                            };
                                            TabItem::new(title)
                                                .with_test_id(format!("detail-tab-{i}"))
                                        })
                                        .collect()
                                },
                                move || {
                                    let active_tab = self.tab.get();
                                    self.tabs
                                        .get()
                                        .iter()
                                        .position(|&t| t == active_tab)
                                        .unwrap_or(0)
                                },
                                move || match self.focus.get() {
                                    Focus::Tab(i) => Some(i),
                                    _ => None,
                                },
                                move |i| {
                                    self.shell.note_touch_input();
                                    self.select_tab(i);
                                },
                            ))
                    })
                    .children(self.phone.map(|_| {
                        when(
                            move || !matches!(self.tab.get(), Tab::About | Tab::Comments),
                            move || {
                                view()
                                    .h(px(38.))
                                    .flex_row()
                                    .items_center()
                                    .px(px(12.))
                                    .role(AccessibilityRole::Button)
                                    .label("返回简介")
                                    .on_press(move || self.select_tab(0))
                                    .child(icon(BACK, 16., || rgb(tokens::MUTED)))
                                    .child(label(self.tab.get().label(), 13., tokens::INK))
                            },
                        )
                    }))
                    .child(dynamic(move || {
                        let tab = self.tab.get();
                        (matches!(tab, Tab::Parts | Tab::Collection | Tab::Seasons)
                            && self.count() > 1)
                            .then(|| self.locator_button(false))
                    }))
                    .child(
                        swipe_tabs(self.shell, move |swipe| {
                            if !self.discussion.in_replies()
                                && !self.player.reading()
                                && !self.player.fills_window()
                                && let Some(i) = swipe.index(
                                    &self.tabs.get_untracked(),
                                    if self.phone.is_some()
                                        && self.tab.get_untracked() != Tab::Comments
                                    {
                                        Tab::About
                                    } else {
                                        self.tab.get_untracked()
                                    },
                                )
                            {
                                self.select_tab(i);
                            }
                        })
                        .flex_1()
                        .min_h_0()
                        .child(dynamic(move || match self.tab.get() {
                            Tab::Queue => self.queue_list().into_element(),
                            Tab::Collection => self.collection_list().into_element(),
                            Tab::Seasons => self.seasons().into_element(),
                            Tab::Chapters => self.chapters().into_element(),
                            Tab::Related => self.related_list(false).into_element(),
                            Tab::Parts => self.parts_list().into_element(),
                            Tab::Comments if self.phone.is_some() => self
                                .discussion
                                .phone_view(
                                    self.panel,
                                    move |index| self.focus.get() == Focus::Row(index),
                                    move |index| self.choose(index),
                                    move || self.phone_login(),
                                )
                                .into_element(),
                            Tab::Comments => self
                                .discussion
                                .view(
                                    |list| list.element_ref(&self.panel),
                                    move |index| self.focus.get() == Focus::Row(index),
                                    move |index| self.choose(index),
                                )
                                .into_element(),
                            Tab::Notes => self.note_view().into_element(),
                            Tab::About => {
                                if let Some(panel) = self.phone {
                                    self.phone_overview(panel).into_element()
                                } else {
                                    self.about(g).into_element()
                                }
                            }
                        })),
                    ),
            )
            .child(when(
                move || !self.player.fills_window(),
                move || {
                    if self.phone.is_some() {
                        self.discussion
                            .phone_replies(move || self.phone_login())
                            .into_element()
                    } else {
                        self.discussion.replies().into_element()
                    }
                },
            ))
            .child(when(
                move || self.player.reading(),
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
            let current = self.player.drawer.get()?;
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
                self.player.drawer.set(Some(tab));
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
                    .border_b_color(tokens::hairline())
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
                                .hover(|s| s.bg(rgb(tokens::HOVER)))
                                .active(|s| s.opacity(0.75))
                                .on_press(dismiss)
                                .child(dynamic(move || {
                                    let size = ControlScale::for_distance(ctx.get().distance).icon;
                                    icon(CLOSE, size, || rgb(tokens::INK))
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
                                    TabItem::new(t.label()).with_test_id(format!("drawer-tab-{i}"))
                                })
                                .collect()
                        },
                        move || {
                            let active = self.player.drawer.get();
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
                Tab::Related => self.related_list(true).into_element(),
                Tab::Comments => self
                    .discussion
                    .view(
                        |list| self.drawer_list(current, list),
                        move |i| self.drawer_row(current).get() == i,
                        move |i| self.choose_drawer(current, i),
                    )
                    .into_element(),
                _ => waiting("暂无内容").into_element(),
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
                    .children((backing == Tab::Comments).then(|| self.discussion.replies())),
            );

            Some(adaptive_sheet(ctx, config, dismiss, body))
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
                            "顺序连播合集".into()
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
        self.row_indexed(at.index())
    }

    fn row_indexed(self, index: usize) -> View {
        let ctx = self.shell.ui_ctx;
        let base = view()
            .w_full()
            .p(px(tokens::space::SM - 2.))
            .hover(|s| s.bg(rgb(tokens::HOVER)))
            .on_press(move || {
                self.shell.note_touch_input();
                self.choose(index);
            });
        focus_ring_only(
            base,
            ctx,
            move || self.focus.get() == Focus::Row(index),
            tokens::radius::MD,
        )
    }

    fn related_row(self, index: impl Fn() -> usize + Copy + 'static, drawer: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || {
            if drawer {
                self.drawer_row(FullscreenDrawerTab::Related).get() == index()
            } else {
                self.tab.get() == Tab::Related && self.focus.get() == Focus::Row(index())
            }
        };
        let base = view()
            .w_full()
            .role(AccessibilityRole::Button)
            .label(move || {
                self.related.with(|items| {
                    items
                        .get(index())
                        .map_or_else(String::new, |item| item.title.clone())
                })
            })
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .p(px(tokens::space::SM - 2.))
            .hover(|s| s.bg(rgb(tokens::HOVER)))
            .on_press(move || {
                self.shell.note_touch_input();
                if drawer {
                    self.choose_drawer(FullscreenDrawerTab::Related, index());
                } else {
                    self.choose_in(Tab::Related, index());
                }
            });
        focus_ring_only(base, ctx, focused, tokens::radius::MD)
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
                                .text_color(rgb(tokens::INK))
                                .number_of_lines(1),
                        )
                    },
                )
                .element_ref(&self.panel)
                .estimated_item_size(px(62.))
                .content_padding(px(tokens::space::SM + 2.))
                .flex_1(),
            )
            .child(dynamic(move || {
                self.player.chapter_status().map(|msg| {
                    text(msg)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                        .text_color(rgb(tokens::MUTED))
                        .m(px(14.))
                        .on_press(move || self.player.retry_chapters())
                })
            }))
    }

    fn related_card(
        self,
        index: impl Fn() -> usize + Copy + 'static,
        grid_tile: bool,
        drawer: bool,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let item = move || self.related.with(|rows| rows.get(index()).cloned());
        if grid_tile {
            // Portrait Tablet 2-column related card: vertical thumbnail-on-top tile.
            self.related_row(index, drawer)
                .flex_1()
                .min_w_0()
                .flex_col()
                .gap(px(tokens::space::SM))
                .bg(rgb(tokens::SURFACE))
                .child(
                    view()
                        .w_full()
                        .aspect_ratio(16. / 9.)
                        .rounded(px(tokens::radius::SM))
                        .overflow_hidden()
                        .bg(rgb(tokens::RAISED))
                        .child(
                            image(move || {
                                ImageSrc::from(
                                    item()
                                        .and_then(|c| catalog::thumbnail(c.cover.as_deref(), 480))
                                        .unwrap_or_default(),
                                )
                            })
                            .absolute()
                            .inset_0()
                            .size_full(),
                        )
                        .child(cover_scrim(36.))
                        .child(
                            view()
                                .absolute()
                                .right(px(6.))
                                .bottom(px(5.))
                                .bg(rgb(tokens::player::COVER_BADGE)
                                    .opacity(tokens::player::COVER_BADGE_ALPHA))
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(tokens::radius::XS))
                                .child(label(
                                    move || {
                                        item()
                                            .and_then(|c| c.duration)
                                            .map_or_else(String::new, |v| clock(v.as_secs()))
                                    },
                                    12.,
                                    tokens::player::INK,
                                )),
                        ),
                )
                .child(
                    text(move || item().map_or_else(String::new, |c| c.title))
                        .text_color(rgb(tokens::INK))
                        .text_size(px(TypeScale::ARMS_LENGTH.card_title))
                        .number_of_lines(2),
                )
                .child(label(
                    move || item().map_or_else(String::new, |c| c.owner),
                    TypeScale::ARMS_LENGTH.meta,
                    tokens::MUTED,
                ))
        } else {
            // Single-column horizontal related row (Phone & Two-Pane Right Column):
            // 132dp crisp 16:9 thumbnail + 2-line title + `UP主 · 播放量` metadata.
            self.related_row(index, drawer)
                .flex_row()
                .gap(px(tokens::space::MD))
                .child(
                    view()
                        .w(move || px(if ctx.get().is_tv() { 144. } else { 132. }))
                        .flex_none()
                        .aspect_ratio(16. / 9.)
                        .rounded(px(tokens::radius::MD))
                        .overflow_hidden()
                        .bg(rgb(tokens::RAISED))
                        .child(
                            image(move || {
                                ImageSrc::from(
                                    item()
                                        .and_then(|c| catalog::thumbnail(c.cover.as_deref(), 360))
                                        .unwrap_or_default(),
                                )
                            })
                            .absolute()
                            .inset_0()
                            .size_full(),
                        )
                        .child(cover_scrim(28.))
                        .child(
                            view()
                                .absolute()
                                .right(px(5.))
                                .bottom(px(4.))
                                .bg(rgb(tokens::player::COVER_BADGE)
                                    .opacity(tokens::player::COVER_BADGE_ALPHA))
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(px(tokens::radius::XS))
                                .child(label(
                                    move || {
                                        item()
                                            .and_then(|c| c.duration)
                                            .map_or_else(String::new, |v| clock(v.as_secs()))
                                    },
                                    11.,
                                    tokens::player::INK,
                                )),
                        ),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w_0()
                        .justify_between()
                        .py(px(1.))
                        .child(
                            text(move || item().map_or_else(String::new, |c| c.title))
                                .text_color(rgb(tokens::INK))
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).card_title)
                                })
                                .font_weight(FontWeight::MEDIUM)
                                .number_of_lines(2),
                        )
                        .child(
                            text(move || {
                                item().map_or_else(String::new, |c| {
                                    format_related_meta(&c.owner, c.views)
                                })
                            })
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(rgb(tokens::MUTED))
                            .number_of_lines(1),
                        ),
                )
        }
    }

    fn related_status(self) -> View {
        match self.related_state.get() {
            RelatedState::Idle | RelatedState::Loading => waiting("正在加载推荐…"),
            RelatedState::Failed => notice(
                "推荐加载失败".to_owned(),
                Some(("重试", move || self.load_related())),
            ),
            RelatedState::Ready => waiting("暂无相关视频"),
        }
    }

    fn related_list(self, drawer: bool) -> impl IntoElement {
        let columns = computed(move || {
            if drawer {
                self.shell.policy().drawer_related_columns()
            } else {
                1
            }
        });
        dynamic(move || {
            let count = self.related.with(Vec::len);
            if count == 0 {
                return self.related_status().into_element();
            }
            let columns = columns.get();
            let list = list(count, move |at| {
                self.related_card(move || at.index(), columns == 2, drawer)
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
            .estimated_item_size(px(if columns == 2 {
                270.
            } else if self.shell.tv {
                98.
            } else {
                90.
            }))
            .content_padding(px(tokens::space::SM))
            .row_gap(px(tokens::space::XS + 2.));
            if drawer {
                self.drawer_list(FullscreenDrawerTab::Related, list)
            } else {
                list.element_ref(&self.panel)
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
            }
            .into_element()
        })
    }

    fn parts_list(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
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
                        .unwrap_or_else(|| format!("{}", at.index() + 1));
                    let title = series.section_name(at.index()).map_or_else(
                        || episode.title.clone(),
                        |name| format!("{name}  ·  {}", episode.title),
                    );
                    Some((badge, title, episode.duration_ms / 1000))
                } else {
                    let part = data.video.parts.get(at.index())?;
                    Some((
                        format!("P{}", part.number),
                        part.title.clone(),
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
            self.row(at)
                .role(AccessibilityRole::Button)
                .accessibility_state(move || selection(playing()))
                .label(move || part().map_or_else(String::new, |p| format!("{} {}", p.0, p.1)))
                .flex_row()
                .items_center()
                .gap(px(tokens::space::MD))
                .min_h(px(56.))
                .bg(move || {
                    if shows_focus(ctx.get(), self.focus.get() == Focus::Row(at.index())) {
                        rgb(tokens::FOCUS_FILL)
                    } else if playing() {
                        rgb(tokens::SELECTION)
                    } else {
                        transparent()
                    }
                })
                .child(label(
                    move || part().map_or_else(String::new, |p| p.0),
                    15.,
                    tokens::ACCENT,
                ))
                .child(
                    text(move || part().map_or_else(String::new, |p| p.1))
                        .number_of_lines(2)
                        .text_color(rgb(tokens::INK))
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                        .flex_1(),
                )
                .child(label(
                    move || {
                        part()
                            .filter(|p| p.2 > 0)
                            .map_or_else(String::new, |p| clock(p.2))
                    },
                    13.,
                    tokens::MUTED,
                ))
        })
        .flex_1()
        .estimated_item_size(px(60.))
        .initial_scroll_index(start)
        .row_gap(px(tokens::space::XS))
        .content_padding(px(tokens::space::SM + 2.))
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

    fn about(self, g: Memo<Layout>) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            if ctx.get().detail_embeds_info_in_overview() {
                self.overview_feed(g).into_element()
            } else {
                self.about_detail().into_element()
            }
        })
    }

    fn overview_feed(self, g: Memo<Layout>) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        let v = &data.video;
        let stats_line = format_stats_line(v.stats.as_ref());
        let owner_text = if data.local().is_some() {
            "离线播放".to_owned()
        } else {
            v.owner.clone()
        };
        let mut meta = vec![v.bvid.to_string()];
        if let Some(date) = v
            .published_at
            .map(mobile_client::rich::posted)
            .filter(|date| !date.is_empty())
        {
            meta.push(date);
        }
        let meta_line = meta.join("  ·  ");
        let snippet = intro_preview(&v.description);
        let has_choices = !data.description.choices.is_empty();
        let has_desc = !snippet.is_empty() || has_choices;
        let collapsible = needs_intro_toggle(&v.description, has_choices);
        let is_upload = data.is_upload();
        let has_local = data.local().is_some();
        let owner_avatar = v.owner_avatar.clone();
        let desc_for_full = data.clone();
        let body_size = TypeScale::for_distance(ctx.get_untracked().distance).body;
        let meta_size = TypeScale::for_distance(ctx.get_untracked().distance).meta;
        let pad_x = move || {
            px(if ctx.get().is_tablet() {
                tokens::space::LG
            } else {
                tokens::space::MD
            })
        };

        let related_cols = computed(move || ctx.get().detail_related_columns(g.get().w));

        scroll()
            .test_id("detail-overview-feed")
            .flex_1()
            .element_ref(&self.panel)
            .on_scroll(move |event: &ScrollEvent| {
                self.scroll.replace(*event);
            })
            .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .pb(px(tokens::space::XL))
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .gap(px(tokens::space::SM + 2.))
                            .px(pad_x)
                            .pt(px(tokens::space::MD))
                            .pb(px(tokens::space::MD))
                            .child(
                                text(move || self.player.display_title())
                                    .test_id("detail-overview-title")
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).section)
                                    })
                                    .line_height(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).section
                                            * 1.32)
                                    })
                                    .text_color(rgb(tokens::INK))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child((!stats_line.is_empty()).then(|| {
                                text(stats_line)
                                    .test_id("detail-stats-line")
                                    .text_size(px(meta_size))
                                    .text_color(rgb(tokens::META))
                                    .number_of_lines(1)
                            }))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(tokens::space::SM))
                                    .pt(px(2.))
                                    .when(self.author().is_some(), |el| {
                                        el.test_id("detail-creator")
                                            .role(AccessibilityRole::Button)
                                            .label("UP 主空间")
                                            .on_press(move || {
                                                self.shell.note_touch_input();
                                                self.open_author();
                                            })
                                    })
                                    .child(
                                        (!has_local)
                                            .then(|| rich::avatar(owner_avatar.as_deref(), 28.)),
                                    )
                                    .child(
                                        text(owner_text)
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance)
                                                    .label)
                                            })
                                            .text_color(rgb(tokens::ACCENT))
                                            .font_weight(FontWeight::MEDIUM)
                                            .number_of_lines(1),
                                    ),
                            )
                            .child(
                                view()
                                    .test_id("detail-action-bar")
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(tokens::space::SM))
                                    .child(is_upload.then(|| self.saved.view(self)))
                                    .child(self.can_download().then(|| {
                                        action_pill(
                                            ctx,
                                            DOWNLOAD,
                                            "下载",
                                            || false,
                                            move || self.focus.get() == Focus::Download,
                                            move || {
                                                self.shell.note_touch_input();
                                                self.player.request_download();
                                            },
                                        )
                                        .test_id("download-open")
                                    }))
                                    .child(
                                        action_pill(
                                            ctx,
                                            COPY,
                                            "分享",
                                            || false,
                                            || false,
                                            move || {
                                                self.shell.note_touch_input();
                                                self.player.open_time_menu();
                                            },
                                        )
                                        .test_id("detail-share"),
                                    ),
                            )
                            .child(has_desc.then(|| {
                                view()
                                    .flex_col()
                                    .gap(px(tokens::space::XS + 2.))
                                    .pt(px(2.))
                                    .child(dynamic(move || {
                                        let expanded = self.about_expanded.get();
                                        if !collapsible {
                                            return text(snippet.clone())
                                                .text_size(px(meta_size))
                                                .line_height(px(meta_size * 1.5))
                                                .text_color(rgb(tokens::MUTED))
                                                .into_element();
                                        }
                                        if expanded {
                                            view()
                                                .flex_col()
                                                .gap(px(tokens::space::SM))
                                                .child(
                                                    text(meta_line.clone())
                                                        .text_size(px(meta_size))
                                                        .text_color(rgb(tokens::META))
                                                        .number_of_lines(1),
                                                )
                                                .child(
                                                    self.links.prose(
                                                        &desc_for_full.description,
                                                        body_size,
                                                    ),
                                                )
                                                .child(has_choices.then(|| {
                                                    view()
                                                        .h(px(ControlScale::for_distance(
                                                            ctx.get_untracked().distance,
                                                        )
                                                        .button))
                                                        .justify_center()
                                                        .role(AccessibilityRole::Button)
                                                        .label("打开简介中的时间点和链接")
                                                        .test_id("description-links")
                                                        .on_press(move || {
                                                            self.shell.note_touch_input();
                                                            self.about_links();
                                                        })
                                                        .child(label(
                                                            format!(
                                                                "相关内容  ·  {} 项  ›",
                                                                desc_for_full
                                                                    .description
                                                                    .choices
                                                                    .len()
                                                            ),
                                                            meta_size,
                                                            tokens::ACCENT,
                                                        ))
                                                }))
                                                .child(
                                                    view()
                                                        .test_id("detail-intro-toggle")
                                                        .role(AccessibilityRole::Button)
                                                        .label("收起简介")
                                                        .on_press(move || {
                                                            self.shell.note_touch_input();
                                                            self.about_expanded.set(false);
                                                        })
                                                        .child(label(
                                                            "收起",
                                                            meta_size,
                                                            tokens::ACCENT,
                                                        )),
                                                )
                                                .into_element()
                                        } else {
                                            view()
                                                .flex_col()
                                                .gap(px(tokens::space::XS))
                                                .child(
                                                    text(snippet.clone())
                                                        .text_size(px(meta_size))
                                                        .line_height(px(meta_size * 1.48))
                                                        .text_color(rgb(tokens::MUTED))
                                                        .number_of_lines(2),
                                                )
                                                .child(
                                                    view()
                                                        .test_id("detail-intro-toggle")
                                                        .role(AccessibilityRole::Button)
                                                        .label("展开简介")
                                                        .on_press(move || {
                                                            self.shell.note_touch_input();
                                                            self.about_expanded.set(true);
                                                        })
                                                        .child(label(
                                                            "展开简介",
                                                            meta_size,
                                                            tokens::ACCENT,
                                                        )),
                                                )
                                                .into_element()
                                        }
                                    }))
                                    .into_element()
                            })),
                    )
                    .child(is_upload.then(|| {
                        view()
                            .flex_col()
                            .child(divider())
                            .child(
                                view()
                                    .px(pad_x)
                                    .pt(px(tokens::space::MD))
                                    .pb(px(tokens::space::SM))
                                    .child(
                                        text("相关推荐")
                                            .test_id("detail-related-header")
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance)
                                                    .label)
                                            })
                                            .text_color(rgb(tokens::INK))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .number_of_lines(1),
                                    ),
                            )
                            .child(dynamic(move || {
                                let count = self.related.with(Vec::len);
                                if count == 0 {
                                    return view()
                                        .h(px(128.))
                                        .child(self.related_status())
                                        .into_element();
                                }
                                let cols = related_cols.get();
                                let pad = if ctx.get().is_tablet() {
                                    tokens::space::LG
                                } else {
                                    tokens::space::SM
                                };
                                if cols == 2 {
                                    let rows = count.div_ceil(2);
                                    view()
                                        .w_full()
                                        .flex_col()
                                        .px(px(pad))
                                        .gap(px(tokens::space::MD))
                                        .children((0..rows).map(move |r| {
                                            let left = r * 2;
                                            let right = left + 1;
                                            view()
                                                .w_full()
                                                .flex_row()
                                                .gap(px(tokens::space::MD))
                                                .child(self.related_card(move || left, true, false))
                                                .child(if right < count {
                                                    self.related_card(move || right, true, false)
                                                        .into_element()
                                                } else {
                                                    view().flex_1().into_element()
                                                })
                                        }))
                                        .into_element()
                                } else {
                                    view()
                                        .w_full()
                                        .flex_col()
                                        .px(px(pad))
                                        .gap(px(tokens::space::XS + 2.))
                                        .children((0..count).map(move |i| {
                                            self.related_card(move || i, false, false)
                                        }))
                                        .into_element()
                                }
                            }))
                    })),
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
        let mut meta = vec![v.bvid.to_string()];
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
                    rgb(tokens::FOCUS_RING)
                } else {
                    transparent()
                }
            })
            .child(
                view()
                    .flex_col()
                    .gap(px(tokens::space::LG))
                    .p(px(tokens::space::LG + 2.))
                    .child(
                        text(v.title.clone())
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(size + 2.))
                            .text_color(rgb(tokens::INK)),
                    )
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
                                    .child(label(meta.join("  ·  "), size - 2., tokens::MUTED)),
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
                    .child(self.links.prose(&data.description, size)),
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

/// Format compact metadata for single-column related video rows (`UP主 · 播放量`).
fn format_related_meta(owner: &str, views: Option<u64>) -> String {
    match (owner.is_empty(), views) {
        (false, Some(v)) => format!("{owner}  ·  {} 播放", number(v)),
        (false, None) => owner.to_owned(),
        (true, Some(v)) => format!("{} 播放", number(v)),
        (true, None) => String::new(),
    }
}

fn intro_preview(description: &str) -> String {
    description
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn needs_intro_toggle(description: &str, has_choices: bool) -> bool {
    has_choices
        || description.lines().filter(|l| !l.trim().is_empty()).count() > 1
        || description.trim().chars().count() > 60
}

#[cfg(test)]
mod tests {
    use super::{
        Details, Layout, Tab, format_related_meta, format_stats_line, intro_preview,
        needs_intro_toggle,
    };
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
        // 1. Portrait Phone (412x915): stacked, NO top header (+54dp reclaimed)
        let phone_p = make_ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            412.,
            915.,
            Inset::new(32., 0., 24., 0.),
            Some(412.),
        );
        let l_phone = Layout::read(phone_p, false, 16. / 9.);
        assert!(!l_phone.two_pane);
        assert!(!l_phone.shows_top_header);
        assert_eq!(l_phone.header, 0.);
        assert!(phone_p.detail_embeds_info_in_overview());
        assert_eq!(l_phone.player_w, 412.);

        // 2. Portrait Tablet Split-Screen (800x600): stacked, NO top header, WITH info strip
        let split = make_ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            800.,
            600.,
            Inset::ZERO,
            Some(800.),
        );
        let l_split = Layout::read(split, false, 16. / 9.);
        assert!(!l_split.two_pane);
        assert!(!l_split.shows_top_header);
        assert_eq!(l_split.header, 0.);
        assert!(split.detail_embeds_info_in_overview());
        assert_eq!(l_split.player_w, 800.);

        // 2b. Portrait Tablet (800x1280): stacked, NO top header, WITH info strip
        let tab_p = make_ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            800.,
            1280.,
            Inset::ZERO,
            Some(800.),
        );
        let l_tab_p = Layout::read(tab_p, false, 16. / 9.);
        assert!(!l_tab_p.two_pane);
        assert!(!l_tab_p.shows_top_header);
        assert!(tab_p.detail_embeds_info_in_overview());
        assert_eq!(tab_p.detail_related_columns(l_tab_p.w), 2);

        // 3. Landscape Tablet (1280x800): 62/38 two-pane with NO top header and info pane below 16:9 canvas
        let tab_l = make_ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            1280.,
            800.,
            Inset::new(24., 0., 24., 0.),
            Some(800.),
        );
        let l_tab = Layout::read(tab_l, false, 16. / 9.);
        assert!(l_tab.two_pane);
        assert!(!l_tab.shows_top_header);
        assert_eq!(l_tab.header, 0.);
        assert!(!tab_l.detail_embeds_info_in_overview());
        assert!(l_tab.left_info_h > 150.);
        assert!((l_tab.player_h - l_tab.player_w * 9. / 16.).abs() < 1.);
        // Portrait video in two-pane keeps identical stage height
        assert_eq!(
            Layout::read(tab_l, false, 9. / 16.).player_h,
            l_tab.player_h
        );

        // 4. Android TV (960x540): overscan-safe 58/42 2-pane, NO top header, left info + action bar
        let tv = make_ctx(
            DeviceKind::AndroidTv,
            InputMode::DpadRemote,
            960.,
            540.,
            Inset::ZERO,
            Some(540.),
        );
        let l_tv = Layout::read(tv, false, 16. / 9.);
        assert!(l_tv.two_pane);
        assert!(!l_tv.shows_top_header);
        assert_eq!(l_tv.header, 0.);
        assert!(!tv.detail_embeds_info_in_overview());
        assert_eq!(l_tv.x, 24.);
        assert_eq!(l_tv.y, 20.);
        assert!(l_tv.left_info_h > 150.);
        assert!(l_tv.player_w < 560.);
    }

    #[test]
    fn stacked_detail_tabs_put_overview_first_and_omit_separate_related_tab() {
        let stacked_single =
            Details::remote_tabs(false, false, false, false, false, true, false, true);
        assert!(stacked_single.as_ref() == [Tab::About, Tab::Comments, Tab::Notes]);

        let stacked_multi =
            Details::remote_tabs(false, false, true, false, false, true, false, true);
        assert!(stacked_multi.as_ref() == [Tab::About, Tab::Parts, Tab::Comments, Tab::Notes]);

        let stacked_series =
            Details::remote_tabs(true, true, false, false, false, false, false, true);
        assert!(stacked_series.as_ref() == [Tab::About, Tab::Parts, Tab::Seasons, Tab::Comments]);

        let stacked_local = Details::local_tabs(true, true, true, true);
        assert!(stacked_local.as_ref() == [Tab::About, Tab::Queue, Tab::Chapters]);

        let two_pane_multi =
            Details::remote_tabs(false, false, true, false, false, true, false, false);
        assert!(
            two_pane_multi.as_ref()
                == [
                    Tab::Related,
                    Tab::Parts,
                    Tab::Comments,
                    Tab::About,
                    Tab::Notes
                ]
        );
        let two_pane_local = Details::local_tabs(true, true, true, false);
        assert!(two_pane_local.as_ref() == [Tab::Queue, Tab::Chapters, Tab::About]);
    }

    #[test]
    fn intro_preview_and_toggle_rules_are_clean() {
        assert_eq!(
            intro_preview("  \n\n第一行  \n  \n第二行\n"),
            "第一行 第二行"
        );
        assert_eq!(intro_preview("   \n  "), "");
        assert!(!needs_intro_toggle("简短介绍", false));
        assert!(needs_intro_toggle("第一行\n第二行", false));
        assert!(needs_intro_toggle("简短介绍", true));
        assert!(needs_intro_toggle(&"字".repeat(61), false));
    }

    #[test]
    fn detail_stats_and_related_metadata_format_cleanly() {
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
        assert_eq!(
            format_related_meta("UP主", Some(2500)),
            "UP主  ·  2500 播放"
        );
        assert_eq!(format_related_meta("UP主", None), "UP主");
    }
}
