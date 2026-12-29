use gpui_kit::{
    AnyElement, Context, Div, FontWeight, Rems, SharedString, Stateful,
    component::searchable_list::SearchableListItem, div, prelude::*, relative,
};
use crate::{
    Card, SettingsView, SettingsDetail, SettingsEvent, Settings, FeedSettings, dynamics,
    controls::{multi_select, toggle_segment},
    ui::{
        self, Palette,
        settings::{
            Entry, detail_entry, section, SECTION_GAP, SettingRow, SettingsChoice, RowLayout, hint,
        },
    },
};

pub(super) const DISPLAY: &str = "显示评论区";
pub(super) const INFO: &str = "评论信息";
pub(super) const FOLD: &str = "评论折叠";
const FIELD_GAP: f32 = 12.;
const WIDTH: f32 = 320.;
pub(super) const CONTROL_WIDTH: Rems = ui::rem(WIDTH);
pub(super) const HALF_WIDTH: Rems = ui::rem((WIDTH - FIELD_GAP) / 2.);
const LINE_PRESETS: [u16; 3] = [3, 6, 10];
const DEPTH_PRESETS: [u16; 3] = [1, 2, 3];
const USERS: &str = "用户黑名单";

#[derive(Clone, PartialEq)]
struct FoldChoice {
    label: &'static str,
    unit: &'static str,
    value: u16,
}

impl SearchableListItem for FoldChoice {
    type Value = u16;

    fn title(&self) -> SharedString {
        if self.value == 0 {
            "不折叠".into()
        } else {
            format!("{} {}", self.value, self.unit).into()
        }
    }

    fn value(&self) -> &u16 {
        &self.value
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(ui::rem(12.))
                .child(div().opacity(0.8).child(self.label))
                .child(
                    div()
                        .font_features(ui::tabular_numbers())
                        .font_weight(FontWeight::MEDIUM)
                        .child(self.title()),
                )
                .into_any_element(),
        )
    }
}

