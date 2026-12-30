use nsh_core::time::{Instant, now};
use std::time::Duration;

use super::*;
use crate::{kit::focus::focus_chrome, layouts::detail::StageHeightMode};
use actions::{Button, Panel};
use widgets::{statistics_with_online, title_row};

pub(super) const STAGE_SCROLL_COLLAPSE_THRESHOLD: f32 = 48.;
const STAGE_SCROLL_EXPAND_TOP: f32 = 4.;
const STAGE_SCROLL_COOLDOWN: Duration = Duration::from_millis(260);
const STAGE_DRAG_RATIO: f32 = 0.32;
const STAGE_FLICK_VELOCITY: f32 = 450.;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum StagePreference {
    #[default]
    Auto,
    Pinned(StageHeightMode),
}

pub(super) fn resolve_stage_mode(
    tab: Tab,
    in_replies: bool,
    about_scrolled: bool,
    preference: StagePreference,
) -> StageHeightMode {
    if in_replies {
        return StageHeightMode::Compact;
    }
    if let StagePreference::Pinned(mode) = preference {
        return mode;
    }
    match tab {
        Tab::About => {
            if about_scrolled {
                StageHeightMode::Compact
            } else {
                StageHeightMode::Expanded
            }
        }
        _ => StageHeightMode::Compact,
    }
}

#[derive(Clone, Copy)]
pub(super) struct PhoneStage {
    preference: Signal<StagePreference>,
    about_scrolled: Signal<bool>,
    about_dragging: Stored<bool>,
    comments_start: Stored<Option<f32>>,
    changed_at: Stored<Option<Instant>>,
    preview: Signal<Option<f32>>,
    dragging: Stored<Option<(f32, f64)>>,
    anim: Task,
}

impl PhoneStage {
    pub(super) fn new() -> Self {
        Self {
            preference: signal(StagePreference::Auto),
            about_scrolled: signal(false),
            about_dragging: stored(false),
            comments_start: stored(None),
            changed_at: stored(None),
            preview: signal(None),
            dragging: stored(None),
            anim: Task::new(),
        }
    }

    pub(super) fn preview_height(self) -> Option<f32> {
        self.preview.get()
    }

    pub(super) fn resolve(self, tab: Tab, in_replies: bool) -> StageHeightMode {
        resolve_stage_mode(
            tab,
            in_replies,
            self.about_scrolled.get(),
            self.preference.get(),
        )
    }

    pub(super) fn cancel_resize(self) {
        self.anim.cancel();
        self.preview.set(None);
        self.dragging.replace(None);
        self.comments_start.replace(None);
    }

    pub(super) fn clear_pin(self) {
        self.cancel_resize();
        self.preference.set(StagePreference::Auto);
        self.changed_at.replace(Some(now()));
    }

    pub(super) fn reset_for_tab(self, about_scrolled: bool) {
        self.clear_pin();
        self.about_scrolled.set(about_scrolled);
        self.about_dragging.replace(false);
    }

    fn pin(self, mode: StageHeightMode) {
        self.cancel_resize();
        self.preference.set(StagePreference::Pinned(mode));
        self.changed_at.replace(Some(now()));
    }

    fn settle(self, from: f32, to: f32) {
        if reduce_motion() || (from - to).abs() < 1. {
            self.preview.set(None);
            return;
        }
        self.preview.set(Some(from));
        self.anim.start(async move {
            let start = next_frame().await;
            loop {
                let t = next_frame().await.duration_since(start).as_secs_f32() / 0.18;
                if t >= 1. {
                    self.preview.set(None);
                    break;
                }
                self.preview.set(Some(to + (from - to) * (1. - t).powi(3)));
            }
        });
    }

    fn toggle(self, current: StageHeightMode) {
        self.pin(match current {
            StageHeightMode::Expanded => StageHeightMode::Compact,
            StageHeightMode::Compact => StageHeightMode::Expanded,
        });
    }

    fn on_about_drag_start(self) {
        self.about_dragging.replace(true);
    }

    fn on_about_scroll(self, event: &ScrollEvent, bounds: Option<(f32, f32)>, usable_h: f32) {
        let Some((_, compact_h)) = bounds else {
            return;
        };
        if self.preference.get_untracked() != StagePreference::Auto {
            return;
        }
        let y = event.offset.y.0;
        if !self.about_scrolled.get_untracked() {
            let compact_panel_h = (usable_h - compact_h).max(1.);
            if self.about_dragging.get()
                && y > STAGE_SCROLL_COLLAPSE_THRESHOLD
                && event.content_size.height.0 > compact_panel_h + STAGE_SCROLL_COLLAPSE_THRESHOLD
            {
                self.about_scrolled.set(true);
                self.changed_at.replace(Some(now()));
            }
        } else {
            let cooled = self
                .changed_at
                .get()
                .is_none_or(|t| now().saturating_duration_since(t) >= STAGE_SCROLL_COOLDOWN);
            if y <= STAGE_SCROLL_EXPAND_TOP && cooled {
                self.about_scrolled.set(false);
                self.changed_at.replace(Some(now()));
            }
        }
    }

    fn drag(self, event: &ResponderEvent, (expanded, compact): (f32, f32)) {
        if let Some((start, _)) = self.dragging.get() {
            self.dragging.replace(Some((start, event.timestamp)));
            self.preview.set(Some(
                (start + event.gesture.delta.y.0).clamp(compact, expanded),
            ));
        }
    }

    fn release(
        self,
        mode: StageHeightMode,
        (expanded, compact): (f32, f32),
        event: &ResponderEvent,
        policy: crate::policy::UiContext,
    ) {
        let Some((_, last_move)) = self.dragging.replace(None) else {
            return;
        };
        let velocity = if event.timestamp - last_move >= nsh_core::input::VELOCITY_WINDOW {
            0.
        } else {
            event.gesture.vy
        };
        let Some(height) = self.preview.get_untracked() else {
            return;
        };
        let threshold = (expanded - compact) * STAGE_DRAG_RATIO;
        let expand = match mode {
            StageHeightMode::Expanded => {
                expanded - height <= threshold && velocity >= -STAGE_FLICK_VELOCITY
            }
            StageHeightMode::Compact => {
                height - compact > threshold || velocity > STAGE_FLICK_VELOCITY
            }
        };
        let target = if expand {
            StageHeightMode::Expanded
        } else {
            StageHeightMode::Compact
        };
        if mode != target {
            crate::kit::trigger_haptic(policy, Haptic::Selection);
            self.pin(target);
        }
        self.settle(height, if expand { expanded } else { compact });
    }
}

pub(super) const TABS: [Tab; 2] = [Tab::About, Tab::Comments];

const ACTIONS: [Button; 5] = [
    Button::Like,
    Button::Coin,
    Button::Favorite,
    Button::Download,
    Button::Share,
];

fn stats(
    values: Option<&app_core::video::VideoStats>,
    published: Option<u64>,
) -> [Option<String>; 3] {
    [
        values.and_then(|s| s.views).map(number),
        values.and_then(|s| s.danmaku).map(number),
        published
            .map(nsh_client::rich::posted)
            .filter(|s| !s.is_empty()),
    ]
}

fn hairline() -> View {
    view()
        .w_full()
        .flex_none()
        .h(move || px(1. / pixel_ratio().max(1.)))
        .bg(tokens::BORDER)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    StageToggle,
    Author,
    Button(Button),
    Title,
    Section(Tab),
    Episode(Tab, usize),
}

impl Details {
    pub(super) fn phone_stage_bounds(self) -> Option<(f32, f32)> {
        if self.shell.family != UiFamily::Phone
            || self.player_fills_window()
            || self.player.showing_story()
            || self.player.audio_only()
            || self.shell.in_pip.get()
        {
            return None;
        }
        let policy = self.shell.policy();
        if keyboard_height().0 > policy.safe_area.bottom {
            return None;
        }
        Layout::phone_stage_bounds(policy, self.player.inline_aspect())
    }

    pub(super) fn phone_stage_mode(self) -> StageHeightMode {
        if self.phone_stage_bounds().is_none() {
            return StageHeightMode::Expanded;
        }
        self.phone_stage
            .resolve(self.tab.get(), self.discussion.in_replies())
    }

    fn resize_bounds(self) -> Option<(f32, f32)> {
        if self.discussion.in_replies() || self.modal_open() {
            return None;
        }
        self.phone_stage_bounds()
    }

