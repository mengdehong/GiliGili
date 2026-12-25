use gpui_kit::{Context, Div, div, prelude::*};
use crate::{
    Card, SettingsView, SettingsDetail, SettingsEvent, Settings, FeedSettings, dynamics,
    ui::{
        settings::{section, SECTION_GAP},
    },
};

pub(super) const DISPLAY: &str = "显示评论区";
pub(super) const INFO: &str = "评论信息";
pub(super) const FOLD: &str = "评论折叠";
const USERS: &str = "用户黑名单";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Video,
    Comments,
    Dynamics,
}

impl Filter {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Video => "视频过滤",
            Self::Comments => "评论屏蔽",
            Self::Dynamics => "动态屏蔽",
        }
    }

    fn summary(self, settings: &Settings) -> (String, Option<String>) {
        let mut parts = Vec::new();
        let count = match self {
            Self::Video => settings.feed.filters.titles.len() + settings.feed.filters.categories.len(),
            Self::Comments => settings.comments.keywords.len(),
            Self::Dynamics => settings.dynamics.filters.keywords.len(),
        };
        if count > 0 {
            parts.push(format!("{count} 个关键词"));
        }
        match self {
            Self::Video => {
                let f = &settings.feed.filters;
                if f.title_pattern.is_some() {
                    parts.push("标题正则".into());
                }
                let limits = [f.min_seconds > 0, f.min_views > 0, f.min_like_percent > 0]
                    .into_iter()
                    .filter(|v| *v)
                    .count();
                if limits > 0 {
                    parts.push(format!("{limits} 项门槛"));
                }
                if parts.is_empty() {
                    parts.push("未设置规则".into());
                }
                if f.exempt_followed {
                    parts.push("已豁免关注 UP 主".into());
                }
                if f.apply_to_related {
                    parts.push("含相关视频".into());
                }
            }
            Self::Comments => {
                let f = &settings.comments;
                if f.hide_commercial {
                    parts.push("已屏蔽带货".into());
                }
                if f.hide_description {
                    parts.push("屏蔽复制简介".into());
                }
                if f.hide_mentions_only {
                    parts.push("屏蔽纯 @".into());
                }
                if f.mention_limit > 0 {
                    parts.push(format!("@ {} 人及以上", f.mention_limit));
                }
                if parts.is_empty() {
                    parts.push("未开启屏蔽".into());
                }
            }
            Self::Dynamics => {
                let f = &settings.dynamics.filters;
                if f.hide_commercial {
                    parts.push("已屏蔽带货".into());
                }
                parts.push(if f.hidden_cards.is_empty() {
                    "附加卡片全部显示".into()
                } else {
                    format!("隐藏 {} 类附加卡片", f.hidden_cards.len())
                });
            }
        }
        let tooltip = (parts.len() > 2).then(|| parts.join(" · "));
        parts.truncate(2);
        (parts.join(" · "), tooltip)
    }
}

pub(super) fn matches(card: Card, title: &str, query: &str) -> bool {
    let labels: &[&str] = match (card, title) {
        (Card::Comments, "快速收藏") => &["默认收藏夹"],
        (Card::Comments, DISPLAY) => &["显示视频评论区", "显示番剧评论区"],
        (Card::Comments, INFO) => &["ip 属地", "ip属地", "大会员", "用户等级", "up 主点赞", "up主点赞"],
        (Card::Comments, FOLD) => &["长评论折叠行数", "评论线程折叠深度", "回复", "楼中楼"],
        (Card::Filters, USERS) => &[
            "屏蔽与黑名单",
            "本地搜索黑名单",
            "按 uid 屏蔽",
            "平台黑名单",
            "解除屏蔽",
        ],
        (Card::Filters, t) if t == Filter::Video.title() => {
            return FeedSettings::matches(query)
                || [
                    "视频过滤策略",
                    "视频过滤规则",
                    "已关注 up 主豁免",
                    "同时过滤详情页相关视频",
                ]
                .iter()
                .any(|s| s.contains(query));
        }
        (Card::Filters, t) if t == Filter::Comments.title() => &[
            "评论关键词过滤",
            "屏蔽带货评论",
            "屏蔽复制视频简介的评论",
            "评论 @ 人数过滤",
            "屏蔽只包含 @ 用户的评论",
        ],
        (Card::Filters, t) if t == Filter::Dynamics.title() => {
            return [dynamics::COMMERCIAL, dynamics::ATTACHMENTS, "动态关键词过滤"]
                .iter()
                .any(|s| s.contains(query) || dynamics::matches(s, query));
        }
        _ => return false,
    };
    labels.iter().any(|s| s.contains(query))
}

