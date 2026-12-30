mod large_screen;
mod navigation;
mod panel;
mod words;

use super::feed::PageRail;
use super::*;
use crate::{
    kit::{
        controls::icon_button,
        search::{field_action, search_field, search_surface},
        sheet::{confirmation_dialog, confirmation_key},
    },
    tokens::{self, ControlContext, ControlScale, TypeScale},
};
use navigation::{Item, Tab, step};
use nsh_client::{
    catalog,
    search::{Destination, Query},
};
use words::Words;

#[derive(Default)]
pub(crate) struct Cache {
    default: Option<Recent<Option<app_core::search::SearchDefault>>>,
    directory: [Option<Recent<Vec<String>>>; 2],
}

#[derive(Clone, Copy)]
struct Search {
    shell: Shell,
    scope: Scope,
    sidebar: Option<PageRail>,
    embedded: bool,
    input: ElementRef,
    expanded: Signal<bool>,
    paste: Task,
    term: Signal<String>,
    history: Signal<Vec<String>>,
    words: Words,
    tabs: Stored<Vec<Tab>>,
    default_word: Signal<Option<app_core::search::SearchDefault>>,
    default_request: Task,
    focused: Signal<Item>,
    pending: Signal<bool>,
    listening: Signal<bool>,
    recording_open: Signal<bool>,
    confirm: Signal<bool>,
    delete: Signal<bool>,
    error: Signal<String>,
    request: Task,
    voice_request: Task,
    read: Task,
}

#[derive(Clone, Copy)]
pub(super) enum Area {
    Live,
    Topics,
    Creator,
    Library,
}

pub(super) enum Selection {
    Link(nsh_client::incoming::Incoming),
    Content(Destination),
    Topics(String),
}

type GlobalResult = Stored<Box<dyn Fn(Option<Selection>)>>;
type LocalResult = Stored<Box<dyn Fn(Option<&str>)>>;

#[derive(Clone, Copy)]
enum Scope {
    Global(Stored<Query>, GlobalResult),
    Within(Area, LocalResult),
}

pub(super) fn global(
    shell: Shell,
    query: Query,
    sidebar: Option<PageRail>,
    finish: impl Fn(Option<Selection>) + 'static,
) -> View {
    let initial = query.term.clone();
    page(
        shell,
        Scope::Global(stored(query), stored(Box::new(finish))),
        initial,
        sidebar,
        false,
        None,
    )
}

pub(super) fn global_embedded(
    shell: Shell,
    query: Query,
    focus_trigger: Signal<u64>,
    finish: impl Fn(Option<Selection>) + 'static,
) -> View {
    let initial = query.term.clone();
    page(
        shell,
        Scope::Global(stored(query), stored(Box::new(finish))),
        initial,
        None,
        true,
        Some(focus_trigger),
    )
}

pub(super) fn within(
    shell: Shell,
    area: Area,
    initial: String,
    finish: impl Fn(Option<&str>) + 'static,
) -> View {
    page(
        shell,
        Scope::Within(area, stored(Box::new(finish))),
        initial,
        None,
        false,
        None,
    )
}