    pub(super) fn phone_comment_list(self, list: List) -> View {
        if self.shell.family != UiFamily::Phone {
            return self.discussion.wrap_pull_refresh(list);
        }
        let stage = self.phone_stage;
        let list = list
            .on_scroll_drag_start(move |offset: &Point<Points>| {
                self.shell.note_touch_input();
                stage.comments_start.replace(Some(offset.y.0.max(0.)));
            })
            .on_scroll_drag_end(move |_: &Point<Points>| {
                stage.comments_start.replace(None);
            })
            .on_scroll(move |event: &ScrollEvent| {
                self.scroll.replace(*event);
                if let Some(start) = stage.comments_start.get()
                    && event.offset.y.0 > STAGE_SCROLL_EXPAND_TOP
                    && (event.offset.y.0 - start).abs() > STAGE_SCROLL_COLLAPSE_THRESHOLD
                    && let Some((_, compact)) = untracked(|| self.resize_bounds())
                    && untracked(|| self.phone_stage_mode()) == StageHeightMode::Expanded
                {
                    let from = self.inline.get_untracked().player_h;
                    stage.clear_pin();
                    stage.settle(from, compact);
                }
            });
        self.discussion.wrap_pull(
            list,
            move || {
                (self.resize_bounds().is_some()
                    && self.phone_stage_mode() == StageHeightMode::Compact)
                    .then_some("下拉刷新评论并展开视频")
            },
            move || {
                if let Some((expanded, _)) = untracked(|| self.resize_bounds()) {
                    let from = self.inline.get_untracked().player_h;
                    stage.pin(StageHeightMode::Expanded);
                    stage.settle(from, expanded);
                }
            },
        )
    }

