use super::*;
use nsh_core::{TouchEvent, TouchPhase};
use ui_model::player_sidebar::COMPACT_EPISODE_ROWS;
use ui_model::split_sidebar::{MIN_HEIGHT, SidebarMemory};

#[derive(Clone, Copy)]
pub(super) struct Panes {
    pub(super) top: Signal<Tab>,
    pub(super) bottom: Signal<Tab>,
    panel: ElementRef,
    top_scroll: Stored<ScrollEvent>,
    scroll: Stored<ScrollEvent>,
    focus: Signal<Focus>,
    strip: ScrollableTabs,
    enabled: Signal<bool>,
    ratio: Signal<f32>,
    drag: Signal<Option<Drag>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Drag {
    id: u32,
    tab: Tab,
    start: (f32, f32),
    at: (f32, f32),
    target: Option<f32>,
    active: bool,
}

impl Panes {
    pub(super) fn new(top: Tab, top_scroll: Stored<ScrollEvent>) -> Self {
        Self {
            top: signal(top),
            top_scroll,
            bottom: signal(Tab::Comments),
            panel: element_ref(),
            scroll: stored(ScrollEvent::default()),
            focus: signal(Focus::Player),
            strip: ScrollableTabs::new().leading(true),
            enabled: signal(false),
            ratio: signal(0.5),
            drag: signal(None),
        }
    }

    pub(super) fn layout(self) -> SplitSidebar {
        SplitSidebar {
            top: self.top.get(),
            bottom: self.enabled.get().then(|| self.bottom.get()),
            ratio: self.ratio.get(),
        }
    }
}

impl Details {
    pub(super) fn split_available(self) -> bool {
        self.tablet_upload() && self.inline.get().two_pane
    }

    pub(super) fn dual(self) -> bool {
        self.split.enabled.get() && self.split_available() && self.inline.get().h >= MIN_HEIGHT
    }

    pub(super) fn lower_pane(self) -> Self {
        Self {
            lower: true,
            tab: self.split.bottom,
            panel: self.split.panel,
            scroll: self.split.scroll,
            tab_strip: self.split.strip,
            focus: self.split.focus,
            ..self
        }
    }

    pub(super) fn observe_split(self, resume: Option<SplitSidebar>) {
        let last = stored(None);
        let saved = stored(resume);
        effect(move || {
            let tabs = self.tabs.get();
            if !self.split_available() {
                return;
            }
            let multi = SidebarMemory::multi(&tabs);
            let previous = last.replace(Some(multi));
            untracked(|| {
                let mut layout = self.split.layout();
                if previous != Some(multi) {
                    let current = layout.top;
                    layout = saved
                        .replace(None)
                        .or_else(|| self.shell.sidebars.split_sidebar(self.shell).restore(&tabs))
                        .unwrap_or_else(|| SplitSidebar::new(current));
                    if current == Tab::Comments || matches!(self.focus.get(), Focus::Row(_)) {
                        layout.select(false, current);
                    }
                }
                if let Some(layout) = layout.reconcile(&tabs) {
                    self.apply_layout(layout);
                }
            });
        });
        let lower = self.lower_pane();
        lower.observe_episode();
        effect(move || {
            if !self.dual()
                && self.discussion.in_replies()
                && self.tab.get_untracked() != Tab::Comments
            {
                self.discussion.close_replies();
            }
        });
    }

    fn apply_layout(self, layout: SplitSidebar) {
        let old = self.split.layout();
        if old == layout {
            return;
        }
        if old.contains(Tab::Comments) && !layout.contains(Tab::Comments) {
            self.discussion.close_replies();
        }
        if old.contains(Tab::Notes)
            && !layout.contains(Tab::Notes)
            && let Some(notes) = self.workspace.notes()
        {
            notes.cancel();
        }
        if old.top != layout.top {
            self.split.top_scroll.replace(ScrollEvent::default());
            self.split.top.set(layout.top);
        }
        if let Some(tab) = layout.bottom
            && self.split.bottom.get() != tab
        {
            self.split.scroll.replace(ScrollEvent::default());
            self.split.bottom.set(tab);
        }
        if old.bottom.is_some() != layout.bottom.is_some() {
            self.split.enabled.set(layout.bottom.is_some());
        }
        if old.ratio != layout.ratio {
            self.split.ratio.set(layout.ratio);
        }
        if layout.contains(Tab::Comments) && !old.contains(Tab::Comments) {
            self.discussion.show();
        }
        if layout.contains(Tab::Chapters) && !old.contains(Tab::Chapters) {
            self.player.retry_chapters();
        }
        if layout.contains(Tab::Notes) && !old.contains(Tab::Notes) {
            self.show_notes();
        }
    }

