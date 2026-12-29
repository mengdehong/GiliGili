use super::*;
use crate::kit::focus::focus_chrome;
use actions::{Button, Panel};
use widgets::{statistics_with_online, title_row};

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
            .map(mobile_client::rich::posted)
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
    Author,
    Button(Button),
    Title,
    Section(Tab),
    Episode(Tab, usize),
}

impl Details {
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
            .min_h(px(48.))
            .flex_none()
            .px(px(12.))
            .py(px(6.))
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

    fn phone_actions(self) -> Vec<Button> {
        let data = self.data.get();
        if data.is_course() {
            return vec![Button::Share];
        }
        ACTIONS
            .into_iter()
            .filter(|b| {
                data.video.target().is_some() || matches!(b, Button::Download | Button::Share)
            })
            .collect()
    }

    fn overview_items(self, panel: Panel) -> Vec<Item> {
        let data = self.data.get();
        let mut items = Vec::new();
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
                        Item::Title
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
        })
        .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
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
        ))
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

    fn action_button(self, panel: Panel, button: Button) -> View {
        widgets::reaction(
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
        })
        .when(button == Button::Like, |v| {
            let pending = stored(None);
            widgets::hold_to_triple(
                v,
                || tokens::ACCENT.rgba(),
                move || {
                    self.shell.note_touch_input();
                    let next = panel.prepare_triple(self);
                    let ok = next.is_some();
                    pending.replace(next);
                    ok
                },
                move || {
                    if let Some(status) = pending.replace(None) {
                        panel.submit_triple(self, status);
                    }
                },
            )
        })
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
    pub(super) fn phone_workspace(self, panel: Option<Panel>) -> View {
        let tabs = if panel.is_some() {
            view().flex_none().child(
                when(
                    move || matches!(self.tab.get(), Tab::About | Tab::Comments),
                    move || self.phone_tabs(),
                )
                .otherwise(move || {
                    let base = view()
                        .h(px(44.))
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .px(px(12.))
                        .role(AccessibilityRole::Button)
                        .label("返回简介")
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.select_tab(0);
                        })
                        .child(icon(BACK, 18., || tokens::INK.rgba()))
                        .child(
                            label(move || self.tab.get().label(), 15., tokens::INK)
                                .font_weight(FontWeight::MEDIUM),
                        );
                    view()
                        .test_id("phone-detail-subheader")
                        .flex_col()
                        .flex_none()
                        .child(focus_chrome(
                            base,
                            self.shell.ui_ctx,
                            move || self.focus.get() == Focus::Tab(0),
                            || false,
                            tokens::radius::SM,
                        ))
                        .child(hairline())
                }),
            )
        } else {
            self.detail_tabs()
        };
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
                move || !self.player_fills_window(),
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
    use super::*;
    use app_core::video::VideoStats;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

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