    fn stage_handle(self) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.phone_focused(Item::StageToggle);
        let compact = move || self.phone_stage_mode() == StageHeightMode::Compact;
        let base = view()
            .test_id("detail-stage-handle")
            .w_full()
            .h(px(16.))
            .flex_none()
            .items_center()
            .justify_center()
            .bg(tokens::BG)
            .border_t(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline)
            .role(AccessibilityRole::Button)
            .label(move || {
                if compact() {
                    "展开视频画面"
                } else {
                    "收起视频画面"
                }
            })
            .accessibility_state(move || AccessibilityState {
                expanded: Some(!compact()),
                ..Default::default()
            })
            .active(|s| s.opacity(0.68))
            .on_press(move || {
                self.shell.note_touch_input();
                crate::kit::trigger_haptic(self.shell.policy_untracked(), Haptic::Selection);
                self.phone_stage
                    .toggle(untracked(|| self.phone_stage_mode()));
            })
            .child(
                view()
                    .w(px(32.))
                    .h(px(3.5))
                    .rounded(px(2.))
                    .bg(move || tokens::MUTED.rgba().opacity(0.38)),
            );
        focus_ring_only(base, ctx, focused, tokens::radius::XS)
    }

    pub(super) fn phone_tabs(self) -> View {
        const TABS_WIDTH: f32 = 104.;
        let ctx = self.shell.ui_ctx;
        let items = TABS
            .into_iter()
            .enumerate()
            .map(|(i, tab)| {
                kit::SegmentedItem::new(tab.label()).with_test_id(format!("detail-tab-{i}"))
            })
            .collect();
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .min_h(move || {
                px(if self.phone_stage_bounds().is_some() {
                    44.
                } else {
                    48.
                })
            })
            .flex_none()
            .px(px(12.))
            .pt(move || {
                px(if self.phone_stage_bounds().is_some() {
                    2.
                } else {
                    6.
                })
            })
            .pb(px(6.))
            .gap(px(6.))
            .border_b(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline)
            .child(
                view().flex_1().min_w(px(TABS_WIDTH)).items_start().child(
                    kit::SegmentedControl::new()
                        .role(AccessibilityRole::Tab)
                        .view(
                            ctx,
                            items,
                            move || usize::from(self.tab.get() == Tab::Comments),
                            move |i| self.focus.get() == Focus::Tab(i),
                            || true,
                            move |i| {
                                self.shell.note_touch_input();
                                self.select_tab(i);
                            },
                        ),
                ),
            )
            .child(self.tab_comment_tools())
            .child(when(
                move || self.player.chapter_count() > 0,
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(3.))
                        .h(px(36.))
                        .role(AccessibilityRole::Button)
                        .label("章节")
                        .test_id("detail-chapters-shortcut")
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.switch(Tab::Chapters);
                            self.focus.set(Focus::Tab(0));
                        })
                        .child(label("章节", 13., tokens::MUTED))
                        .child(icon(CHEVRON_DOWN, 14., || tokens::MUTED.rgba()))
                },
            ))
    }

    fn sections(self) -> Vec<Tab> {
        let data = self.data.get();
        Self::tabs_for(
            &data,
            self.nav.playlist.queued(),
            self.player.chapter_count() > 0,
            UiFamily::Phone,
        )
        .iter()
        .copied()
        .filter(|t| {
            matches!(
                t,
                Tab::Queue | Tab::Collection | Tab::Seasons | Tab::Parts | Tab::Chapters
            )
        })
        .collect()
    }

    fn section_summary(self, tab: Tab) -> (&'static str, String, String) {
        let data = self.data.get();
        match tab {
            Tab::Collection => {
                if let Some(c) = data.video.collection.as_ref() {
                    let total = c.episodes.len();
                    let progress = match data.collection_index(self.player.part.get()) {
                        Some(i) => format!("{}/{total}", i + 1),
                        None if total > 0 => format!("共 {total} 集"),
                        None => String::new(),
                    };
                    ("合集", c.title.clone(), progress)
                } else {
                    ("合集", String::new(), String::new())
                }
            }
            Tab::Parts => {
                if let Some(series) = data.series() {
                    let active = series.active_index();
                    let total = series.len();
                    let title = series
                        .episode(active)
                        .map(|ep| ep.title.clone())
                        .unwrap_or_default();
                    let progress = if total > 0 {
                        format!("{}/{total}", active + 1)
                    } else {
                        String::new()
                    };
                    ("选集", title, progress)
                } else {
                    let part = self.player.part.get();
                    let total = data.video.parts.len();
                    let title = data
                        .video
                        .part(Some(part))
                        .ok()
                        .map(|p| p.title.clone())
                        .unwrap_or_default();
                    let current = data
                        .video
                        .parts
                        .iter()
                        .position(|p| p.number == part)
                        .map_or(part.get() as usize, |i| i + 1);
                    let progress = if total > 0 {
                        format!("{current}/{total}")
                    } else {
                        String::new()
                    };
                    ("选集", title, progress)
                }
            }
            Tab::Seasons => {
                if let Some(series) = data.series() {
                    let total = series.info.seasons.len();
                    let active = series.active_season();
                    let title = active
                        .and_then(|i| series.info.seasons.get(i))
                        .map(|s| s.title.clone())
                        .unwrap_or_default();
                    let progress = match active {
                        Some(i) => format!("{}/{total}", i + 1),
                        None if total > 0 => format!("共 {total} 季"),
                        None => String::new(),
                    };
                    ("系列", title, progress)
                } else {
                    ("系列", String::new(), String::new())
                }
            }
            Tab::Chapters => {
                let total = self.player.chapter_count();
                ("章节", format!("共 {total} 个章节"), String::new())
            }
            Tab::Queue => {
                self.player.order_changed.get();
                let (cur, total) = self.nav.playlist.queue_position().unwrap_or((0, 0));
                let title = self
                    .nav
                    .playlist
                    .queue
                    .with(|q| {
                        let list = q.as_ref()?.list();
                        let source = ui_model::playlist::playback_position(
                            cur,
                            list.entries().len(),
                            list.order(),
                        );
                        list.entries().get(source).map(|c| c.title().to_owned())
                    })
                    .unwrap_or_else(|| "播放列表".to_owned());
                let progress = if total > 0 {
                    format!("{}/{total}", cur + 1)
                } else {
                    String::new()
                };
                ("队列", title, progress)
            }
            _ => (tab.label(), String::new(), String::new()),
        }
    }

    pub(super) fn phone_actions(self) -> Vec<Button> {
        let data = self.data.get();
        if data.is_course() {
            return vec![Button::Share];
        }
        let can_download = self.can_download();
        ACTIONS
            .into_iter()
            .filter(|b| match b {
                Button::Download => can_download,
                Button::Share => true,
                _ => data.video.target().is_some(),
            })
            .collect()
    }

    fn overview_items(self, panel: Panel) -> Vec<Item> {
        let data = self.data.get();
        let mut items = Vec::new();
        if self.phone_stage_bounds().is_some() {
            items.push(Item::StageToggle);
        }
        let has_creator_row = data.series().is_none()
            && (self.author().is_some() || !data.video.owner.trim().is_empty());
        if let Some(series) = data.series().filter(|_| !data.is_course()) {
            items.push(Item::Button(Button::Subscribe));
            if series.info.media_id.is_some() {
                items.push(Item::Button(Button::Reviews));
            }
        } else if has_creator_row && self.author().is_some() {
            items.push(Item::Author);
            if panel.following().is_some() {
                items.push(Item::Button(Button::Follow));
            }
        }
        if has_creator_row && data.is_upload() {
            items.push(Item::Button(Button::More));
        }
        items.push(Item::Title);
        if !has_creator_row && data.is_upload() {
            items.push(Item::Button(Button::More));
        }
        items.extend(self.phone_actions().into_iter().map(Item::Button));
        if self.split_available() {
            if let Some((tab, count)) = self.preview() {
                items.push(Item::Section(tab));
                items.extend((0..count).map(|i| Item::Episode(tab, i)));
            }
        } else if !self.tablet_upload() {
            items.extend(self.sections().into_iter().map(Item::Section));
        }
        items
    }

    pub(super) fn phone_focused(self, item: Item) -> bool {
        if !self.shell.keys.get() {
            return false;
        }
        let focus = self.focus.get();
        if let Focus::Phone(target) = focus {
            return target == item;
        }
        self.inline.get().two_pane
            && match item {
                Item::Author => focus == Focus::Author,
                Item::Button(Button::Download) => focus == Focus::Download,
                Item::Button(b) => focus == Focus::Action(b),
                Item::Title => focus == Focus::Description,
                _ => false,
            }
    }

    fn activate_phone(self, panel: Panel, item: Item) {
        match item {
            Item::StageToggle => {
                self.phone_stage
                    .toggle(untracked(|| self.phone_stage_mode()));
            }
            Item::Author => self.open_author(),
            Item::Button(Button::Share) if self.tablet_upload() => panel.share(self),
            Item::Button(button) => panel.tap(self, button),
            Item::Title => self.about_expanded.update(|v| *v = !*v),
            Item::Episode(tab, i) => self.choose_preview(tab, i),
            Item::Section(tab) => {
                self.switch(tab);
                self.focus.set(Focus::Tab(
                    self.tabs
                        .get_untracked()
                        .iter()
                        .position(|t| *t == tab)
                        .unwrap_or_default(),
                ));
            }
        }
    }

    pub(super) fn phone_key(self, panel: Panel, key: &str) -> bool {
        if self.tab.get_untracked() != Tab::About {
            return false;
        }
        let focus = self.focus.get_untracked();
        match (focus, key) {
            (Focus::Phone(item), "ok") => self.activate_phone(panel, item),
            (Focus::Row(i), "ok") => self.choose_in(Tab::Related, i),
            (Focus::Row(i), "menu") => {
                if let Some(card) = self.related.with_untracked(|rows| rows.get(i).cloned()) {
                    panel.more(&card);
                }
            }
            (Focus::Tab(_), "down")
            | (
                Focus::Phone(_) | Focus::Row(_) | Focus::Author,
                "up" | "left" | "down" | "right" | "pageUp" | "pageDown",
            ) => {
                let items = untracked(|| self.overview_items(panel));
                let index = match focus {
                    Focus::Phone(item) => items.iter().position(|&elem| elem == item),
                    Focus::Row(i) => Some(items.len() + i),
                    Focus::Author => Some(0),
                    _ => None,
                };
                let step = if key.starts_with("page") { 4 } else { 1 };
                let up = matches!(key, "up" | "left" | "pageUp");
                let total = items.len() + self.related.with_untracked(Vec::len);
                let next = match index {
                    Some(0) if up => {
                        self.focus.set(Focus::Tab(0));
                        return true;
                    }
                    Some(i) if up => i.saturating_sub(step).min(total - 1),
                    Some(i) => (i + step).min(total - 1),
                    None => 0,
                };
                if let Some(&item) = items.get(next) {
                    self.focus.set(Focus::Phone(item));
                    let offset = if matches!(
                        item,
                        Item::StageToggle
                            | Item::Title
                            | Item::Author
                            | Item::Button(
                                Button::Follow | Button::More | Button::Subscribe | Button::Reviews,
                            )
                    ) {
                        0.
                    } else {
                        (panel.header_height.get() - self.scroll.get().size.height.0).max(0.)
                    };
                    self.panel.scroll_to_offset(px(offset), false);
                } else {
                    let row = next - items.len();
                    self.focus.set(Focus::Row(row));
                    self.panel
                        .scroll_to_index(row as u32, Percentage(0.4), px(0.), false);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn phone_overview(self, panel: Panel) -> impl IntoElement {
        let wide = self.split_available();
        self.remember_about_list(
            self.panel,
            list(
                move || self.related.with(Vec::len),
                move |at| {
                    (if wide {
                        self.related_card(move || at.index(), false, false, false)
                    } else {
                        self.phone_related(panel, at)
                    })
                    .when(wide, |row| row.py(px(6.)))
                    .bind_test_id(move || format!("detail-related-{}", at.index()))
                },
            )
            .columns(self.related_columns(false) as u32)
            .test_id("detail-overview-feed")
            .when(wide, |list| list.scrollbar(false))
            .scrollable(move || !self.modal_open())
            .element_ref(&self.panel)
            .flex_1()
            .estimated_item_size(px(100.))
            .on_scroll(move |event: &ScrollEvent| {
                self.scroll.replace(*event);
                if self.shell.family == UiFamily::Phone && !wide {
                    let bounds = untracked(|| self.phone_stage_bounds());
                    let usable_h = self.inline.get_untracked().h;
                    self.phone_stage.on_about_scroll(event, bounds, usable_h);
                }
            })
            .on_scroll_drag_start(move |_: &Point<Points>| {
                self.shell.note_touch_input();
                if self.shell.family == UiFamily::Phone && !wide {
                    self.phone_stage.on_about_drag_start();
                }
            })
            .header(
                view()
                    .w_full()
                    .child(self.video_info(panel))
                    .child(wide.then(|| self.overview_links()))
                    .on_layout(move |bounds: &Bounds<Points>| {
                        panel.header_height.replace(bounds.size.height.0);
                    }),
            )
            .footer(when(
                move || self.data.get().is_upload() && self.related.with(Vec::is_empty),
                move || view().h(px(96.)).child(self.related_status()),
            )),
        )
    }

    pub(super) fn video_info(self, panel: Panel) -> View {
        let data = self.data.get();
        let v = &data.video;
        let ctx = self.shell.ui_ctx;
        let has_owner = self.author().is_some();
        let has_creator_row = data.series().is_none() && (has_owner || !v.owner.trim().is_empty());
        let tablet = self.tablet_upload();
        let sidebar = tablet && self.inline.get().two_pane;
        let line = if tablet {
            [None, None, None]
        } else if let Some(series) = data.series() {
            [
                series.info.stats.views.map(number),
                series.info.stats.danmakus.map(number),
                series.info.update.clone().filter(|s| !s.trim().is_empty()),
            ]
        } else {
            stats(v.stats.as_ref(), v.published_at)
        };
        let owner = view()
            .test_id("detail-creator")
            .flex_1()
            .min_w_0()
            .flex_row()
            .items_center()
            .gap(px(if sidebar { 8. } else { 10. }))
            .h(px(if sidebar { 36. } else { 44. }))
            .when(has_owner, |v| {
                v.role(AccessibilityRole::Button)
                    .label("UP 主空间")
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.open_author()
                    })
            })
            .child(rich::avatar(
                v.owner_avatar.as_deref(),
                if sidebar { 28. } else { 36. },
            ))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        label(
                            v.owner.clone(),
                            if sidebar { 14. } else { 15. },
                            tokens::INK,
                        )
                        .font_weight(FontWeight::MEDIUM),
                    )
                    .child(dynamic(move || {
                        panel
                            .followers
                            .get()
                            .map(|n| label(format!("{} 粉丝", number(n)), 12., tokens::MUTED))
                    })),
            );

        let title = dynamic(move || {
            if tablet {
                return self.sidebar_title();
            }
            let title = self.data.get().video.title.clone();
            title_row(&title, self.about_expanded, move || {
                self.shell.note_touch_input();
                self.activate_phone(panel, Item::Title)
            })
        });
        let preview = (!tablet).then(|| intro_preview(&v.description));
        let duration = move || {
            dynamic(move || {
                let data = self.data.get();
                let seconds = if let Some(series) = data.series() {
                    series.episode(series.active_index())?.duration_ms / 1000
                } else {
                    data.video
                        .part(Some(self.player.part.get()))
                        .ok()?
                        .duration?
                        .as_secs()
                };
                (seconds > 0).then(|| {
                    view()
                        .test_id("detail-duration")
                        .flex_row()
                        .items_center()
                        .gap(px(3.))
                        .child(icon(CLOCK, 13., || tokens::MUTED.rgba()))
                        .child(label(clock(seconds), 12., tokens::MUTED))
                })
            })
        };
        let expanded = move || {
            let data = self.data.get();
            let v = &data.video;
            view()
                .w_full()
                .flex_col()
                .gap(px(8.))
                .test_id("detail-inline-description")
                .py(px(6.))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.))
                        .child(self.bvid(v.bvid.to_string(), 12.))
                        .child(tablet.then(duration))
                        .child(
                            v.stats
                                .as_ref()
                                .and_then(|s| s.shares)
                                .map(|n| label(format!("分享 {}", number(n)), 12., tokens::MUTED)),
                        ),
                )
                .children(
                    (!v.description.trim().is_empty())
                        .then(|| self.description_body(&data.description, 14.)),
                )
                .child(self.credits(&data, 14.))
        };
        let more_button = move || {
            kit::controls::render_icon_button(
                ctx,
                MORE_HORIZ,
                "更多操作",
                sidebar.then_some(30.),
                move || self.phone_focused(Item::Button(Button::More)),
                || false,
                || true,
                move || {
                    self.shell.note_touch_input();
                    panel.tap(self, Button::More)
                },
            )
            .test_id("detail-more")
        };
        let warning = v.warning.clone();
        let description = nsh_base::collapsible()
            .open(self.about_expanded)
            .reveal(true)
            .w_full()
            .content(dynamic(expanded))
            .child(when(
                move || !self.about_expanded.get(),
                move || {
                    widgets::description_preview(preview.clone()?, move || {
                        self.activate_phone(panel, Item::Title)
                    })
                },
            ));
        let mut description = Some(description);
        view()
            .w_full()
            .flex_col()
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .px(px(if sidebar { 0. } else { 14. }))
                    .pt(px(if tablet { 4. } else { 8. }))
                    .gap(px(if sidebar {
                        6.
                    } else if tablet {
                        2.
                    } else {
                        4.
                    }))
                    .children(data.series().filter(|_| !data.is_course()).map(|series| {
                        let verb = actions::season_verb(&data);
                        let has_reviews = series.info.media_id.is_some();
                        let rating_label = series.info.rating.map_or_else(
                            || "作品评价".to_owned(),
                            |rating| format!("{:.1} 评价", rating.score),
                        );
                        let rated = series.info.rating.is_some();
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(dynamic(move || {
                                let status = panel.follow_status();
                                let loading = panel.subscription_loading();
                                let subscribed = status
                                    .is_some_and(|s| s != app_core::pgc::FollowStatus::Unfollowed);
                                let caption = match status {
                                    Some(s) if s != app_core::pgc::FollowStatus::Unfollowed => {
                                        format!("已{verb} · {}", s.label())
                                    }
                                    _ => verb.to_owned(),
                                };
                                let base =
                                    view()
                                        .test_id("detail-subscribe")
                                        .h(px(44.))
                                        .justify_center()
                                        .role(AccessibilityRole::Button)
                                        .label(caption.clone())
                                        .accessibility_state(move || selection(subscribed))
                                        .opacity(if loading { 0.65 } else { 1. })
                                        .active(|s| s.opacity(0.76))
                                        .on_press(move || {
                                            self.shell.note_touch_input();
                                            panel.tap(self, Button::Subscribe);
                                        })
                                        .child(
                                            view()
                                                .h(px(32.))
                                                .px(px(12.))
                                                .rounded(px(tokens::radius::SM))
                                                .border(move || px(1. / pixel_ratio().max(1.)))
                                                .border_color(if subscribed {
                                                    tokens::BORDER.rgba()
                                                } else {
                                                    tokens::ACCENT.rgba().opacity(0.28)
                                                })
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.))
                                                .bg(if subscribed {
                                                    tokens::SURFACE.rgba()
                                                } else {
                                                    tokens::active_fill_rgba()
                                                })
                                                .hover(|s| s.bg(tokens::HOVER))
                                                .children((!subscribed).then(|| {
                                                    icon(PLUS, 15., || tokens::ACCENT.rgba())
                                                }))
                                                .child(
                                                    label(
                                                        caption,
                                                        13.,
                                                        if subscribed {
                                                            tokens::INK
                                                        } else {
                                                            tokens::ACCENT
                                                        },
                                                    )
                                                    .font_weight(FontWeight::MEDIUM),
                                                )
                                                .children(subscribed.then(|| {
                                                    icon(CHEVRON_DOWN, 14., || tokens::MUTED.rgba())
                                                })),
                                        );
                                focus_ring_only(
                                    base,
                                    ctx,
                                    move || self.phone_focused(Item::Button(Button::Subscribe)),
                                    tokens::radius::SM,
                                )
                            }))
                            .children(has_reviews.then(move || {
                                let base = view()
                                    .test_id("detail-reviews")
                                    .h(px(44.))
                                    .justify_center()
                                    .role(AccessibilityRole::Button)
                                    .label(rating_label.clone())
                                    .active(|s| s.opacity(0.76))
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        panel.tap(self, Button::Reviews);
                                    })
                                    .child(
                                        view()
                                            .h(px(32.))
                                            .px(px(10.))
                                            .rounded(px(tokens::radius::SM))
                                            .border(move || px(1. / pixel_ratio().max(1.)))
                                            .border_color(tokens::BORDER)
                                            .flex_row()
                                            .items_center()
                                            .gap(px(4.))
                                            .bg(tokens::SURFACE)
                                            .hover(|s| s.bg(tokens::HOVER))
                                            .child(icon(STAR, 14., move || {
                                                (if rated { tokens::ACCENT } else { tokens::MUTED })
                                                    .rgba()
                                            }))
                                            .child(label(rating_label, 13., tokens::INK))
                                            .child(icon(CHEVRON_RIGHT, 14., || {
                                                tokens::MUTED.rgba()
                                            })),
                                    );
                                focus_ring_only(
                                    base,
                                    ctx,
                                    move || self.phone_focused(Item::Button(Button::Reviews)),
                                    tokens::radius::SM,
                                )
                            }))
                    }))
                    .children(has_creator_row.then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(if sidebar { 2. } else { 10. }))
                            .child(focus_ring_only(
                                owner,
                                ctx,
                                move || self.phone_focused(Item::Author),
                                tokens::radius::SM,
                            ))
                            .children(has_owner.then(|| {
                                dynamic(move || {
                                    panel.following().map(|following| {
                                        let press = move || {
                                            self.shell.note_touch_input();
                                            panel.tap(self, Button::Follow)
                                        };
                                        let base = if sidebar {
                                            widgets::sidebar_follow(following, press)
                                        } else {
                                            ui_nsh_widgets::UserCard::follow_button(
                                                ctx,
                                                move || following,
                                                || false,
                                                || true,
                                                press,
                                            )
                                        }
                                        .test_id("detail-follow")
                                        .accessibility_state(move || selection(following));
                                        focus_ring_only(
                                            base,
                                            ctx,
                                            move || {
                                                self.phone_focused(Item::Button(Button::Follow))
                                            },
                                            tokens::radius::SM,
                                        )
                                    })
                                })
                            }))
                            .child(data.is_upload().then(more_button))
                    }))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .child(focus_ring_only(
                                view()
                                    .test_id("detail-description")
                                    .flex_1()
                                    .min_w_0()
                                    .child(title),
                                ctx,
                                move || self.phone_focused(Item::Title),
                                tokens::radius::SM,
                            ))
                            .child((!has_creator_row && data.is_upload()).then(more_button)),
                    )
                    .child((!tablet).then(move || {
                        statistics_with_online(
                            line.clone(),
                            Some(self.online_viewers),
                            warning.clone(),
                        )
                        .child(self.supporter_badge())
                        .child(duration())
                    }))
                    .child(if tablet { description.take() } else { None })
                    .child(
                        view()
                            .test_id("detail-action-bar")
                            .flex_row()
                            .items_center()
                            .children(
                                self.phone_actions()
                                    .into_iter()
                                    .map(|button| self.action_button(panel, button)),
                            ),
                    )
                    .child((!sidebar).then(|| hairline().mb(px(8.))))
                    .child(description)
                    .child(dynamic(move || {
                        if tablet {
                            return None;
                        }
                        let sections = self.sections();
                        (!sections.is_empty()).then(|| {
                            view()
                                .test_id("detail-sections")
                                .w_full()
                                .flex_col()
                                .gap(px(6.))
                                .pb(px(4.))
                                .children(sections.into_iter().map(move |tab| {
                                    let item = Item::Section(tab);
                                    let id = match tab {
                                        Tab::Parts => "detail-parts",
                                        Tab::Chapters => "detail-chapters",
                                        Tab::Queue => "detail-queue",
                                        Tab::Collection => "detail-collection",
                                        _ => "detail-seasons",
                                    };
                                    let (tag, title, progress) = self.section_summary(tab);
                                    let a11y_label = if title.is_empty() {
                                        tag.to_owned()
                                    } else if progress.is_empty() {
                                        format!("{tag} · {title}")
                                    } else {
                                        format!("{tag} · {title} {progress}")
                                    };
                                    let focused = move || self.phone_focused(item);
                                    view()
                                        .test_id(id)
                                        .w_full()
                                        .h(px(38.))
                                        .px(px(12.))
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.))
                                        .rounded(px(tokens::radius::SM))
                                        .border(move || {
                                            px(if shows_focus(ctx.get(), focused()) {
                                                focus_border_width(ctx.get())
                                            } else {
                                                1.
                                            })
                                        })
                                        .border_color(move || {
                                            if shows_focus(ctx.get(), focused()) {
                                                tokens::FOCUS_RING.rgba()
                                            } else {
                                                tokens::BORDER.rgba()
                                            }
                                        })
                                        .bg(move || {
                                            if shows_focus(ctx.get(), focused()) {
                                                tokens::FOCUS_SURFACE.rgba()
                                            } else {
                                                tokens::SURFACE.rgba()
                                            }
                                        })
                                        .hover(|s| s.bg(tokens::HOVER))
                                        .active(|s| s.opacity(0.76))
                                        .role(AccessibilityRole::Button)
                                        .label(a11y_label)
                                        .on_press(move || {
                                            self.shell.note_touch_input();
                                            self.activate_phone(panel, item)
                                        })
                                        .children((!title.is_empty()).then(|| {
                                            text(format!("{tag} ·"))
                                                .flex_none()
                                                .text_size(px(12.5))
                                                .text_color(tokens::MUTED)
                                                .number_of_lines(1)
                                        }))
                                        .child(
                                            text(if title.is_empty() {
                                                tag.to_owned()
                                            } else {
                                                title
                                            })
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens::INK)
                                            .number_of_lines(1),
                                        )
                                        .children((!progress.is_empty()).then(|| {
                                            view()
                                                .flex_none()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.))
                                                .child(icon(PLAYLIST, 14., || tokens::MUTED.rgba()))
                                                .child(
                                                    text(progress)
                                                        .font_family("monospace")
                                                        .text_size(px(12.))
                                                        .text_color(tokens::MUTED)
                                                        .number_of_lines(1),
                                                )
                                        }))
                                        .child(icon(CHEVRON_RIGHT, 14., || tokens::MUTED.rgba()))
                                }))
                        })
                    })),
            )
            .pb(px(if sidebar {
                0.
            } else if tablet {
                20.
            } else {
                8.
            }))
            .child((!self.inline.get().two_pane).then(|| hairline().mt(px(8.))))
            .child(
                (tablet && !self.inline.get().two_pane)
                    .then(|| label("相关推荐", 14., tokens::INK).px(px(14.)).pt(px(10.))),
            )
    }

    pub(super) fn portrait_actions(self) -> View {
        use crate::kit::player_chrome::{hud_icon_button, hud_reaction};
        let ctx = self.shell.ui_ctx;
        let mut row = view().flex_row().flex_none().items_center();
        if let Some(panel) = self.workspace.phone() {
            for button in [Button::Like, Button::Coin, Button::Favorite] {
                let action = hud_reaction(
                    ctx,
                    panel.triple_motion,
                    button,
                    move || panel.active(button),
                    move || panel.tap(self, button),
                );
                row = row.child(self.reaction_hold(action, panel, button));
            }
        }
        row.child(when(
            move || self.comments_enabled() && self.tabs.get().contains(&Tab::Comments),
            move || {
                hud_icon_button(
                    ctx,
                    COMMENT,
                    "评论",
                    || false,
                    || false,
                    move || {
                        self.switch(Tab::Comments);
                        self.player.show_details(true);
                    },
                )
                .test_id("portrait-comments")
            },
        ))
    }

    fn action_button(self, panel: Panel, button: Button) -> View {
        let action = widgets::reaction(
            panel.triple_motion,
            self.shell.ui_ctx,
            button,
            move || self.phone_focused(Item::Button(button)),
            move || panel.active(button),
            move || {
                panel.adjusted_count(
                    button,
                    self.data.get().video.stats.as_ref(),
                    self.tablet_upload(),
                )
            },
            self.tablet_upload(),
        )
        .when(button == Button::Coin, |v| {
            v.element_ref(&panel.coin_anchor())
        })
        .on_press(move || {
            self.shell.note_touch_input();
            self.activate_phone(panel, Item::Button(button))
        });
        self.reaction_hold(action, panel, button)
    }

    fn reaction_hold(self, action: View, panel: Panel, button: Button) -> View {
        action
            .when(button == Button::Like, |v| panel.hold_to_triple(self, v))
            .when(button == Button::Favorite, |v| {
                v.on_long_press(move || panel.manage_folders(self))
            })
    }

    fn phone_related(self, panel: Panel, at: Position) -> View {
        let focused = move || self.shell.keys.get() && self.focus.get() == Focus::Row(at.index());
        VideoRow {
            cover: self.related_cover(move || at.index(), 384),
            width: computed(move || (self.inline.get().panel().2 * 0.37).clamp(105., 158.)),
        }
        .compact(
            move || at.index(),
            focused,
            move || {
                self.shell.note_touch_input();
                self.choose_in(Tab::Related, at.index());
            },
            move || {
                self.shell.note_touch_input();
                if let Some(card) = self
                    .related
                    .with_untracked(|rows| rows.get(at.index()).cloned())
                {
                    panel.more(&card)
                }
            },
        )
    }
}

