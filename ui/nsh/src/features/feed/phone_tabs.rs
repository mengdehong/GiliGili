use super::*;
use crate::kit::focus::{focus_chrome, shows_focus};

impl Browser {
    fn phone_tab(
        self,
        id: &str,
        title: &'static str,
        focus: Focus,
        selected: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(focus);
        let base = view()
            .test_id(id)
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Tab)
            .label(title)
            .accessibility_state(move || selection(selected() || shows_focus(ctx.get(), focused())))
            .on_press(move || {
                self.shell.note_touch_input();
                press();
            })
            .child(
                text(title)
                    .text_size(move || {
                        px(if ctx.get().safe_width() < 350. {
                            14.
                        } else {
                            16.
                        })
                    })
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1)
                    .text_color(move || {
                        rgb(if selected() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                    }),
            )
            .child(when(selected, || {
                view()
                    .absolute()
                    .bottom(px(2.))
                    .w(px(22.))
                    .h(px(3.))
                    .rounded(px(2.))
                    .bg(rgb(tokens::ACCENT))
                    .pointer_events(PointerEvents::None)
            }));
        focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
    }

    pub(super) fn phone_tabs(self, social: bool) -> View {
        let row = view().flex_1().min_w_0().h_full().flex_row().items_center();
        if social {
            row.children(
                ["全部", "视频", "图文"]
                    .into_iter()
                    .enumerate()
                    .map(move |(i, title)| {
                        self.phone_tab(
                            &format!("social-tab-{i}"),
                            title,
                            Focus::Filter(i),
                            move || self.route.with(social::phone_index) == Some(i),
                            move || social::activate(self, i),
                        )
                    }),
            )
        } else {
            row.children(PHONE_TABS.into_iter().map(move |tab| {
                let id = match tab {
                    Tab::Live => "home-tab-live".into(),
                    Tab::Feed(home) => format!("home-tab-{}", home as usize),
                };
                let tool = navigation::tool(tab);
                self.phone_tab(
                    &id,
                    tab.label(),
                    Focus::Tool(tool),
                    move || self.route.with(Tab::of).map(Tab::primary) == Some(tab),
                    move || self.select_tool(tool),
                )
            }))
        }
    }

    pub(super) fn phone_search(self) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Tool(SEARCH_TOOL));
        let button = view()
            .test_id("search-open")
            .size(px(48.))
            .flex_none()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label("搜索")
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(move || {
                self.shell.note_touch_input();
                self.select_tool(SEARCH_TOOL);
            })
            .child(icon(SEARCH, 20., || rgb(tokens::INK)));
        focus_chrome(button, ctx, focused, || false, tokens::radius::SM)
    }

    pub(super) fn popular_entries(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id("popular-entries")
            .w_full()
            .flex_row()
            .gap(px(6.))
            .pb(px(6.))
            .children(
                CHARTS
                    .into_iter()
                    .zip([TROPHY, CALENDAR, FLAME])
                    .enumerate()
                    .map(move |(i, (home, glyph))| {
                        let focused = move || self.focused(Focus::Popular(i));
                        let title = home.label();
                        let surface = view()
                            .w_full()
                            .h(px(36.))
                            .rounded(px(8.))
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(4.))
                            .child(icon(glyph, 16., || rgb(tokens::INK)))
                            .child(
                                text(title)
                                    .number_of_lines(1)
                                    .text_color(rgb(tokens::INK))
                                    .text_size(move || {
                                        px(if ctx.get().safe_width() < 350. {
                                            12.
                                        } else {
                                            13.
                                        })
                                    }),
                            );
                        view()
                            .test_id(&format!("popular-entry-{i}"))
                            .flex_1()
                            .min_w_0()
                            .h(px(44.))
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label(title)
                            .accessibility_state(move || {
                                selection(shows_focus(ctx.get(), focused()))
                            })
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.open_grid(Browse::Home(home), None);
                            })
                            .child(
                                focus_chrome(surface, ctx, focused, || false, 8.)
                                    .bg(move || {
                                        if shows_focus(ctx.get(), focused()) {
                                            rgb(tokens::FOCUS_SURFACE)
                                        } else {
                                            rgb(0xffffff).opacity(0.05)
                                        }
                                    })
                                    .pointer_events(PointerEvents::None),
                            )
                    }),
            )
    }

    pub(super) fn chart_header(self) -> View {
        let ctx = self.shell.ui_ctx;
        let back = crate::kit::controls::icon_button(
            ctx,
            BACK,
            "返回",
            move || self.focused(Focus::Tool(BACK_TOOL)),
            || false,
            move || {
                self.shell.note_touch_input();
                self.back();
            },
        )
        .test_id("chart-back");
        let title = dynamic(move || {
            let route = self.route.get();
            let title = match &route {
                Browse::Channel(Channel::Rank(category)) => {
                    format!("排行榜 · {}", category.label())
                }
                Browse::Channel(Channel::Weekly(issue)) => {
                    format!("每周必看 · 第{}期", issue.number)
                }
                Browse::Home(Home::Weekly) => "每周必看 · 最新一期".into(),
                Browse::Home(Home::Ranking) => "排行榜 · 全站".into(),
                _ => Home::Classics.label().to_owned(),
            };
            let row = view()
                .test_id("chart-title")
                .flex_row()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .gap(px(4.))
                .child(
                    text(title.clone())
                        .flex_shrink(1.)
                        .min_w_0()
                        .text_size(move || {
                            px(if ctx.get().safe_width() < 350. {
                                14.
                            } else {
                                16.
                            })
                        })
                        .text_color(rgb(tokens::INK))
                        .font_weight(FontWeight::MEDIUM)
                        .number_of_lines(1),
                );
            if channels::controls(&route).is_none() {
                return row;
            }
            let focused = move || self.focused(Focus::Filter(0));
            focus_chrome(
                row.role(AccessibilityRole::Button)
                    .label(title)
                    .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                    .on_press(move || {
                        self.shell.note_touch_input();
                        channels::open(self);
                    })
                    .child(icon(CHEVRON_DOWN, 15., || rgb(tokens::MUTED))),
                ctx,
                focused,
                || false,
                tokens::radius::SM,
            )
        });
        view()
            .w_full()
            .flex_none()
            .bg(rgb(tokens::CHROME))
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(ctx.get().overscan_padding().left))
            .pr(move || px(ctx.get().overscan_padding().right + 4.))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .h(px(48.))
                    .child(back)
                    .child(title)
                    .child(when(
                        move || !self.route.with(Browse::portrait),
                        move || playlist::button(self, 1),
                    )),
            )
            .child(dynamic(move || {
                self.revision.get();
                let count = self.count.get();
                let subtitle = match self.route.get() {
                    Browse::Home(Home::Weekly) => self.rows.with(|rows| {
                        rows.issue
                            .as_ref()
                            .map(|issue| weekly_caption(issue, Some(count)))
                    }),
                    Browse::Channel(Channel::Weekly(issue)) => Some(weekly_caption(
                        &issue,
                        (count > 0 || (!self.loading.get() && self.error.get().is_none()))
                            .then_some(count),
                    )),
                    _ => None,
                };
                subtitle.map(|title| {
                    view()
                        .test_id("weekly-caption")
                        .h(px(28.))
                        .justify_center()
                        .px(px(12.))
                        .child(
                            text(title)
                                .text_size(px(12.))
                                .text_color(rgb(0xffffff).opacity(0.45))
                                .number_of_lines(1),
                        )
                })
            }))
    }

    pub(super) fn chart_key(
        self,
        key: &str,
        route: &Browse,
        current: Focus,
        restore: Focus,
    ) -> Option<Focus> {
        let mut controls = vec![Focus::Tool(BACK_TOOL)];
        if channels::controls(route).is_some() {
            controls.push(Focus::Filter(0));
        }
        if !route.portrait() {
            controls.push(Focus::Filter(1));
        }
        let n = self.count.get_untracked();
        let columns = untracked(|| self.geometry.get()).columns;
        match (current, key) {
            (_, "tab" | "shiftTab") => return Some(tab_move(current, key == "tab", n, &controls)),
            (Focus::Card(i), "ok") => self.confirm.down(self, i),
            (Focus::Card(i), "toggle") => self.show(i),
            (Focus::Card(i), "menu") if i < n => self.options(i),
            (Focus::Card(i), "up") if i < columns => return controls.get(1).copied(),
            (Focus::Card(i), "down" | "pageDown")
                if self.retry.get() == Load::More
                    && self.error.get_untracked().is_some()
                    && i / columns == n.saturating_sub(1) / columns =>
            {
                self.fetch(Load::More)
            }
            (Focus::Card(i), _) if n > 0 => {
                return Some(Focus::Card(grid_move(i, n, columns, key)));
            }
            (Focus::Tool(BACK_TOOL), "ok") => {
                self.back();
            }
            (Focus::Filter(0), "ok") => channels::open(self),
            (Focus::Filter(1), "ok") => self.offer_queue(None),
            (_, "down") => return Some(restore),
            (_, "left" | "right") => {
                let i = controls.iter().position(|&item| item == current)?;
                return controls
                    .get(if key == "left" {
                        i.saturating_sub(1)
                    } else {
                        i + 1
                    })
                    .copied();
            }
            _ => {}
        }
        None
    }
}

fn weekly_caption(issue: &app_core::feed::WeeklyIssue, count: Option<usize>) -> String {
    let mut parts = vec![format!("第{}期", issue.number)];
    if let Some(dates) = issue.dates {
        parts.push(format!(
            "{} - {}",
            dates.start.format("%m.%d"),
            dates.end.format("%m.%d")
        ));
    }
    if let Some(n) = count {
        parts.push(format!("共{n}个视频"));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::weekly_caption;
    use app_core::feed::{WeeklyIssue, WeeklyIssueDates};

    #[test]
    fn captions_keep_zero_counts_distinct_from_missing_counts_and_dates() {
        let mut issue = WeeklyIssue {
            number: 35,
            name: String::new(),
            subject: String::new(),
            dates: None,
        };
        assert_eq!(weekly_caption(&issue, None), "第35期");
        assert_eq!(weekly_caption(&issue, Some(0)), "第35期 · 共0个视频");
        issue.dates = Some(WeeklyIssueDates {
            start: "2025-12-29".parse().unwrap(),
            end: "2026-01-04".parse().unwrap(),
        });
        assert_eq!(
            weekly_caption(&issue, Some(7)),
            "第35期 · 12.29 - 01.04 · 共7个视频"
        );
    }
}
