use super::*;
use crate::{
    kit::{
        controls::{divider, sized_icon_button, with_card_menu},
        focus::{focus_chrome, reveal_focused},
        media::{TileState, Video, VideoCover, VideoTile},
        reveal::CoverReveal,
    },
    picker::{Choice, Picker},
};
use app_core::{
    pgc::{FollowStatus, SeasonLink},
    pgc_browse::{BrowseKind, FollowSort},
};
use nsh_client::{
    catalog::{Card, channels::FollowQuery},
    series::{self, FollowMeta, RecentAnime},
};
use nsh_core::time::{Instant, now};
use std::{num::NonZeroU64, time::Duration};

#[derive(Clone)]
struct UndoFollow {
    kind: BrowseKind,
    season: NonZeroU64,
    previous: FollowStatus,
    card: Rc<Card>,
    meta: FollowMeta,
    index: usize,
    route: Browse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    All,
    Season(NonZeroU64),
    Index,
}

#[derive(Clone, Copy)]
pub(super) struct Featured {
    items: [Signal<Rc<Vec<RecentAnime>>>; 2],
    loaded: [Stored<Option<Instant>>; 2],
    request: [Task; 2],
    reveal: [CoverReveal; 2],
    pub(super) list_mode: Signal<bool>,
    undo: Stored<Option<UndoFollow>>,
    undo_banner: Signal<Option<(BrowseKind, String)>>,
    undo_timer: Task,
    write: Task,
}

fn slot(kind: BrowseKind) -> usize {
    usize::from(kind == BrowseKind::Film)
}

impl Featured {
    pub(super) fn new(default_list: bool) -> Self {
        Self {
            items: [signal(Rc::default()), signal(Rc::default())],
            loaded: [stored(None), stored(None)],
            request: [Task::new(), Task::new()],
            reveal: [CoverReveal::new(1), CoverReveal::new(1)],
            list_mode: signal(default_list),
            undo: stored(None),
            undo_banner: signal(None),
            undo_timer: Task::new(),
            write: Task::new(),
        }
    }

    pub(super) fn cancel(self) {
        for request in self.request {
            request.cancel();
        }
    }

    pub(super) fn clear(self) {
        for i in 0..2 {
            self.request[i].cancel();
            self.loaded[i].replace(None);
            self.items[i].set(Rc::default());
            self.reveal[i].reset();
        }
        self.undo_timer.cancel();
        self.undo.replace(None);
        self.undo_banner.set(None);
    }

    pub(super) fn invalidate(self, b: Browser) {
        for loaded in &self.loaded {
            loaded.replace(None);
        }
        match b.route.get_untracked() {
            Browse::Home(Home::Anime) => self.load(b, BrowseKind::Anime, true),
            Browse::Home(Home::Film) => self.load(b, BrowseKind::Film, true),
            _ => {}
        }
    }

    pub(super) fn listen(self, b: Browser) {
        let watching = stored(false);
        effect(move || {
            let series = b
                .detail
                .route
                .with(|route| matches!(route.target(), Some(Target::Series(_))));
            if watching.replace(series) && !series {
                match b.route.get_untracked() {
                    Browse::Home(Home::Anime) => {
                        self.loaded[slot(BrowseKind::Anime)].replace(None);
                        self.load(b, BrowseKind::Anime, true);
                    }
                    Browse::Home(Home::Film) => {
                        self.loaded[slot(BrowseKind::Film)].replace(None);
                        self.load(b, BrowseKind::Film, true);
                    }
                    _ => {}
                }
            }
        });
    }

    pub(super) fn load(self, b: Browser, kind: BrowseKind, refresh: bool) {
        let shell = b.shell;
        if !shell.caps.secure_storage || shell.policy_untracked().is_tv() {
            return;
        }
        let i = slot(kind);
        if !refresh
            && self.loaded[i].get().is_some_and(|t| {
                now().saturating_duration_since(t) < app_core::snapshots::FOLLOW_POLICY.fresh_for
            })
        {
            return;
        }
        let epoch = shell.identity_epoch.get_untracked();
        let client = shell.client.get();
        let fix_focus = move || {
            if let Focus::Anime(entry) = b.focus.get_untracked()
                && !self.entries(kind).contains(&Focus::Anime(entry))
            {
                b.focus.set(Focus::Anime(Entry::Index));
            }
        };
        self.request[i].start(async move {
            let mut has_cached = false;
            if !refresh {
                match client
                    .read_local(move |app| series::cached_recent_follows(app, kind))
                    .await
                {
                    Ok((Some(items), needs_refresh)) => {
                        if epoch != shell.identity_epoch.get_untracked() {
                            return;
                        }
                        self.items[i].set(Rc::new(items));
                        fix_focus();
                        has_cached = true;
                        if !needs_refresh {
                            self.loaded[i].replace(Some(now()));
                            return;
                        }
                    }
                    Ok((None, _)) => {}
                    Err(e) if e.needs_sign_in() => {
                        if epoch == shell.identity_epoch.get_untracked() {
                            self.clear();
                            fix_focus();
                        }
                        return;
                    }
                    Err(e) => log::warn!("cached continue {kind:?}: {}", e.diagnostic()),
                }
            }
            let priority = Priority::page(
                has_cached || self.items[i].with_untracked(|items| !items.is_empty()),
            );
            match client
                .read(priority, move |app| series::recent_follows(app, kind, true))
                .await
            {
                Ok(items) => {
                    if epoch != shell.identity_epoch.get_untracked() {
                        return;
                    }
                    self.loaded[i].replace(Some(now()));
                    self.items[i].set(Rc::new(items));
                }
                Err(e) if e.needs_sign_in() => {
                    if epoch == shell.identity_epoch.get_untracked() {
                        self.clear();
                    }
                }
                Err(e) => log::warn!("continue {kind:?}: {}", e.diagnostic()),
            }
            if epoch == shell.identity_epoch.get_untracked() {
                fix_focus();
            }
        });
    }