impl Details {
    fn phone_subheader(self, tab: Tab) -> View {
        let collection = tab == Tab::Collection;
        let data = self.data.get();
        let title = data
            .video
            .collection
            .as_ref()
            .map(|c| c.title.trim())
            .filter(|title| collection && !title.is_empty())
            .unwrap_or_else(|| tab.label());
        let back = view()
            .h(px(44.))
            .flex_1()
            .min_w_0()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .pl(px(12.))
            .role(AccessibilityRole::Button)
            .label("返回简介")
            .on_press(move || {
                self.shell.note_touch_input();
                self.select_tab(0);
            })
            .child(icon(BACK, 18., || tokens::INK.rgba()))
            .child(
                label(title.to_owned(), 15., tokens::INK)
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(collection.then(|| {
                label(move || self.section_summary(tab).2, 13., tokens::MUTED).flex_none()
            }));
        view()
            .test_id("phone-detail-subheader")
            .flex_col()
            .flex_none()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .pr(px(6.))
                    .child(focus_chrome(
                        back,
                        self.shell.ui_ctx,
                        move || self.focus.get() == Focus::Tab(0),
                        || false,
                        tokens::radius::SM,
                    ))
                    .child(collection.then(|| self.collection_tools())),
            )
            .child(hairline())
    }

