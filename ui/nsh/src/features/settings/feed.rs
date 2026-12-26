use super::*;
use crate::{
    picker::{Choice, Picker, Prompt, filter_dialog},
    tokens,
};
use app_core::feed::preferences::{FeedPrefs, FilterField};
use mobile_client::blocks::Scope;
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
    const ALL: [Self; 13] = [
        Self::Source,
        Self::Keep,
        Self::Text(TextField::Titles),
        Self::Text(TextField::Rule(FilterField::Pattern)),
        Self::Text(TextField::Owners),
        Self::Text(TextField::Rule(FilterField::OwnerPattern)),
        Self::Text(TextField::Categories),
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
                    TextField::Owners => format!("{} 个", f.owners.len()),
                    TextField::Categories => format!("{} 个", f.categories.len()),
                    TextField::Rule(FilterField::Pattern | FilterField::OwnerPattern) => {
                        if saved.is_empty() {
                            "关闭"
                        } else {
                            "已设置"
                        }
                        .into()
                    }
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
        TextField::Titles => "逗号分隔，留空清除。",
        TextField::Owners => "逗号分隔，忽略大小写。无 UP 主信息的卡片跳过，留空清除。",
        TextField::Categories => "仅 App 推荐、热门和榜单。逗号分隔，留空清除。",
        TextField::Rule(FilterField::Pattern | FilterField::OwnerPattern) => {
            "忽略大小写，留空关闭。"
        }
        TextField::Rule(FilterField::Duration) => "推荐和相关视频的最短时长，单位为秒。留空不限。",
        TextField::Rule(FilterField::Views) => "保留无播放数据的内容，留空不限。",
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
    Loading(usize),
    Retry(usize),
    Hidden(usize),
    Restore(usize, usize),
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    shell: Shell,
    picker: Picker,
    owner: Owner,
    step: Stored<Step>,
    standalone: Stored<Option<Scope>>,
    page: Stored<NonZeroU64>,
    more: Stored<bool>,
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
            standalone: stored(None),
            page: stored(NonZeroU64::MIN),
            more: stored(false),
            creators: stored(Vec::new()),
            field: signal(None),
            draft: signal(String::new()),
            input: element_ref(),
            busy: signal(false),
            error: signal(None),
            task: Task::new(),
        }
    }

    pub(super) fn show_hidden(self, scope: Scope) {
        self.standalone.replace(Some(scope));
        self.load_hidden(0, NonZeroU64::MIN);
    }

    pub(super) fn drop_platform(self) -> bool {
        if !matches!(self.standalone.get(), Some(Scope::Platform(_))) {
            return false;
        }
        self.task.cancel();
        self.standalone.replace(None);
        self.creators.with(Vec::clear);
        self.busy.set(false);
        self.error.set(None);
        true
    }

    pub(super) fn show(self, focus: usize) {
        self.standalone.replace(None);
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

    fn scope(self) -> Scope {
        self.standalone.get().unwrap_or(Scope::Local)
    }

    fn load_hidden(self, origin: usize, page: NonZeroU64) {
        let scope = self.scope();
        let title = blocks::kind(scope).info(false).1;
        self.step.replace(Step::Loading(origin));
        self.page.replace(page);
        self.creators.with(Vec::clear);
        self.error.set(None);
        self.picker
            .set(title, vec![Choice::new("正在读取…", "", false)], None);
        self.shell.load(
            self.task,
            Priority::Interactive,
            move |app| scope.list(app, page),
            move |result| match result {
                Ok(list) => {
                    self.creators.replace(list.rows);
                    self.more.replace(list.more);
                    self.hidden_list(origin, 0);
                }
                Err(_) => {
                    self.step.replace(Step::Retry(origin));
                    self.picker.set(
                        title,
                        vec![Choice::new("未能读取名单", "重试", false)],
                        None,
                    );
                }
            },
        );
    }

    fn hidden_list(self, origin: usize, focus: usize) {
        self.step.replace(Step::Hidden(origin));
        self.error.set(None);
        let mut items: Vec<_> = self.creators.with(|v| {
            v.iter()
                .map(|(uid, label)| {
                    let detail = if matches!(self.scope(), Scope::Platform(_)) {
                        format!("UID {uid}")
                    } else {
                        "解除屏蔽".to_owned()
                    };
                    Choice::new(label, detail, false)
                })
                .collect()
        });
        let count = items.len();
        let page = self.page.get();
        if self.more.get() {
            items.push(Choice::new("下一页", "", false));
        }
        if page > NonZeroU64::MIN {
            items.push(Choice::new("上一页", "", false));
        }
        if items.is_empty() {
            items.push(Choice::new("名单为空", "返回", false));
        }
        let scope = self.scope();
        let label = blocks::kind(scope).info(false).1;
        let title = if matches!(scope, Scope::Platform(_)) {
            format!("{label} · 第 {page} 页")
        } else {
            format!("{label} · {count} 人")
        };
        self.picker.set(title, items, Some(focus));
    }

    fn restore(self, origin: usize, index: usize) {
        let Some(uid) = self.creators.with(|v| v.get(index).map(|(uid, _)| *uid)) else {
            self.hidden_list(origin, index);
            return;
        };
        self.busy.set(true);
        let scope = self.scope();
        let change = crate::library::CreatorChange {
            scope,
            uid,
            hidden: false,
        };
        self.shell
            .change_block(self.owner, change, None, move |result| {
                if self.scope() != scope {
                    return;
                }
                self.busy.set(false);
                match result {
                    Ok(()) if matches!(scope, Scope::Platform(_)) => {
                        let page = self.page.get();
                        let single = self.creators.with(|users| users.len() == 1);
                        let previous = NonZeroU64::new(page.get() - 1);
                        self.load_hidden(
                            origin,
                            previous
                                .filter(|_| single && !self.more.get())
                                .unwrap_or(page),
                        );
                    }
                    Ok(()) => {
                        self.creators.with(|v| v.retain(|(key, _)| *key != uid));
                        self.hidden_list(origin, index);
                    }
                    Err(_) => self.error.set(Some("未能解除屏蔽，请重试")),
                }
            });
    }

    fn select(self, index: usize, close: impl Fn()) {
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
            Step::Loading(_) => return,
            Step::Retry(origin) => return self.load_hidden(origin, self.page.get()),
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
                            match self.scope() {
                                Scope::Local => Choice::new("解除本机屏蔽", "恢复显示", false),
                                Scope::Search => {
                                    Choice::new("解除搜索屏蔽", "仅在搜索中恢复", false)
                                }
                                Scope::Platform(_) => {
                                    Choice::new("移出平台黑名单", "同步到其他设备", false)
                                }
                            },
                        ],
                        Some(0),
                    );
                } else {
                    let page = self.page.get();
                    let count = self.creators.with(|items| items.len());
                    if index == count
                        && self.more.get()
                        && let Some(next) = page.checked_add(1)
                    {
                        self.load_hidden(origin, next);
                    } else if let Some(previous) = NonZeroU64::new(page.get() - 1) {
                        self.load_hidden(origin, previous);
                    } else {
                        self.back(close);
                    }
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
            Entry::Hidden => self.load_hidden(index, NonZeroU64::MIN),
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
                Step::Loading(origin) | Step::Retry(origin) | Step::Hidden(origin) => {
                    self.task.cancel();
                    self.creators.with(Vec::clear);
                    if self.standalone.replace(None).is_some() {
                        close()
                    } else {
                        self.show(origin)
                    }
                }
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
                .key(key, || self.back(&close), |i| self.select(i, &close));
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
                    .view(back, move |i| self.select(i, close))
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
                        .bg(tokens::CHROME)
                        .border_1()
                        .border_color(tokens::hairline)
                        .p(px(tokens::space::MD))
                        .child(label(message, 15., tokens::INK)),
                )
            }))
    }
}

pub(crate) fn page(shell: Shell, close: impl Fn() + Copy + 'static) -> View {
    let panel = Panel::new(shell);
    panel.show(0);
    on_host_event("giligili.key", move |event| {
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
