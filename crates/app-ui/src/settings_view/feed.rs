use gpui_kit::{
    Context, Div, Entity, FontWeight, SharedString, Subscription, Window,
    base::input::{InputEvent, InputState},
    component::{Disableable, Sizable, button::Button},
    div,
    prelude::*,
    px, rgb,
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
    _events: [Subscription; Field::ALL.len()],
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
        let events = fields.each_ref().map(|input| {
            cx.subscribe(input, |view, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    view.feed_settings.validation = None;
                    cx.notify();
                }
            })
        });
        Self {
            fields,
            validation: None,
            _events: events,
        }
    }

    fn value(&self, field: Field, cx: &Context<MainView>) -> SharedString {
        self.fields[field as usize].read(cx).value()
    }

    fn integer(&self, field: Field, cx: &Context<MainView>) -> Result<u64, String> {
        let input = self.value(field, cx);
        let input = input.trim();
        if input.is_empty() {
            return Ok(0);
        }
        input
            .parse::<u64>()
            .map_err(|_| format!("{}需要输入非负整数。", field.presentation().0))
    }

    fn changed(&self, saved: &Filters, cx: &Context<MainView>) -> bool {
        parse_keywords(&self.value(Field::Title, cx)) != saved.titles
            || self.value(Field::Pattern, cx).trim()
                != saved
                    .title_pattern
                    .as_ref()
                    .map_or("", TitlePattern::as_str)
            || parse_keywords(&self.value(Field::Category, cx)) != saved.categories
            || self.integer(Field::Duration, cx) != Ok(saved.min_seconds)
            || self.integer(Field::Views, cx) != Ok(saved.min_views)
            || self.integer(Field::Likes, cx) != Ok(u64::from(saved.min_like_percent))
    }

    fn filters(&self, before: &Filters, cx: &Context<MainView>) -> Result<Filters, String> {
        let pattern = self.value(Field::Pattern, cx);
        let pattern = pattern.trim();
        let title_pattern = if pattern.is_empty() {
            None
        } else {
            Some(
                TitlePattern::try_from(pattern.to_owned())
                    .map_err(|error| format!("标题正则表达式无效。{error}"))?,
            )
        };
        let likes = self.integer(Field::Likes, cx)?;
        if likes > 100 {
            return Err("最低点赞率应在 0 至 100 之间。".into());
        }
        Ok(Filters {
            titles: parse_keywords(&self.value(Field::Title, cx)),
            title_pattern,
            categories: parse_keywords(&self.value(Field::Category, cx)),
            min_seconds: self.integer(Field::Duration, cx)?,
            min_views: self.integer(Field::Views, cx)?,
            min_like_percent: likes as u8,
            exempt_followed: before.exempt_followed,
            apply_to_related: before.apply_to_related,
        })
    }
}

impl MainView {
    pub(super) fn feed_filter_controls(
        &self,
        row_width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let columns = if row_width < 400. { 1 } else { 2 };
        let field_control = |&field: &Field| {
            let (label, scope, _) = field.presentation();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w_0()
                .flex_1()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label))
                .child(div().text_xs().text_color(rgb(palette.muted)).child(scope))
                .child(
                    super::inset_input(&self.feed_settings.fields[field as usize], cx)
                        .accessibility_id(label)
                        .cleanable(true),
                )
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(Field::ALL.chunks(columns).map(|fields| {
                div()
                    .flex()
                    .gap(px(24. * scale))
                    .children(fields.iter().map(field_control))
            }))
            .children(self.feed_settings.validation.as_ref().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.accent))
                    .child(error.clone())
            }))
            .child(
                div().flex().justify_end().child(
                    Button::new("save-feed-filters")
                        .outline()
                        .small()
                        .label("应用过滤规则")
                        .disabled(
                            super::DataSettings::busy(cx)
                                || !self.feed_settings.changed(&self.settings.feed.filters, cx),
                        )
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
    }
}
