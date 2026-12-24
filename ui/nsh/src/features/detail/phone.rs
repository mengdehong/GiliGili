mod actions;
use super::*;
use crate::kit::focus::focus_chrome;
pub(super) use actions::Panel;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Button {
    Follow,
    Like,
    Coin,
    Favorite,
    Download,
    Share,
}

pub(super) const TABS: [Tab; 2] = [Tab::About, Tab::Comments];

const ACTIONS: [Button; 5] = [
    Button::Like,
    Button::Coin,
    Button::Favorite,
    Button::Download,
    Button::Share,
];

impl Button {
    fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Follow => ("detail-follow", "关注", PLUS),
            Self::Like => ("detail-like", "点赞", THUMB),
            Self::Coin => ("detail-coin", "投币", COINS),
            Self::Favorite => ("detail-favorite", "收藏", STAR),
            Self::Download => ("download-open", "下载", DOWNLOAD),
            Self::Share => ("detail-share", "分享", SHARE),
        }
    }

    fn caption(self, stats: Option<&app_core::video::VideoStats>) -> String {
        stats
            .and_then(|s| match self {
                Self::Like => s.likes,
                Self::Coin => s.coins,
                Self::Favorite => s.favorites,
                _ => None,
            })
            .filter(|&v| v > 0)
            .map_or_else(|| self.info().1.to_owned(), number)
    }
}