fn page(
    shell: Shell,
    scope: Scope,
    initial: String,
    sidebar: Option<PageRail>,
    embedded: bool,
    focus_trigger: Option<Signal<u64>>,
) -> View {
    let options = shell.preferences.with_untracked(|p| p.search);
    let panel = Search {
        tabs: stored(
            Tab::ALL
                .into_iter()
                .filter(|tab| match tab {
                    Tab::History => true,
                    Tab::Hot => options.is_some_and(|o| o.hot),
                    Tab::Discovery => options.is_some_and(|o| o.discovery),
                    Tab::Suggestions => options.is_some_and(|o| o.suggestions),
                })
                .collect(),
        ),
        default_word: signal(None),
        default_request: Task::new(),
        shell,
        scope,
        sidebar,
        embedded,
        input: element_ref(),
        expanded: signal(false),
        paste: Task::new(),
        term: signal(initial),
        history: signal(vec![]),
        words: Words::new(),
        focused: signal(Item::Field),
        pending: signal(false),
        listening: signal(false),
        recording_open: signal(false),
        confirm: signal(false),
        delete: signal(false),
        error: signal(String::new()),
        request: Task::new(),
        voice_request: Task::new(),
        read: Task::new(),
    };
    if panel.is_global() && options.is_some_and(|o| o.default_word) {
        let owner = shell.identity_epoch.get_untracked();
        let epoch = nsh_client::snapshots::epoch();
        let cached = shell
            .search_cache
            .with(|cache| cache.default.as_ref()?.get(owner).cloned());
        if let Some(item) = cached {
            panel.default_word.set(item);
        } else {
            shell.load(
                panel.default_request,
                Priority::Background,
                nsh_client::search::hints::default_word,
                move |result| {
                    if shell.identity_epoch.get_untracked() == owner
                        && lifecycle() != Lifecycle::Background
                        && let Ok(item) = result
                    {
                        shell.search_cache.with(|cache| {
                            cache.default = Some(Recent::new(owner, epoch, item.clone()))
                        });
                        panel.default_word.set(item);
                    }
                },
            );
        }
    }
    if panel.is_global() && shell.preferences.with_untracked(|p| p.remember()) {
        panel.read_history();
    }
    if panel.is_global() {
        panel.refresh_directory(false);
        if !shell.tv
            && panel.visible(Tab::Suggestions)
            && nsh_client::search::hints::suggestible(&panel.term.get_untracked())
        {
            panel.request_words(Tab::Suggestions);
        }
    }
    if let Some(trigger) = focus_trigger {
        let last = stored(trigger.get_untracked());
        effect(move || {
            let next = trigger.get();
            if last.replace(next) != next {
                panel.input.focus();
            }
        });
    }
    effect(move || {
        if lifecycle() == Lifecycle::Background {
            panel.stop_words();
        }
    });
    on_back_press(move || {
        panel.back();
        true
    });
    shell.on_key(move |key| {
        if !panel.recording_open.get_untracked() {
            panel.key(key)
        }
    });
    let surface = match sidebar {
        Some(rail) => panel.large_search(rail),
        None => panel.view(),
    };
    #[cfg(feature = "screenshots")]
    let surface = if shell.screenshot_route.get().as_deref() == Some("search") {
        super::feed::screenshots::report(surface, move || {
            let words = panel.words;
            if words.loading.get_untracked()
                || words
                    .states
                    .iter()
                    .any(|s| s.get_untracked() == words::DirectoryState::Loading)
            {
                "loading"
            } else if !panel.error.get_untracked().is_empty()
                || !words.prompt.get_untracked().is_empty()
                || words
                    .states
                    .iter()
                    .any(|s| matches!(s.get_untracked(), words::DirectoryState::Message(_)))
            {
                "error"
            } else {
                "ready"
            }
        })
    } else {
        surface
    };
    surface
        .test_id("search-box")
        .child(when(panel.confirm, move || {
            confirmation_dialog(
                shell,
                "清空本机全部搜索记录？",
                None,
                "清空",
                true,
                panel.delete,
                move || !panel.pending.get(),
                move |clear| panel.confirm_deletion(clear),
            )
        }))
}

impl Search {
    fn visible(self, tab: Tab) -> bool {
        self.tabs.with(|tabs| tabs.contains(&tab))
    }

    fn placeholder(self, fallback: &str) -> String {
        self.default_word.with(|item| {
            item.as_ref()
                .map_or_else(|| fallback.to_owned(), |w| w.label.clone())
        })
    }

    fn is_global(self) -> bool {
        matches!(self.scope, Scope::Global(..))
    }

    fn auto_focus(self) -> bool {
        self.shell
            .policy_untracked()
            .search_auto_focus(self.shell.caps.fullscreen_input)
    }

    pub(super) fn can_voice_search(self) -> bool {
        self.shell.caps.voice_search && self.shell.policy_untracked().is_tv()
    }