    pub(super) fn change_split(self, change: impl FnOnce(&mut SplitSidebar, &[Tab])) {
        untracked(|| {
            let tabs = self.tabs.get();
            let mut layout = self.split.layout();
            change(&mut layout, &tabs);
            if let Some(layout) = layout.reconcile(&tabs) {
                self.apply_layout(layout);
                let mut next = self.shell.sidebars.split_sidebar(self.shell);
                next.save(&tabs, layout);
                self.shell.sidebars.commit_split_sidebar(self.shell, next);
            }
        })
    }

    pub(super) fn close_pane_button(self) -> View {
        kit::controls::sized_icon_button(
            self.shell.ui_ctx,
            CLOSE,
            "关闭下栏",
            34.,
            || false,
            || false,
            move || {
                self.shell.note_touch_input();
                self.change_split(|layout, _| layout.merge(false));
            },
        )
        .test_id("detail-close-bottom")
    }

    pub(super) fn sidebar_panes(self, top: View) -> View {
        if !untracked(|| self.tablet_upload()) {
            return top;
        }
        let lower = self.lower_pane();
        let height = move || self.inline.get().panel().3;
        let divider = computed(move || {
            if self.dual() {
                self.split.layout().divider(height())
            } else {
                None
            }
        });
        widgets::split_sidebar(
            top,
            height,
            divider,
            move || self.dual(),
            move || {
                lower
                    .pane(lower.detail_tabs(), lower.sidebar_body())
                    .overflow_hidden()
            },
            move || self.height_handle(divider),
        )
        .child(self.drag_overlay())
    }

    fn height_handle(self, divider: Memo<Option<f32>>) -> View {
        let start = stored(None::<(u32, f32, f32, f32)>);
        let hover = signal(false);
        let active = signal(false);
        let cancel = move || {
            if let Some((_, _, _, ratio)) = start.replace(None) {
                self.split.ratio.set(ratio);
            }
            active.set(false);
        };
        cleanup(cancel);
        view()
            .absolute()
            .left_0()
            .right_0()
            .h(px(18.))
            .top(move || px(divider.get().unwrap_or_default() - 9.))
            .test_id("detail-split-divider")
            .justify_center()
            .items_center()
            .on_mouse_enter(move |_: &MouseEvent| hover.set(true))
            .on_mouse_leave(move |_: &MouseEvent| hover.set(false))
            .on_touch(move |event: &TouchEvent| {
                let [p] = event.points.as_slice() else {
                    return cancel();
                };
                let y = p.page.y.0;
                match event.phase {
                    TouchPhase::Start => {
                        self.shell.note_touch_input();
                        start.replace(Some((
                            p.id,
                            y,
                            divider.get_untracked().unwrap_or_default(),
                            self.split.ratio.get_untracked(),
                        )));
                        active.set(true);
                    }
                    TouchPhase::Cancel => cancel(),
                    TouchPhase::Move | TouchPhase::End => {
                        let Some((id, origin, initial, _)) = start.get() else {
                            return;
                        };
                        if p.id != id {
                            return cancel();
                        }
                        let raw = (initial + y - origin) / self.inline.get_untracked().h;
                        if event.phase == TouchPhase::End {
                            cancel();
                            if (y - origin).abs() > 2. {
                                self.change_split(|layout, _| layout.release(raw));
                            }
                        } else {
                            self.split.ratio.set(raw.clamp(0.25, 0.75));
                        }
                    }
                }
            })
            .child(
                view()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(8.))
                    .h(move || px(1. / pixel_ratio().max(1.)))
                    .bg(tokens::hairline),
            )
            .child(view().w(px(28.)).h(px(3.)).rounded_full().bg(move || {
                tokens::MUTED
                    .rgba()
                    .opacity(if hover.get() || active.get() {
                        0.95
                    } else {
                        0.55
                    })
            }))
    }

