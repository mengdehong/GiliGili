use super::*;
use crate::{
    picker::{Choice, Picker, Prompt, filter_dialog},
    tokens,
};
use app_core::feed::preferences::{FeedPrefs, FilterField};
use mobile_client::preferences::feed::{Change, MAX_INPUT, TextField};
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    Source,
    Keep,
    Text(TextField),
    Exempt,
    Related,
    Hidden,
}

impl Entry {
    const ALL: [Self; 11] = [
        Self::Source,
        Self::Keep,
        Self::Text(TextField::Titles),
        Self::Text(TextField::Categories),
        Self::Text(TextField::Rule(FilterField::Pattern)),
        Self::Text(TextField::Rule(FilterField::Duration)),
        Self::Text(TextField::Rule(FilterField::Views)),
        Self::Text(TextField::Rule(FilterField::Likes)),
        Self::Exempt,
        Self::Related,
        Self::Hidden,
    ];

    fn row(self, prefs: &FeedPrefs) -> Choice {
        let f = &prefs.filters;
        match self {
            Self::Source => Choice::new("首页推荐来源", source_label(prefs), false),
            Self::Keep => Choice::toggle("刷新时保留推荐", prefs.keep_on_refresh),
            Self::Text(field) => {
                let saved = field.saved(prefs);
                let detail = match field {
                    TextField::Titles => format!("{} 个", f.titles.len()),
                    TextField::Categories => format!("{} 个", f.categories.len()),
                    TextField::Rule(FilterField::Pattern) => if saved.is_empty() {
                        "关闭"
                    } else {
                        "已设置"
                    }
                    .into(),
                    _ if saved.is_empty() => "不限".into(),
                    TextField::Rule(FilterField::Duration) => format!("{saved} 秒"),
                    TextField::Rule(FilterField::Views) => format!("{saved} 次"),
                    TextField::Rule(FilterField::Likes) => format!("{saved}%"),
                };
                Choice::new(field.label(), detail, false)
            }
            Self::Exempt => Choice::toggle("推荐豁免已关注 UP 主", f.exempt_followed),
            Self::Hidden => Choice::new("屏蔽的 UP 主", "本机名单", false),
            Self::Related => Choice::toggle("同时过滤相关视频", f.apply_to_related),
        }
    }
}

pub(super) fn detail(field: TextField, prefs: &FeedPrefs) -> String {
    Entry::Text(field).row(prefs).detail
}

pub(super) fn hint(field: TextField) -> &'static str {
    match field {
        TextField::Titles => "屏蔽含这些词的标题。逗号分隔，留空清除。",
        TextField::Categories => "仅 App 推荐、热门和榜单。逗号分隔，留空清除。",
        TextField::Rule(FilterField::Pattern) => "屏蔽匹配的标题，忽略大小写。留空关闭。",
        TextField::Rule(FilterField::Duration) => "推荐和相关视频的最短时长，单位为秒。留空不限。",
        TextField::Rule(FilterField::Views) => "最低播放次数。没有播放数据的内容保留，留空不限。",
        TextField::Rule(FilterField::Likes) => "最低点赞率 0 到 100，App 推荐及相关视频不适用。",
    }
}

pub(super) fn source_label(prefs: &FeedPrefs) -> &'static str {
    FeedPrefs::SOURCES
        .into_iter()
        .find(|(s, _)| *s == prefs.source)
        .map_or("自动", |(_, label)| label)
}

