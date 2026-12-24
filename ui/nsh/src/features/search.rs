mod navigation;
mod words;

use super::*;
use crate::{
    kit::{
        controls::icon_button,
        focus::{focus_chrome, shows_focus},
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
    input: ElementRef,
    list: ElementRef,
    term: Signal<String>,
    history: Signal<Vec<String>>,
    words: Words,
    focused: Signal<Item>,
    pending: Signal<bool>,
    confirm: Signal<bool>,
    delete: Signal<bool>,
    error: Signal<String>,
    request: Task,
    read: Task,
}

#[derive(Clone, Copy)]
pub(super) enum Area {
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
    finish: impl Fn(Option<Selection>) + 'static,
) -> View {
    let initial = query.term.clone();
    page(
        shell,
        Scope::Global(stored(query), stored(Box::new(finish))),
        initial,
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
    )
}

fn page(shell: Shell, scope: Scope, initial: String) -> View {
    let panel = Search {
        shell,
        scope,
        input: element_ref(),
        list: element_ref(),
        term: signal(initial),
        history: signal(vec![]),
        words: Words::new(),
        focused: signal(Item::Field),
        pending: signal(false),
        confirm: signal(false),
        delete: signal(false),
        error: signal(String::new()),
        request: Task::new(),
        read: Task::new(),
    };
    if panel.is_global() && shell.preferences.with_untracked(|p| p.remember()) {
        panel.read_history();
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
    on_host_event("lab.key", move |e| {
        if let Some(key) = e.as_str() {
            panel.key(key)
        }
    });
    panel.view()
}

impl Search {
    fn is_global(self) -> bool {
        matches!(self.scope, Scope::Global(..))
    }

    fn auto_focus(self) -> bool {
        self.shell
            .policy_untracked()
            .search_auto_focus(self.shell.fullscreen_input)
    }

    fn read_history(self) {
        self.shell.load(
            self.read,
            Priority::Interactive,
            catalog::search_history,
            move |result| match result {
                Ok(terms) => self.history.set(terms),
                Err(_) => self.error.set("暂时无法读取搜索记录".into()),
            },
        );
    }

    fn back(self) {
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
        if let Item::Row(i) | Item::Delete(i) = target {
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
        let (mut request, finish) = match self.scope {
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
        let recording = mobile_client::history::recording(
            self.shell.preferences.with_untracked(|p| p.remember()),
        );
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
            match key {
                "left" | "right" | "tab" | "shiftTab" => self.delete.update(|yes| *yes = !*yes),
                "ok" if self.delete.get_untracked() => self.remove(None),
                "ok" => self.back(),
                _ => {}
            }
            return;
        }
        let focus = self.focused.get_untracked();
        match key {
            "ok" => self.activate(focus),
            "search" => self.activate(Item::Field),
            _ => {
                let tab = self.words.tab.get_untracked();
                let n = self.rows(tab).with_untracked(Vec::len);
                let next = if self.is_global() && self.shell.family == UiFamily::Phone {
                    match (focus, key) {
                        (Item::Submit, "right" | "tab") => Item::Topics,
                        (Item::Topics, "left" | "shiftTab") => Item::Submit,
                        (Item::Topics, "down") => Item::Switch(tab),
                        (Item::Topics, "tab") => Item::Switch(Tab::History),
                        (Item::Switch(Tab::History), "shiftTab") => Item::Topics,
                        _ => step(focus, key, Some(tab), n),
                    }
                } else {
                    step(focus, key, self.is_global().then_some(tab), n)
                };
                if next != focus {
                    // On TV, moving left/right across Search tabs switches tabs
                    // immediately (matching Detail tabs) rather than requiring OK.
                    if self.shell.policy_untracked().is_tv()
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
        self.shell.keys.get() && self.focused.get() == item
    }

    fn view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let auto_focus = self.auto_focus();
        let (limit, placeholder) = match self.scope {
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
        let modal_height = move || {
            let p = ctx.get();
            let pad = p.overscan_padding();
            let size = ControlScale::for_distance(p.distance).button;
            let top_gap = if p.is_tv() { 12. } else { 10. };
            let bottom_gap = if p.is_tv() { 12. } else { 10. };
            let available = p.viewport.height.0
                - pad.top
                - pad.bottom
                - keyboard_height().0
                - top_gap
                - bottom_gap;
            let chrome_h = if !self.is_global() || self.confirm.get() {
                size + 84.
            } else {
                size * 2. + 48.
            };
            let wanted = if !self.is_global() || self.confirm.get() {
                chrome_h + size
            } else if count() == 0 {
                chrome_h + 96.
            } else {
                // Fit whole rows cleanly inside available safe height to avoid
                // vertically clipping the last visible Hot Search / History item.
                let max_rows = (((available - chrome_h) / size).floor() as usize).clamp(1, 7);
                let visible_rows = count().min(max_rows);
                chrome_h + size * visible_rows as f32 + 12.
            };
            px(wanted.min(available.max(size * 2. + 32.)))
        };

        let field_focused = move || shows_focus(ctx.get(), self.active(Item::Field));
        view()
            .absolute()
            .inset_0()
            .bg(rgb(tokens::player::SCRIM).opacity(0.66))
            .items_center()
            .test_id("search-box")
            .pt(move || {
                let p = ctx.get();
                px(p.overscan_padding().top + if p.is_tv() { 12. } else { 10. })
            })
            .pl(move || px(ctx.get().overscan_padding().left + tokens::space::MD))
            .pr(move || px(ctx.get().overscan_padding().right + tokens::space::MD))
            .child(view().absolute().inset_0().on_press(move || {
                self.shell.note_touch_input();
                self.back();
            }))
            .child(
                view()
                    .w_full()
                    .max_w(px(760.))
                    .h(modal_height)
                    .rounded(px(tokens::radius::LG))
                    .bg(rgb(tokens::POPOVER).opacity(tokens::player::SHEET_OPAQUE_ALPHA))
                    .border_1()
                    .border_color(tokens::hairline())
                    .p(px(tokens::space::MD))
                    .gap(px(tokens::space::SM))
                    .overflow_hidden()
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
                            .child(
                                nsh_core::element::input()
                                    .element_ref(&self.input)
                                    .test_id("search-input")
                                    .min_w_0()
                                    .flex_1()
                                    .h(move || px(row_height()))
                                    .px(px(tokens::space::MD))
                                    .rounded(px(tokens::radius::MD))
                                    .bg(rgb(tokens::CHROME))
                                    .border(move || {
                                        px(crate::kit::focus::focus_border_width(ctx.get()))
                                    })
                                    .border_color(move || {
                                        if field_focused() {
                                            rgb(tokens::FOCUS_RING)
                                        } else {
                                            tokens::hairline()
                                        }
                                    })
                                    .auto_focus(auto_focus)
                                    .select_text_on_focus(true)
                                    .disabled(move || self.confirm.get() || self.pending.get())
                                    .max_length(limit)
                                    .value(move || self.term.get())
                                    .text_color(rgb(tokens::INK))
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).body)
                                    })
                                    .placeholder(placeholder)
                                    .placeholder_color(Hsla::from(rgb(tokens::MUTED)))
                                    .return_key_type(ReturnKeyType::Search)
                                    .on_focus(move || self.focused.set(Item::Field))
                                    .on_change(move |s: &str| self.edit(s))
                                    .on_submit(move |s: &str| self.submit(s)),
                            )
                            .child(
                                icon_button(
                                    ctx,
                                    SEARCH,
                                    "开始搜索",
                                    move || self.active(Item::Submit),
                                    || false,
                                    move || {
                                        self.shell.note_touch_input();
                                        self.activate(Item::Submit);
                                    },
                                )
                                .test_id("search-submit"),
                            )
                            .children(
                                (self.shell.family == UiFamily::Phone && self.is_global()).then(
                                    || {
                                        crate::kit::controls::pill_button(
                                            ctx,
                                            None,
                                            "话题",
                                            move || self.active(Item::Topics),
                                            || false,
                                            move || {
                                                self.shell.note_touch_input();
                                                self.activate(Item::Topics)
                                            },
                                        )
                                        .test_id("search-topics")
                                    },
                                ),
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
                            .text_color(rgb(tokens::MUTED))
                        },
                    ))
                    .child(
                        when(self.confirm, move || self.confirmation()).otherwise(move || {
                            view()
                                .flex_1()
                                .min_h_0()
                                .gap(px(tokens::space::XS))
                                .child(when(move || self.is_global(), move || self.tabs()))
                                .child(self.words_content(count))
                        }),
                    ),
            )
    }

    fn words_content(self, count: impl Fn() -> usize + 'static) -> View {
        let content = if self.is_global() {
            swipe_tabs(self.shell, move |swipe| {
                if let Some(index) = swipe.index(&Tab::ALL, self.words.tab.get_untracked()) {
                    self.change_tab(Tab::ALL[index], true);
                }
            })
        } else {
            view()
        };
        content.flex_1().min_h_0().child(
            when(move || count() > 0, move || self.word_list()).otherwise(move || self.prompt()),
        )
    }

    fn confirmation(self) -> View {
        let ctx = self.shell.ui_ctx;
        let choose = move |clear: bool| {
            let focused = move || self.shell.keys.get() && self.delete.get() == clear;
            let base = view()
                .h(move || px(ControlScale::for_distance(ctx.get().distance).button))
                .px(px(18.))
                .justify_center()
                .items_center()
                .role(AccessibilityRole::Button)
                .label(if clear { "清空" } else { "取消" })
                .on_press(move || {
                    self.shell.note_touch_input();
                    if clear {
                        self.remove(None);
                    } else {
                        self.back();
                    }
                })
                .child(
                    text(if clear { "清空" } else { "取消" })
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                        .text_color(rgb(if clear {
                            tokens::status::DANGER
                        } else {
                            tokens::INK
                        }))
                        .number_of_lines(1),
                );
            focus_chrome(base, ctx, focused, || false, tokens::radius::MD)
        };
        view()
            .flex_1()
            .gap(px(tokens::space::MD))
            .items_center()
            .justify_center()
            .child(
                text("清空本机全部搜索记录？")
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                    .text_color(rgb(tokens::INK))
                    .number_of_lines(1),
            )
            .child(
                view()
                    .flex_row()
                    .gap(px(tokens::space::LG))
                    .child(choose(false))
                    .child(choose(true)),
            )
    }
}
