use ui_core::services::DataWork;
use gpui_kit::{Context, Div, Window};
use crate::{
    SettingsView,
    host::{self, Draft},
    preferences::feed::{FilterField as Field, Filters},
    keywords::PreferenceKeywords,
};
use ui_nsh_widgets::settings::{Edit, Editor, FieldKind};

pub(crate) struct FeedSettings {
    titles: PreferenceKeywords,
    categories: PreferenceKeywords,
    fields: [Draft; Field::ALL.len()],
    errors: [Option<String>; Field::ALL.len()],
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

    pub fn new(filters: &Filters) -> Self {
        Self {
            titles: PreferenceKeywords::new(|s| &mut s.feed.filters.titles),
            categories: PreferenceKeywords::new(|s| &mut s.feed.filters.categories),
            fields: Field::ALL.map(|f| Draft::new(f.saved(filters))),
            errors: Default::default(),
        }
    }
}

impl SettingsView {
    fn commit_filter(&mut self, field: Field, input: &str, window: &mut Window, cx: &mut Context<Self>) {
        if DataWork::busy(cx) {
            return;
        }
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
        let categories_help =
            "匹配列表返回的一级分区、子分区和旧版分区名。部分推荐来源不提供分区，这些视频会跳过此规则。";
        let mut rows = vec![
            draft.titles.render(TITLES, "", &filters.titles, cx),
            draft
                .categories
                .render(CATEGORIES, categories_help, &filters.categories, cx),
        ];
        rows.extend(Field::ALL.map(|field| {
            let (kind, help) =
                if let Some((_, unit)) = Field::THRESHOLDS.iter().find(|(f, _)| *f == field) {
                    (FieldKind::Number(unit), "")
                } else {
                    (FieldKind::Regex, "用正则表达式匹配视频标题。匹配的内容会被过滤，留空关闭。")
                };
            let editor = Editor {
                title: field.label(),
                placeholder: field.placeholder(),
                help,
                enabled: !busy,
                kind,
                error: draft.errors[field as usize].clone(),
            };
            host::editor(editor, &draft.fields[field as usize], cx, move |view, event, window, cx| {
                if let Edit::Submit(text) = event {
                    view.commit_filter(field, &text, window, cx);
                }
            })
        }));
        rows
    }
}