fn stats(values: Option<&app_core::video::VideoStats>, published: Option<u64>) -> String {
    [
        values
            .and_then(|s| s.views)
            .map(|n| format!("{} 播放", number(n))),
        values
            .and_then(|s| s.danmaku)
            .map(|n| format!("{} 弹幕", number(n))),
        published
            .map(mobile_client::rich::posted)
            .filter(|s| !s.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

fn hairline() -> View {
    view()
        .w_full()
        .flex_none()
        .h(px(1.))
        .bg(rgb(0xffffff).opacity(0.06))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    Author,
    Button(Button),
    Title,
    Links,
    Section(Tab),
}

fn title_row(title: &str, expanded: Signal<bool>, press: impl Fn() + 'static) -> View {
    view()
        .test_id("detail-intro-toggle")
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .min_h(px(36.))
        .role(AccessibilityRole::Button)
        .label(title.to_owned())
        .accessibility_state(move || AccessibilityState {
            expanded: Some(expanded.get()),
            ..Default::default()
        })
        .on_press(press)
        .child(
            text(title.to_owned())
                .test_id("detail-title")
                .flex_1()
                .min_w_0()
                .text_size(px(16.))
                .line_height(px(23.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(tokens::INK))
                .number_of_lines(move || if expanded.get() { 0u32 } else { 2u32 }),
        )
        .child(dynamic(move || {
            icon(
                if expanded.get() {
                    CHEVRON_UP
                } else {
                    CHEVRON_DOWN
                },
                18.,
                || rgb(tokens::MUTED),
            )
        }))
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
                let title = move || {
                    if tab == Tab::Comments {
                        self.discussion.phone_title(&self.data.get().video)
                    } else {
                        tab.label().to_owned()
                    }
                };
                let selected = move || (self.tab.get() == Tab::Comments) == (tab == Tab::Comments);
                let focused = move || self.focus.get() == Focus::Tab(i);
                let base = view()
                    .test_id(&format!("detail-tab-{i}"))
                    .h_full()
                    .px(px(12.))
                    .items_center()
                    .justify_center()
                    .role(AccessibilityRole::Tab)
                    .label(title)
                    .accessibility_state(move || selection(selected()))
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.select_tab(i);
                    })
                    .child(
                        text(title)
                            .text_size(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                rgb(if selected() {
                                    tokens::INK
                                } else {
                                    tokens::MUTED
                                })
                            })
                            .number_of_lines(1),
                    )
                    .child(when(selected, || {
                        view()
                            .absolute()
                            .bottom(px(1.))
                            .w(px(22.))
                            .h(px(2.))
                            .rounded(px(1.))
                            .bg(rgb(tokens::ACCENT))
                    }));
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
        let mut items = Vec::with_capacity(12);
        if self.author().is_some() {
            items.push(Item::Author);
            if panel.following().is_some() {
                items.push(Item::Button(Button::Follow));
            }
        }
        items.push(Item::Title);
        if self.about_expanded.get() && !self.data.get().description.choices.is_empty() {
            items.push(Item::Links)
        }
        items.extend(
            ACTIONS
                .into_iter()
                .filter(|b| {
                    self.data.get().is_upload() || matches!(b, Button::Download | Button::Share)
                })
                .map(Item::Button),
        );
        items.extend(self.sections().into_iter().map(Item::Section));
        items
    }

    fn phone_focused(self, item: Item) -> bool {
        self.shell.keys.get() && self.focus.get() == Focus::Phone(item)
    }

    fn activate_phone(self, panel: Panel, item: Item) {
        match item {
            Item::Author => self.open_author(),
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
        list(
            move || self.related.with(Vec::len),
            move |at| self.phone_related(panel, at),
        )
        .test_id("detail-overview-feed")
        .element_ref(&self.panel)
        .flex_1()
        .estimated_item_size(px(100.))
        .on_scroll(move |event: &ScrollEvent| {
            self.scroll.replace(*event);
        })
        .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
        .header(
            self.phone_info(panel)
                .on_layout(move |bounds: &Bounds<Points>| {
                    panel.header_height.replace(bounds.size.height.0);
                }),
        )
        .footer(when(
            move || self.data.get().is_upload() && self.related.with(Vec::is_empty),
            move || view().h(px(96.)).child(self.related_status()),
        ))
    }

    fn phone_info(self, panel: Panel) -> View {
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
        let title = title_row(&v.title, self.about_expanded, move || {
            self.shell.note_touch_input();
            self.activate_phone(panel, Item::Title)
        });
        let expanded = move || {
            let data = self.data.get();
            let v = &data.video;
            view()
                .w_full()
                .flex_col()
                .gap(px(8.))
                .py(px(6.))
                .child(label(v.bvid.to_string(), 12., tokens::MUTED))
                .children(
                    (!v.description.trim().is_empty())
                        .then(|| self.links.prose(&data.description, 14.)),
                )
                .children((!data.description.choices.is_empty()).then(|| {
                    view()
                        .test_id("description-links")
                        .bg(move || {
                            if self.phone_focused(Item::Links) {
                                rgb(tokens::FOCUS_SURFACE)
                            } else {
                                tokens::transparent()
                            }
                        })
                        .role(AccessibilityRole::Button)
                        .label("时间点和链接")
                        .on_press(move || self.about_links())
                        .child(label("时间点和链接", 13., tokens::ACCENT))
                }))
                .child(dynamic(move || {
                    let names = panel.tags.get();
                    (!names.is_empty()).then(|| {
                        text(names.join("   ·   "))
                            .text_size(px(12.))
                            .line_height(px(19.))
                            .text_color(rgb(tokens::MUTED))
                    })
                }))
        };
        view()
            .w_full()
            .flex_col()
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .px(px(14.))
                    .pt(px(8.))
                    .gap(px(4.))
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
                                                        rgb(tokens::RAISED)
                                                    } else {
                                                        tokens::active_fill_rgba()
                                                    })
                                                    .children((!following).then(|| {
                                                        icon(PLUS, 15., || rgb(tokens::ACCENT))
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
                    }))
                    .child(focus_ring_only(
                        title,
                        ctx,
                        move || self.phone_focused(Item::Title),
                        tokens::radius::SM,
                    ))
                    .children(
                        (!line.is_empty())
                            .then(|| label(line, 12., tokens::MUTED).test_id("detail-stats-line")),
                    )
                    .child(when(self.about_expanded, expanded))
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
                    .child(dynamic(move || {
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
                                        .child(icon(CHEVRON_RIGHT, 14., || rgb(tokens::MUTED)));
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
            .child(hairline())
    }

    fn action_button(self, panel: Panel, button: Button) -> View {
        let (id, name, glyph) = button.info();
        let selected = move || panel.active(button);
        let tint = move || {
            rgb(if selected() {
                tokens::ACCENT
            } else {
                tokens::MUTED
            })
        };
        let caption = button.caption(self.data.get().video.stats.as_ref());
        let base = view()
            .test_id(id)
            .flex_1()
            .min_w_0()
            .h(px(60.))
            .items_center()
            .justify_center()
            .gap(px(4.))
            .role(AccessibilityRole::Button)
            .label(name)
            .accessibility_state(move || selection(selected()))
            .on_press(move || {
                self.shell.note_touch_input();
                panel.tap(self, button)
            })
            .child(icon(glyph, 22., tint))
            .child(
                text(caption)
                    .text_size(px(11.))
                    .text_color(tint)
                    .number_of_lines(1),
            );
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
        let item = move || {
            let i = at.index();
            self.related.with(|rows| rows.get(i).cloned())
        };
        let more = move || {
            self.shell.note_touch_input();
            if let Some(card) = item() {
                panel.more(&card)
            }
        };
        let base = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .py(px(6.))
            .bind_test_id(move || format!("related-{}", at.index()))
            .role(AccessibilityRole::Button)
            .label(move || item().map_or_else(String::new, |v| v.title))
            .on_press(move || {
                self.shell.note_touch_input();
                self.choose_in(Tab::Related, at.index())
            })
            .on_long_press(more)
            .child(
                view()
                    .w(move || px((ctx.get().safe_width() * 0.37).clamp(105., 158.)))
                    .aspect_ratio(1.6_f32)
                    .flex_none()
                    .overflow_hidden()
                    .rounded(px(tokens::radius::SM))
                    .bg(rgb(tokens::RAISED))
                    .child(
                        image(move || {
                            ImageSrc::from(
                                item()
                                    .and_then(|v| catalog::thumbnail(v.cover.as_deref(), 384))
                                    .unwrap_or_default(),
                            )
                        })
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ResizeMode::Cover),
                    )
                    .child(when(
                        move || item().is_some_and(|v| v.duration.is_some()),
                        move || {
                            view()
                                .absolute()
                                .inset_0()
                                .justify_end()
                                .child(cover_scrim(30.))
                                .child(
                                    label(
                                        move || {
                                            item()
                                                .and_then(|v| v.duration)
                                                .map_or_else(String::new, |d| clock(d.as_secs()))
                                        },
                                        11.,
                                        tokens::player::INK,
                                    )
                                    .absolute()
                                    .right(px(5.))
                                    .bottom(px(4.)),
                                )
                        },
                    )),
            )
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        text(move || item().map_or_else(String::new, |v| v.title))
                            .text_size(px(14.))
                            .line_height(px(19.))
                            .text_color(rgb(tokens::INK))
                            .number_of_lines(2),
                    )
                    .child(
                        label(
                            move || item().map_or_else(String::new, |v| v.owner),
                            12.,
                            tokens::MUTED,
                        )
                        .mr(px(24.)),
                    )
                    .child(
                        label(
                            move || {
                                item()
                                    .and_then(|v| v.views)
                                    .map_or_else(String::new, |n| format!("{} 播放", number(n)))
                            },
                            12.,
                            tokens::MUTED,
                        )
                        .mr(px(24.)),
                    ),
            )
            .child(
                view()
                    .absolute()
                    .bottom(px(2.))
                    .right(px(2.))
                    .size(px(38.))
                    .items_center()
                    .justify_center()
                    .bind_test_id(move || format!("related-more-{}", at.index()))
                    .role(AccessibilityRole::Button)
                    .label("更多操作")
                    .on_press(more)
                    .child(icon(MORE_VERT, 17., || rgb(tokens::MUTED))),
            );
        focus_ring_only(base, ctx, focused, tokens::radius::SM)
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
                        .child(icon(BACK, 16., || rgb(tokens::MUTED)))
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
                    (Tab::Comments, Some(_)) => self
                        .discussion
                        .phone_view(
                            self.panel,
                            move |i| self.focus.get() == Focus::Row(i),
                            move |i| self.choose(i),
                            move || self.phone_login(),
                        )
                        .into_element(),
                    _ => self.section(tab),
                },
            ),
            when(
                move || !self.player.fills_window(),
                move || self.discussion.phone_replies(move || self.phone_login()),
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
        assert_eq!(stats(None, None), "");
        assert_eq!(stats(Some(&values), Some(0)), "1.1万 播放 · 52 弹幕");
        assert_eq!(Button::Coin.caption(Some(&values)), "投币");
        assert_eq!(Button::Like.caption(Some(&values)), "69");
        assert_eq!(Button::Favorite.caption(None), "收藏");
    }
}
