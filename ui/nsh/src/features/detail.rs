mod article;
mod collections;
mod download;
mod locator;
mod navigation;
mod notes;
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
    controls::{cover_scrim, icon_button, pill_button},
    focus::{focus_border_width, focus_ring_only, shows_focus},
    sheet::{SheetConfig, adaptive_sheet},
    tabs::{ScrollableTabs, TabItem},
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
    Row(usize),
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
    focus: Signal<Focus>,
    drawer_focus: Signal<usize>,
    drawer_panel: ElementRef,
    panel: ElementRef,
    scroll: Stored<ScrollEvent>,
    related: Signal<Vec<Card>>,
    related_error: Signal<bool>,
    related_started: Stored<bool>,
    get_related: Task,
    discussion: Discussion,
    notes: notes::Panel,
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

impl Details {
    fn listen_for_shortcuts(self) {
        use ui_model::shortcuts::Shortcut;

        on_host_event("lab.shortcut", move |e| {
            let Some(key) = e.as_str() else { return };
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
                returning: resume.as_ref().map(|s| s.player.clone()),
            },
            computed(move || locator.visible()),
            move |target| nav.replace(target),
            related,
        );
        let layout = computed(move || {
            let policy = shell.policy();
            let layout = Layout::read(policy, player.fills_window(), player.inline_aspect());
            if player.showing_story() {
                layout.story(policy.is_tv())
            } else {
                layout
            }
        });
        let queued = nav.playlist.queued();
        // Reactive tabs: hide empty `章节` tab when chapter_count() == 0 (#9).
        let tabs = computed(move || {
            let has_chapters = player.chapter_count() > 0;
            Self::tabs_for(&data.get(), queued, has_chapters)
        });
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
            tab: signal(Tab::Related),
            focus: signal(Focus::Player),
            drawer_focus: signal(0),
            drawer_panel: element_ref(),
            panel: element_ref(),
            scroll: stored(ScrollEvent::default()),
            related,
            related_error: signal(false),
            related_started: stored(false),
            get_related: Task::new(),
            notes: notes::Panel::new(shell),
            discussion: Discussion::new(
                shell,
                mobile_client::replies::Topic::video(&data.get().video),
                links,
            ),
            links,
            saved: saved::Button::new(shell, data),
        };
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
        // Keep active tab valid when dynamic tabs (like Chapters) appear or disappear.
        effect(move || {
            let list = this.tabs.get();
            let current = this.tab.get_untracked();
            if !list.contains(&current)
                && let Some(&first) = list.first()
            {
                this.tab.set(first);
            }
        });
        // Trigger lazy loading when TV fullscreen drawer opens Related or Comments.
        effect(move || match this.player.drawer.get() {
            Some(FullscreenDrawerTab::Related) => {
                this.drawer_focus.set(0);
                if this.related.with_untracked(Vec::is_empty) && !this.related_started.get() {
                    this.load_related();
                }
            }
            Some(FullscreenDrawerTab::Comments) => {
                this.drawer_focus.set(0);
                this.discussion.show();
            }
            Some(FullscreenDrawerTab::Episodes) => {
                let initial = untracked(|| {
                    if this.nav.playlist.queued() {
                        this.active_episode(Tab::Queue)
                    } else if this.data.get().series().is_some()
                        || this.data.get().video.parts.len() > 1
                    {
                        this.active_episode(Tab::Parts)
                    } else {
                        this.active_episode(Tab::Collection)
                    }
                })
                .unwrap_or(0);
                this.drawer_focus.set(initial);
            }
            None => {}
        });
        if let Some(resume) = resume {
            this.restore(resume);
        } else if let Some(Target::Comment(_, anchor)) = nav.current.get_untracked() {
            this.tab.set(Tab::Comments);
            this.focus.set(Focus::Row(0));
            this.discussion.anchor.replace(Some(anchor));
            this.discussion.show();
        } else if nav.playlist.queued() {
            this.tab.set(Tab::Queue);
        } else if this.data.get().series().is_some() {
            this.tab.set(Tab::Parts);
        } else if this.data.get().local().is_some() {
            this.tab.set(this.tabs.get_untracked()[0]);
        }
        if this.data.get().is_upload() {
            effect(move || {
                if (this.tab.get() == Tab::Related || player.needs_recommendations())
                    && !this.related_started.get()
                    && this.related.with_untracked(Vec::is_empty)
                {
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

    fn tabs_for(detail: &Detail, queue: bool, has_chapters: bool) -> Arc<[Tab]> {
        if let Some(local) = detail.local() {
            if local.key.kind == app_core::offline::Kind::Audio || !has_chapters {
                return if queue {
                    Arc::from([Tab::Queue, Tab::About])
                } else {
                    Arc::from([Tab::About])
                };
            }
            return if queue {
                Arc::from([Tab::Queue, Tab::Chapters, Tab::About])
            } else {
                Arc::from([Tab::Chapters, Tab::About])
            };
        }
        let mut tabs = Vec::with_capacity(8);
        if queue {
            tabs.push(Tab::Queue);
        }
        if let Some(series) = detail.series() {
            tabs.push(Tab::Parts);
            if series.info.seasons.iter().any(|s| s.id != series.info.id) {
                tabs.push(Tab::Seasons);
            }
        } else {
            tabs.push(Tab::Related);
            if !detail.video.interactive && detail.video.parts.len() > 1 {
                tabs.push(Tab::Parts);
            }
            if detail
                .video
                .collection
                .as_ref()
                .is_some_and(|c| c.episodes.len() > 1)
            {
                tabs.push(Tab::Collection);
            }
            if !detail.video.interactive && has_chapters {
                tabs.push(Tab::Chapters);
            }
        }
        tabs.extend([Tab::Comments, Tab::About]);
        if detail.is_upload() && detail.video.aid().is_some() {
            tabs.push(Tab::Notes);
        }
        tabs.into()
    }

    fn load_related(self) {
        self.related_started.replace(true);
        let data = self.data.get();
        self.related_error.set(false);
        let filters = self
            .shell
            .preferences
            .with_untracked(|p| p.feed.filters.clone());
        self.shell.load(
            self.get_related,
            Priority::Interactive,
            move |app| catalog::related(app, &data.video, &filters),
            move |result| match result {
                Ok(page) => self.related.set(page.items),
                Err(_) => self.related_error.set(true),
            },
        );
    }

    fn switch(self, tab: Tab) {
        if tab == Tab::Chapters {
            self.player.retry_chapters();
        }
        if tab == Tab::Related
            && self.tab.get_untracked() != tab
            && self.related.with_untracked(Vec::is_empty)
        {
            self.load_related();
        }
        if tab == Tab::Comments {
            if self.tab.get_untracked() == tab {
                self.discussion.toggle_sort(self.panel);
            } else {
                self.discussion.show();
            }
        }
        if self.tab.get_untracked() != tab {
            self.notes.cancel();
            self.scroll.replace(ScrollEvent::default());
            self.tab.set(tab);
        }
        if tab == Tab::Notes {
            self.show_notes();
        }
    }

    fn back(self) {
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
            Tab::Notes => self.notes.count(),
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
        if self.nav.playlist.queued()
            || data.series().is_some()
            || (!data.video.interactive && data.video.parts.len() > 1)
            || data
                .video
                .collection
                .as_ref()
                .is_some_and(|c| c.episodes.len() > 1)
        {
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
                    || self.data.get().video.parts.len() > 1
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

    fn drawer_key(self, key: &str, current: FullscreenDrawerTab) -> bool {
        if self.discussion.key(key) {
            return true;
        }
        let tabs = self.drawer_tabs();
        let tab_idx = tabs.iter().position(|&t| t == current).unwrap_or(0);
        let backing = self.drawer_backing_tab(current);
        let count = self.count_for(backing);
        let at = self.drawer_focus.get_untracked();
        match key {
            "back" => {
                self.player.drawer.set(None);
                true
            }
            "left" => {
                if tab_idx > 0 {
                    self.player.drawer.set(Some(tabs[tab_idx - 1]));
                } else {
                    self.player.drawer.set(None);
                }
                true
            }
            "right" => {
                if tab_idx + 1 < tabs.len() {
                    self.player.drawer.set(Some(tabs[tab_idx + 1]));
                }
                true
            }
            "up" | "shiftTab" if count > 0 => {
                let next = at.saturating_sub(1);
                self.drawer_focus.set(next);
                self.drawer_panel
                    .scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
                true
            }
            "down" | "tab" if count > 0 => {
                let next = (at + 1).min(count - 1);
                self.drawer_focus.set(next);
                self.drawer_panel
                    .scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
                true
            }
            "pageUp" if count > 0 => {
                let next = at.saturating_sub(5);
                self.drawer_focus.set(next);
                self.drawer_panel
                    .scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
                true
            }
            "pageDown" if count > 0 => {
                let next = (at + 5).min(count - 1);
                self.drawer_focus.set(next);
                self.drawer_panel
                    .scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
                true
            }
            "ok" if at < count => {
                if backing != Tab::Comments {
                    self.player.drawer.set(None);
                }
                self.choose_in(backing, at);
                true
            }
            _ => true,
        }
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
        if self.locator_key(key) || self.links.key(key) {
            return;
        }
        if self.saved.key(self, key) {
            return;
        }
        if let Some(drawer_tab) = self.player.drawer.get_untracked()
            && self.drawer_key(key, drawer_tab)
        {
            return;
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
        let related_cols = if self.tab.get_untracked() == Tab::Related {
            let g = self.layout.get_untracked();
            let pane_w = if g.two_pane { g.w - g.player_w } else { g.w };
            self.shell.policy_untracked().detail_related_columns(pane_w)
        } else {
            1
        };
        let has_save = self.data.get().is_upload();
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
            (Focus::Row(i), "right") if related_cols == 2 && i % 2 == 0 && i + 1 < n => {
                Focus::Row(i + 1)
            }
            (Focus::Row(i), "left") if related_cols == 2 && i % 2 == 1 => Focus::Row(i - 1),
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
                    && self.related_error.get_untracked() =>
            {
                return self.load_related();
            }
            (Focus::Row(i), "ok") => return self.choose(i),
            (Focus::Row(i), "up") if i < related_cols => Focus::Tab(active),
            (Focus::Row(i), "up") => Focus::Row(i.saturating_sub(related_cols)),
            (Focus::Row(i), "down") => Focus::Row((i + related_cols).min(n.saturating_sub(1))),
            (Focus::Row(i), "pageDown") => {
                Focus::Row((i + 5 * related_cols).min(n.saturating_sub(1)))
            }
            (Focus::Row(i), "pageUp") => Focus::Row(i.saturating_sub(5 * related_cols)),
            _ => return,
        };
        self.focus.set(next);
        if let Focus::Row(row) = next
            && self.tab.get_untracked() != Tab::About
        {
            let list_row = if related_cols == 2 { row / 2 } else { row };
            self.panel
                .scroll_to_index(list_row as u32, Percentage(0.4), px(0.), false);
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
            pill_button(
                ctx,
                Some(DOWNLOAD),
                "下载",
                move || self.focus.get() == Focus::Download,
                || false,
                move || {
                    self.shell.note_touch_input();
                    self.player.request_download();
                },
            )
            .test_id("download-open")
        };

        let share_pill = move || {
            pill_button(
                ctx,
                Some(COPY),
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
            pill_button(
                ctx,
                Some(PROFILE),
                "UP主页",
                move || self.focus.get() == Focus::Author,
                || false,
                move || {
                    self.shell.note_touch_input();
                    self.open_author();
                },
            )
            .test_id("detail-creator")
        };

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
            // Landscape Tablet: Author row with labeled action pills right beside author,
            // followed by complete stats line (`播放 · 赞 · 收藏 · 弹幕`).
            .child(when(move || !ctx.get().is_tv(), {
                let avatar_url = v.owner_avatar.clone();
                let is_local = data.local().is_some();
                let owner = owner_text.clone();
                let stats = stats_line.clone();
                move || {
                    view()
                        .flex_col()
                        .gap(px(tokens::space::SM))
                        .child(
                            view()
                                .test_id("detail-action-bar")
                                .flex_row()
                                .items_center()
                                .gap(px(tokens::space::SM))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w_0()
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
                                .text_size(px(TypeScale::ARMS_LENGTH.meta))
                                .text_color(rgb(tokens::MUTED))
                                .number_of_lines(1)
                        }))
                }
            }))
    }

    /// Unified stacked info block rendered directly below the player on Phone Portrait,
    /// Portrait Tablet, AND Split-Screen Tablet (reclaims 54dp top header while showing
    /// Title, complete Stats line, Author, and labeled action pills!).
    fn stacked_info_strip(self) -> View {
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        let v = &data.video;
        let stats_line = format_stats_line(v.stats.as_ref());
        let owner_text = if data.local().is_some() {
            "离线播放".to_owned()
        } else {
            v.owner.clone()
        };
        view()
            .test_id("detail-info-strip")
            .flex_none()
            .flex_col()
            .gap(px(tokens::space::SM - 2.))
            .px(move || {
                px(if ctx.get().is_tablet() {
                    tokens::space::LG
                } else {
                    tokens::space::MD
                })
            })
            .pt(px(tokens::space::MD))
            .pb(px(tokens::space::SM))
            .bg(rgb(tokens::BG))
            .child(
                text(move || self.player.display_title())
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(rgb(tokens::INK))
                    .font_weight(FontWeight::SEMIBOLD)
                    .number_of_lines(2),
            )
            .child((!stats_line.is_empty()).then(|| {
                text(stats_line)
                    .test_id("detail-stats-line")
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(rgb(tokens::META))
                    .number_of_lines(1)
            }))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .pt(px(2.))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::SM))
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
                                (data.local().is_none())
                                    .then(|| rich::avatar(v.owner_avatar.as_deref(), 26.)),
                            )
                            .child(
                                text(owner_text)
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).label)
                                    })
                                    .text_color(rgb(tokens::ACCENT))
                                    .font_weight(FontWeight::MEDIUM)
                                    .number_of_lines(1),
                            ),
                    )
                    .child(data.is_upload().then(|| self.saved.view(self)))
                    .child(self.can_download().then(|| {
                        pill_button(
                            ctx,
                            Some(DOWNLOAD),
                            "下载",
                            move || self.focus.get() == Focus::Download,
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.player.request_download();
                            },
                        )
                        .test_id("download-open")
                    }))
                    .child(
                        pill_button(
                            ctx,
                            Some(COPY),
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
    }

    fn sidebar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let g = computed(move || Layout::read(ctx.get(), false, self.player.inline_aspect()));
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
                    .child(when(
                        move || shows_stacked_info_strip(g.get()),
                        move || self.stacked_info_strip(),
                    ))
                    .child(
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
                                    self.focus.set(Focus::Tab(i));
                                    if let Some(&tab) = self.tabs.get_untracked().get(i) {
                                        self.switch(tab);
                                    }
                                },
                            )),
                    )
                    .child(dynamic(move || {
                        let tab = self.tab.get();
                        (matches!(tab, Tab::Parts | Tab::Collection | Tab::Seasons)
                            && self.count() > 1)
                            .then(|| self.locator_button(false))
                    }))
                    .child(dynamic(move || match self.tab.get() {
                        Tab::Queue => self.queue_list().into_element(),
                        Tab::Collection => self.collection_list().into_element(),
                        Tab::Seasons => self.seasons().into_element(),
                        Tab::Chapters => self.chapters().into_element(),
                        Tab::Related => self.related_list(g).into_element(),
                        Tab::Parts => self.parts_list().into_element(),
                        Tab::Comments => self
                            .discussion
                            .view(
                                self.panel,
                                move |index| self.focus.get() == Focus::Row(index),
                                move |index| self.choose(index),
                            )
                            .into_element(),
                        Tab::Notes => self.note_view().into_element(),
                        Tab::About => self.about().into_element(),
                    })),
            )
            .child(self.discussion.replies())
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
            if has_tabs {
                config = config.without_header();
            }
            let dismiss = move || {
                self.player.drawer.set(None);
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
                                self.player.drawer.set(Some(t));
                            }
                        },
                    ))
            });

            let content = match backing {
                Tab::Queue => self.drawer_episodes_list(Tab::Queue).into_element(),
                Tab::Parts => self.drawer_episodes_list(Tab::Parts).into_element(),
                Tab::Collection => self.drawer_episodes_list(Tab::Collection).into_element(),
                Tab::Related => self.drawer_related_list().into_element(),
                Tab::Comments => view()
                    .flex_1()
                    .child(self.discussion.view(
                        self.drawer_panel,
                        move |i| self.drawer_focus.get() == i,
                        move |i| self.choose_in(Tab::Comments, i),
                    ))
                    .child(self.discussion.replies())
                    .into_element(),
                _ => waiting("暂无内容").into_element(),
            };

            let body = view().flex_1().flex_col().children(tab_bar).child(content);

            Some(adaptive_sheet(ctx, config, dismiss, body))
        })
    }

    fn drawer_episodes_list(self, backing: Tab) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let count = self.count_for(backing);
        let active_idx = untracked(|| self.active_episode(backing));
        let data = self.data;
        list(count, move |at| {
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
                move || self.drawer_focus.get() == at.index(),
                selected,
                false,
                true,
                move || {
                    self.shell.note_touch_input();
                    self.player.drawer.set(None);
                    self.choose_in(backing, at.index());
                },
            )
        })
        .flex_1()
        .element_ref(&self.drawer_panel)
        .initial_scroll_index(active_idx.unwrap_or(0))
        .content_padding(px(tokens::space::SM))
        .row_gap(px(tokens::space::XS))
        .estimated_item_size(px(ctx.get_untracked().sheet_row_height()))
    }

    fn drawer_related_list(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        list(
            move || self.related.with(Vec::len),
            move |at| {
                let item = move || list_item(self.related, at);
                kit::sheet::sheet_row(
                    ctx,
                    None,
                    move || item().map_or_else(String::new, |c| c.title),
                    None,
                    move || self.drawer_focus.get() == at.index(),
                    || false,
                    false,
                    true,
                    move || {
                        self.shell.note_touch_input();
                        self.player.drawer.set(None);
                        self.choose_in(Tab::Related, at.index());
                    },
                )
            },
        )
        .flex_1()
        .element_ref(&self.drawer_panel)
        .content_padding(px(tokens::space::SM))
        .row_gap(px(tokens::space::XS))
        .estimated_item_size(px(ctx.get_untracked().sheet_row_height()))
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

    fn related_card(self, index: usize, grid_tile: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let item = move || self.related.with(|rows| rows.get(index).cloned());
        if grid_tile {
            // Portrait Tablet 2-column related card: vertical thumbnail-on-top tile.
            self.row_indexed(index)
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
            self.row_indexed(index)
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

    fn related_list(self, g: Memo<Layout>) -> View {
        let ctx = self.shell.ui_ctx;
        let columns = computed(move || {
            let layout = g.get();
            let pane_w = if layout.two_pane {
                layout.w - layout.player_w
            } else {
                layout.w
            };
            ctx.get().detail_related_columns(pane_w)
        });
        view()
            .flex_1()
            .child(dynamic(move || {
                let cols = columns.get();
                if cols == 2 {
                    list(
                        move || self.related.with(Vec::len).div_ceil(2),
                        move |at| {
                            let left = at.index() * 2;
                            let right = left + 1;
                            let has_right = move || self.related.with(|r| right < r.len());
                            view()
                                .w_full()
                                .flex_row()
                                .gap(px(tokens::space::MD))
                                .child(self.related_card(left, true))
                                .child(
                                    when(has_right, move || self.related_card(right, true))
                                        .otherwise(|| view().flex_1()),
                                )
                        },
                    )
                    .key("related-grid-2")
                    .element_ref(&self.panel)
                    .flex_1()
                    .estimated_item_size(px(230.))
                    .content_padding(px(tokens::space::MD))
                    .row_gap(px(tokens::space::MD))
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
                    .into_element()
                } else {
                    list(
                        move || self.related.with(Vec::len),
                        move |at| self.related_card(at.index(), false),
                    )
                    .key("related-list-1")
                    .element_ref(&self.panel)
                    .flex_1()
                    .estimated_item_size(px(88.))
                    .content_padding(px(tokens::space::SM))
                    .row_gap(px(tokens::space::XS + 2.))
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
                    .into_element()
                }
            }))
            .child(when(self.related_error, move || {
                notice(
                    "推荐加载失败".to_owned(),
                    Some(("重试", move || self.load_related())),
                )
            }))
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

    fn about(self) -> impl IntoElement {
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

/// Stacked info block renders on Phone Portrait, Portrait Tablet, and Split-Screen Tablet
/// (all non-two-pane modes without a top header).
const fn shows_stacked_info_strip(layout: Layout) -> bool {
    !layout.shows_top_header && !layout.two_pane
}

#[cfg(test)]
mod tests {
    use super::{Layout, format_related_meta, format_stats_line, shows_stacked_info_strip};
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
        assert!(shows_stacked_info_strip(l_split));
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
        assert!(shows_stacked_info_strip(l_tab_p));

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
        assert!(!shows_stacked_info_strip(l_tab));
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
        assert!(!shows_stacked_info_strip(l_tv));
        assert_eq!(l_tv.x, 24.);
        assert_eq!(l_tv.y, 20.);
        assert!(l_tv.left_info_h > 150.);
        assert!(l_tv.player_w < 560.);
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
