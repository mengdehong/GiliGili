use gpui_kit::{
    Context, Div, Entity, FontWeight, Window,
    base::input::InputState,
    component::{
        button::{Button, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    rems, rgb,
};

use crate::{
    MainView,
    preferences::{
        feed::{Filters, TitlePattern},
        parse_keywords,
    },
    ui::Palette,
};

#[derive(Clone, Copy)]
enum Field {
    Title,
    Pattern,
    Category,
    Duration,
    Views,
    Likes,
}

impl Field {
    const ALL: [Self; 6] = [
        Self::Title,
        Self::Pattern,
        Self::Category,
        Self::Duration,
        Self::Views,
        Self::Likes,
    ];

    fn presentation(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Title => (
                "标题关键词",
                "推荐、热门、分区、相关视频",
                "关键词用逗号分隔",
            ),
            Self::Pattern => (
                "标题正则表达式",
                "推荐、热门、分区、相关视频",
                "留空时关闭正则过滤",
            ),
            Self::Category => ("分区关键词", "App 推荐、热门、分区", "关键词用逗号分隔"),
            Self::Duration => ("最短时长（秒）", "推荐、相关视频", "0 表示不限"),
            Self::Views => ("最低播放量", "推荐、热门、分区、相关视频", "0 表示不限"),
            Self::Likes => ("最低点赞率（%）", "Web 和桌面推荐、热门、分区", "0 至 100"),
        }
    }

    fn saved(self, filters: &Filters) -> String {
        match self {
            Self::Title => filters.titles.join("，"),
            Self::Pattern => filters
                .title_pattern
                .as_ref()
                .map(|pattern| pattern.as_str().to_owned())
                .unwrap_or_default(),
            Self::Category => filters.categories.join("，"),
            Self::Duration => filters.min_seconds.to_string(),
            Self::Views => filters.min_views.to_string(),
            Self::Likes => filters.min_like_percent.to_string(),
        }
    }
}

pub(crate) struct FeedSettings {
    fields: [Entity<InputState>; Field::ALL.len()],
    validation: Option<String>,
}

impl FeedSettings {
    pub fn new(filters: &Filters, window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let fields = Field::ALL.map(|field| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(field.presentation().2);
                input.set_value(field.saved(filters), window, cx);
                input
            })
        });
        Self {
            fields,
            validation: None,
        }
    }

    fn filters(&self, before: &Filters, cx: &Context<MainView>) -> Result<Filters, String> {
        let value = |field: Field| {
            self.fields[field as usize]
                .read(cx)
                .value()
                .trim()
                .to_owned()
        };
        let integer = |field: Field| {
            let input = value(field);
            if input.is_empty() {
                return Ok(0);
            }
            input
                .parse::<u64>()
                .map_err(|_| format!("{}需要输入非负整数。", field.presentation().0))
        };
        let pattern = value(Field::Pattern);
        let title_pattern = if pattern.is_empty() {
            None
        } else {
            Some(
                TitlePattern::try_from(pattern)
                    .map_err(|error| format!("标题正则表达式无效。{error}"))?,
            )
        };
        let likes = integer(Field::Likes)?;
        if likes > 100 {
            return Err("最低点赞率应在 0 至 100 之间。".into());
        }
        Ok(Filters {
            titles: parse_keywords(&value(Field::Title)),
            title_pattern,
            categories: parse_keywords(&value(Field::Category)),
            min_seconds: integer(Field::Duration)?,
            min_views: integer(Field::Views)?,
            min_like_percent: likes as u8,
            exempt_followed: before.exempt_followed,
            apply_to_related: before.apply_to_related,
        })
    }
}

impl MainView {
    pub(super) fn feed_filter_controls(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let controls = Field::ALL.map(|field| {
            let (label, scope, _) = field.presentation();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w(rems(12.))
                .flex_1()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label))
                .child(div().text_xs().text_color(rgb(palette.muted)).child(scope))
                .child(
                    Input::new(&self.feed_settings.fields[field as usize])
                        .accessibility_id(label)
                        .cleanable(true),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().flex_wrap().gap_3().children(controls))
            .child(
                div().flex().flex_wrap().gap_2().child(
                    Button::new("save-feed-filters")
                        .primary()
                        .label("应用过滤规则")
                        .on_click(cx.listener(|view, _, window, cx| {
                            match view.feed_settings.filters(&view.settings.feed.filters, cx) {
                                Ok(filters) => {
                                    view.feed_settings.validation = None;
                                    view.edit_settings(window, cx, |settings| {
                                        settings.feed.filters = filters
                                    });
                                }
                                Err(error) => {
                                    view.feed_settings.validation = Some(error);
                                    cx.notify();
                                }
                            }
                        })),
                ),
            )
            .children(self.feed_settings.validation.as_ref().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.accent))
                    .child(error.clone())
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        Button::new("followed-filter-exempt")
                            .label("首页推荐中的已关注 UP 主豁免")
                            .toggled(self.settings.feed.filters.exempt_followed)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.edit_settings(window, cx, |settings| {
                                    settings.feed.filters.exempt_followed =
                                        !settings.feed.filters.exempt_followed;
                                })
                            })),
                    )
                    .child(
                        Button::new("filter-related")
                            .label("同时过滤详情页相关视频")
                            .toggled(self.settings.feed.filters.apply_to_related)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.edit_settings(window, cx, |settings| {
                                    settings.feed.filters.apply_to_related =
                                        !settings.feed.filters.apply_to_related;
                                })
                            })),
                    ),
            )
    }
}