fn fold_values(presets: [u16; 3], current: u16) -> impl Iterator<Item = u16> {
    let custom = (current != 0 && !presets.contains(&current)).then_some(current);
    presets.into_iter().chain(custom).chain([0])
}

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
            Self::Video => {
                let f = &settings.feed.filters;
                f.titles.len() + f.owners.len() + f.categories.len()
            }
            Self::Comments => settings.comments.keywords.len(),
            Self::Dynamics => settings.dynamics.filters.keywords.len(),
        };
        if count > 0 {
            parts.push(format!("{count} 个关键词"));
        }
        match self {
            Self::Video => {
                let f = &settings.feed.filters;
                match (f.title_pattern.is_some(), f.owner_pattern.is_some()) {
                    (true, true) => parts.push("2 条正则".into()),
                    (true, false) => parts.push("标题正则".into()),
                    (false, true) => parts.push("UP 主名正则".into()),
                    (false, false) => {}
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
        (Card::Comments, FOLD) => {
            &["长评论折叠行数", "评论线程折叠深度", "回复折叠层数", "楼中楼", "不折叠"]
        }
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
    pub(super) fn comment_choices(&self, palette: Palette, cx: &Context<Self>) -> [Div; 2] {
        let prefs = &self.settings.comments;
        let segment = |title: &'static str, label, enabled, field: fn(&mut Settings) -> &mut bool| {
            toggle_segment(title, label, title, enabled, palette, cx)
                .flex_1()
                .px(ui::rem(2.))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.edit_settings(window, cx, |s| {
                        let value = field(s);
                        *value = !*value;
                    });
                }))
        };
        let sections = [
            segment("显示视频评论区", "视频", prefs.show_video, |s| {
                &mut s.comments.show_video
            }),
            segment("显示番剧评论区", "番剧", prefs.show_bangumi, |s| {
                &mut s.comments.show_bangumi
            }),
        ];
        let info = [
            segment("显示评论 IP 属地", "IP 属地", prefs.show_ip_location, |s| {
                &mut s.comments.show_ip_location
            }),
            segment("显示大会员", "大会员", prefs.show_vip, |s| &mut s.comments.show_vip),
            segment("显示用户等级", "用户等级", prefs.show_level, |s| {
                &mut s.comments.show_level
            }),
            segment("显示 UP 主点赞", "UP 主点赞", prefs.show_author_liked, |s| {
                &mut s.comments.show_author_liked
            }),
        ];
        [
            multi_select(sections, cx).w(HALF_WIDTH),
            multi_select(info, cx).w(CONTROL_WIDTH),
        ]
    }

    pub(super) fn comment_folding(&self, cx: &Context<Self>) -> Div {
        let picker = |label: &'static str,
                      unit: &'static str,
                      presets,
                      current,
                      field: fn(&mut Settings) -> &mut u16| {
            let option = |value| FoldChoice { label, unit, value };
            div().flex_1().min_w_0().child(
                SettingsChoice::new(
                    label,
                    label,
                    fold_values(presets, current).map(option),
                    (current, option(current).title()),
                    move |view, next, window, cx| view.edit_settings(window, cx, |s| *field(s) = next),
                    cx,
                )
                .dropdown(relative(1.)),
            )
        };
        let prefs = &self.settings.comments;
        div()
            .flex()
            .w(CONTROL_WIDTH)
            .max_w_full()
            .gap(ui::rem(FIELD_GAP))
            .child(picker("长评论", "行", LINE_PRESETS, prefs.fold_lines, |s| {
                &mut s.comments.fold_lines
            }))
            .child(picker("回复", "层", DEPTH_PRESETS, prefs.fold_depth, |s| {
                &mut s.comments.fold_depth
            }))
    }

    pub(super) fn filter_entries(
        &self,
        matches: impl Fn(Card, &str) -> bool,
        cx: &Context<Self>,
    ) -> Vec<(Card, Stateful<Div>)> {
        let mut entries = Vec::new();
        if matches(Card::Filters, USERS) {
            let summary = hint(self.search_settings.blacklist_summary(), cx).truncate();
            let entry = detail_entry(USERS, summary, Entry::Page)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenBlacklist)));
            entries.push((Card::Filters, div().id(USERS).child(entry)));
        }
        for filter in [Filter::Video, Filter::Comments, Filter::Dynamics] {
            let title = filter.title();
            if !matches(Card::Filters, title) {
                continue;
            }
            let (summary, tooltip) = filter.summary(&self.settings);
            let entry = SettingsDetail::Filter(filter)
                .entry(hint(summary, cx).truncate(), cx)
                .when_some(tooltip, |entry, text| entry.tooltip(text));
            entries.push((Card::Filters, div().id(title).child(entry)));
        }
        entries
    }

    pub(super) fn filter_controls(&self, filter: Filter, palette: Palette, cx: &Context<Self>) -> Div {
        let settings = &self.settings;
        let render = |title: &'static str, description: &'static str, control: AnyElement, layout| {
            SettingRow::new(title, control)
                .layout(layout)
                .help(description)
                .render(cx)
        };
        let row = |t, d, c| render(t, d, c, RowLayout::Inline);
        let group = |t, d, c| render(t, d, c, RowLayout::Editor);
        match filter {
            Filter::Video => div()
                .flex()
                .flex_col()
                .gap(SECTION_GAP)
                .child(section(
                    "过滤策略",
                    None,
                    [
                        row(
                            "已关注 UP 主豁免",
                            "仅对首页推荐生效，已关注 UP 主的视频不受过滤规则限制。",
                            self.settings_toggle(
                                "followed-filter-exempt",
                                "已关注 UP 主豁免",
                                settings.feed.filters.exempt_followed,
                                |settings| &mut settings.feed.filters.exempt_followed,
                                cx,
                            )
                            .into_any_element(),
                        ),
                        row(
                            "同时过滤详情页相关视频",
                            "默认过滤推荐、热门与分区",
                            self.settings_toggle(
                                "filter-related",
                                "同时过滤详情页相关视频",
                                settings.feed.filters.apply_to_related,
                                |settings| &mut settings.feed.filters.apply_to_related,
                                cx,
                            )
                            .into_any_element(),
                        ),
                    ],
                    cx,
                ))
                .child(section("过滤规则", None, self.feed_filter_rows(cx), cx)),
            Filter::Comments => section(
                "评论过滤规则",
                None,
                [
                    group(
                        "评论关键词过滤",
                        "",
                        self.comment_keywords
                            .render(
                                "comment-keywords",
                                &settings.comments.keywords,
                                self.content_scale(),
                                cx,
                            )
                            .into_any_element(),
                    ),
                    row(
                        "屏蔽带货评论",
                        "",
                        self.settings_toggle(
                            "hide-commercial-comments",
                            "屏蔽带货评论",
                            settings.comments.hide_commercial,
                            |settings| &mut settings.comments.hide_commercial,
                            cx,
                        )
                        .into_any_element(),
                    ),
                    row(
                        "屏蔽复制视频简介的评论",
                        "",
                        self.settings_toggle(
                            "hide-copied-description",
                            "屏蔽复制视频简介的评论",
                            settings.comments.hide_description,
                            |settings| &mut settings.comments.hide_description,
                            cx,
                        )
                        .into_any_element(),
                    ),
                    row(
                        "评论 @ 人数过滤",
                        "隐藏达到设置人数的评论，0 表示关闭",
                        Self::stepper(
                            "comment-mention-limit",
                            "评论 @ 人数过滤",
                            |settings| &mut settings.comments.mention_limit,
                            settings.comments.mention_limit,
                            (0, 30, 1),
                            " 人",
                            cx,
                        )
                        .into_any_element(),
                    ),
                    row(
                        "屏蔽只包含 @ 用户的评论",
                        "",
                        self.settings_toggle(
                            "hide-mention-only-comments",
                            "屏蔽只包含 @ 用户的评论",
                            settings.comments.hide_mentions_only,
                            |settings| &mut settings.comments.hide_mentions_only,
                            cx,
                        )
                        .into_any_element(),
                    ),
                ],
                cx,
            ),
            Filter::Dynamics => section(
                "动态过滤规则",
                None,
                [
                    row(
                        dynamics::COMMERCIAL,
                        dynamics::COMMERCIAL_HINT,
                        self.settings_toggle(
                            "hide-commercial-dynamics",
                            dynamics::COMMERCIAL,
                            settings.dynamics.filters.hide_commercial,
                            |settings| &mut settings.dynamics.filters.hide_commercial,
                            cx,
                        )
                        .into_any_element(),
                    ),
                    row(
                        dynamics::ATTACHMENTS,
                        dynamics::ATTACHMENTS_HINT,
                        self.hidden_card_types(palette, cx).into_any_element(),
                    ),
                    group(
                        "动态关键词过滤",
                        "隐藏标题、正文或转发原文包含任一关键词的动态",
                        self.dynamic_keywords
                            .render(
                                "dynamic-keywords",
                                &settings.dynamics.filters.keywords,
                                self.content_scale(),
                                cx,
                            )
                            .into_any_element(),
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
    fn folding_choices_keep_saved_values_without_duplicating_presets() {
        let saved = Settings::default().comments;
        assert_eq!(fold_values(LINE_PRESETS, saved.fold_lines).collect::<Vec<_>>(), [3, 6, 10, 0]);
        assert_eq!(fold_values(DEPTH_PRESETS, saved.fold_depth).collect::<Vec<_>>(), [1, 2, 3, 0]);
        assert_eq!(fold_values(LINE_PRESETS, 0).collect::<Vec<_>>(), [3, 6, 10, 0]);
        assert_eq!(fold_values(LINE_PRESETS, 7).collect::<Vec<_>>(), [3, 6, 10, 7, 0]);
        assert_eq!(fold_values(DEPTH_PRESETS, 30).collect::<Vec<_>>(), [1, 2, 3, 30, 0]);
    }

    #[test]
    fn summaries_reflect_saved_rules_and_scopes() {
        let mut settings = Settings::default();
        let video = &mut settings.feed.filters;
        video.titles.push("直播".into());
        video.owners.push("营销号".into());
        video.categories.push("音乐".into());
        video.owner_pattern = Some("说电影$".to_owned().try_into().unwrap());
        video.min_views = 100;
        video.apply_to_related = false;
        video.exempt_followed = true;
        let (summary, tooltip) = Filter::Video.summary(&settings);
        assert_eq!(summary, "3 个关键词 · UP 主名正则");
        assert_eq!(
            tooltip.as_deref(),
            Some("3 个关键词 · UP 主名正则 · 1 项门槛 · 已豁免关注 UP 主")
        );
        settings.feed.filters.title_pattern = Some("^测试".to_owned().try_into().unwrap());
        assert_eq!(Filter::Video.summary(&settings).0, "3 个关键词 · 2 条正则");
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
            (Filter::Video.title(), "用户名"),
            (Filter::Video.title(), "up 主名正则"),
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
