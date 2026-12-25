use super::*;
use crate::kit::focus::focus_chrome;
#[cfg(test)]
use actions::Caption;
use actions::{Button, Panel};
use widgets::{statistics, title_row};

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
    Links,
    Section(Tab),
}

impl Details {
    pub(super) fn phone_tabs(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_row()
            .items_center()
            .h(px(44.))
            .flex_none()
            .px(px(8.))
            .children(TABS.into_iter().enumerate().map(move |(i, tab)| {
                let title = tab.label();
                let selected = move || (self.tab.get() == Tab::Comments) == (tab == Tab::Comments);
                let focused = move || self.focus.get() == Focus::Tab(i);
                let base = widgets::sidebar_tab(title.to_owned(), selected, 15.)
                    .test_id(&format!("detail-tab-{i}"))
                    .h_full()
                    .px(px(12.))
                    .role(AccessibilityRole::Tab)
                    .label(title)
                    .accessibility_state(move || selection(selected()))
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.select_tab(i);
                    });
                focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
            }))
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

    fn overview_items(self, panel: Panel) -> Vec<Item> {
        let mut items = Vec::new();
        if self.author().is_some() {
            items.push(Item::Author);
            if panel.following().is_some() {
                items.push(Item::Button(Button::Follow));
            }
        }
        if self.tablet_upload() {
            items.push(Item::Button(Button::More));
        }
        items.push(Item::Title);
        items.extend(
            ACTIONS
                .into_iter()
                .filter(|b| {
                    self.data.get().is_upload() || matches!(b, Button::Download | Button::Share)
                })
                .map(Item::Button),
        );
        if self.about_expanded.get() && !self.data.get().description.choices.is_empty() {
            items.push(Item::Links)
        }
        if !self.tablet_upload() {
            items.extend(self.sections().into_iter().map(Item::Section));
        }
        items
    }

    fn phone_focused(self, item: Item) -> bool {
        self.shell.keys.get()
            && self.focus.get()
                == if self.inline.get().two_pane {
                    match item {
                        Item::Author => Focus::Author,
                        Item::Button(Button::Download) => Focus::Download,
                        Item::Button(b) => Focus::Action(b),
                        _ => Focus::Description,
                    }
                } else {
                    Focus::Phone(item)
                }
    }

    fn activate_phone(self, panel: Panel, item: Item) {
        match item {
            Item::Author => self.open_author(),
            Item::Button(Button::Share) if self.tablet_upload() => panel.share(self),
            Item::Button(button) => panel.tap(self, button),
            Item::Title => self.about_expanded.update(|v| *v = !*v),
            Item::Links => self.about_links(),
            Item::Section(tab) => {
                self.switch(tab);
                self.focus.set(Focus::Tab(0));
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
                        Item::Title | Item::Author | Item::Button(Button::Follow)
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
                .bind_test_id(move || format!("detail-related-{}", at.index()))
            },
        )
        .columns(self.related_columns(false) as u32)
        .test_id("detail-overview-feed")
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
        let line = stats(v.stats.as_ref(), v.published_at);
        let owner = view()
            .test_id("detail-creator")
            .flex_1()
            .min_w_0()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .h(px(44.))
            .when(has_owner, |v| {
                v.role(AccessibilityRole::Button)
                    .label("UP 主空间")
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.open_author()
                    })
            })
            .child(rich::avatar(v.owner_avatar.as_deref(), 36.))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap(px(2.))
                    .child(label(v.owner.clone(), 15., tokens::INK).font_weight(FontWeight::MEDIUM))
                    .child(dynamic(move || {
                        panel
                            .followers
                            .get()
                            .map(|n| label(format!("{} 粉丝", number(n)), 12., tokens::MUTED))
                    })),
            );
        let tablet = self.tablet_upload();
        let sidebar = tablet && self.inline.get_untracked().two_pane;
        let title = dynamic(move || {
            let title = if tablet {
                self.player.display_title()
            } else {
                self.data.get().video.title.clone()
            };
            title_row(&title, self.about_expanded, move || {
                self.shell.note_touch_input();
                self.activate_phone(panel, Item::Title)
            })
        });
        let preview = intro_preview(&v.description);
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
                    v.stats
                        .as_ref()
                        .and_then(|v| v.shares)
                        .map(|n| label(format!("分享 {}", number(n)), 12., tokens::MUTED)),
                )
                .child(self.bvid(v.bvid.to_string(), 12.))
                .children(
                    (!v.description.trim().is_empty())
                        .then(|| self.links.prose(&data.description, 14.)),
                )
                .children((!data.description.choices.is_empty()).then(|| {
                    view()
                        .test_id("description-links")
                        .bg(move || {
                            if self.phone_focused(Item::Links) {
                                tokens::FOCUS_SURFACE.rgba()
                            } else {
                                tokens::transparent()
                            }
                        })
                        .role(AccessibilityRole::Button)
                        .label("时间点和链接")
                        .on_press(move || self.about_links())
                        .child(label("时间点和链接", 13., tokens::ACCENT))
                }))
                .child(self.credits(&data, 14.))
        };
        let mut description = Some(when(self.about_expanded, expanded).otherwise(move || {
            widgets::description_preview(preview.clone(), move || {
                self.activate_phone(panel, Item::Title)
            })
        }));
        view()
            .w_full()
            .flex_col()
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .px(px(14.))
                    .pt(px(if tablet { 4. } else { 8. }))
                    .gap(px(if tablet { 2. } else { 4. }))
                    .children((has_owner || !v.owner.trim().is_empty()).then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(focus_ring_only(
                                owner,
                                ctx,
                                move || self.phone_focused(Item::Author),
                                tokens::radius::SM,
                            ))
                            .children(has_owner.then(|| {
                                dynamic(move || {
                                    panel.following().map(|following| {
                                        let title = if following { "已关注" } else { "关注" };
                                        let base = view()
                                            .test_id("detail-follow")
                                            .h(px(42.))
                                            .justify_center()
                                            .role(AccessibilityRole::Button)
                                            .label(title)
                                            .accessibility_state(move || selection(following))
                                            .on_press(move || {
                                                self.shell.note_touch_input();
                                                panel.tap(self, Button::Follow)
                                            })
                                            .child(
                                                view()
                                                    .h(px(29.))
                                                    .px(px(12.))
                                                    .rounded(px(tokens::radius::SM))
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(4.))
                                                    .bg(if following {
                                                        tokens::RAISED.rgba()
                                                    } else {
                                                        tokens::active_fill_rgba()
                                                    })
                                                    .children((!following).then(|| {
                                                        icon(PLUS, 15., || tokens::ACCENT.rgba())
                                                    }))
                                                    .child(label(
                                                        title,
                                                        13.,
                                                        if following {
                                                            tokens::MUTED
                                                        } else {
                                                            tokens::ACCENT
                                                        },
                                                    )),
                                            );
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
                            .child(tablet.then(|| {
                                icon_button(
                                    ctx,
                                    MORE_HORIZ,
                                    "更多操作",
                                    move || self.phone_focused(Item::Button(Button::More)),
                                    || false,
                                    move || {
                                        self.shell.note_touch_input();
                                        panel.tap(self, Button::More)
                                    },
                                )
                                .test_id("detail-more")
                            }))
                    }))
                    .child(
                        view().flex_row().items_center().child(focus_ring_only(
                            view()
                                .test_id("detail-description")
                                .flex_1()
                                .min_w_0()
                                .child(title),
                            ctx,
                            move || self.phone_focused(Item::Title),
                            tokens::radius::SM,
                        )),
                    )
                    .child(statistics(line, v.warning.clone()))
                    .child(if sidebar { description.take() } else { None })
                    .child(
                        view()
                            .test_id("detail-action-bar")
                            .flex_row()
                            .items_center()
                            .children(
                                ACTIONS
                                    .into_iter()
                                    .filter(|button| {
                                        data.is_upload()
                                            || matches!(button, Button::Download | Button::Share)
                                    })
                                    .map(|button| self.action_button(panel, button)),
                            ),
                    )
                    .child(hairline().mb(px(if sidebar { 0. } else { 8. })))
                    .child(description)
                    .child(dynamic(move || {
                        if tablet {
                            return None;
                        }
                        let sections = self.sections();
                        (!sections.is_empty()).then(|| {
                            view()
                                .w_full()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(6.))
                                .pb(px(8.))
                                .children(sections.into_iter().map(move |tab| {
                                    let item = Item::Section(tab);
                                    let id = match tab {
                                        Tab::Parts => "detail-parts",
                                        Tab::Chapters => "detail-chapters",
                                        Tab::Queue => "detail-queue",
                                        Tab::Collection => "detail-collection",
                                        _ => "detail-seasons",
                                    };
                                    let base = view()
                                        .test_id(id)
                                        .h(px(38.))
                                        .px(px(8.))
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.))
                                        .role(AccessibilityRole::Button)
                                        .label(tab.label())
                                        .on_press(move || {
                                            self.shell.note_touch_input();
                                            self.activate_phone(panel, item)
                                        })
                                        .child(label(tab.label(), 13., tokens::INK))
                                        .child(icon(CHEVRON_RIGHT, 14., || tokens::MUTED.rgba()));
                                    focus_chrome(
                                        base,
                                        ctx,
                                        move || self.phone_focused(item),
                                        || true,
                                        tokens::radius::SM,
                                    )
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
        let base = widgets::reaction(
            button,
            move || panel.active(button),
            move || panel.adjusted_count(button, self.data.get().video.stats.as_ref()),
            self.tablet_upload(),
        )
        .on_press(move || {
            self.shell.note_touch_input();
            self.activate_phone(panel, Item::Button(button))
        })
        .when(button == Button::Like, |v| {
            v.on_long_press(move || panel.triple(self))
        })
        .when(button == Button::Favorite, |v| {
            v.on_long_press(move || panel.manage_folders(self))
        });
        focus_chrome(
            base,
            self.shell.ui_ctx,
            move || self.phone_focused(Item::Button(button)),
            || false,
            tokens::radius::SM,
        )
    }

    fn phone_related(self, panel: Panel, at: Position) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.shell.keys.get() && self.focus.get() == Focus::Row(at.index());
        VideoRow {
            cover: self.related_cover(move || at.index(), 384),
            width: computed(move || (ctx.get().safe_width() * 0.37).clamp(105., 158.)),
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
            view().flex_none().child(self.phone_tabs()).child(when(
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
                        .child(icon(BACK, 16., || tokens::MUTED.rgba()))
                        .child(label(self.tab.get().label(), 13., tokens::INK))
                },
            ))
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
                move || !self.player.fills_window(),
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
        assert_eq!(Button::Coin.caption(Some(&values)), "投币");
        assert_eq!(Button::Like.caption(Some(&values)), "69");
        assert_eq!(Button::Favorite.caption(None), "收藏");
    }
}