#[derive(Clone, Copy)]
enum Step {
    Main,
    Sources,
    Hidden(usize),
    Restore(usize, usize),
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    shell: Shell,
    picker: Picker,
    owner: Owner,
    step: Stored<Step>,
    standalone: Stored<bool>,
    creators: Stored<Vec<(NonZeroU64, String)>>,
    field: Signal<Option<TextField>>,
    draft: Signal<String>,
    input: ElementRef,
    busy: Signal<bool>,
    error: Signal<Option<&'static str>>,
    task: Task,
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            shell,
            picker: Picker::for_shell(shell),
            owner: Owner::current(),
            step: stored(Step::Main),
            standalone: stored(false),
            creators: stored(Vec::new()),
            field: signal(None),
            draft: signal(String::new()),
            input: element_ref(),
            busy: signal(false),
            error: signal(None),
            task: Task::new(),
        }
    }

    pub(super) fn show_hidden(self) {
        self.standalone.replace(true);
        self.step.replace(Step::Hidden(0));
        self.picker.set(
            "屏蔽的 UP 主",
            vec![Choice::new("正在读取…", "", false)],
            None,
        );
        self.error.set(None);
        self.load_hidden(0);
    }

    pub(super) fn show(self, focus: usize) {
        self.standalone.replace(false);
        self.step.replace(Step::Main);
        self.creators.with(Vec::clear);
        self.field.set(None);
        self.draft.set(String::new());
        self.error.set(None);
        let entries = self.shell.preferences.with_untracked(|p| {
            Entry::ALL
                .into_iter()
                .map(|entry| entry.row(&p.feed))
                .collect()
        });
        self.picker.set("首页推荐与过滤", entries, Some(focus));
    }

    fn source(self, prefs: &FeedPrefs) {
        let entries = FeedPrefs::SOURCES
            .into_iter()
            .map(|(source, label)| {
                Choice::new(
                    label,
                    match source {
                        None => "推荐账号有 App 凭据时使用 App 端，否则使用 Web 端",
                        Some(app_core::feed::Source::App) => "无 App 凭据时无法按账号推荐",
                        _ => "",
                    },
                    source == prefs.source,
                )
            })
            .collect();
        self.step.replace(Step::Sources);
        self.picker.set("首页推荐来源", entries, None);
    }

    fn save(self, change: Change, focus: usize) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let prefs = self.shell.preferences.with_untracked(|p| p.feed.clone());
        let client = self.shell.client.get();
        self.task.start(async move {
            let result = client.edit_feed(prefs, change).await;
            self.busy.set(false);
            match result {
                Ok(next) => {
                    self.shell.preferences.set(next);
                    if self.field.get_untracked().is_some() {
                        dismiss_keyboard();
                    }
                    self.show(focus);
                }
                Err(message) => self.error.set(Some(message)),
            }
        });
    }

    fn load_hidden(self, origin: usize) {
        self.busy.set(true);
        self.shell.load(
            self.task,
            Priority::Interactive,
            mobile_client::creator::blocked,
            move |result| {
                self.busy.set(false);
                match result {
                    Ok(labels) => {
                        self.creators.replace(labels.into_iter().collect());
                        self.hidden_list(origin, 0);
                    }
                    Err(_) => self.error.set(Some("未能读取本机屏蔽名单，请重试")),
                }
            },
        );
    }

    fn hidden_list(self, origin: usize, focus: usize) {
        self.step.replace(Step::Hidden(origin));
        self.error.set(None);
        let mut items: Vec<_> = self.creators.with(|v| {
            v.iter()
                .map(|(_, label)| Choice::new(label, "解除屏蔽", false))
                .collect()
        });
        let count = items.len();
        if items.is_empty() {
            items.push(Choice::new("暂时没有屏蔽的 UP 主", "返回", false));
        }
        self.picker
            .set(format!("本机屏蔽  ·  {count} 人"), items, Some(focus));
    }

    fn restore(self, origin: usize, index: usize) {
        let Some(uid) = self.creators.with(|v| v.get(index).map(|(uid, _)| *uid)) else {
            self.hidden_list(origin, index);
            return;
        };
        self.busy.set(true);
        self.shell.set_hidden(self.owner, uid, None, move |result| {
            self.busy.set(false);
            match result {
                Ok(()) => {
                    self.creators.with(|v| v.retain(|(key, _)| *key != uid));
                    self.hidden_list(origin, index);
                }
                Err(_) => self.error.set(Some("未能解除屏蔽，请重试")),
            }
        });
    }

    fn select(self, index: usize) {
        if self.busy.get_untracked() || self.field.get_untracked().is_some() {
            return;
        }
        match self.step.get() {
            Step::Sources => {
                if let Some((source, _)) = FeedPrefs::SOURCES.get(index) {
                    self.save(Change::Source(*source), 0);
                }
                return;
            }
            Step::Hidden(origin) => {
                if let Some(label) = self
                    .creators
                    .with(|v| v.get(index).map(|(_, label)| label.clone()))
                {
                    self.step.replace(Step::Restore(origin, index));
                    self.picker.set(
                        label,
                        vec![
                            Choice::new("取消", "", false),
                            Choice::new("解除本机屏蔽", "恢复显示", false),
                        ],
                        Some(0),
                    );
                } else if self.standalone.get() {
                    return;
                } else {
                    self.show(origin);
                }
                return;
            }
            Step::Restore(origin, row) => {
                if index == 1 {
                    self.restore(origin, row);
                } else {
                    self.hidden_list(origin, row);
                }
                return;
            }
            Step::Main => {}
        }
        let Some(&row) = Entry::ALL.get(index) else {
            return;
        };
        self.picker.focus.set(index);
        self.error.set(None);
        let prefs = self.shell.preferences.with_untracked(|p| p.feed.clone());
        match row {
            Entry::Source => self.source(&prefs),
            Entry::Hidden => self.load_hidden(index),
            Entry::Keep => self.save(Change::Keep(!prefs.keep_on_refresh), index),
            Entry::Exempt => self.save(Change::Exempt(!prefs.filters.exempt_followed), index),
            Entry::Related => self.save(Change::Related(!prefs.filters.apply_to_related), index),
            Entry::Text(field) => {
                self.draft.set(field.saved(&prefs));
                self.field.set(Some(field));
            }
        }
    }

    pub(super) fn back(self, close: impl Fn()) {
        if self.busy.get_untracked() {
            return;
        }
        if self.field.get_untracked().is_some() {
            self.field.set(None);
            self.draft.set(String::new());
            self.error.set(None);
            dismiss_keyboard();
        } else {
            self.error.set(None);
            match self.step.get() {
                Step::Sources => self.show(0),
                Step::Hidden(_) if self.standalone.get() => close(),
                Step::Hidden(origin) => self.show(origin),
                Step::Restore(origin, i) => self.hidden_list(origin, i),
                Step::Main => close(),
            }
        }
    }

    fn submit(self, field: TextField, text: &str) {
        self.save(
            Change::Text(field, text.to_owned()),
            self.picker.focus.get_untracked(),
        );
    }

    pub(super) fn key(self, key: &str, close: impl Fn()) {
        self.shell.note_key_event(key);
        if self.busy.get_untracked() {
            return;
        }
        if let Some(field) = self.field.get_untracked() {
            match key {
                "ok" if self.shell.fullscreen_input => self.input.focus(),
                "ok" | "down" => self.submit(field, &self.draft.get_untracked()),
                "back" => self.back(close),
                _ => {}
            }
        } else {
            self.picker
                .key(key, || self.back(&close), |i| self.select(i));
        }
    }

    pub(super) fn view(self, close: impl Fn() + Copy + 'static) -> View {
        let ctx = self.shell.ui_ctx;
        let back = move || self.back(close);
        view()
            .absolute()
            .inset_0()
            .test_id("feed-settings")
            .child(
                self.picker
                    .view(back, move |i| self.select(i))
                    .accessibility_elements_hidden(move || self.field.get().is_some()),
            )
            .child(dynamic(move || {
                self.field.get().map(|field| {
                    filter_dialog(
                        self.shell,
                        self.draft,
                        "feed-input",
                        Prompt::Save(field.label(), MAX_INPUT, self.input),
                        move || self.error.get().unwrap_or_else(|| hint(field)),
                        back,
                        move |value| self.submit(field, value),
                    )
                })
            }))
            .child(dynamic(move || {
                let message = self.error.get().filter(|_| self.field.get().is_none())?;
                Some(
                    view()
                        .absolute()
                        .top(move || px(ctx.get().overscan_padding().top + tokens::space::SM))
                        .left(move || px(ctx.get().overscan_padding().left + tokens::space::MD))
                        .rounded(px(tokens::radius::MD))
                        .bg(rgb(tokens::CHROME))
                        .border_1()
                        .border_color(tokens::hairline())
                        .p(px(tokens::space::MD))
                        .child(label(message, 15., tokens::INK)),
                )
            }))
    }
}

pub(crate) fn page(shell: Shell, close: impl Fn() + Copy + 'static) -> View {
    let panel = Panel::new(shell);
    panel.show(0);
    on_host_event("lab.key", move |event| {
        if lifecycle() != Lifecycle::Background
            && let Some(key) = event.as_str()
        {
            panel.key(key, close);
        }
    });
    on_back_press(move || {
        panel.back(close);
        true
    });
    panel.view(close)
}
