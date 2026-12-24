use super::*;
use crate::{
    picker::{Prompt, filter_dialog},
    sidebar::Sidebar,
};
use app_core::feed::preferences::FilterField;
use mobile_client::preferences::feed::{Change, MAX_INPUT, TextField};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Detail {
    Video,
    Navigation,
}

impl Detail {
    pub(super) fn info(self) -> (&'static str, &'static str) {
        match self {
            Self::Video => ("settings-feed", "视频过滤"),
            Self::Navigation => ("settings-navigation", "首页与导航"),
        }
    }

    pub(super) fn parent(self) -> Category {
        match self {
            Self::Video => Category::Content,
            Self::Navigation => Category::Appearance,
        }
    }

    pub(super) fn groups(self) -> &'static [Group] {
        use Setting::*;
        match self {
            Self::Video => &[
                ("过滤范围", &[Exempt, Related]),
                (
                    "屏蔽与门槛",
                    &[
                        Filter(TextField::Titles),
                        Filter(TextField::Categories),
                        Filter(TextField::Rule(FilterField::Pattern)),
                        Filter(TextField::Rule(FilterField::Duration)),
                        Filter(TextField::Rule(FilterField::Views)),
                        Filter(TextField::Rule(FilterField::Likes)),
                    ],
                ),
            ],
            Self::Navigation => &[
                (
                    "启动与导航",
                    &[
                        Navigation,
                        Order(navigation::Group::Tabs),
                        Order(navigation::Group::Rail),
                    ],
                ),
                (
                    "侧栏宽度",
                    &[
                        Width(Sidebar::Navigation),
                        Width(Sidebar::Detail),
                        Width(Sidebar::Fullscreen),
                    ],
                ),
            ],
        }
    }

    pub(super) fn summary(self, p: &Preferences) -> String {
        match self {
            Self::Navigation => p.navigation.home_start.label().into(),
            Self::Video => {
                let f = &p.feed.filters;
                let count =
                    f.titles.len() + f.categories.len() + usize::from(f.title_pattern.is_some());
                let limits = [f.min_views > 0, f.min_seconds > 0, f.min_like_percent > 0]
                    .into_iter()
                    .filter(|v| *v)
                    .count();
                match (count, limits) {
                    (0, 0) => "未设置规则".into(),
                    (0, _) => format!("{limits} 项门槛"),
                    (_, 0) => format!("{count} 条规则"),
                    _ => format!("{count} 条规则 · {limits} 项门槛"),
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TextEdit {
    pub(super) setting: Signal<Option<Setting>>,
    input: ElementRef,
    draft: Signal<String>,
    error: Signal<String>,
}

impl TextEdit {
    pub(super) fn new() -> Self {
        Self {
            setting: signal(None),
            input: element_ref(),
            draft: signal(String::new()),
            error: signal(String::new()),
        }
    }
}

impl Editor {
    pub(super) fn detail_header(self, page: Detail) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id(match page {
                Detail::Video => "feed-settings",
                Detail::Navigation => "navigation-settings",
            })
            .flex_none()
            .w_full()
            .flex_row()
            .items_center()
            .h(move || px(ctx.get().sheet_row_height()))
            .border_b_1()
            .border_b_color(tokens::hairline())
            .child(
                toolbar_button(
                    ctx,
                    BACK,
                    "返回上级设置",
                    move || self.focused(FocusArea::Parent),
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.leave_detail(page);
                    },
                )
                .test_id("settings-parent"),
            )
            .child(
                text(page.info().1)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens::INK)),
            )
    }

    pub(super) fn leave_detail(self, page: Detail) {
        if self.busy.get_untracked() {
            return;
        }
        let offset = self
            .origin
            .get()
            .filter(|(parent, _)| *parent == page.parent());
        self.select(page.parent());
        let row = Setting::More(page);
        self.focus_item(row);
        self.restore.start(async move {
            next_frame().await;
            if self.focus.get_untracked() != FocusArea::Item(row) {
                return;
            }
            if let Some((_, y)) = offset {
                self.list.scroll_to_offset(y, false);
            } else {
                self.highlight.set(Some(row));
            }
        });
    }

    pub(super) fn edit_text(self, setting: Setting) {
        let draft = self
            .shell
            .preferences
            .with_untracked(|prefs| match setting {
                Setting::Filter(field) => field.saved(&prefs.feed),
                _ => String::new(),
            });
        self.text.draft.set(draft);
        self.text.error.set(String::new());
        self.text.setting.set(Some(setting));
    }

    pub(super) fn close_text(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.text.input.blur();
        dismiss_keyboard();
        self.text.setting.set(None);
        self.text.draft.set(String::new());
        self.text.error.set(String::new());
    }

    fn submit(self, setting: Setting, value: &str) {
        if self.busy.get_untracked() {
            return;
        }
        let client = self.shell.client.get();
        let prefs = self.shell.preferences.get_untracked();
        let value = value.to_owned();
        if let Setting::Filter(field) = setting {
            self.busy.set(true);
            self.save.start(async move {
                let result = client
                    .edit_feed(prefs.feed, Change::Text(field, value))
                    .await;
                self.busy.set(false);
                match result {
                    Ok(next) => {
                        self.shell.preferences.set(next);
                        self.close_text();
                        self.message.set("已保存".into());
                    }
                    Err(error) => self.text.error.set(error.into()),
                }
            })
        }
    }

    pub(super) fn text_key(self, setting: Setting, key: &str) {
        match key {
            "back" => self.close_text(),
            "ok" if self.shell.fullscreen_input => self.text.input.focus(),
            "ok" | "down" => self.submit(setting, &self.text.draft.get_untracked()),
            _ => {}
        }
    }

    pub(super) fn text_dialog(self, setting: Setting) -> View {
        let (id, hint, limit) = match setting {
            Setting::Filter(field) => ("feed-input", feed::hint(field), MAX_INPUT),
            _ => ("settings-input", "", MAX_INPUT),
        };
        filter_dialog(
            self.shell,
            self.text.draft,
            id,
            Prompt::Save(setting.title(), limit, self.text.input),
            move || {
                let error = self.text.error.get();
                if self.busy.get() {
                    "正在保存…".to_owned()
                } else if error.is_empty() {
                    hint.to_owned()
                } else {
                    error
                }
            },
            move || self.close_text(),
            move |v| self.submit(setting, v),
        )
    }
}
