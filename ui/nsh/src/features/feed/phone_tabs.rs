use super::*;
use crate::kit::focus::{focus_chrome, shows_focus};

impl Browser {
    pub(super) fn phone_tabs(self, social: bool) -> View {
        use crate::kit::tabs::{TopTabItem, TopTabs};

        let items = if social {
            ["全部", "投稿", "图文", "转发", "番剧"]
                .into_iter()
                .enumerate()
                .map(|(i, title)| TopTabItem::new(title).with_test_id(format!("social-tab-{i}")))
                .collect()
        } else {
            PHONE_TABS
                .into_iter()
                .map(|tab| {
                    let id = match tab {
                        Tab::Live => "home-tab-live".into(),
                        Tab::Feed(home) => format!("home-tab-{}", home as usize),
                    };
                    let item = TopTabItem::new(tab.label()).with_test_id(id);
                    let hint = match tab {
                        Tab::Live => "长按打开直播分区",
                        Tab::Feed(Home::Anime) => "长按打开番剧索引",
                        Tab::Feed(Home::Film) => "长按打开影视索引",
                        _ => return item,
                    };
                    item.with_long_press(hint, move || {
                        self.shell.note_touch_input();
                        crate::kit::trigger_haptic(
                            self.shell.policy_untracked(),
                            Haptic::Impact(HapticImpact::Light),
                        );
                        channels::open_index(self, tab);
                    })
                })
                .collect()
        };
        let selected = move || {
            self.route.with(|route| {
                if social {
                    social::phone_index(route)
                } else {
                    let current = Tab::of(route)?.primary();
                    PHONE_TABS.iter().position(|&t| t == current)
                }
            })
        };
        let control = TopTabs::new().view(
            self.shell.ui_ctx,
            items,
            selected,
            move |i| {
                self.focused(if social {
                    Focus::Filter(i)
                } else {
                    Focus::Tool(navigation::tool(PHONE_TABS[i]))
                })
            },
            move |i| {
                self.shell.note_touch_input();
                if social {
                    social::activate(self, i);
                } else {
                    self.select_tool(navigation::tool(PHONE_TABS[i]));
                }
            },
        );
        view()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(tokens::space::SM))
            .child(control)
    }

    pub(super) fn popular_entries(self) -> View {
        let ctx = self.shell.ui_ctx;
        ui_nsh_widgets::browse::popular(
            ctx,
            CHARTS.map(|h| h.label()),
            |_| false,
            move |i| {
                self.shell.note_touch_input();
                self.open_grid(Browse::Home(CHARTS[i]), None);
            },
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
            use app_core::pgc_browse::{BrowseKind, IndexCategory};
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
                Browse::Channel(Channel::Following(query)) => match query.kind {
                    BrowseKind::Anime => "我的追番".into(),
                    BrowseKind::Film => "我的追剧".into(),
                },
                Browse::Channel(Channel::Index(IndexCategory::Anime, _)) => "番剧索引".into(),
                Browse::Channel(Channel::Index(IndexCategory::Film(cat), _)) => {
                    format!("影视索引 · {}", cat.label())
                }
                Browse::Live(mobile_client::live::Browse::Following, _) => "关注直播".into(),
                _ => Home::Classics.label().to_owned(),
            };
            let row = view()
                .test_id("chart-title")
                .flex_row()
                .flex_shrink(1.)
                .min_w_0()
                .h(px(34.))
                .px(px(8.))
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
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::MEDIUM)
                        .number_of_lines(1),
                );
            let inner = if !channels::has_picker(&route) {
                row
            } else {
                let focused = move || self.focused(Focus::Filter(0));
                focus_chrome(
                    row.role(AccessibilityRole::Button)
                        .label(title)
                        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            channels::open(self);
                        })
                        .child(icon(CHEVRON_DOWN, 15., || tokens::MUTED.rgba())),
                    ctx,
                    focused,
                    || false,
                    tokens::radius::SM,
                )
            };
            view()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex_row()
                .items_center()
                .child(inner)
        });
        view()
            .w_full()
            .flex_none()
            .border_b_1()
            .border_color(tokens::hairline)
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(ctx.get().overscan_padding().left))
            .pr(move || px(ctx.get().overscan_padding().right + 4.))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .h(move || px(ctx.get().top_bar_height()))
                    .child(back)
                    .child(title)
                    .child(when(
                        move || self.route.with(|r| chart(r) && !r.portrait()),
                        move || playlist::button(self, 1),
                    ))
                    .child(dynamic(move || {
                        if let Browse::Channel(Channel::Following(query)) = self.route.get() {
                            let list = self.anime.list_mode.get();
                            return Some(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        crate::kit::controls::pill_button(
                                            ctx,
                                            None,
                                            query.sort.label(query.kind),
                                            || false,
                                            move || {
                                                query.sort
                                                    != app_core::pgc_browse::FollowSort::default()
                                            },
                                            move || {
                                                self.shell.note_touch_input();
                                                self.sheet.set(Some(Sheet::FollowSort));
                                            },
                                        )
                                        .child(icon(CHEVRON_DOWN, 13., || tokens::MUTED.rgba()))
                                        .test_id("follow-sort"),
                                    )
                                    .child(
                                        crate::kit::controls::icon_button(
                                            ctx,
                                            if list { MEDIA_IMAGE } else { LIST },
                                            if list { "网格视图" } else { "列表视图" },
                                            || false,
                                            || false,
                                            move || {
                                                self.shell.note_touch_input();
                                                self.anime.list_mode.update(|v| *v = !*v);
                                            },
                                        )
                                        .test_id("follow-layout"),
                                    )
                                    .into_element(),
                            );
                        }
                        let tab = match self.route.get() {
                            Browse::Channel(Channel::Index(
                                app_core::pgc_browse::IndexCategory::Anime,
                                _,
                            )) => Tab::Feed(Home::Anime),
                            Browse::Channel(Channel::Index(
                                app_core::pgc_browse::IndexCategory::Film(_),
                                _,
                            )) => Tab::Feed(Home::Film),
                            _ => return None,
                        };
                        Some(
                            crate::kit::controls::icon_button(
                                ctx,
                                FILTER,
                                "筛选",
                                || false,
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    channels::open_index(self, tab);
                                },
                            )
                            .test_id("index-filter")
                            .into_element(),
                        )
                    })),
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
                        (count > 0 || self.load.with(|l| !l.is_loading() && l.error().is_none()))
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
                                .text_color(WEEKLY_CAPTION_TONE)
                                .number_of_lines(1),
                        )
                })
            }))
    }
}

const WEEKLY_CAPTION_TONE: tokens::Tone = tokens::MUTED;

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
