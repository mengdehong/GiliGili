use super::*;
use crate::kit::focus::{focus_chrome, shows_focus};

impl Browser {
    pub(super) fn phone_tabs(self, social: bool, pager: Stored<Option<phone::Pager>>) -> View {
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
                    phone::home_index(route)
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
                } else if let Some(page) = pager.get() {
                    page.select(self, i);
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
            let route = self.route.get();
            let (title, caption) = self.chart_title(&route);
            let label = caption.as_ref().map_or_else(
                || title.clone(),
                |number| format!("每周必看，{title}，{number}"),
            );
            let mut row = view()
                .test_id("chart-title")
                .flex_row()
                .flex_shrink(1.)
                .min_w_0()
                .h(px(if caption.is_some() { 44. } else { 34. }))
                .px(px(8.))
                .items_center()
                .gap(px(4.))
                .child(
                    text(title)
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
            if let Some(number) = caption {
                row = row.child(
                    text(number)
                        .test_id("weekly-caption")
                        .flex_none()
                        .ml(px(4.))
                        .text_size(px(13.))
                        .text_color(tokens::MUTED)
                        .number_of_lines(1),
                );
            }
            let inner = if !channels::has_picker(&route) {
                row
            } else {
                let focused = move || self.focused(Focus::Filter(0));
                focus_chrome(
                    row.role(AccessibilityRole::Button)
                        .label(label)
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
    }

    fn chart_title(self, route: &Browse) -> (String, Option<String>) {
        use app_core::pgc_browse::{BrowseKind, IndexCategory};
        let title = match route {
            Browse::Channel(Channel::Rank(category)) => {
                format!("排行榜 · {}", category.label())
            }
            Browse::Channel(Channel::Weekly(issue)) => return weekly_title(Some(issue)),
            Browse::Home(Home::Weekly) => {
                self.revision.get();
                return self.rows.with(|rows| weekly_title(rows.issue.as_ref()));
            }
            Browse::Home(Home::Ranking) => "排行榜 · 全站".into(),
            Browse::Channel(Channel::Following(query)) => match query.kind {
                BrowseKind::Anime => "我的追番".into(),
                BrowseKind::Film => "我的追剧".into(),
            },
            Browse::Channel(Channel::Index(IndexCategory::Anime, _)) => "番剧索引".into(),
            Browse::Channel(Channel::Index(IndexCategory::Film(cat), _)) => {
                format!("影视索引 · {}", cat.label())
            }
            Browse::Live(
                mobile_client::live::Browse::Following | mobile_client::live::Browse::History,
                _,
            ) => "关注与历史".into(),
            Browse::Live(
                mobile_client::live::Browse::Channel {
                    area, detail: true, ..
                },
                name,
            ) => self
                .live_home
                .areas
                .with(|areas| {
                    areas
                        .iter()
                        .find(|a| a.id == area.parent)
                        .map(|a| a.name.clone())
                })
                .unwrap_or_else(|| name.clone()),
            Browse::Live(_, name) => name.clone(),
            _ => Home::Classics.label().to_owned(),
        };
        (title, None)
    }
}

fn weekly_title(issue: Option<&app_core::feed::WeeklyIssue>) -> (String, Option<String>) {
    let Some(issue) = issue else {
        return ("每周必看 · 最新一期".into(), None);
    };
    let caption = format!("第{}期", issue.number);
    match issue.subject.trim() {
        "" => (caption, None),
        subject => (subject.to_owned(), Some(caption)),
    }
}

#[cfg(test)]
mod tests {
    use super::weekly_title;
    use app_core::feed::WeeklyIssue;

    #[test]
    fn weekly_heading_prefers_the_subject_and_falls_back_to_the_issue_number() {
        let mut issue = WeeklyIssue {
            number: 35,
            name: "2019第35期 11.15 - 11.21".into(),
            subject: "本期主题".into(),
            dates: None,
        };
        assert_eq!(
            weekly_title(Some(&issue)),
            ("本期主题".into(), Some("第35期".into()))
        );
        issue.subject.clear();
        assert_eq!(weekly_title(Some(&issue)), ("第35期".into(), None));
        assert_eq!(weekly_title(None), ("每周必看 · 最新一期".into(), None));
    }
}