    pub(super) fn phone_workspace(self, panel: Option<Panel>) -> View {
        let header = if panel.is_some() {
            view().flex_none().child(
                when(
                    move || matches!(self.tab.get(), Tab::About | Tab::Comments),
                    move || self.phone_tabs(),
                )
                .otherwise(move || dynamic(move || self.phone_subheader(self.tab.get()))),
            )
        } else {
            self.detail_tabs()
        };
        let stage = self.phone_stage;
        let tabs = view()
            .flex_none()
            .flex_col()
            .claim_touches(
                TouchClaim::on_pan(PanActivation::vertical(px(8.), px(12.))).ask(
                    move |request: &ClaimRequest| {
                        if untracked(|| self.player.detail_fraction()) > 0. {
                            request.claim();
                            return;
                        }
                        if untracked(|| self.resize_bounds()).is_some() {
                            let start = self.inline.get_untracked().player_h
                                + request.event.gesture.delta.y.0;
                            stage
                                .dragging
                                .replace(Some((start, request.event.timestamp)));
                            request.claim();
                        }
                    },
                ),
            )
            .on_responder_grant(move |_: &ResponderEvent| {
                self.shell.note_touch_input();
                stage.anim.cancel();
            })
            .on_responder_move(move |e: &ResponderEvent| {
                if untracked(|| self.player.portrait_fullscreen()) {
                    self.player.drag_details(1., e.gesture.delta.y.0);
                } else if let Some(bounds) = untracked(|| self.resize_bounds()) {
                    stage.drag(e, bounds);
                }
            })
            .on_responder_release(move |e: &ResponderEvent| {
                if untracked(|| self.player.portrait_fullscreen()) {
                    self.player.finish_details(false);
                } else if let Some(bounds) = untracked(|| self.resize_bounds()) {
                    stage.release(
                        untracked(|| self.phone_stage_mode()),
                        bounds,
                        e,
                        self.shell.policy_untracked(),
                    );
                } else {
                    stage.cancel_resize();
                }
            })
            .on_responder_terminate(move |_: &ResponderEvent| {
                if untracked(|| self.player.portrait_fullscreen()) {
                    self.player.finish_details(true);
                } else {
                    stage.cancel_resize();
                }
            })
            .child(when(
                move || self.player.detail_fraction() > 0.,
                move || {
                    view()
                        .w_full()
                        .h(px(24.))
                        .items_center()
                        .justify_center()
                        .role(AccessibilityRole::Button)
                        .label("收起详情")
                        .test_id("portrait-expand")
                        .on_press(move || self.player.show_details(false))
                        .child(
                            view()
                                .w(px(40.))
                                .h(px(4.))
                                .rounded_full()
                                .bg(tokens::BORDER),
                        )
                },
            ))
            .child(when(
                move || self.phone_stage_bounds().is_some() && !self.discussion.in_replies(),
                move || self.stage_handle(),
            ))
            .child(header);
        self.inspector(
            tabs,
            self.browser_body(
                move |tab| {
                    if panel.is_some() && tab != Tab::Comments {
                        Tab::About
                    } else {
                        tab
                    }
                },
                move |tab| match (tab, panel) {
                    (Tab::About, Some(panel)) => self.phone_overview(panel).into_element(),
                    _ => self.section(tab),
                },
            ),
            when(
                move || !self.inspector_hidden(),
                move || {
                    self.discussion
                        .phone_replies(self.panel, move || self.action_login())
                },
            ),
        )
        .test_id("phone-detail")
    }
}