    pub(super) fn has_items(self, kind: BrowseKind) -> bool {
        self.items[slot(kind)].with(|items| !items.is_empty())
    }

    #[cfg(test)]
    pub(super) fn set_test_items(self, kind: BrowseKind, items: Vec<RecentAnime>) {
        self.items[slot(kind)].set(Rc::new(items));
    }

    pub(super) fn entries(self, kind: BrowseKind) -> Vec<Focus> {
        self.items[slot(kind)].with_untracked(|items| {
            let mut entries = vec![Focus::Anime(Entry::All)];
            entries.extend(
                items
                    .iter()
                    .map(|item| Focus::Anime(Entry::Season(item.id))),
            );
            entries.push(Focus::Anime(Entry::Index));
            entries
        })
    }

    pub(super) fn step(self, kind: BrowseKind, entry: Entry, key: &str, rail: Focus) -> Focus {
        use Entry::{All, Index, Season};
        let current = Focus::Anime(entry);
        let entries = self.entries(kind);
        let has_rail = entries.len() > 2;
        let Some(at) = entries.iter().position(|&e| e == current) else {
            return Focus::Anime(Index);
        };
        match (entry, key) {
            (Season(_), "left") if at > 1 => entries[at - 1],
            (Index, "left") if !has_rail => Focus::Anime(All),
            (_, "left") => rail,
            (All, "right") if !has_rail => Focus::Anime(Index),
            (Season(_), "right") if at + 2 < entries.len() => entries[at + 1],
            (All, "down") if has_rail => entries[1],
            (All, "down") => Focus::Card(0),
            (Season(_), "up") => Focus::Anime(All),
            (Season(_), "down") => Focus::Anime(Index),
            (Index, "up") if has_rail => entries[1],
            (_, "up") => Focus::Filter(0),
            (Index, "down") => Focus::Card(0),
            _ => current,
        }
    }

    pub(super) fn open(self, b: Browser, kind: BrowseKind, entry: Entry) {
        let home = if kind == BrowseKind::Anime {
            Home::Anime
        } else {
            Home::Film
        };
        match entry {
            Entry::All => {
                let route = Browse::Channel(Channel::Following(FollowQuery::new(kind, None)));
                if b.shell.family == UiFamily::Phone {
                    b.open_grid(route, None);
                } else {
                    b.go(route);
                }
            }
            Entry::Index => channels::activate(b, home, 1),
            Entry::Season(id) => self.open_season(b, kind, id, true),
        }
    }

    fn open_season(self, b: Browser, kind: BrowseKind, id: NonZeroU64, focus: bool) {
        if let Some(item) = self.items[slot(kind)]
            .get_untracked()
            .iter()
            .find(|item| item.id == id)
        {
            if focus {
                b.focus.set(Focus::Anime(Entry::Season(id)));
            }
            b.detail.resume_season(id, item.resume);
        }
    }