    pub(super) fn drag_tab(self, tab: Tab, event: &TouchEvent) {
        let drag = self.split.drag;
        let [p] = event.points.as_slice() else {
            return drag.set(None);
        };
        let (left, top, w, h) = self.inline.get_untracked().panel();
        if !untracked(|| self.split_available()) || h < MIN_HEIGHT {
            return drag.set(None);
        }
        let (x, y) = (p.page.x.0 - left, p.page.y.0 - top);
        match event.phase {
            TouchPhase::Start => {
                drag.set(Some(Drag {
                    id: p.id,
                    tab,
                    start: (x, y),
                    at: (x, y),
                    target: None,
                    active: false,
                }));
            }
            TouchPhase::Cancel => drag.set(None),
            TouchPhase::Move | TouchPhase::End => {
                let Some(mut d) = drag.get_untracked() else {
                    return;
                };
                let dx = (x - d.start.0).abs();
                let dy = y - d.start.1;
                if d.id != p.id || (!d.active && dx > 10. && dx > dy.abs()) {
                    return drag.set(None);
                }
                d.active |= if self.lower { -dy } else { dy } > 12. && dy.abs() > dx;
                d.at = (x, y);
                d.target = if !d.active || !(0. ..=w).contains(&x) || !(0. ..=h).contains(&y) {
                    None
                } else if self.lower {
                    (dy <= -32.).then_some(0.)
                } else if dy < 32. {
                    None
                } else if untracked(|| self.dual()) {
                    Some(self.split.ratio.get_untracked())
                } else {
                    Some(if y > h * 0.7 { 2. / 3. } else { 0.5 })
                };
                if event.phase == TouchPhase::End {
                    drag.set(None);
                    if let Some(ratio) = d.target {
                        self.shell.note_touch_input();
                        self.change_split(|layout, tabs| {
                            if self.lower {
                                layout.merge(true);
                            } else {
                                layout.dock(d.tab, ratio, tabs)
                            }
                        });
                    }
                } else {
                    drag.set(Some(d));
                }
            }
        }
    }