#[cfg(test)]
mod tests {
    use std::{
        num::{NonZeroU32, NonZeroU64},
        rc::Rc,
        sync::Arc,
        time::Duration,
    };

    use super::*;
    use app_core::{VideoDetail, VideoPart, links::Bvid, video::VideoStats};
    use nsh_client::catalog::Detail;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{DragOptions, Headless, windowed_root};
    use serde_json::json;

    #[component]
    fn TitleFixture() -> impl IntoElement {
        let short = signal(false);
        let long = signal(false);
        view()
            .w_full()
            .flex_col()
            .child(title_row("短标题", short, move || short.update(|v| *v = !*v)).test_id("short"))
            .child(
                title_row(
                    &"窄屏下也要能展开完整视频标题".repeat(7),
                    long,
                    move || long.update(|v| *v = !*v),
                )
                .test_id("long"),
            )
    }

    #[component]
    fn PortraitStageFixture() -> impl IntoElement {
        crate::with_shell(|shell| {
            shell
                .preferences
                .update(|prefs| prefs.apply_layout(Default::default()));
            let nav = Navigation::new();
            let bvid = match Bvid::parse("BV1et411b73Z") {
                Some(v) => v,
                None => unreachable!(),
            };
            let video = VideoDetail {
                bvid,
                aid: NonZeroU64::new(1001),
                title: "竖屏测试视频".into(),
                owner: "测试UP主".into(),
                owner_id: Some(NonZeroU64::MIN),
                owner_avatar: None,
                published_at: None,
                stats: Some(VideoStats {
                    views: Some(25_000),
                    danmaku: Some(120),
                    likes: Some(320),
                    replies: Some(45),
                    coins: Some(18),
                    favorites: Some(64),
                    shares: Some(9),
                }),
                staff: vec![],
                supporter: Default::default(),
                warning: None,
                description: "测试竖屏视频简介".into(),
                cover: None,
                collection: None,
                interactive: false,
                redirected_episode: None,
                parts: vec![
                    VideoPart {
                        number: NonZeroU32::MIN,
                        cid: NonZeroU64::new(7001).unwrap_or(NonZeroU64::MIN),
                        title: "第一话".into(),
                        duration: Some(Duration::from_secs(120)),
                    },
                    VideoPart {
                        number: NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN),
                        cid: NonZeroU64::new(7002).unwrap_or(NonZeroU64::MIN),
                        title: "第二话".into(),
                        duration: Some(Duration::from_secs(140)),
                    },
                ],
                playback: Ok(()),
            };
            let detail = Arc::new(Detail::upload_fixture(video));
            nav.start(Target::Online(detail.requested.clone()));
            let grid_link: GridLink = stored(Rc::new(|_, _| {}));
            let d = Details::new(
                shell,
                detail,
                nav,
                grid_link,
                None,
                None,
                LaunchMode::Fresh {
                    start_audio: false,
                    follow: None,
                    watch_later: false,
                },
            );
            if let Some(panel) = d.workspace.actions() {
                panel.set_guest_for_test();
            }
            d.discussion.test_fill_comments(12);
            on_host_event("test.active", move |value| {
                d.player
                    .set_active_for_test(media_core::playback::Mode::vod(value == "audio"));
            });
            on_host_event("test.related", move |_| {
                d.get_related.cancel();
                d.related_state.set(RelatedState::Ready);
                d.related.set(
                    (0..12)
                        .map(|i| Card {
                            target: Target::Online(d.data.get().requested.clone()),
                            title: format!("相关视频 {i}"),
                            owner: "测试UP主".into(),
                            published: None,
                            owner_id: None,
                            danmaku: None,
                            cover: None,
                            duration: None,
                            views: None,
                            document: None,
                            post: None,
                            viewed_at: None,
                            history_key: None,
                            progress: None,
                            badge: None,
                        })
                        .collect(),
                );
            });
            on_host_event("test.refill", move |value| {
                let count = value.as_u64().unwrap_or(12);
                d.discussion.test_fill_comments(count);
            });
            let refreshed = signal(false);
            effect(move || {
                if d.discussion.is_refreshing() {
                    refreshed.set(true);
                }
            });
            d.render().bind_test_id(move || {
                if refreshed.get() {
                    "portrait-refreshed"
                } else {
                    "portrait-initial"
                }
            })
        })
    }

    fn start_portrait_phone() -> Result<(mobile_client::IsolatedProcessGuard, Headless), String> {
        start_phone(Os::Android)
    }

    fn start_phone(os: Os) -> Result<(mobile_client::IsolatedProcessGuard, Headless), String> {
        let private = crate::fixture_root();

        let root = windowed_root::<PortraitStageFixture>().capabilities_json(
            r#"{"clipboard":true,"picker":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.pipMode","giligili.multiWindow","giligili.secure","test.active","test.related","test.refill"]}"#,
        );
        let mut cfg = EngineConfig::new(root);
        cfg.clock = nsh_engine::Clock::manual(std::time::SystemTime::UNIX_EPOCH);
        cfg.environment.os = os;
        cfg.environment.clipboard_write_result = true;
        cfg.viewport = Size {
            width: px(390.),
            height: px(750.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": false,
                    "smallest_width_dp": 390,
                    "can_rotate": true,
                    "online_audio": true,
                    "background_audio": true,
                    "offline": true,
                    "pip": false,
                    "secure_storage": true,
                    "clipboard": true,
                    "offline_replay":true, "files": private.files(),
                    "cache": private.cache()
                }),
            )
            .map_err(|e| e.to_string())?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        cfg.host
            .handle("giligili.fullscreen", |call| call.resolve(Value::Null));
        cfg.host
            .handle("giligili.rotate", |call| call.resolve(json!(false)));
        cfg.host
            .handle("giligili.secure", |call| call.resolve(json!(true)));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render().map_err(|e| e.to_string())?;
        ui.wait_for("id:detail-player-surface")
            .map_err(|e| e.to_string())?;
        ui.send_host_event("test.active", Value::Null)
            .map_err(|e| e.to_string())?;
        Ok((private, ui))
    }

    fn node_height(ui: &Headless, id: &str) -> Result<f32, String> {
        Ok(ui
            .screen()
            .layout(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("missing layout for {id}"))?
            .bounds
            .size
            .height
            .0)
    }

    fn emit_video_size(ui: &mut Headless, width: u32, height: u32) -> Result<(), String> {
        ui.native_event(
            "id:native-player",
            "status",
            json!({
                "id": 1,
                "phase": "ready",
                "foreground": true,
                "firstFrame": true,
                "positionMs": 5000,
                "durationMs": 120000,
                "width": width,
                "height": height,
                "pixelRatio": 1.0
            }),
        )
        .map_err(|e| e.to_string())
    }

    #[test]
    fn listening_starts_background_audio_when_playback_begins() -> Result<(), String> {
        for os in [Os::Android, Os::Ios] {
            let (_private, mut ui) = start_phone(os)?;
            let report = |ui: &mut Headless, id: i64, playing: bool, active: bool| {
                ui.clear_commands();
                ui.native_event(
                    "id:native-player",
                    "status",
                    json!({
                        "id": id, "phase": "ready", "foreground": true, "playing": playing,
                        "audioReady": true, "backgroundAudio": active, "durationMs": 120000
                    }),
                )?;
                Ok::<_, String>(ui.screen().commands().iter().any(|(_, cmd)| {
                    matches!(cmd, nsh_core::Command::Native { name, args }
                        if name.as_ref() == "backgroundAudio" && args.as_i64() == Some(id))
                }))
            };
            assert!(!report(&mut ui, 1, true, false)?);
            ui.send_host_event("test.active", json!("audio"))?;
            assert!(!report(&mut ui, 1, false, false)?);
            assert!(!report(&mut ui, 2, true, false)?);
            assert!(report(&mut ui, 1, true, false)?);
            assert!(!report(&mut ui, 1, true, false)?);
            assert!(!report(&mut ui, 1, false, true)?);
            assert!(!report(&mut ui, 1, true, true)?);
            assert!(!report(&mut ui, 1, false, false)?);
            assert!(report(&mut ui, 1, true, false)?);
            assert!(ui.screen().id("id:background-audio").is_err());
        }
        Ok(())
    }

    #[test]
    fn progress_edges_allow_taps_but_never_seek_during_back_swipes() -> Result<(), String> {
        use nsh_testing::{TouchAction, TouchPointer};

        let (_private, mut ui) = start_portrait_phone()?;
        emit_video_size(&mut ui, 1920, 1080)?;
        let track = "id:player-progress";
        ui.wait_for(track)?;
        let size = ui.screen().layout(track)?.ok_or("progress")?.bounds.size;
        let at = |x| point(px(x), size.height * 0.5);
        let down = |x| TouchAction::Down {
            target: track.into(),
            position: Some(at(x)),
        };
        let seeks = |ui: &Headless| {
            ui.screen().commands().iter().filter(|(_, cmd)| {
                matches!(cmd, nsh_core::Command::Native { name, .. } if name.as_ref() == "seek")
            }).count()
        };
        for x in [4., size.width.0 - 4.] {
            ui.clear_commands();
            ui.touch(&[TouchPointer::new(
                1,
                vec![
                    down(x),
                    TouchAction::Move {
                        position: at(size.width.0 * 0.5),
                    },
                    TouchAction::Move { position: at(x) },
                    TouchAction::Up,
                ],
            )])?;
            assert_eq!(seeks(&ui), 0);
            ui.touch(&[TouchPointer::new(1, vec![down(x), TouchAction::Up])])?;
            assert_eq!(seeks(&ui), 1);
        }
        Ok(())
    }

    #[test]
    fn portrait_menu_preserves_fitting_video_and_releases_space_for_tall_video()
    -> Result<(), String> {
        let (_private, mut ui) = start_portrait_phone()?;
        ui.set_viewport(Size::new(px(390.), px(844.)))?;
        emit_video_size(&mut ui, 1080, 1920)?;
        ui.wait(Duration::from_millis(350))?;
        let full = node_height(&ui, "id:native-player")?;
        assert!(full >= 390. * 16. / 9.);
        ui.press("id:player-stage")?;
        ui.wait(Duration::from_millis(350))?;
        assert_eq!(node_height(&ui, "id:native-player")?, full);
        emit_video_size(&mut ui, 1080, 2400)?;
        ui.wait(Duration::from_millis(350))?;
        assert_eq!(node_height(&ui, "id:native-player")?, 844.);
        ui.press("id:player-stage")?;
        ui.wait(Duration::from_millis(350))?;
        assert_eq!(node_height(&ui, "id:native-player")?, full);
        ui.drag(
            "id:player-stage",
            Point {
                x: px(0.),
                y: px(-180.),
            },
            DragOptions::default(),
        )?;
        ui.wait(Duration::from_millis(350))?;
        assert!(node_height(&ui, "id:native-player")? < 400.);
        ui.drag(
            "id:portrait-expand",
            Point {
                x: px(0.),
                y: px(160.),
            },
            DragOptions::default(),
        )?;
        ui.wait(Duration::from_millis(350))?;
        assert_eq!(node_height(&ui, "id:native-player")?, full);
        Ok(())
    }

    #[test]
    fn portrait_controls_clear_safe_areas_and_follow_rotation() -> Result<(), String> {
        let (_private, mut ui) = start_phone(Os::Ios)?;
        ui.set_viewport(Size::new(px(320.), px(690.)))?;
        ui.set_environment("cutout", |env| {
            env.safe_area = Edges {
                top: px(48.),
                bottom: px(24.),
                left: px(0.),
                right: px(0.),
            };
        })?;
        emit_video_size(&mut ui, 0, 0)?;
        assert!(node_height(&ui, "id:detail-player-surface")? < 300.);
        emit_video_size(&mut ui, 1080, 2400)?;
        ui.wait(Duration::from_millis(350))?;
        let screen = ui.screen();
        let frame = screen.layout("id:native-player")?.ok_or("video")?.bounds;
        let exit = screen
            .layout("id:player-exit-fullscreen")?
            .ok_or("exit")?
            .bounds;
        let bottom = screen
            .layout("id:player-bottom-bar")?
            .ok_or("bottom")?
            .bounds;
        assert!(exit.origin.y.0 >= 48.);
        assert!(exit.origin.y.0 + exit.size.height.0 <= frame.origin.y.0);
        assert!(frame.origin.y.0 + frame.size.height.0 <= bottom.origin.y.0);
        assert!(bottom.origin.y.0 + bottom.size.height.0 <= 666.);
        for id in [
            "id:player-progress",
            "id:portrait-comments",
            "id:player-compose",
            "id:player-danmaku",
        ] {
            let control = screen.layout(id)?.ok_or(id)?;
            assert!(
                !control.clipped && !control.hidden && control.bounds.size.width.0 >= 44.,
                "{id}"
            );
        }
        let sound = screen.layout("id:player-mute")?.ok_or("sound")?.bounds;
        let more = screen.layout("id:player-more")?.ok_or("more")?.bounds;
        assert_eq!(sound.origin.y, more.origin.y);
        assert!(sound.right() <= more.origin.x);
        ui.press("id:player-mute")?;
        ui.set_viewport(Size::new(px(690.), px(320.)))?;
        ui.wait_for("id:lock-controls")?;
        ui.screen().id("id:player-unmute")?;
        assert!(ui.screen().id("id:portrait-comments").is_err());
        ui.set_viewport(Size::new(px(320.), px(690.)))?;
        ui.wait_for("id:portrait-comments")?;
        ui.press("id:player-unmute")?;
        ui.screen().id("id:player-mute")?;
        ui.press("id:player-more")?;
        ui.wait_for("id:more-lock")?;
        Ok(())
    }

    #[test]
    fn portrait_fullscreen_starts_once_and_keeps_details_reachable() -> Result<(), String> {
        for os in [Os::Android, Os::Ios] {
            let (_private, mut ui) = start_phone(os)?;
            emit_video_size(&mut ui, 1080, 1920)?;
            assert_eq!(node_height(&ui, "id:detail-player-surface")?, 750.);
            ui.press("id:portrait-comments")?;
            ui.wait(Duration::from_millis(350))?;
            assert!(node_height(&ui, "id:native-player")? < 400.);
            ui.press("id:portrait-expand")?;
            ui.wait(Duration::from_millis(350))?;
            ui.press("id:player-exit-fullscreen")?;
            emit_video_size(&mut ui, 1080, 1920)?;
            assert!(node_height(&ui, "id:detail-player-surface")? < 550.);
        }
        Ok(())
    }

    #[test]
    fn portrait_video_collapses_on_comments_and_subtabs_and_toggles_via_handle()
    -> Result<(), String> {
        let (_private, mut ui) = start_portrait_phone()?;
        emit_video_size(&mut ui, 1920, 1080)?;
        let landscape_h = node_height(&ui, "id:detail-player-surface")?;
        assert!((landscape_h - 219.375).abs() < 1.);
        assert!(ui.screen().id("id:detail-stage-handle").is_err());

        ui.press("id:detail-tab-1").map_err(|e| e.to_string())?;
        assert!((node_height(&ui, "id:detail-player-surface")? - landscape_h).abs() < 1.);
        assert!(ui.screen().id("id:detail-stage-handle").is_err());

        ui.press("id:detail-tab-0").map_err(|e| e.to_string())?;
        emit_video_size(&mut ui, 1080, 1920)?;
        let expanded_h = node_height(&ui, "id:detail-player-surface")?;
        assert!(expanded_h > landscape_h + 200.);
        ui.wait_for("id:detail-stage-handle")
            .map_err(|e| e.to_string())?;
        assert_eq!(
            ui.screen()
                .accessibility_state("id:detail-stage-handle")
                .map_err(|e| e.to_string())?
                .expanded,
            Some(true)
        );

        ui.press("id:detail-tab-1").map_err(|e| e.to_string())?;
        let compact_h = node_height(&ui, "id:detail-player-surface")?;
        assert!((compact_h - landscape_h).abs() < 1.);
        assert!(expanded_h - compact_h > 200.);
        assert_eq!(
            ui.screen()
                .accessibility_state("id:detail-stage-handle")
                .map_err(|e| e.to_string())?
                .expanded,
            Some(false)
        );

        ui.press("id:detail-stage-handle")
            .map_err(|e| e.to_string())?;
        assert!((node_height(&ui, "id:detail-player-surface")? - expanded_h).abs() < 1.);

        ui.press("id:detail-stage-handle")
            .map_err(|e| e.to_string())?;
        assert!((node_height(&ui, "id:detail-player-surface")? - compact_h).abs() < 1.);

        ui.drag_and_hold(
            "id:detail-stage-handle",
            Point {
                x: px(0.),
                y: px(40.),
            },
            DragOptions::default(),
        )?;
        ui.wait(Duration::from_millis(150))?;
        ui.drop_held()?;
        ui.wait(Duration::from_millis(300))?;
        assert!((node_height(&ui, "id:native-player")? - compact_h).abs() < 1.);

        ui.drag_and_hold(
            "id:detail-stage-handle",
            Point {
                x: px(0.),
                y: px(160.),
            },
            DragOptions::default(),
        )
        .map_err(|e| e.to_string())?;
        let mid = node_height(&ui, "id:detail-player-surface")?;
        assert!(mid > compact_h + 120. && mid < expanded_h);
        assert!((node_height(&ui, "id:native-player")? - mid).abs() < 1.);
        assert!((node_height(&ui, "id:phone-detail")? + mid - 750.).abs() < 1.);
        ui.pause_clock()?;
        ui.drop_held()?;
        ui.run_for(Duration::from_millis(90))?;
        let settling = node_height(&ui, "id:native-player")?;
        assert!(
            settling > mid && settling < expanded_h,
            "{mid} -> {settling} -> {expanded_h}"
        );
        ui.resume_clock()?;
        assert!((node_height(&ui, "id:phone-detail")? + settling - 750.).abs() < 1.);
        ui.wait_until("drag expand", Duration::from_secs(2), |screen| {
            screen
                .layout("id:detail-player-surface")
                .ok()
                .flatten()
                .is_some_and(|l| (l.bounds.size.height.0 - expanded_h).abs() < 1.)
        })
        .map_err(|e| e.to_string())?;

        ui.drag(
            "id:detail-stage-handle",
            Point {
                x: px(0.),
                y: px(-160.),
            },
            DragOptions::default(),
        )
        .map_err(|e| e.to_string())?;
        ui.wait_until("drag collapse", Duration::from_secs(2), |screen| {
            screen
                .layout("id:detail-player-surface")
                .ok()
                .flatten()
                .is_some_and(|l| (l.bounds.size.height.0 - compact_h).abs() < 1.)
        })
        .map_err(|e| e.to_string())?;

        ui.press("id:detail-tab-0").map_err(|e| e.to_string())?;
        assert!((node_height(&ui, "id:detail-player-surface")? - expanded_h).abs() < 1.);

        ui.press("id:detail-parts").map_err(|e| e.to_string())?;
        assert!((node_height(&ui, "id:detail-player-surface")? - compact_h).abs() < 1.);

        ui.press("label:返回简介").map_err(|e| e.to_string())?;
        assert!((node_height(&ui, "id:detail-player-surface")? - expanded_h).abs() < 1.);

        ui.set_viewport(Size {
            width: px(844.),
            height: px(390.),
        })
        .map_err(|e| e.to_string())?;
        assert!((node_height(&ui, "id:detail-player-surface")? - 390.).abs() < 1.);
        assert!(ui.screen().id("id:detail-stage-handle").is_err());

        ui.set_viewport(Size {
            width: px(390.),
            height: px(750.),
        })
        .map_err(|e| e.to_string())?;
        assert!((node_height(&ui, "id:detail-player-surface")? - expanded_h).abs() < 1.);
        ui.wait_for("id:detail-stage-handle")
            .map_err(|e| e.to_string())?;

        emit_video_size(&mut ui, 1920, 1080)?;
        assert!((node_height(&ui, "id:detail-player-surface")? - landscape_h).abs() < 1.);
        assert!(ui.screen().id("id:detail-stage-handle").is_err());
        Ok(())
    }

    #[test]
    fn portrait_video_expands_only_on_pull_past_top_and_shrinks_when_reading() -> Result<(), String>
    {
        let (_private, mut ui) = start_portrait_phone()?;
        emit_video_size(&mut ui, 1080, 1920)?;
        ui.press("id:player-exit-fullscreen")?;
        let expanded = node_height(&ui, "id:native-player")?;
        ui.press("id:detail-tab-1")?;
        let compact = node_height(&ui, "id:native-player")?;
        assert!(expanded > compact + 200.);
        let drag = |ui: &mut Headless, y| {
            ui.drag(
                "id:comment-0",
                Point {
                    x: px(0.),
                    y: px(y),
                },
                DragOptions::default(),
            )?;
            ui.wait(Duration::from_millis(350))
        };
        assert!(ui.screen().id("id:pull-refresh-indicator").is_err());
        drag(&mut ui, -90.)?;
        drag(&mut ui, 90.)?;
        assert!((node_height(&ui, "id:native-player")? - compact).abs() < 1.);
        assert!(ui.screen().id("id:portrait-initial").is_ok());
        drag(&mut ui, 140.)?;
        assert!(ui.screen().id("id:portrait-refreshed").is_ok());
        assert!((node_height(&ui, "id:native-player")? - expanded).abs() < 1.);
        assert!(ui.screen().id("id:pull-refresh-indicator").is_ok());
        drag(&mut ui, -120.)?;
        assert!((node_height(&ui, "id:native-player")? - compact).abs() < 1.);
        drag(&mut ui, 260.)?;
        assert!((node_height(&ui, "id:native-player")? - expanded).abs() < 1.);
        ui.pause_clock()?;
        ui.drag(
            "id:comment-0",
            Point {
                x: px(0.),
                y: px(-120.),
            },
            DragOptions::default(),
        )?;
        ui.press("id:detail-tab-0")?;
        ui.run_for(Duration::from_millis(350))?;
        assert!((node_height(&ui, "id:native-player")? - expanded).abs() < 1.);
        Ok(())
    }

    #[test]
    fn title_reserves_at_most_two_lines_until_expanded() -> Result<(), String> {
        let mut cfg = EngineConfig::new(windowed_root::<TitleFixture>());
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(292.),
            height: px(640.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        let height = |ui: &Headless, id: &str| {
            ui.screen()
                .layout(id)
                .unwrap()
                .unwrap()
                .bounds
                .size
                .height
                .0
        };
        let short = height(&ui, "id:short");
        let long = height(&ui, "id:long");
        assert!(short < long && long <= 47.);
        ui.press("id:long")?;
        assert!(height(&ui, "id:long") > long);
        ui.press("id:long")?;
        assert_eq!(height(&ui, "id:long"), long);
        Ok(())
    }

    #[test]
    fn phone_about_and_comments_remember_scroll_positions_across_tab_switches() -> Result<(), String>
    {
        let (_private, mut ui) = start_portrait_phone()?;
        emit_video_size(&mut ui, 1920, 1080)?;
        ui.send_host_event("test.related", json!(true))?;
        ui.wait_for("id:detail-related-0")?;

        let y_of = |ui: &Headless, id: &str| -> Result<f32, String> {
            Ok(ui
                .screen()
                .layout(id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("missing layout for {id}"))?
                .bounds
                .origin
                .y
                .0)
        };

        let related_top = y_of(&ui, "id:detail-related-0")?;
        ui.drag(
            "id:detail-overview-feed",
            Point {
                x: px(0.),
                y: px(-260.),
            },
            DragOptions::default(),
        )?;
        ui.wait_for("id:detail-related-2")?;
        let related_scrolled = y_of(&ui, "id:detail-related-2")?;
        assert!(
            y_of(&ui, "id:detail-related-0").is_err()
                || y_of(&ui, "id:detail-related-0")? < related_top - 100.,
            "expected overview to scroll"
        );

        ui.press("id:detail-tab-1")?;
        ui.wait_for("id:comment-0")?;
        let comment0_top = y_of(&ui, "id:comment-0")?;

        ui.drag(
            "id:comment-1",
            Point {
                x: px(0.),
                y: px(-340.),
            },
            DragOptions::default(),
        )?;
        ui.wait_for("id:comment-4")?;
        let comment4_scrolled = y_of(&ui, "id:comment-4")?;
        assert!(
            y_of(&ui, "id:comment-0").is_err() || y_of(&ui, "id:comment-0")? < comment0_top - 150.,
            "expected comments to scroll down"
        );

        ui.press("id:detail-tab-0")?;
        ui.wait_for("id:detail-related-2")?;
        let related_restored = y_of(&ui, "id:detail-related-2")?;
        assert!(
            (related_restored - related_scrolled).abs() < 2.,
            "expected overview scroll restored: saved={related_scrolled}, restored={related_restored}"
        );

        ui.press("id:detail-tab-1")?;
        ui.wait_for("id:comment-4")?;
        let comment4_restored = y_of(&ui, "id:comment-4")?;
        assert!(
            (comment4_restored - comment4_scrolled).abs() < 2.,
            "expected comment scroll restored: saved={comment4_scrolled}, restored={comment4_restored}"
        );

        ui.press("id:detail-tab-0")?;
        ui.press("id:detail-tab-1")?;
        ui.wait_for("id:comment-4")?;
        let comment4_second = y_of(&ui, "id:comment-4")?;
        assert!(
            (comment4_second - comment4_scrolled).abs() < 2.,
            "expected comment scroll preserved on repeated switch: saved={comment4_scrolled}, second={comment4_second}"
        );

        ui.press("id:comment-sort-new")?;
        ui.send_host_event("test.refill", json!(12))?;
        ui.wait_for("id:comment-0")?;
        ui.press("id:detail-tab-0")?;
        ui.press("id:detail-tab-1")?;
        ui.wait_for("id:comment-0")?;
        let comment0_after_sort = y_of(&ui, "id:comment-0")?;
        assert!(
            (comment0_after_sort - comment0_top).abs() < 2.,
            "expected sort change to reset comment scroll: top={comment0_top}, after={comment0_after_sort}"
        );
        Ok(())
    }

    #[test]
    fn phone_tabs_and_stats_are_independent_of_actions() {
        assert!(TABS == [Tab::About, Tab::Comments]);
        let values = VideoStats {
            views: Some(11000),
            danmaku: Some(52),
            likes: Some(69),
            replies: Some(47),
            coins: None,
            favorites: Some(10),
            shares: None,
        };
        assert_eq!(stats(None, None), [None, None, None]);
        assert_eq!(
            stats(Some(&values), Some(0)),
            [Some("1.1万".into()), Some("52".into()), None]
        );
    }
}