    fn voice_prompt(self) -> &'static str {
        match self.scope {
            Scope::Within(Area::Live, _) => "请说出直播间号",
            Scope::Within(Area::Topics, _) => "请说出要搜索的话题",
            Scope::Within(Area::Creator, _) => "请说出要搜索的内容",
            Scope::Within(Area::Library, _) => "请说出要查找的内容",
            Scope::Global(..) => "请说出要搜索的内容",
        }
    }

    fn start_voice_search(self) {
        if !self.can_voice_search()
            || self.confirm.get_untracked()
            || self.pending.get_untracked()
            || self.listening.get_untracked()
        {
            return;
        }
        self.focused.set(Item::Voice);
        self.input.blur();
        dismiss_keyboard();
        self.error.set(String::new());
        self.listening.set(true);
        let prompt = self.voice_prompt();
        self.voice_request.start(async move {
            let result = crate::host::call_unbounded(
                crate::host::VOICE_SEARCH,
                serde_json::json!({ "prompt": prompt }),
            )
            .await;
            self.listening.set(false);
            match result {
                Ok(Value::String(raw)) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        self.error.set("未识别到语音内容，请重试".into());
                        self.focused.set(Item::Voice);
                    } else {
                        self.edit(trimmed);
                        self.submit(trimmed);
                    }
                }
                Ok(Value::Null) => {
                    self.focused.set(Item::Voice);
                }
                Ok(_) => {
                    self.error.set("语音识别失败，请重试".into());
                    self.focused.set(Item::Voice);
                }
                Err(reason) => {
                    let detail = reason.to_string();
                    let message = if detail.contains("no_match") {
                        "未识别到语音内容，请重试"
                    } else if detail.contains("unavailable") {
                        "当前设备不支持语音搜索"
                    } else if detail.contains("network") {
                        "语音识别网络异常，请重试"
                    } else if detail.contains("audio") {
                        "未检测到麦克风输入，请检查遥控器"
                    } else {
                        "语音识别失败，请重试"
                    };
                    self.error.set(message.into());
                    self.focused.set(Item::Voice);
                }
            }
        });
    }

    fn read_history(self) {
        self.shell.load_local(
            self.read,
            catalog::search_history,
            move |result| match result {
                Ok(terms) => {
                    self.history.set(terms);
                }
                Err(_) => self.error.set("暂时无法读取搜索记录".into()),
            },
        );
    }

    fn back(self) {
        if self.sidebar.is_some_and(|rail| rail.key("back", false)) {
            return;
        }
        if self.listening.get_untracked() {
            self.voice_request.cancel();
            self.listening.set(false);
            self.focused.set(Item::Voice);
            return;
        }
        if self.confirm.get_untracked() {
            self.confirm.set(false);
            self.delete.set(false);
            self.focus(Item::Clear);
        } else {
            self.stop_words();
            self.voice_request.cancel();
            self.read.cancel();
            dismiss_keyboard();
            match self.scope {
                Scope::Global(_, finish) => finish.with(|f| f(None)),
                Scope::Within(_, finish) => finish.with(|f| f(None)),
            }
        }
    }

    fn focus(self, target: Item) {
        self.focused.set(target);
        if target == Item::Field {
            // Never hijack fullscreen-input hosts (Apple TV) before the user
            // explicitly clicks/presses OK on the search field.
            if self.auto_focus() {
                self.input.focus();
            }
        } else {
            self.input.blur();
            dismiss_keyboard();
        }
    }

    fn remove(self, index: Option<usize>) {
        if self.pending.get_untracked() || self.words.tab.get_untracked() != Tab::History {
            return;
        }
        let term = index.and_then(|i| self.history.with_untracked(|rows| rows.get(i).cloned()));
        if index.is_some() && term.is_none() {
            return;
        }
        self.confirm.set(false);
        self.delete.set(false);
        self.pending.set(true);
        self.read.cancel();
        let client = self.shell.client.get();
        self.request.start(async move {
            let result = client
                .write(move |app| match term {
                    Some(term) => catalog::remove_search(app, &term),
                    None => catalog::clear_search_history(app),
                })
                .await;
            self.pending.set(false);
            if result.is_err() {
                self.error.set("记录删除失败，请重试".into());
                return;
            }
            self.history.update(|rows| match index {
                Some(i) if i < rows.len() => {
                    rows.remove(i);
                }
                None => rows.clear(),
                _ => {}
            });
            let count = self.history.with_untracked(Vec::len);
            if !self.shell.tv && !self.shell.keys.get_untracked() {
                self.focused.set(Item::Field);
                return;
            }
            self.focus(if count == 0 {
                Item::Field
            } else {
                Item::Row(index.unwrap_or(0).min(count - 1))
            });
        });
    }

    fn submit(self, term: &str) {
        self.paste.cancel();
        let term = term.trim();
        if self.confirm.get_untracked() || self.pending.get_untracked() {
            return;
        }
        let word = term
            .is_empty()
            .then(|| self.default_word.get_untracked())
            .flatten();
        if let Some(app_core::search::SearchDefaultAction::Open(link)) =
            word.as_ref().map(|w| &w.action)
            && let Scope::Global(_, finish) = self.scope
            && let Some(target) = catalog::Target::from_link(link.clone())
        {
            self.stop_words();
            self.input.blur();
            dismiss_keyboard();
            finish.with(|f| f(Some(Selection::Content(Destination::Open(target)))));
            return;
        }
        let term = match word.as_ref().map(|w| &w.action) {
            Some(app_core::search::SearchDefaultAction::Search(keyword)) => keyword.as_str(),
            _ => term,
        };
        let (mut request, finish) = match self.scope {
            Scope::Within(Area::Live, _) if nsh_client::live::room_input(term).is_none() => {
                self.error.set("请输入有效的直播间号或直播链接".into());
                return;
            }
            Scope::Within(_, finish) => {
                self.input.blur();
                dismiss_keyboard();
                finish.with(|f| f(Some(term)));
                return;
            }
            Scope::Global(_, _) if term.is_empty() => return,
            Scope::Global(query, finish) => (query.get(), finish),
        };
        request.term = term.to_owned();
        self.stop_words();
        self.error.set(String::new());
        self.pending.set(true);
        self.input.blur();
        dismiss_keyboard();
        let recording =
            nsh_client::history::recording(self.shell.preferences.with_untracked(|p| {
                p.remember() && p.search.is_some_and(|options| options.recording)
            }));
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| nsh_client::search::submit(app, request),
            move |result| {
                self.pending.set(false);
                match result {
                    Err(error) => {
                        self.error.set(match error {
                            RequestError::Unavailable(_) => {
                                "无法打开链接，请检查地址是否完整。".into()
                            }
                            _ => describe(&error),
                        });
                        self.focused.set(Item::Field);
                    }
                    Ok(destination) => {
                        if let Destination::Results(query) = &destination
                            && let Some(recording) = recording
                        {
                            let term = query.term.clone();
                            let _ = self.shell.client.get().save(move |app| {
                                recording.check()?;
                                catalog::record_search(app, &term)
                            });
                        }
                        finish.with(|f| f(Some(Selection::Content(destination))));
                    }
                }
            },
        );
    }

    fn activate(self, target: Item) {
        if self.confirm.get_untracked() && target != Item::Back {
            return;
        }
        match target {
            Item::Back => self.back(),
            Item::Field => {
                self.focused.set(Item::Field);
                self.input.focus();
            }
            Item::Voice => self.start_voice_search(),
            Item::Submit
                if self.sidebar.is_some()
                    && self.default_word.get_untracked().is_none()
                    && self.term.with_untracked(|v| v.trim().is_empty()) =>
            {
                self.refresh_directory(true)
            }
            Item::Complete(i) => {
                if !self.pending.get_untracked()
                    && let Some(term) = self
                        .rows(Tab::Suggestions)
                        .with_untracked(|rows| rows.get(i).cloned())
                {
                    let end = term.encode_utf16().count() as u32;
                    self.edit(&term);
                    self.input.focus();
                    self.input.set_selection(end, end);
                }
            }
            Item::Query | Item::Submit => self.submit(&self.term.get_untracked()),
            Item::Paste => self.paste_query(),
            Item::Refresh => self.refresh_directory(true),
            Item::Recording => {
                self.input.blur();
                dismiss_keyboard();
                self.recording_open.set(true);
            }
            Item::Expand => self.expanded.update(|v| *v = !*v),
            Item::Topics => {
                if let Scope::Global(_, finish) = self.scope {
                    let term = self.term.get_untracked();
                    if term.trim().chars().count() > 64 {
                        self.error.set("请输入 64 字以内的话题关键词".into());
                        return;
                    }
                    self.stop_words();
                    self.read.cancel();
                    self.input.blur();
                    dismiss_keyboard();
                    finish.with(|f| f(Some(Selection::Topics(term))));
                }
            }
            Item::Switch(tab) => self.change_tab(tab, true),
            Item::Clear => {
                if self.history.with_untracked(Vec::is_empty) {
                    return;
                }
                self.words.tab.set(Tab::History);
                self.focus(Item::Clear);
                self.delete.set(false);
                self.confirm.set(true);
            }
            Item::Row(i) => {
                let tab = self.words.tab.get_untracked();
                if let Some(term) = self.rows(tab).with_untracked(|rows| rows.get(i).cloned()) {
                    self.submit(&term);
                }
            }
            Item::Delete(i) => self.remove(Some(i)),
        }
    }

    fn key(self, key: &str) {
        self.shell.note_key_event(key);
        if key == "back" {
            self.back();
            return;
        }
        if self.pending.get_untracked() || self.listening.get_untracked() {
            return;
        }
        if self.confirm.get_untracked() {
            confirmation_key(key, self.delete, move |clear| self.confirm_deletion(clear));
            return;
        }
        let focus = self.focused.get_untracked();
        if self
            .sidebar
            .is_some_and(|rail| rail.key(key, focus == Item::Back))
        {
            return;
        }
        match key {
            "ok" => self.activate(focus),
            "search" => self.activate(Item::Field),
            "voiceSearch" if self.can_voice_search() => self.start_voice_search(),
            _ => {
                let tab = self.words.tab.get_untracked();
                let n = self.rows(tab).with_untracked(Vec::len);
                let next = if self.is_global() && !self.shell.tv {
                    self.panel_step(focus, key)
                } else if self.sidebar.is_some() {
                    self.large_step(focus, key, tab, n)
                } else {
                    self.tabs.with(|tabs| {
                        step(
                            focus,
                            key,
                            self.is_global().then_some(tab),
                            n,
                            tabs,
                            self.can_voice_search(),
                        )
                    })
                };
                if next != focus {
                    // On TV, moving left/right across Search tabs switches tabs
                    // immediately (matching Detail tabs) rather than requiring OK.
                    if self.sidebar.is_some()
                        && matches!(key, "left" | "right")
                        && let (Item::Switch(_), Item::Switch(next_tab)) = (focus, next)
                    {
                        self.change_tab(next_tab, false);
                    } else {
                        self.focus(next);
                    }
                }
            }
        }
    }

    fn active(self, item: Item) -> bool {
        self.shell.keys.get()
            && !self.sidebar.is_some_and(PageRail::focused)
            && self.focused.get() == item
    }

    fn view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let auto_focus = self.auto_focus();
        let (limit, placeholder) = match self.scope {
            Scope::Within(Area::Live, _) => (2048, "直播间号或直播链接"),
            Scope::Within(Area::Topics, _) => (64u32, "搜索话题"),
            Scope::Within(Area::Creator, _) => (80, "搜索空间内容"),
            Scope::Within(Area::Library, _) => (128, "搜索此列表"),
            Scope::Global(..) => (2048, "搜索关键词、BV 号或链接"),
        };
        let row_height = move || {
            let p = ctx.get();
            ControlScale::for_distance(p.distance).button
        };
        let global = self.is_global();
        let field = if global {
            crate::kit::search::search_input(ctx, placeholder, limit)
        } else {
            search_field(ctx, placeholder, limit, move || self.active(Item::Field))
        }
        .placeholder(move || self.placeholder(placeholder))
        .element_ref(&self.input)
        .test_id("search-input")
        .auto_focus(auto_focus)
        .disabled(move || self.confirm.get() || self.pending.get() || self.listening.get())
        .value(move || self.term.get())
        .on_focus(move || self.focused.set(Item::Field))
        .on_change(move |s: &str| self.edit(s))
        .on_submit(move |s: &str| self.submit(s));
        let panel = view()
            .child(
                view()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .h(move || px(row_height()))
                    .child(
                        icon_button(
                            ctx,
                            BACK,
                            "关闭搜索",
                            move || self.active(Item::Back),
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.back();
                            },
                        )
                        .test_id("search-back"),
                    )
                    .child(if global {
                        view()
                            .flex_row()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .h(move || {
                                px(ui_nsh_widgets::search::field_height(ctx.get().controls()))
                            })
                            .pl(px(10.))
                            .pr(px(3.))
                            .gap(px(6.))
                            .rounded(px(tokens::radius::MD))
                            .bg(tokens::SEGMENT_TROUGH)
                            .border(move || {
                                px(if self.active(Item::Field) {
                                    crate::kit::focus::focus_border_width(ctx.get())
                                } else {
                                    1. / pixel_ratio().max(1.)
                                })
                            })
                            .border_color(move || {
                                if self.active(Item::Field) {
                                    tokens::FOCUS_RING.rgba()
                                } else {
                                    tokens::hairline()
                                }
                            })
                            .child(icon(SEARCH, 16., || tokens::MUTED.rgba()))
                            .child(field)
                            .child(
                                when(
                                    move || self.term.with(|s| !s.is_empty()),
                                    move || {
                                        field_action(
                                            ctx,
                                            CLOSE,
                                            "清除输入",
                                            || false,
                                            move || {
                                                if !self.pending.get_untracked() {
                                                    self.edit("");
                                                    self.input.focus();
                                                }
                                            },
                                        )
                                        .test_id("search-clear")
                                    },
                                )
                                .otherwise(move || {
                                    self.shell.caps.clipboard.then(|| {
                                        field_action(
                                            ctx,
                                            COPY,
                                            "粘贴剪贴板文字",
                                            move || self.active(Item::Paste),
                                            move || {
                                                self.shell.note_touch_input();
                                                self.activate(Item::Paste);
                                            },
                                        )
                                        .test_id("search-paste")
                                    })
                                }),
                            )
                    } else {
                        view().flex_row().flex_1().min_w_0().child(field)
                    })
                    .children(self.can_voice_search().then(|| {
                        icon_button(
                            ctx,
                            MICROPHONE,
                            "语音搜索",
                            move || self.active(Item::Voice),
                            move || self.listening.get(),
                            move || {
                                self.shell.note_touch_input();
                                self.activate(Item::Voice);
                            },
                        )
                        .test_id("search-voice")
                    }))
                    .child(if global && !self.shell.tv {
                        let focused = move || self.active(Item::Submit);
                        let action = view()
                            .test_id("search-submit")
                            .role(AccessibilityRole::Button)
                            .label("搜索")
                            .disabled(move || self.pending.get())
                            .w(px(44.))
                            .h_full()
                            .items_center()
                            .justify_center()
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.activate(Item::Submit);
                            })
                            .child(
                                text("搜索")
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).body)
                                    })
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens::ACCENT),
                            );
                        crate::kit::focus::focus_chrome(
                            action,
                            ctx,
                            focused,
                            || false,
                            tokens::radius::SM,
                        )
                    } else {
                        icon_button(
                            ctx,
                            if matches!(self.scope, Scope::Within(Area::Live, _)) {
                                BROADCAST
                            } else {
                                SEARCH
                            },
                            if matches!(self.scope, Scope::Within(Area::Live, _)) {
                                "打开直播间"
                            } else {
                                "开始搜索"
                            },
                            move || self.active(Item::Submit),
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.activate(Item::Submit);
                            },
                        )
                        .test_id("search-submit")
                    })
                    .child((global && ctx.get_untracked().is_tablet()).then(|| {
                        dynamic(move || {
                            let hidden = !self.shell.preferences.with(|p| p.remember());
                            icon_button(
                                ctx,
                                if hidden { HIDDEN } else { EYE },
                                "本机观看和搜索记录",
                                move || self.active(Item::Recording),
                                move || hidden,
                                move || {
                                    self.shell.note_touch_input();
                                    self.activate(Item::Recording);
                                },
                            )
                            .test_id("search-recording")
                        })
                    })),
            )
            .child(when(
                move || self.listening.get() || self.pending.get() || !self.error.get().is_empty(),
                move || {
                    text(move || {
                        if self.listening.get() {
                            "正在聆听…".into()
                        } else if self.pending.get() {
                            "正在处理…".into()
                        } else {
                            self.error.get()
                        }
                    })
                    .px(px(tokens::space::MD))
                    .number_of_lines(2)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(tokens::MUTED)
                },
            ))
            .child(if global {
                self.directory()
            } else {
                self.prompt()
            });
        if global {
            return self.search_page(panel);
        }
        if !self.shell.tv {
            return self.overlay(panel);
        }
        search_surface(
            ctx,
            || None,
            false,
            move || {
                self.shell.note_touch_input();
                self.back();
            },
            panel,
        )
    }

    fn confirm_deletion(self, clear: bool) {
        if clear {
            self.remove(None);
        } else {
            self.back();
        }
    }
}