    fn drag_overlay(self) -> View {
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::None)
            .child(dynamic(move || {
                let d = self.split.drag.get().filter(|d| d.active)?;
                let (_, _, w, h) = self.inline.get().panel();
                Some(
                    view()
                        .absolute()
                        .inset_0()
                        .child(d.target.map(|r| {
                            let edge = if r == 0. {
                                self.split.layout().divider(h).unwrap_or(h)
                            } else {
                                h
                            };
                            let offset = if r == 0. {
                                0.
                            } else {
                                SplitSidebar::position(h, r).unwrap_or(h * r)
                            };
                            view()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(px(offset))
                                .h(px(edge - offset))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(tokens::ACCENT)
                                .bg(tokens::ACCENT.rgba().opacity(0.08))
                                .justify_center()
                                .items_center()
                                .child(label(
                                    if r == 0. {
                                        "合并为单栏"
                                    } else {
                                        "停靠到下半栏"
                                    },
                                    14.,
                                    tokens::ACCENT,
                                ))
                        }))
                        .child(
                            view()
                                .absolute()
                                .left(px((d.at.0 - 44.).clamp(0., (w - 112.).max(0.))))
                                .top(px(d.at.1 - 42.))
                                .rounded(px(tokens::radius::SM))
                                .px(px(12.))
                                .py(px(6.))
                                .bg(tokens::RAISED.rgba().opacity(0.94))
                                .child(label(d.tab.label(), 14., tokens::INK)),
                        ),
                )
            }))
    }

    pub(super) fn sidebar_title(self) -> View {
        let data = self.data.get();
        let video = &data.video;
        let stats = video.stats.as_ref();
        let part = self.player.part.get();
        let date = video
            .published_at
            .filter(|t| *t > 0)
            .map(ui_model::comments::timestamp);
        let views = stats
            .and_then(|s| s.views)
            .map(|n| format!("{} 播放", number(n)));
        let danmaku = stats
            .and_then(|s| s.danmaku)
            .map(|n| format!("{} 弹幕", ui_model::format::grouped_count(n)));
        let part = (video.parts.len() > 1).then(|| format!("第 {part} P"));
        let caption = [views, danmaku, date, part]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        self.intro_header(|| tokens::INK.rgba(), || tokens::MUTED.rgba())
            .child(
                view()
                    .test_id("detail-stats-line")
                    .flex_row()
                    .items_start()
                    .child(
                        widgets::sidebar_metadata(
                            (!caption.is_empty()).then(|| text(caption).text_color(tokens::META)),
                            video.warning.clone(),
                        )
                        .child(self.supporter_badge())
                        .child(dynamic(move || {
                            self.online_viewers.get().map(|count| {
                                label(format!("{count} 人正在看"), 12., tokens::META)
                                    .test_id("detail-online-viewers")
                            })
                        })),
                    ),
            )
    }

    pub(super) fn preview(self) -> Option<(Tab, usize)> {
        let tabs = self.tabs.get();
        let tab = tabs.iter().copied().find(|t| {
            matches!(t, Tab::Queue | Tab::Parts | Tab::Collection) && self.count_for(*t) > 1
        })?;
        Some((tab, self.count_for(tab) - self.episode_offset(tab)))
    }

    pub(super) fn sidebar_episode(self, tab: Tab, index: usize) -> Option<widgets::Episode> {
        let data = self.data.get();
        let mut number = format!("{:02}", index + 1);
        let (title, duration, progress) = match tab {
            Tab::Queue => self.nav.playlist.queue.with(|queue| {
                let list = queue.as_ref()?.list();
                let source = ui_model::playlist::playback_position(
                    index,
                    list.entries().len(),
                    list.order(),
                );
                let clip = list.entries().get(source)?;
                let progress = self
                    .queue_history
                    .with(|history| collections::watch_label(history, source));
                Some((clip.title().to_owned(), clip.duration(), progress))
            })?,
            Tab::Parts => {
                if let Some(series) = data.series() {
                    let ep = series.episode(index)?;
                    if let Some(badge) = ep
                        .badge
                        .clone()
                        .or_else(|| ep.preview.as_ref().map(|_| "试看".into()))
                    {
                        number = badge;
                    }
                    let title = series
                        .section_name(index)
                        .map_or_else(|| ep.title.clone(), |name| format!("{name} · {}", ep.title));
                    (
                        title,
                        Some(std::time::Duration::from_millis(ep.duration_ms)),
                        collections::watch_label(&series.info.viewing.history, index),
                    )
                } else {
                    let part = data.video.parts.get(index)?;
                    number = format!("P{}", part.number);
                    (
                        part.title.clone(),
                        part.duration,
                        collections::watch_label(&data.part_history, index),
                    )
                }
            }
            Tab::Collection => {
                let index = self.collection_position(index);
                number = format!("{:02}", index + 1);
                let entry = data.video.collection.as_ref()?.episodes.get(index)?;
                (
                    entry.title.clone(),
                    entry.duration,
                    self.collection_history
                        .with(|history| collections::watch_label(history, index)),
                )
            }
            Tab::Seasons => {
                let season = data.series()?.info.seasons.get(index)?;
                (season.title.clone(), None, season.progress_label())
            }
            _ => return None,
        };
        Some(widgets::Episode {
            number,
            title,
            duration: progress.or_else(|| {
                duration
                    .filter(|d| !d.is_zero())
                    .map(|d| clock(d.as_secs()))
            }),
            ..Default::default()
        })
    }

    pub(super) fn compact_episodes(
        self,
        tab: Tab,
        count: usize,
        current: Option<usize>,
        theater: bool,
    ) -> List {
        const HEIGHT: f32 = 36.;
        let visible = count.min(COMPACT_EPISODE_ROWS);
        let scroll = element_ref();
        let start = current
            .unwrap_or_default()
            .saturating_sub(visible / 2)
            .min(count - visible);
        if !theater {
            effect(move || {
                if let Focus::Phone(phone::Item::Episode(source, index)) = self.focus.get()
                    && source == tab
                    && index < count
                {
                    scroll.scroll_to_index(index as u32, Percentage(0.5), px(0.), false);
                }
            });
        }
        list(count, move |at| {
            dynamic(move || {
                let index = at.index();
                let episode = self.sidebar_episode(tab, index)?;
                let selected = current == Some(index);
                let name = format!("{} {}", episode.number, episode.title);
                let prefix = if theater {
                    "theater-compact-episode"
                } else {
                    "detail-preview"
                };
                let row = widgets::episode_button(
                    view()
                        .test_id(&format!("{prefix}-{index}"))
                        .w_full()
                        .h(px(HEIGHT))
                        .px(px(6.))
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .hover(|s| s.bg(tokens::HOVER))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.choose_preview(tab, index);
                        }),
                    move || name.clone(),
                    move || selected,
                )
                .child(
                    view()
                        .min_w(px(28.))
                        .flex_none()
                        .child(selected.then(|| icon(PLAY_SOLID, 12., || tokens::ACCENT.rgba())))
                        .child((!selected).then(|| label(episode.number, 12., tokens::MUTED))),
                )
                .child(
                    label(
                        episode.title,
                        14.,
                        if selected {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        },
                    )
                    .flex_1()
                    .min_w_0()
                    .number_of_lines(1),
                )
                .child(
                    episode
                        .duration
                        .map(|caption| label(caption, 12., tokens::META).flex_none()),
                );
                Some(kit::focus::focus_chrome(
                    row,
                    self.shell.ui_ctx,
                    move || !theater && self.phone_focused(phone::Item::Episode(tab, index)),
                    move || selected,
                    tokens::radius::XS,
                ))
            })
        })
        .test_id("detail-compact-episodes")
        .initial_scroll_index(start)
        .element_ref(&scroll)
        .w_full()
        .h(px(visible as f32 * HEIGHT))
        .scrollbar(false)
        .estimated_item_size(px(HEIGHT))
    }

    pub(super) fn overview_links(self) -> View {
        view()
            .child(dynamic(move || {
                self.player.order_changed.get();
                let (tab, count) = self.preview()?;
                let current = self.active_episode(tab);
                let progress = current.map_or_else(
                    || format!("共 {count} 集"),
                    |i| format!("{}/{count}", i + 1),
                );
                let data = self.data.get();
                let title = match tab {
                    Tab::Collection => {
                        let name = data.video.collection.as_ref()?.title.trim();
                        if name.is_empty() { "合集" } else { name }
                    }
                    Tab::Queue if self.watch_later => "稍后再看",
                    Tab::Queue => "播放列表",
                    _ => "分 P 选集",
                };
                let focused = move || self.phone_focused(phone::Item::Section(tab));
                let ctx = self.shell.ui_ctx;
                Some(
                    view()
                        .rounded(px(tokens::radius::MD))
                        .bg(tokens::INK.rgba().opacity(0.045))
                        .p(px(4.))
                        .mt(px(6.))
                        .mb(px(12.))
                        .child(
                            kit::focus::focus_chrome(
                                view()
                                    .h(px(28.))
                                    .px(px(6.))
                                    .element_ref(&kit::focus::reveal_focused(ctx, focused))
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        self.switch(tab);
                                    }),
                                ctx,
                                focused,
                                || false,
                                tokens::radius::XS,
                            )
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .test_id("detail-overview-parts")
                            .role(AccessibilityRole::Button)
                            .label("全部选集")
                            .child(
                                label(title.to_owned(), 14., tokens::INK)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(label(progress, 12., tokens::MUTED))
                            .child(icon(MAXIMIZE, 14., || tokens::MUTED.rgba())),
                        )
                        .child(self.compact_episodes(tab, count, current, false)),
                )
            }))
            .child(
                view()
                    .border_t(move || px(1. / pixel_ratio().max(1.)))
                    .border_color(tokens::hairline)
                    .pt(px(12.))
                    .pb(px(8.))
                    .child(label("相关推荐", 13., tokens::MUTED).font_weight(FontWeight::MEDIUM)),
            )
    }

    pub(super) fn choose_preview(self, tab: Tab, index: usize) {
        self.choose_in(tab, index + self.episode_offset(tab));
    }
}