    fn rail(
        self,
        b: Browser,
        kind: BrowseKind,
        items: Rc<Vec<RecentAnime>>,
        list_id: &'static str,
        card_prefix: &'static str,
        focusable: bool,
    ) -> impl IntoElement {
        let ctx = b.shell.ui_ctx;
        let geo = b.geometry;
        let single = computed({
            let items = items.clone();
            move || {
                items
                    .iter()
                    .all(|item| geo.get().metrics.fits_title(&item.title))
            }
        });
        let reveal = (!b.in_home_pager()).then_some(self.reveal[slot(kind)]);
        if let Some(reveal) = reveal {
            let visible_cols = ((ctx.get_untracked().content_width()
                / (geo.get_untracked().width + geo.get_untracked().spacing).max(1.))
            .ceil() as usize
                + 1)
            .clamp(2, 8);
            reveal.reset_viewport();
            reveal.begin_row(0, items.len(), visible_cols);
        }
        let offset = signal(0.);
        let covers = computed(move || {
            let layout = geo.get();
            crate::kit::media::rail_window(
                offset.get(),
                ctx.get().content_width(),
                layout.width + layout.spacing,
            )
        });
        let cards: Vec<View> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let id = item.id;
                let entry = Entry::Season(id);
                let focused = move || focusable && b.focused(Focus::Anime(entry));
                let reveal_slot = reveal.map(|reveal| {
                    let cover_url = catalog::cover_url(item.cover.as_deref(), 480, true);
                    let identity = format!("anime-{id}|{}", cover_url.as_deref().unwrap_or(""));
                    reveal.slot(0, i, identity, cover_url.is_some())
                });
                let items = items.clone();
                let visible = computed(move || covers.with(|window| window.contains(&i)));
                let cover = VideoCover::new(ctx, move || {
                    let item = &items[i];
                    Video {
                        title: item.title.clone(),
                        owner: item.progress.clone(),
                        badge: item.badge.clone(),
                        cover: if visible.get() {
                            catalog::cover_url(item.cover.as_deref(), 480, true)
                        } else {
                            None
                        },
                        ..Default::default()
                    }
                });
                VideoTile {
                    cover,
                    metrics: computed(move || geo.get().metrics),
                }
                .grid_revealed(
                    move || MAX_CARDS + i,
                    move || TileState {
                        focused: focused(),
                        single_line: single.get(),
                        ..Default::default()
                    },
                    move || {
                        b.shell.note_touch_input();
                        self.open_season(b, kind, id, focusable);
                    },
                    || {},
                    || {},
                    reveal_slot,
                    None,
                )
                .test_id(&format!("{card_prefix}-{i}"))
                .element_ref(&reveal_focused(ctx, focused))
                .w(move || px(geo.get().width))
                .flex_none()
            })
            .collect();
        if let Some(reveal) = reveal {
            reveal.flush();
        }
        scroll()
            .horizontal()
            .scrollbar(false)
            .test_id(list_id)
            .w_full()
            .h(move || px(geo.get().estimated))
            .on_scroll(move |e: &ScrollEvent| {
                offset.set(e.offset.x.0);
                if e.offset.x.0 > 1.
                    && let Some(reveal) = reveal
                {
                    reveal.on_scroll();
                }
            })
            .on_scroll_drag_start(move |_: &Point<Points>| {
                b.shell.note_touch_input();
                if let Some(reveal) = reveal {
                    reveal.on_scroll();
                }
            })
            .child(
                view()
                    .flex_row()
                    .gap(move || px(geo.get().spacing))
                    .children(cards),
            )
    }

    pub(super) fn header(self, b: Browser, kind: BrowseKind) -> View {
        let ctx = b.shell.ui_ctx;
        let (continue_title, follows_title, follows_id, index_id, list_id) = match kind {
            BrowseKind::Anime => (
                "继续追番",
                "我的追番",
                "anime-follows",
                "anime-index",
                "continue-anime",
            ),
            BrowseKind::Film => (
                "继续追剧",
                "我的追剧",
                "film-follows",
                "film-index",
                "continue-film",
            ),
        };
        let action_button = move |label: &'static str, entry: Entry, id: &'static str| {
            let focused = move || b.focused(Focus::Anime(entry));
            ui_nsh_widgets::controls::button(
                ctx,
                None,
                label,
                ui_nsh_widgets::controls::ButtonVariant::Subtle,
                focused,
                || false,
                || true,
                move || {
                    b.shell.note_touch_input();
                    self.open(b, kind, entry);
                },
            )
            .gap(px(3.))
            .child(icon(CHEVRON_RIGHT, 12., || tokens::MUTED.rgba()))
            .test_id(id)
            .element_ref(&reveal_focused(ctx, focused))
        };
        view()
            .w_full()
            .gap(px(tokens::space::SM))
            .child(dynamic(move || {
                let items = self.items[slot(kind)].get();
                if items.is_empty() {
                    return view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::XS))
                        .px(px(TileMetrics::INSET))
                        .child(
                            text("精选推荐")
                                .text_color(tokens::INK)
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).section)
                                })
                                .number_of_lines(1),
                        )
                        .child(view().flex_1())
                        .child(action_button(follows_title, Entry::All, follows_id))
                        .child(action_button("查看全部", Entry::Index, index_id));
                }
                view()
                    .w_full()
                    .gap(px(tokens::space::SM))
                    .child(
                        ui_nsh_widgets::browse::heading(
                            ctx,
                            continue_title,
                            "全部",
                            move || b.focused(Focus::Anime(Entry::All)),
                            move || {
                                b.shell.note_touch_input();
                                self.open(b, kind, Entry::All);
                            },
                            follows_id,
                        )
                        .px(px(TileMetrics::INSET)),
                    )
                    .child(self.rail(b, kind, items, list_id, list_id, true))
                    .child(divider())
                    .child(
                        ui_nsh_widgets::browse::heading(
                            ctx,
                            "精选推荐",
                            "查看全部",
                            move || b.focused(Focus::Anime(Entry::Index)),
                            move || {
                                b.shell.note_touch_input();
                                self.open(b, kind, Entry::Index);
                            },
                            index_id,
                        )
                        .px(px(TileMetrics::INSET)),
                    )
            }))
            .pb(px(tokens::space::XS))
    }

    pub(super) fn phone_continue(self, b: Browser, kind: BrowseKind) -> View {
        use ui_model::pgc_home::ContinueStyle;
        let ctx = b.shell.ui_ctx;
        let (continue_title, follows_label, follows_id, list_id) = match kind {
            BrowseKind::Anime => ("继续追番", "我的追番", "anime-follows", "continue-anime"),
            BrowseKind::Film => ("继续追剧", "我的追剧", "film-follows", "continue-film"),
        };
        let open_follows = move || {
            b.shell.note_touch_input();
            b.open_grid(
                Browse::Channel(Channel::Following(FollowQuery::new(kind, None))),
                None,
            );
        };
        let compact_width = move || (ctx.get().content_width() * 0.52).clamp(182., 224.);
        let compact_height = move || (86. * font_scale().max(1.)).round();
        let compact_poster_w = move || (compact_height() * 0.75).round();
        let poster_width = move || (ctx.get().content_width() * 0.285).clamp(96., 126.);
        let poster_cover_h = move || (poster_width() * 4. / 3.).round();
        let poster_height = move || {
            let scale = font_scale().max(1.);
            (poster_cover_h() + 6. + 18. * scale + 16. * scale).round()
        };
        view().w_full().child(dynamic(move || {
            let items = self.items[slot(kind)].get();
            if items.is_empty() {
                return None;
            }
            let style = b
                .shell
                .preferences
                .with(|p| p.pgc_home(kind).continue_style);
            let updated = items.iter().filter(|item| item.has_update).count();
            let cards: Vec<View> = items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let id = item.id;
                    let cover = catalog::cover_url(item.cover.as_deref(), 256, true);
                    let progress = if item.has_update {
                        format!("有更新 · {}", item.progress)
                    } else {
                        item.progress.clone()
                    };
                    let has_update = item.has_update;
                    let pct = item.completion_pct;
                    let badge = item.badge.clone();
                    let title = item.title.clone();
                    let summary = format!("{title}，{progress}");
                    let open = move || {
                        b.shell.note_touch_input();
                        self.open_season(b, kind, id, false);
                    };
                    match style {
                        ContinueStyle::Compact => view()
                            .test_id(&format!("{list_id}-{i}"))
                            .w(move || px(compact_width()))
                            .h(move || px(compact_height()))
                            .flex_none()
                            .flex_row()
                            .items_stretch()
                            .overflow_hidden()
                            .rounded(px(tokens::radius::MD))
                            .bg(tokens::SURFACE)
                            .border_1()
                            .border_color(tokens::hairline)
                            .role(AccessibilityRole::Button)
                            .label(summary)
                            .active(|s| s.opacity(0.75))
                            .on_press(open)
                            .child(
                                view()
                                    .w(move || px(compact_poster_w()))
                                    .h_full()
                                    .flex_none()
                                    .bg(tokens::CHROME)
                                    .relative()
                                    .child(cover.map(|url| {
                                        image(ImageSrc::from(url))
                                            .size_full()
                                            .object_fit(ResizeMode::Cover)
                                    }))
                                    .child(has_update.then(|| {
                                        view()
                                            .absolute()
                                            .top(px(5.))
                                            .left(px(5.))
                                            .size(px(8.))
                                            .rounded(px(4.))
                                            .bg(tokens::ACCENT)
                                    })),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .justify_center()
                                    .px(px(10.))
                                    .py(px(8.))
                                    .gap(px(5.))
                                    .child(
                                        text(title)
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens::INK)
                                            .number_of_lines(2),
                                    )
                                    .child(
                                        text(progress)
                                            .text_size(px(12.))
                                            .text_color(if has_update {
                                                tokens::ACCENT
                                            } else {
                                                tokens::MUTED
                                            })
                                            .number_of_lines(1),
                                    )
                                    .child(pct.map(|value| {
                                        view()
                                            .w_full()
                                            .h(px(3.))
                                            .rounded(px(1.5))
                                            .bg(tokens::hairline)
                                            .overflow_hidden()
                                            .child(
                                                view()
                                                    .h_full()
                                                    .w(relative(f32::from(value) / 100.))
                                                    .rounded(px(1.5))
                                                    .bg(tokens::ACCENT),
                                            )
                                    })),
                            ),
                        ContinueStyle::Poster => view()
                            .test_id(&format!("{list_id}-{i}"))
                            .w(move || px(poster_width()))
                            .h(move || px(poster_height()))
                            .flex_none()
                            .gap(px(4.))
                            .role(AccessibilityRole::Button)
                            .label(summary)
                            .active(|s| s.opacity(0.75))
                            .on_press(open)
                            .child(
                                view()
                                    .w_full()
                                    .h(move || px(poster_cover_h()))
                                    .flex_none()
                                    .rounded(px(tokens::radius::SM))
                                    .overflow_hidden()
                                    .bg(tokens::CHROME)
                                    .relative()
                                    .child(cover.map(|url| {
                                        image(ImageSrc::from(url))
                                            .size_full()
                                            .object_fit(ResizeMode::Cover)
                                    }))
                                    .child(has_update.then(|| {
                                        view()
                                            .absolute()
                                            .top(px(4.))
                                            .left(px(4.))
                                            .px(px(5.))
                                            .py(px(1.5))
                                            .rounded(px(4.))
                                            .bg(tokens::ACCENT)
                                            .child(
                                                text("有更新")
                                                    .text_size(px(10.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(tokens::player::INK)),
                                            )
                                    }))
                                    .child((!has_update).then_some(badge).flatten().map(|tag| {
                                        view()
                                            .absolute()
                                            .bottom(px(if pct.is_some() { 6. } else { 4. }))
                                            .right(px(4.))
                                            .px(px(5.))
                                            .py(px(1.5))
                                            .rounded(px(4.))
                                            .bg(rgb(tokens::player::SCRIM).opacity(0.72))
                                            .child(
                                                text(tag)
                                                    .text_size(px(10.))
                                                    .text_color(rgb(tokens::player::INK)),
                                            )
                                    }))
                                    .child(pct.map(|value| {
                                        view()
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .bottom_0()
                                            .h(px(3.))
                                            .bg(rgb(tokens::player::SCRIM).opacity(0.55))
                                            .child(
                                                view()
                                                    .h_full()
                                                    .w(relative(f32::from(value) / 100.))
                                                    .bg(tokens::ACCENT),
                                            )
                                    })),
                            )
                            .child(
                                text(title)
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens::INK)
                                    .number_of_lines(1),
                            )
                            .child(
                                text(item.progress.clone())
                                    .text_size(px(11.5))
                                    .text_color(if has_update {
                                        tokens::ACCENT
                                    } else {
                                        tokens::MUTED
                                    })
                                    .number_of_lines(1),
                            ),
                    }
                })
                .collect();
            let (mode_glyph, mode_label) = match style {
                ContinueStyle::Compact => (MEDIA_IMAGE, "竖版海报视图"),
                ContinueStyle::Poster => (LIST, "紧凑横卡视图"),
            };
            Some(
                view()
                    .w_full()
                    .pb(px(tokens::space::XS))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .min_h(px(44.))
                            .child(
                                label(continue_title, 16., tokens::INK)
                                    .font_weight(tokens::TITLE_WEIGHT),
                            )
                            .children((updated > 0).then(|| {
                                label(format!("{updated} 部有更新"), 12., tokens::ACCENT).ml(px(8.))
                            }))
                            .child(view().flex_1())
                            .child(
                                crate::kit::controls::icon_button(
                                    ctx,
                                    mode_glyph,
                                    mode_label,
                                    || false,
                                    || false,
                                    move || {
                                        b.shell.note_touch_input();
                                        b.pgc_home.toggle_continue_style(b, kind);
                                    },
                                )
                                .opacity(0.7)
                                .test_id("continue-style-toggle"),
                            )
                            .child(
                                crate::kit::controls::icon_button(
                                    ctx,
                                    SAVE,
                                    follows_label,
                                    || false,
                                    || false,
                                    open_follows,
                                )
                                .opacity(0.7)
                                .test_id(follows_id),
                            ),
                    )
                    .child(
                        scroll()
                            .horizontal()
                            .scrollbar(false)
                            .test_id(list_id)
                            .w_full()
                            .h(move || {
                                px(match style {
                                    ContinueStyle::Compact => compact_height(),
                                    ContinueStyle::Poster => poster_height(),
                                })
                            })
                            .on_scroll_drag_start(move |_: &Point<Points>| {
                                b.shell.note_touch_input();
                            })
                            .child(view().flex_row().gap(px(tokens::space::SM)).children(cards)),
                    ),
            )
        }))
    }

    pub(super) fn commit_pending(self, b: Browser) {
        self.undo_timer.cancel();
        let Some(pending) = self.undo.replace(None) else {
            return;
        };
        self.undo_banner.set(None);
        let client = b.shell.client.get();
        let owner = b.shell.owner;
        let epoch = b.shell.identity_epoch.get_untracked();
        let kind = pending.kind;
        let season = pending.season;
        let previous = pending.previous;
        self.write.start(async move {
            let result = client
                .write(move |app| {
                    series::set_follow_status(app, kind, season, previous, FollowStatus::Unfollowed)
                })
                .await;
            if !owner.is_live() || epoch != b.shell.identity_epoch.get_untracked() {
                return;
            }
            match result {
                Ok(()) => b.follows_changed_quiet(),
                Err(error) => b.notify(error.to_string()),
            }
        });
    }

    pub(super) fn cancel_undo(self, b: Browser) {
        self.undo_timer.cancel();
        let Some(pending) = self.undo.replace(None) else {
            return;
        };
        self.undo_banner.set(None);
        if b.route.get_untracked() == pending.route {
            let key = pending.card.target.key();
            let count = b.rows.with(|rows| {
                let at = pending.index.min(rows.items.len());
                rows.keys.insert(key.clone());
                rows.follows.insert(key, pending.meta);
                rows.items.insert(at, pending.card);
                if let Some(total) = rows.follow_total.as_mut() {
                    *total = total.saturating_add(1);
                }
                rows.items.len()
            });
            b.revision.update(|n| *n += 1);
            b.count.set(count);
        }
        b.notify("已撤销");
    }

    pub(super) fn set_status(self, b: Browser, index: usize, next: FollowStatus) {
        let Some((card, meta)) = b.rows.with(|rows| {
            let card = rows.items.get(index)?.clone();
            let meta = rows.follows.get(&card.target.key())?.clone();
            Some((card, meta))
        }) else {
            return;
        };
        if meta.status == next {
            return;
        }
        self.commit_pending(b);
        let route = b.route.get_untracked();
        let key = card.target.key();
        if next == FollowStatus::Unfollowed {
            let remaining = b.rows.with(|rows| {
                if index < rows.items.len() && rows.items[index].target.key() == key {
                    rows.items.remove(index);
                }
                rows.keys.remove(&key);
                rows.follows.remove(&key);
                if let Some(total) = rows.follow_total.as_mut() {
                    *total = total.saturating_sub(1);
                }
                rows.items.len()
            });
            b.revision.update(|n| *n += 1);
            b.count.set(remaining);
            if matches!(b.focus.get_untracked(), Focus::Card(_)) {
                b.focus
                    .set(Focus::Card(index.min(remaining.saturating_sub(1))));
            }
            let title = card.title.clone();
            let kind = meta.kind;
            self.undo.replace(Some(UndoFollow {
                kind,
                season: meta.season,
                previous: meta.status,
                card,
                meta,
                index,
                route,
            }));
            self.undo_banner.set(Some((kind, title)));
            self.undo_timer.start(async move {
                timer(Duration::from_secs(5)).await;
                self.commit_pending(b);
            });
            return;
        }
        let client = b.shell.client.get();
        let owner = b.shell.owner;
        let epoch = b.shell.identity_epoch.get_untracked();
        let kind = meta.kind;
        let season = meta.season;
        let previous = meta.status;
        self.write.start(async move {
            let result = client
                .write(move |app| series::set_follow_status(app, kind, season, previous, next))
                .await;
            if !owner.is_live() || epoch != b.shell.identity_epoch.get_untracked() {
                return;
            }
            match result {
                Ok(()) => {
                    let filtered_out = match b.route.get_untracked() {
                        Browse::Channel(Channel::Following(q)) => {
                            q.status.is_some_and(|s| s != next)
                        }
                        Browse::Library(
                            nsh_client::library::Query::Category(
                                app_core::favorites::FavoriteCategory::Pgc(_, s),
                            ),
                            _,
                        ) => s != next,
                        _ => false,
                    };
                    if filtered_out {
                        let remaining = b.rows.with(|rows| {
                            if let Some(pos) = rows.items.iter().position(|c| c.target.key() == key)
                            {
                                rows.items.remove(pos);
                            }
                            rows.keys.remove(&key);
                            rows.follows.remove(&key);
                            rows.items.len()
                        });
                        b.revision.update(|n| *n += 1);
                        b.count.set(remaining);
                        if matches!(b.focus.get_untracked(), Focus::Card(_)) {
                            b.focus
                                .set(Focus::Card(index.min(remaining.saturating_sub(1))));
                        }
                    } else {
                        b.rows.with(|rows| {
                            if let Some(entry) = rows.follows.get_mut(&key) {
                                entry.status = next;
                            }
                        });
                        b.revision.update(|n| *n += 1);
                    }
                    b.follows_changed_quiet();
                    b.notify(format!("已标记为「{}」", next.label()));
                }
                Err(error) => b.notify(error.to_string()),
            }
        });
    }

    pub(super) fn follow_sheet(self, b: Browser, index: usize) -> View {
        let Some((title, meta)) = b.rows.with(|rows| {
            let card = rows.items.get(index)?;
            let meta = rows.follows.get(&card.target.key())?.clone();
            Some((card.title.clone(), meta))
        }) else {
            return view();
        };
        let picker = Picker::for_shell(b.shell);
        let unfollow_label = match meta.kind {
            BrowseKind::Anime => "取消追番",
            BrowseKind::Film => "取消追剧",
        };
        let rows = vec![
            Choice::new(
                FollowStatus::Plan.label(),
                "",
                meta.status == FollowStatus::Plan,
            ),
            Choice::new(
                FollowStatus::Watching.label(),
                "",
                meta.status == FollowStatus::Watching,
            ),
            Choice::new(
                FollowStatus::Finished.label(),
                "",
                meta.status == FollowStatus::Finished,
            ),
            Choice::new(unfollow_label, "移出列表（5 秒内可撤销）", false),
            Choice::new("查看详情", "查看简介与选集", false),
        ];
        picker.set(title, rows, None);
        let close = move || b.sheet.set(None);
        let season = meta.season;
        let choose = move |choice: usize| {
            close();
            match choice {
                0 => self.set_status(b, index, FollowStatus::Plan),
                1 => self.set_status(b, index, FollowStatus::Watching),
                2 => self.set_status(b, index, FollowStatus::Finished),
                3 => self.set_status(b, index, FollowStatus::Unfollowed),
                4 => b.detail.start(Target::Series(SeasonLink::Season(season))),
                _ => {}
            }
        };
        on_back_press(move || {
            close();
            true
        });
        b.shell.on_key(move |key| picker.key(key, close, choose));
        picker.view(close, choose)
    }

    pub(super) fn sort_sheet(self, b: Browser) -> View {
        let Browse::Channel(Channel::Following(query)) = b.route.get_untracked() else {
            return view();
        };
        let picker = Picker::for_shell(b.shell);
        let rows: Vec<_> = FollowSort::ALL
            .into_iter()
            .map(|sort| Choice::new(sort.label(query.kind), "", sort == query.sort))
            .collect();
        picker.set("排序方式", rows, None);
        let close = move || b.sheet.set(None);
        let choose = move |choice: usize| {
            close();
            if let Some(&sort) = FollowSort::ALL.get(choice)
                && sort != query.sort
            {
                b.go(Browse::Channel(Channel::Following(FollowQuery {
                    sort,
                    ..query
                })));
            }
        };
        on_back_press(move || {
            close();
            true
        });
        b.shell.on_key(move |key| picker.key(key, close, choose));
        picker.view(close, choose)
    }

    pub(super) fn undo_toast(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        view().child(dynamic(move || {
            let (kind, title) = self.undo_banner.get()?;
            let action = match kind {
                BrowseKind::Anime => "取消追番",
                BrowseKind::Film => "取消追剧",
            };
            let message = format!("已{action}「{title}」");
            let bottom = if b.geometry.get().bottom {
                ctx.get().bottom_nav_height() + 14.
            } else {
                20.
            };
            Some(
                view()
                    .test_id("follow-undo-toast")
                    .absolute()
                    .left(px(16.))
                    .right(px(16.))
                    .bottom(px(bottom))
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(tokens::radius::MD))
                    .bg(tokens::INK)
                    .child(
                        text(message)
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .text_color(tokens::BG)
                            .number_of_lines(1),
                    )
                    .child(
                        view()
                            .test_id("follow-undo-button")
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(px(tokens::radius::SM))
                            .role(AccessibilityRole::Button)
                            .label("撤销")
                            .on_press(move || {
                                b.shell.note_touch_input();
                                self.cancel_undo(b);
                            })
                            .child(
                                text("撤销")
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens::ACCENT),
                            ),
                    ),
            )
        }))
    }

    pub(super) fn row_card(
        self,
        b: Browser,
        index: impl Fn() -> usize + Copy + 'static,
        read: impl Fn() -> Option<Rc<Card>> + Copy + 'static,
        focused: impl Fn() -> bool + Copy + 'static,
    ) -> View {
        let ctx = b.shell.ui_ctx;
        let row = focus_chrome(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .px(px(10.))
                .py(px(8.))
                .role(AccessibilityRole::Button)
                .bind_test_id(move || format!("video-card-{}", index()))
                .label(move || {
                    let Some(card) = read() else {
                        return SharedString::default();
                    };
                    let key = card.target.key();
                    b.rows
                        .with(|rows| {
                            if let Some(meta) = rows.follows.get(&key) {
                                format!(
                                    "{}，{}，{}",
                                    card.title,
                                    meta.meta.as_deref().unwrap_or(""),
                                    meta.progress
                                )
                            } else {
                                format!("{}，{}", card.title, card.owner)
                            }
                        })
                        .into()
                })
                .on_press(move || {
                    b.shell.note_touch_input();
                    b.show(index());
                })
                .child(dynamic(move || {
                    let card = read()?;
                    let key = card.target.key();
                    let meta = b.rows.with(|rows| rows.follows.get(&key).cloned())?;
                    let cover = catalog::cover_url(card.cover.as_deref(), 352, true);
                    let badge = card.badge.clone();
                    let has_update = meta.has_update;
                    let scale = TypeScale::for_distance(ctx.get().distance);
                    let show_status = match b.route.get_untracked() {
                        Browse::Channel(Channel::Following(q)) => q.status.is_none(),
                        _ => false,
                    };
                    Some(
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                view()
                                    .w(px(64.))
                                    .h(px(92.))
                                    .flex_none()
                                    .rounded(px(tokens::radius::SM))
                                    .overflow_hidden()
                                    .bg(tokens::CHROME)
                                    .relative()
                                    .child(cover.map(|url| {
                                        image(ImageSrc::from(url))
                                            .size_full()
                                            .object_fit(ResizeMode::Cover)
                                    }))
                                    .child(has_update.then(|| {
                                        view()
                                            .absolute()
                                            .top(px(4.))
                                            .left(px(4.))
                                            .px(px(5.))
                                            .py(px(1.5))
                                            .rounded(px(4.))
                                            .bg(tokens::ACCENT)
                                            .child(
                                                text("有更新")
                                                    .text_size(px(10.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(tokens::player::INK)),
                                            )
                                    }))
                                    .child((!has_update).then_some(badge).flatten().map(|label| {
                                        view()
                                            .absolute()
                                            .bottom(px(4.))
                                            .right(px(4.))
                                            .px(px(5.))
                                            .py(px(1.5))
                                            .rounded(px(4.))
                                            .bg(rgb(tokens::player::SCRIM).opacity(0.72))
                                            .child(
                                                text(label)
                                                    .text_size(px(10.))
                                                    .text_color(rgb(tokens::player::INK)),
                                            )
                                    })),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(
                                        text(card.title.clone())
                                            .text_size(px(scale.body))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens::INK)
                                            .number_of_lines(2),
                                    )
                                    .child(meta.meta.map(|info| {
                                        text(info)
                                            .text_size(px(scale.meta))
                                            .text_color(tokens::MUTED)
                                            .number_of_lines(1)
                                    }))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                text(meta.progress)
                                                    .flex_shrink(1.)
                                                    .min_w_0()
                                                    .text_size(px(scale.meta))
                                                    .text_color(if meta.has_update {
                                                        tokens::ACCENT
                                                    } else {
                                                        tokens::MUTED
                                                    })
                                                    .number_of_lines(1),
                                            )
                                            .child(show_status.then(|| {
                                                view()
                                                    .px(px(6.))
                                                    .py(px(1.5))
                                                    .rounded(px(4.))
                                                    .bg(tokens::CHROME)
                                                    .child(
                                                        text(meta.status.label())
                                                            .text_size(px(11.))
                                                            .text_color(tokens::MUTED),
                                                    )
                                            })),
                                    ),
                            ),
                    )
                }))
                .child(
                    sized_icon_button(
                        ctx,
                        MORE_VERT,
                        "管理追剧状态",
                        34.,
                        || false,
                        || false,
                        move || {
                            b.shell.note_touch_input();
                            b.options(index());
                        },
                    )
                    .bind_test_id(move || format!("follow-more-{}", index())),
                ),
            ctx,
            focused,
            || false,
            tokens::radius::SM,
        );
        with_card_menu(row, move || {
            b.shell.note_touch_input();
            b.options(index());
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use app_core::pgc_browse::{FollowPosition, FollowResume};
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{DragOptions, Headless, windowed_root};
    use serde_json::json;

    #[component]
    fn FeaturedPage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            b.route.set(Browse::Home(Home::Anime));
            b.anime.items[slot(BrowseKind::Anime)].set(Rc::new(
                (1..=8)
                    .map(|i| RecentAnime {
                        id: NonZeroU64::new(i).unwrap(),
                        title: format!("第{i}部超长标题的番剧 第三季"),
                        cover: None,
                        badge: None,
                        progress: "第3话 / 共12话".into(),
                        has_update: false,
                        completion_pct: Some(25),
                        resume: FollowResume {
                            account: NonZeroU64::MIN,
                            position: Some(FollowPosition {
                                episode: Some(3.try_into().unwrap()),
                                elapsed: None,
                            }),
                            watch: None,
                        },
                    })
                    .collect(),
            ));
            crate::host::on_event(crate::host::KEY, move |value| {
                b.key(value.as_str().unwrap())
            });
            view()
                .size_full()
                .child(b.large_workspace())
                .child(dynamic(move || {
                    let Some(Target::Series(app_core::pgc::SeasonLink::Season(id))) =
                        b.detail.route.with(|r| r.target().cloned())
                    else {
                        return None;
                    };
                    Some(text(format!("ss{id}")))
                }))
        })
    }

    #[test]
    fn tablet_scrolls_recent_anime_and_opens_the_focused_season() -> Result<(), String> {
        let private = crate::fixture_root();
        let root = windowed_root::<FeaturedPage>()
            .app_id("io.github.giligili.anime")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(800.),
            height: px(840.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        let launch = json!({
            "tv": false, "smallest_width_dp": 800, "secure_storage": false,
            "offline_replay": true, "files": private.files(), "cache": private.cache()
        });
        cfg.host.send("giligili.environment", launch).unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;
        ui.wait_for("id:continue-anime-0")?;
        assert!(ui.shows("继续追番") && ui.shows("第3话 / 共12话"));
        let first = |ui: &Headless| {
            ui.screen()
                .layout("id:continue-anime-0")
                .unwrap()
                .unwrap()
                .bounds
                .origin
                .x
                .0
        };
        let x = first(&ui);
        ui.drag(
            "id:continue-anime",
            point(px(-200.), px(2.)),
            DragOptions::default(),
        )?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-0")?
                .selected
        );
        assert!(first(&ui) < x);
        for key in ["up", "up"].into_iter().chain(["right"; 7]) {
            ui.send_host_event("giligili.key", json!(key))?;
        }
        ui.set_viewport(Size {
            width: px(480.),
            height: px(740.),
        })?;
        ui.send_host_event("giligili.key", json!("left"))?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        ui.wait_for("text:ss7")?;
        ui.press("id:anime-follows")?;
        ui.wait_for("id:channel-bar")?;
        assert!(ui.shows("我的追番"));
        assert!(!ui.shows("继续追番"));
        Ok(())
    }

    #[component]
    fn PhoneFilmFollowListPage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            b.route
                .set(Browse::Channel(Channel::Following(FollowQuery::new(
                    BrowseKind::Film,
                    None,
                ))));
            let sid = NonZeroU64::new(99).unwrap();
            let target = Target::Series(SeasonLink::Season(sid));
            let key = target.key();
            let mut follows = nsh_client::series::FollowMap::new();
            follows.insert(
                key.clone(),
                FollowMeta {
                    kind: BrowseKind::Film,
                    season: sid,
                    status: FollowStatus::Finished,
                    meta: Some("电影 · 日本".into()),
                    progress: "看到 0:01".into(),
                    has_update: false,
                    resume: None,
                },
            );
            let card = Card {
                target,
                title: "刀剑神域进击篇：无星之夜".into(),
                owner: "看到 0:01".into(),
                badge: Some("独家".into()),
                cover: None,
                duration: None,
                views: None,
                document: None,
                post: None,
                published: None,
                owner_id: None,
                danmaku: None,
                viewed_at: None,
                history_key: None,
                progress: None,
            };
            b.display(
                nsh_client::catalog::Loaded {
                    follows,
                    follow_total: Some(1),
                    ..nsh_client::catalog::Page {
                        items: vec![card],
                        next: None,
                    }
                    .into()
                },
                Load::Open,
            );
            view()
                .size_full()
                .child(b.phone_workspace())
                .child(dynamic(move || match b.sheet.get()? {
                    Sheet::Follow(i) => Some(b.anime.follow_sheet(b, i)),
                    Sheet::FollowSort => Some(b.anime.sort_sheet(b)),
                    _ => None,
                }))
                .child(b.anime.undo_toast(b))
        })
    }

    #[test]
    fn phone_film_follows_show_list_metadata_and_undo_unfollow() -> Result<(), String> {
        let private = crate::fixture_root();
        let root = windowed_root::<PhoneFilmFollowListPage>()
            .app_id("io.github.giligili.film")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(844.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        let launch = json!({
            "tv": false, "smallest_width_dp": 390, "secure_storage": true,
            "offline_replay": true, "files": private.files(), "cache": private.cache()
        });
        cfg.host.send("giligili.environment", launch).unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;
        ui.wait_for("id:follow-more-0")?;
        assert!(ui.shows("刀剑神域进击篇：无星之夜"));
        assert!(ui.shows("电影 · 日本"));
        assert!(ui.shows("看到 0:01"));
        assert!(ui.shows("看过"));

        ui.press("id:follow-more-0")?;
        ui.wait_for("text:取消追剧")?;
        ui.press("text:取消追剧")?;
        ui.wait_for("id:follow-undo-button")?;
        assert!(!ui.shows("刀剑神域进击篇：无星之夜"));

        ui.press("id:follow-undo-button")?;
        ui.wait_for("id:follow-more-0")?;
        assert!(ui.shows("刀剑神域进击篇：无星之夜"));
        Ok(())
    }
}
