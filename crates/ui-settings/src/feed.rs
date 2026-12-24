use ui_core::services::DataWork;
use gpui_kit::{
    Context, Div, Entity, Subscription, Window,
    base::input::InputState,
    component::{ActiveTheme},
    prelude::*,
    rems,
};
use crate::{
    SettingsView,
    preferences::feed::{FilterField as Field, Filters},
    ui::settings::{SettingRow, hint, inset_input},
    settings_input,
};
use super::{
    controls::{commit_input, editor_row, numeric_input},
    keywords::PreferenceKeywords,
};

pub(crate) struct FeedSettings {
    titles: PreferenceKeywords,
    categories: PreferenceKeywords,
    fields: [Entity<InputState>; Field::ALL.len()],
    errors: [Option<String>; Field::ALL.len()],
    _events: [Subscription; Field::ALL.len()],
}

const TITLES: &str = "标题关键词";
const CATEGORIES: &str = "分区关键词";

impl FeedSettings {
    pub(super) fn matches(query: &str) -> bool {
        [TITLES, CATEGORIES, "分区屏蔽", "屏蔽分区", "分类"]
            .into_iter()
            .chain(Field::ALL.map(Field::label))
            .any(|label| label.contains(query))
            || "标题正则表达式".contains(query)
    }

    pub fn new(filters: &Filters, window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let titles = PreferenceKeywords::new(|s| &mut s.feed.filters.titles, window, cx);
        let categories = PreferenceKeywords::new(|s| &mut s.feed.filters.categories, window, cx);
        let fields = Field::ALL
            .map(|field| settings_input(&field.saved(filters), field.placeholder(), false, window, cx));
        let events = Field::ALL.map(|field| {
            commit_input(
                &fields[field as usize],
                window,
                cx,
                move |view| view.feed_settings.errors[field as usize] = None,
                move |view, window, cx| view.commit_filter(field, window, cx),
            )
        });
        Self {
            titles,
            categories,
            fields,
            errors: Default::default(),
            _events: events,
        }
    }
}

impl SettingsView {
    fn commit_filter(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        if DataWork::busy(cx) {
            return;
        }
        let input = self.feed_settings.fields[field as usize].read(cx).value();
        let value = input.trim();
        let saved = field.saved(&self.settings.feed.filters);
        let result = (|| {
            if value == saved {
                return Ok(());
            }
            let change = field.parse(value)?;
            self.try_edit_settings(window, cx, |s| change.apply(&mut s.feed.filters))
        })();
        self.feed_settings.errors[field as usize] = result.err();
        cx.notify();
    }

    pub(super) fn feed_filter_rows(&self, cx: &Context<Self>) -> Vec<Div> {
        let draft = &self.feed_settings;
        let filters = &self.settings.feed.filters;
        let busy = DataWork::busy(cx);
        let pattern = Field::Pattern;
        let mut rows = vec![
            editor_row(
                TITLES,
                "",
                draft.titles.render(TITLES, &filters.titles, self.content_scale(), cx),
                None,
                cx,
            ),
            editor_row(
                CATEGORIES,
                "匹配列表返回的一级分区、子分区和旧版分区名。部分推荐来源不提供分区，这些视频会跳过此规则。",
                draft
                    .categories
                    .render(CATEGORIES, &filters.categories, self.content_scale(), cx),
                None,
                cx,
            ),
            editor_row(
                pattern.label(),
                "用正则表达式匹配视频标题。匹配的内容会被过滤，留空关闭。",
                inset_input(&draft.fields[pattern as usize], cx)
                    .accessibility_id(pattern.label())
                    .disabled(busy)
                    .w_full(),
                draft.errors[pattern as usize].as_deref(),
                cx,
            ),
        ];
        rows.extend(Field::THRESHOLDS.map(|(field, unit)| {
            let input = numeric_input(&draft.fields[field as usize], unit, cx)
                .accessibility_id(field.label())
                .disabled(busy)
                .w(rems(9.));
            SettingRow::new(field.label(), input)
                .status(
                    draft.errors[field as usize]
                        .as_ref()
                        .map(|e| hint(e.clone(), cx).text_color(cx.theme().danger).into_any_element()),
                )
                .render(cx)
        }));
        rows
    }
}
