mod large_screen;
mod navigation;
mod words;

use super::feed::PageRail;
use super::*;
use crate::{
    kit::{
        controls::icon_button,
        search::{search_field, search_surface},
        sheet::{confirmation_dialog, confirmation_key},
        tabs::swipe_tabs,
    },
    tokens::{self, ControlScale, TypeScale},
};
use mobile_client::{
    catalog,
    search::{Destination, Query},
};
use navigation::{Item, Tab, step};
use words::Words;

#[derive(Clone, Copy)]
struct Search {
    shell: Shell,
    scope: Scope,
    sidebar: Option<PageRail>,
    input: ElementRef,
    list: ElementRef,
    term: Signal<String>,
    history: Signal<Vec<String>>,
    words: Words,
    tabs: Stored<Vec<Tab>>,
    default_word: Signal<Option<app_core::search::SearchDefault>>,
    default_request: Task,
    focused: Signal<Item>,
    pending: Signal<bool>,
    recording_open: Signal<bool>,
    confirm: Signal<bool>,
    delete: Signal<bool>,
    error: Signal<String>,
    request: Task,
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
    )
}

fn page(shell: Shell, scope: Scope, initial: String, sidebar: Option<PageRail>) -> View {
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
        input: element_ref(),
        list: element_ref(),
        term: signal(initial),
        history: signal(vec![]),
        words: Words::new(),
        focused: signal(Item::Field),
        pending: signal(false),
        recording_open: signal(false),
        confirm: signal(false),
        delete: signal(false),
        error: signal(String::new()),
        request: Task::new(),
        read: Task::new(),
    };
    if panel.is_global() && options.is_some_and(|o| o.default_word) {
        let owner = shell.identity_epoch.get_untracked();
        shell.load(
            panel.default_request,
            Priority::Background,
            mobile_client::search::hints::default_word,
            move |result| {
                if shell.identity_epoch.get_untracked() == owner
                    && lifecycle() != Lifecycle::Background
                    && let Ok(Some(item)) = result
                {
                    panel.default_word.set(Some(item));
                }
            },
        );
    }
    if panel.is_global() && shell.preferences.with_untracked(|p| p.remember()) {
        panel.read_history();
    } else if panel.is_global() {
        panel.default_tab();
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
    on_host_event("giligili.key", move |e| {
        if !panel.recording_open.get_untracked()
            && let Some(key) = e.as_str()
        {
            panel.key(key)
        }
    });
    let surface = match sidebar {
        Some(rail) => panel.large_search(rail),
        None => panel.view(),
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
            .search_auto_focus(self.shell.fullscreen_input)
    }

    fn default_tab(self) {
        if self.shell.family == UiFamily::Phone
            && self.focused.get_untracked() == Item::Field
            && self.words.tab.get_untracked() == Tab::History
            && let Some(tab) = [Tab::Hot, Tab::Discovery]
                .into_iter()
                .find(|t| self.visible(*t))
        {
            self.words.tab.set(tab);
            self.request_words(tab);
        }
    }

    fn read_history(self) {
        self.shell.load(
            self.read,
            Priority::Interactive,
            catalog::search_history,
            move |result| match result {
                Ok(terms) => {
                    if terms.is_empty() {
                        self.default_tab();
                    }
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
        if self.confirm.get_untracked() {
            self.confirm.set(false);
            self.delete.set(false);
            self.focus(Item::Clear);
        } else {
            self.stop_words();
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
        if !self.is_large()
            && let Item::Row(i) | Item::Delete(i) = target
        {
            self.list
                .scroll_to_index(i as u32, Percentage(0.5), px(0.), false);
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
            self.focus(if count == 0 {
                Item::Field
            } else {
                Item::Row(index.unwrap_or(0).min(count - 1))
            });
        });
    }

    fn submit(self, term: &str) {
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
            Scope::Within(Area::Live, _) if mobile_client::live::room_input(term).is_none() => {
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
            mobile_client::history::recording(self.shell.preferences.with_untracked(|p| {
                p.remember() && p.search.is_some_and(|options| options.recording)
            }));
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| mobile_client::search::submit(app, request),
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
            Item::Submit
                if self.is_large()
                    && self.default_word.get_untracked().is_none()
                    && self.term.with_untracked(|v| v.trim().is_empty()) =>
            {
                self.refresh_directory()
            }
            Item::Submit => self.submit(&self.term.get_untracked()),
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
                if self.words.tab.get_untracked() != Tab::History {
                    return;
                }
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
        if self.pending.get_untracked() {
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
            _ => {
                let tab = self.words.tab.get_untracked();
                let n = self.rows(tab).with_untracked(Vec::len);
                let next = if self.is_large() {
                    self.large_step(focus, key, tab, n)
                } else if self.is_global() && self.shell.family == UiFamily::Phone {
                    match (focus, key) {
                        (Item::Submit, "right" | "tab") => Item::Topics,
                        (Item::Topics, "left" | "shiftTab") => Item::Submit,
                        (Item::Topics, "down") => Item::Switch(tab),
                        (Item::Topics, "tab") => Item::Switch(Tab::History),
                        (Item::Switch(Tab::History), "shiftTab") => Item::Topics,
                        _ => self.tabs.with(|tabs| step(focus, key, Some(tab), n, tabs)),
                    }
                } else {
                    self.tabs
                        .with(|tabs| step(focus, key, self.is_global().then_some(tab), n, tabs))
                };
                if next != focus {
                    // On TV, moving left/right across Search tabs switches tabs
                    // immediately (matching Detail tabs) rather than requiring OK.
                    if (self.is_large() || self.shell.policy_untracked().is_tv())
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
            Scope::Within(Area::Creator, _) => (80, "搜索当前栏目"),
            Scope::Within(Area::Library, _) => (128, "搜索此列表"),
            Scope::Global(..) => (2048, "搜索关键词、BV 号或链接"),
        };
        let count = move || self.rows(self.words.tab.get()).with(Vec::len);
        let row_height = move || {
            let p = ctx.get();
            ControlScale::for_distance(p.distance).button
        };
        let phone = self.is_global() && self.shell.family == UiFamily::Phone;
        let field = if phone {
            crate::kit::search::search_input(ctx, placeholder, limit).px(px(7.))
        } else {
            search_field(ctx, placeholder, limit, move || self.active(Item::Field))
        }
        .placeholder(move || self.placeholder(placeholder))
        .element_ref(&self.input)
        .test_id("search-input")
        .auto_focus(auto_focus)
        .disabled(move || self.confirm.get() || self.pending.get())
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
                    .gap(px(tokens::space::SM))
                    .h(move || px(row_height()))
                    .child(icon_button(
                        ctx,
                        BACK,
                        "关闭搜索",
                        move || self.active(Item::Back),
                        || false,
                        move || {
                            self.shell.note_touch_input();
                            self.back();
                        },
                    ))
                    .child(if phone {
                        view()
                            .flex_row()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pl(px(10.))
                            .rounded(px(9.))
                            .bg(tokens::CHROME)
                            .border_1()
                            .border_color(move || {
                                if self.active(Item::Field) {
                                    tokens::FOCUS_RING.rgba()
                                } else {
                                    tokens::hairline()
                                }
                            })
                            .child(icon(SEARCH, 17., || tokens::MUTED.rgba()))
                            .child(field)
                            .child(when(
                                move || self.term.with(|s| !s.is_empty()),
                                move || {
                                    icon_button(
                                        ctx,
                                        CLOSE,
                                        "清除输入",
                                        || false,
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
                            ))
                    } else {
                        view().flex_row().flex_1().min_w_0().child(field)
                    })
                    .child(
                        if phone {
                            crate::kit::controls::pill_button(
                                ctx,
                                None,
                                "搜索",
                                move || self.active(Item::Submit),
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    self.activate(Item::Submit)
                                },
                            )
                            .px(px(6.))
                            .h_full()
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
                        }
                        .test_id("search-submit"),
                    ),
            )
            .child(when(
                move || self.pending.get() || !self.error.get().is_empty(),
                move || {
                    text(move || {
                        if self.pending.get() {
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
            .child(
                view()
                    .flex_1()
                    .min_h_0()
                    .gap(px(tokens::space::XS))
                    .child(when(move || self.is_global(), move || self.tabs()))
                    .child(self.words_content(count)),
            );
        if phone {
            return panel
                .absolute()
                .inset_0()
                .bg(tokens::BG)
                .gap(px(6.))
                .pt(move || px(ctx.get().overscan_padding().top + 6.))
                .pb(move || px(ctx.get().overscan_padding().bottom.max(keyboard_height().0)))
                .pl(move || px(ctx.get().overscan_padding().left + 6.))
                .pr(move || px(ctx.get().overscan_padding().right + 6.));
        }
        search_surface(
            ctx,
            move || self.is_global().then(count),
            self.is_global(),
            move || {
                self.shell.note_touch_input();
                self.back();
            },
            panel,
        )
    }

    fn words_content(self, count: impl Fn() -> usize + 'static) -> View {
        let content = if self.is_global() {
            swipe_tabs(self.shell, move |swipe| {
                let tabs = self.tabs.get();
                if let Some(index) = swipe.index(&tabs, self.words.tab.get_untracked()) {
                    self.change_tab(tabs[index], true);
                }
            })
        } else {
            view()
        };
        content.flex_1().min_h_0().child(
            when(move || count() > 0, move || self.word_list()).otherwise(move || self.prompt()),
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