impl SettingsView {
    pub(super) fn comment_choices(
        &self,
        matches: impl Fn(Card, &str) -> bool,
        cx: &Context<Self>,
    ) -> crate::Form {
        let prefs = &self.settings.comments;
        let mut form = crate::Form::default();
        let mut add = |title, items: Vec<(&'static str, bool, crate::ToggleField)>| {
            if matches(Card::Comments, title) {
                let checks = items.iter().map(|&(name, on, _)| (name, on)).collect();
                form.bind(
                    crate::Row::new(title, crate::Control::Checks(checks)),
                    cx,
                    move |view, index, window, cx| {
                        if let Some(&(_, _, field)) = items.get(index) {
                            view.edit_settings(window, cx, |s| {
                                let v = field(s);
                                *v = !*v;
                            });
                        }
                    },
                );
            }
        };
        add(
            DISPLAY,
            vec![
                ("视频", prefs.show_video, |s| &mut s.comments.show_video),
                ("番剧", prefs.show_bangumi, |s| &mut s.comments.show_bangumi),
            ],
        );
        add(
            INFO,
            vec![
                ("IP 属地", prefs.show_ip_location, |s| &mut s.comments.show_ip_location),
                ("大会员", prefs.show_vip, |s| &mut s.comments.show_vip),
                ("用户等级", prefs.show_level, |s| &mut s.comments.show_level),
                ("UP 主点赞", prefs.show_author_liked, |s| &mut s.comments.show_author_liked),
            ],
        );
        if matches(Card::Comments, FOLD) {
            form.pickers(
                FOLD,
                "",
                [("长评论", prefs.fold_lines), ("回复", prefs.fold_depth)],
                |i| {
                    let unit = if i == 0 { "行" } else { "层" };
                    (0..=30)
                        .map(|n| {
                            (
                                n,
                                if n == 0 {
                                    "不折叠".into()
                                } else {
                                    format!("{n} {unit}")
                                },
                            )
                        })
                        .collect()
                },
                cx,
                |view, i, next, window, cx| {
                    view.edit_settings(window, cx, |s| {
                        if i == 0 {
                            s.comments.fold_lines = next
                        } else {
                            s.comments.fold_depth = next
                        }
                    })
                },
            );
        }
        form
    }

    pub(super) fn filter_entries(
        &self,
        matches: impl Fn(Card, &str) -> bool,
        cx: &Context<Self>,
    ) -> crate::Form {
        let mut entries = crate::Form::default();
        if matches(Card::Filters, USERS) {
            entries.bind(
                crate::Row::new(USERS, crate::Control::entry(self.search_settings.blacklist_summary())),
                cx,
                |_, _, _, cx| cx.emit(SettingsEvent::OpenBlacklist),
            );
        }
        for filter in [Filter::Video, Filter::Comments, Filter::Dynamics] {
            let title = filter.title();
            if matches(Card::Filters, title) {
                let (value, tooltip) = filter.summary(&self.settings);
                entries.bind(
                    crate::Row::new(title, crate::Control::Entry { value, tooltip, warning: false }),
                    cx,
                    move |_, _, _, cx| {
                        cx.emit(SettingsEvent::OpenDetail(SettingsDetail::Filter(filter)))
                    },
                );
            }
        }
        entries
    }

    pub(super) fn filter_controls(&self, filter: Filter, cx: &Context<Self>) -> Div {
        let prefs = &self.settings;
        let mut form = crate::Form::default();
        match filter {
            Filter::Video => {
                let mut exempt = crate::Row::new(
                    "已关注 UP 主豁免",
                    crate::Control::Toggle(prefs.feed.filters.exempt_followed),
                );
                exempt.help = "仅对首页推荐生效，已关注 UP 主的视频不受过滤规则限制。";
                form.bind(exempt, cx, |view, i, window, cx| {
                    view.edit_settings(window, cx, |s| s.feed.filters.exempt_followed = i != 0)
                });
                let mut related = crate::Row::new(
                    "同时过滤详情页相关视频",
                    crate::Control::Toggle(prefs.feed.filters.apply_to_related),
                );
                related.help = "默认过滤推荐、热门与分区";
                form.bind(related, cx, |view, i, window, cx| {
                    view.edit_settings(window, cx, |s| s.feed.filters.apply_to_related = i != 0)
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(SECTION_GAP)
                    .child(form.render("video-filter", Some("过滤策略"), None, false))
                    .child(section("过滤规则", None, self.feed_filter_rows(cx), cx))
            }
            Filter::Comments => {
                let comments = &prefs.comments;
                form.toggle(
                    "屏蔽带货评论",
                    comments.hide_commercial,
                    |s| &mut s.comments.hide_commercial,
                    cx,
                );
                form.toggle(
                    "屏蔽复制视频简介的评论",
                    comments.hide_description,
                    |s| &mut s.comments.hide_description,
                    cx,
                );
                let count = comments.mention_limit;
                form.step(
                    "评论 @ 人数过滤",
                    count,
                    (0, 30, 1),
                    format!("{count} 人"),
                    cx,
                    |view, n, window, cx| {
                        view.edit_settings(window, cx, |s| s.comments.mention_limit = n)
                    },
                );
                form.help("隐藏达到设置人数的评论，0 表示关闭");
                form.toggle(
                    "屏蔽只包含 @ 用户的评论",
                    comments.hide_mentions_only,
                    |s| &mut s.comments.hide_mentions_only,
                    cx,
                );
                section(
                    "评论过滤规则",
                    None,
                    [
                        self.comment_keywords
                            .render("评论关键词过滤", "", &comments.keywords, cx),
                        form.render("comment-filter", None, None, false),
                    ],
                    cx,
                )
            }
            Filter::Dynamics => section(
                "动态过滤规则",
                None,
                [
                    self.dynamics_filters(cx).render("dynamic-filter", None, None, false),
                    self.dynamic_keywords.render(
                        "动态关键词过滤",
                        "隐藏标题、正文或转发原文包含任一关键词的动态",
                        &prefs.dynamics.filters.keywords,
                        cx,
                    ),
                ],
                cx,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_reflect_saved_rules_and_scopes() {
        let mut settings = Settings::default();
        let video = &mut settings.feed.filters;
        video.titles.push("直播".into());
        video.categories.push("音乐".into());
        video.min_views = 100;
        video.apply_to_related = false;
        video.exempt_followed = true;
        let (summary, tooltip) = Filter::Video.summary(&settings);
        assert_eq!(summary, "2 个关键词 · 1 项门槛");
        assert_eq!(tooltip.as_deref(), Some("2 个关键词 · 1 项门槛 · 已豁免关注 UP 主"));
        assert_eq!(Filter::Comments.summary(&settings).0, "未开启屏蔽");
        settings.comments.hide_commercial = true;
        settings.comments.mention_limit = 3;
        assert_eq!(Filter::Comments.summary(&settings).0, "已屏蔽带货 · @ 3 人及以上");
        settings.dynamics.filters.hidden_cards.clear();
        settings.dynamics.filters.hide_commercial = false;
        assert_eq!(Filter::Dynamics.summary(&settings).0, "附加卡片全部显示");
        settings
            .dynamics
            .filters
            .hidden_cards
            .insert(app_core::dynamics::AttachmentKind::Game);
        assert_eq!(Filter::Dynamics.summary(&settings).0, "隐藏 1 类附加卡片");
    }

    #[test]
    fn nested_controls_remain_searchable() {
        for (entry, query) in [
            (USERS, "uid"),
            (Filter::Video.title(), "点赞率"),
            (Filter::Video.title(), "分区屏蔽"),
            (Filter::Comments.title(), "复制视频简介"),
            (Filter::Dynamics.title(), "游戏推广"),
        ] {
            assert!(matches(Card::Filters, entry, query));
        }
        assert!(matches(Card::Comments, FOLD, "回复"));
        assert!(matches(Card::Comments, FOLD, "楼中楼"));
        assert!(matches(Card::Comments, DISPLAY, "番剧"));
    }
}
