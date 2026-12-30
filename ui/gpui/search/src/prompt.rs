use std::{collections::HashSet, num::NonZeroU64, time::Duration};

use app_core::{
    history::{History, HistoryResult, SearchHint},
    links::LinkTarget,
    search::{SearchDefaultAction, looks_like_url},
};
use gpui_kit::{
    App, Context, Div, Entity, EntityInputHandler, EventEmitter, Focusable, FontWeight, HighlightStyle,
    KeyDownEvent, MouseButton, PathBuilder, Render, ScrollHandle, Subscription, Task, Window,
    assets::IconName,
    base::{
        Button as BaseButton, ElementExt, MotionReveal,
        input::{InputEvent, InputState},
    },
    component::{
        Icon, Sizable, Size,
        button::{Button, ButtonVariants},
        input::Input,
    },
    canvas, div, linear_color_stop, linear_gradient, point,
    prelude::*,
    px, rgb,
};
use ui_core::{
    accounts::{AccountChanges, numeric_uid},
    incognito::Incognito,
    network::{Priority, ReadExecutor},
    preferences::changes::{DataRestored, SearchSettingsChanged},
    services::{LocalHistory, application},
};
use ui_kit::ui::{self, Palette};

use super::{
    SearchAccount,
    hints::{BrowseHint, BrowseHints},
};

const RECENT: usize = 5;
const RANKED: usize = 10;
const MATCHES: usize = 6;

pub enum PromptEvent {
    Edit,
    Search(String),
    Link(LinkTarget),
    Dismiss,
}

#[derive(Clone, PartialEq)]
enum Pick {
    Search(String),
    Link(LinkTarget),
}

impl Pick {
    fn event(self) -> PromptEvent {
        match self {
            Self::Search(term) => PromptEvent::Search(term),
            Self::Link(target) => PromptEvent::Link(target),
        }
    }
}

#[derive(Default)]
struct Recent {
    terms: Vec<String>,
    suggest: bool,
}

impl Recent {
    fn read(cx: &App) -> Result<Self, String> {
        let store = cx.global::<LocalHistory>().store()?;
        let terms = if cx.global::<Incognito>().is_enabled() {
            Vec::new()
        } else {
            store.search_history(30).map_err(|error| error.to_string())?
        };
        let suggest = store
            .search_hint_visible(SearchHint::Suggestions)
            .map_err(|error| error.to_string())?;
        Ok(Self { terms, suggest })
    }
}

#[derive(Default)]
struct Browse {
    all_recent: bool,
    all_hot: bool,
    confirming: bool,
}

pub struct SearchPrompt {
    input: Entity<InputState>,
    open: bool,
    width: f32,
    expansion: f32,
    palette: Palette,
    scroll: ScrollHandle,
    recent: Recent,
    browse: Browse,
    notice: Option<String>,
    account: SearchAccount,
    suggestions: Vec<String>,
    request: Option<Task<()>>,
    choices: Vec<Pick>,
    active: Option<usize>,
    reveal: bool,
    _events: Subscription,
    _hints: Subscription,
}

impl EventEmitter<PromptEvent> for SearchPrompt {}

impl SearchPrompt {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (input, hints) = BrowseHints::input("搜索视频、番剧、UP主…", window, cx);
        let events = cx.subscribe_in(&input, window, |view: &mut Self, _, event, _, cx| match event {
            InputEvent::Focus if !view.open => cx.emit(PromptEvent::Edit),
            InputEvent::Change if view.open => view.changed(cx),
            InputEvent::Change => cx.emit(PromptEvent::Edit),
            InputEvent::PressEnter { .. } => view.submit(cx),
            _ => {}
        });
        cx.observe_global::<AccountChanges>(Self::account_changed).detach();
        cx.observe_global::<Incognito>(Self::account_changed).detach();
        cx.observe_global::<SearchSettingsChanged>(Self::refresh_history)
            .detach();
        cx.observe_global::<DataRestored>(Self::refresh_history).detach();
        Self {
            input,
            open: false,
            width: 0.,
            expansion: 0.,
            palette: Palette::LIGHT,
            scroll: ScrollHandle::new(),
            recent: Recent::default(),
            browse: Browse::default(),
            notice: None,
            account: SearchAccount::current(cx),
            suggestions: Vec::new(),
            request: None,
            choices: Vec::new(),
            active: None,
            reveal: false,
            _events: events,
            _hints: hints,
        }
    }

    pub fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            self.open = true;
            self.read_history(cx);
            BrowseHints::entity(cx).clone().update(cx, BrowseHints::refresh);
            self.changed(cx);
        }
        self.focus(window, cx);
    }

    pub fn end(&mut self, keyword: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.reset();
        self.recent = Recent::default();
        self.notice = None;
        if self.input.read(cx).value().as_str() != keyword {
            self.input
                .update(cx, |input, cx| input.set_value(keyword.to_owned(), window, cx));
        }
        cx.notify();
    }

    #[cfg(feature = "playback-test")]
    pub fn input_bounds(&self, cx: &App) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        self.input.read(cx).input_bounds()
    }

    pub fn toolbar_input(
        &self,
        view: &Entity<Self>,
        scale: f32,
        palette: Palette,
        window: &Window,
    ) -> Input {
        ui::page::titlebar_search_input(&self.input, scale, palette)
            .aria_label("全局搜索")
            .prefix(
                ui::page::icon_button("submit-search", IconName::Search, "搜索")
                    .with_size(Size::Size(px(20. * scale)))
                    .on_click(window.listener_for(view, |view, _, _, cx| {
                        if view.open {
                            view.submit(cx)
                        } else {
                            cx.emit(PromptEvent::Edit)
                        }
                    })),
            )
            .when(self.open, |input| {
                input.suffix(
                    Button::new("close-search")
                        .ghost()
                        .xsmall()
                        .child(
                            div()
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(palette.muted).opacity(0.38))
                                .px_1()
                                .text_color(rgb(palette.muted))
                                .line_height(px(15. * scale))
                                .child("Esc"),
                        )
                        .tooltip("关闭搜索")
                        .accessibility_label("关闭搜索")
                        .on_click(
                            window.listener_for(view, |_, _, _, cx| cx.emit(PromptEvent::Dismiss)),
                        ),
                )
            })
    }

    pub fn set_layout(&mut self, width: f32, palette: Palette, expansion: f32, cx: &mut Context<Self>) {
        if (self.width, self.palette, self.expansion) != (width, palette, expansion) {
            self.expansion = expansion;
            self.width = width;
            self.palette = palette;
            cx.notify();
        }
    }

    pub fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let input = self.input.read(cx);
        if !self.open
            || !input.focus_handle(cx).is_focused(window)
            || input.is_composing()
            || event.keystroke.modifiers.modified()
            || self.choices.is_empty()
        {
            return false;
        }
        let last = self.choices.len() - 1;
        self.active = Some(match event.keystroke.key.as_str() {
            "up" => self.active.map_or(last, |i| i.saturating_sub(1)),
            "down" => self.active.map_or(0, |i| (i + 1).min(last)),
            _ => return false,
        });
        self.reveal = true;
        cx.notify();
        true
    }

    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.input.read(cx).is_composing() {
            self.input
                .update(cx, |input, cx| input.replace_text_in_range(None, "", window, cx));
            return true;
        }
        if self.browse.confirming {
            self.browse.confirming = false;
            self.focus(window, cx);
            cx.notify();
            return true;
        }
        false
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn reset(&mut self) {
        self.request.take();
        self.suggestions.clear();
        self.choices.clear();
        self.active = None;
        self.reveal = false;
        self.browse = Browse::default();
        self.scroll.set_offset(Default::default());
    }

    fn account_changed(&mut self, cx: &mut Context<Self>) {
        let account = SearchAccount::current(cx);
        if self.account != account {
            self.account = account;
            self.reset();
            if self.open {
                self.read_history(cx);
                cx.notify();
            }
        }
    }

    fn read_history(&mut self, cx: &App) {
        match Recent::read(cx) {
            Ok(recent) => {
                self.recent = recent;
                self.notice = None;
            }
            Err(error) => {
                self.recent = Recent::default();
                self.notice = Some(format!("无法读取本地搜索历史。{error}"));
            }
        }
    }

    fn refresh_history(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let suggest = self.recent.suggest;
        self.read_history(cx);
        if suggest != self.recent.suggest {
            self.changed(cx);
        }
        cx.notify();
    }

    fn change_history(
        &mut self,
        change: impl FnOnce(&dyn History) -> HistoryResult<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.browse.confirming = false;
        let result = cx
            .global::<LocalHistory>()
            .store()
            .and_then(|store| change(store).map_err(|error| error.to_string()));
        match result {
            Ok(()) => {
                self.read_history(cx);
                if self.recent.terms.len() <= RECENT {
                    self.browse.all_recent = false;
                }
            }
            Err(error) => self.notice = Some(format!("无法更新搜索历史。{error}")),
        }
        self.active = None;
        self.focus(window, cx);
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.reset();
        cx.notify();
        let input = self.input.read(cx);
        let value = input.value();
        let term = value.trim();
        if term.is_empty()
            || input.is_composing()
            || !self.recent.suggest
            || looks_like_url(term)
            || LinkTarget::parse(term).is_some()
        {
            return;
        }
        let keyword = term.to_owned();
        let account = self.account;
        let api = application(cx);
        self.request = Some(cx.spawn(async move |view, cx| {
            let executor = cx.background_executor();
            executor.timer(Duration::from_millis(250)).await;
            let response = executor
                .spawn_read(Priority::Interactive, async move {
                    let cookie = api.search_cookie(account == SearchAccount::Incognito)?;
                    api.search().search_suggestions(&keyword, cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.request.take();
                view.suggestions = response.unwrap_or_default();
                cx.notify();
            });
        }));
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        if input.is_composing() {
            return;
        }
        if let Some(pick) = self.active.and_then(|i| self.choices.get(i)) {
            cx.emit(pick.clone().event());
            return;
        }
        let value = input.value();
        let term = value.trim();
        if let Some(link) = LinkTarget::parse(term) {
            cx.emit(PromptEvent::Link(link));
        } else if looks_like_url(term) {
            cx.notify();
        } else if !term.is_empty() {
            cx.emit(PromptEvent::Search(term.to_owned()));
        } else if let Some(action) = BrowseHints::entity(cx)
            .read(cx)
            .default_candidate()
            .map(|candidate| candidate.action.clone())
        {
            cx.emit(match action {
                SearchDefaultAction::Search(word) => PromptEvent::Search(word),
                SearchDefaultAction::Open(target) => PromptEvent::Link(target),
            });
            BrowseHints::entity(cx).clone().update(cx, BrowseHints::reload_default);
        }
    }
}

fn suggestions<'a>(term: &str, recent: &'a [String], remote: &'a [String]) -> Vec<(&'a str, bool)> {
    let query = term.to_lowercase();
    let mut seen = HashSet::from([query.clone()]);
    recent
        .iter()
        .filter(|word| word.to_lowercase().contains(&query))
        .map(|word| (word, true))
        .chain(remote.iter().map(|word| (word, false)))
        .map(|(word, history)| (word.trim(), history))
        .filter(|(word, _)| !word.is_empty() && seen.insert(word.to_lowercase()))
        .take(MATCHES)
        .collect()
}

fn icon(name: &'static str, palette: Palette) -> Icon {
    Icon::empty()
        .path(format!("iconoir/{name}.svg"))
        .size(ui::rem(15.))
        .text_color(rgb(palette.muted))
}

impl SearchPrompt {
    fn pick(&mut self, choice: Pick, label: String, cx: &Context<Self>) -> BaseButton {
        let index = self.choices.len();
        self.choices.push(choice.clone());
        let palette = self.palette;
        BaseButton::new(("search-choice", index))
            .accessibility_label(label)
            .min_w_0()
            .flex()
            .items_center()
            .justify_start()
            .rounded_md()
            .hover(move |button| button.bg(palette.hover_fill()).text_color(rgb(palette.accent)))
            .focus_visible(move |button| {
                button
                    .bg(palette.selection_fill())
                    .text_color(rgb(palette.selection_ink()))
            })
            .when(self.active == Some(index), |button| {
                button
                    .bg(palette.selection_fill())
                    .text_color(rgb(palette.selection_ink()))
                    .when(self.reveal, |button| {
                        let scroll = self.scroll.clone();
                        button.on_prepaint(move |bounds, window, _| {
                            window.on_next_frame(move |window, _| {
                                let viewport = scroll.bounds();
                                let delta = (viewport.top() - bounds.top()).max(px(0.))
                                    + (viewport.bottom() - bounds.bottom()).min(px(0.));
                                if delta != px(0.) {
                                    let mut offset = scroll.offset();
                                    offset.y += delta;
                                    scroll.set_offset(offset);
                                    window.refresh();
                                }
                            });
                        })
                    })
            })
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(choice.clone().event())))
    }

    fn row(
        &mut self,
        choice: Pick,
        label: String,
        leading: impl IntoElement,
        title: impl IntoElement,
        cx: &Context<Self>,
    ) -> BaseButton {
        let active = self.active == Some(self.choices.len());
        self.pick(choice, label, cx)
            .h(ui::rem(36.))
            .px_2()
            .gap_2()
            .child(leading)
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(active, |row| {
                row.child(div().flex_none().px_1().text_size(ui::rem(14.)).child("↵"))
            })
    }

    fn heading(&self, glyph: &'static str, title: &'static str) -> Div {
        div()
            .flex()
            .items_center()
            .h(ui::rem(34.))
            .mb_2()
            .gap_2()
            .pl_1()
            .child(
                div()
                    .flex_none()
                    .w(ui::rem(20.))
                    .flex()
                    .justify_center()
                    .child(icon(glyph, self.palette).size(ui::rem(16.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(ui::rem(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
    }

    fn expand_button(&self, history: bool, total: usize, cx: &Context<Self>) -> Button {
        let expanded = if history {
            self.browse.all_recent
        } else {
            self.browse.all_hot
        };
        Button::new(if history { "expand-history" } else { "expand-hot" })
            .custom(ui::browse::ghost_colors(self.palette.muted, self.palette, cx))
            .small()
            .label(if expanded {
                "收起".to_owned()
            } else {
                format!("全部 {total} 条")
            })
            .child(
                Icon::new(if expanded {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .size(ui::rem(13.)),
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                if history {
                    view.browse.all_recent = !expanded;
                } else {
                    view.browse.all_hot = !expanded;
                }
                view.active = None;
                view.focus(window, cx);
                cx.notify();
            }))
    }

    fn chip(&mut self, word: &str, history: bool, cx: &Context<Self>) -> Div {
        let index = self.choices.len();
        let palette = self.palette;
        let pick = self
            .pick(Pick::Search(word.into()), format!("搜索 {word}"), cx)
            .h(ui::rem(30.))
            .px_3()
            .when(history, |button| button.pr(ui::rem(28.)))
            .when(!history, |button| button.border_1().border_color(palette.panel_border()))
            .child(div().min_w_0().max_w(ui::rem(224.)).truncate().child(word.to_owned()));
        div()
            .relative()
            .flex()
            .items_center()
            .max_w_full()
            .min_w_0()
            .rounded_md()
            .text_size(ui::rem(12.))
            .child(pick)
            .when(history, |chip| {
                let term = word.to_owned();
                let remove =
                    ui::page::icon_button(("remove-history", index), IconName::X, "删除搜索历史")
                        .custom(
                            ui::browse::ghost_colors(palette.muted, palette, cx)
                                .hover_foreground(rgb(palette.danger.ink).into()),
                        )
                        .xsmall()
                        .size(ui::rem(20.))
                        .accessibility_label(format!("删除搜索历史 {term}"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.change_history(|store| store.remove_search(&term), window, cx);
                        }));
                chip.bg(rgb(palette.ink).opacity(0.065))
                    .child(div().absolute().right_1().occlude().child(remove))
            })
    }

    fn history_panel(&mut self, cx: &Context<Self>) -> Div {
        let heading = self.heading("clock-rotate-right", "最近搜索");
        let panel = div().flex_none();
        if self.browse.confirming {
            return panel.child(heading).child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .px_1()
                    .py_1()
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(self.palette.muted))
                            .child("清空全部搜索历史？"),
                    )
                    .child(Button::new("cancel-clear").ghost().xsmall().label("取消").on_click(
                        cx.listener(|view, _, window, cx| {
                            view.escape(window, cx);
                        }),
                    ))
                    .child(
                        Button::new("confirm-clear")
                            .ghost()
                            .xsmall()
                            .label("确认清空")
                            .text_color(rgb(self.palette.danger.ink))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.change_history(|store| store.clear_search_history(), window, cx);
                            })),
                    ),
            );
        }
        let total = self.recent.terms.len();
        let heading = heading
            .when(total > RECENT, |heading| heading.child(self.expand_button(true, total, cx)))
            .child(
                Button::new("clear-search-history")
                    .custom(ui::browse::ghost_colors(self.palette.muted, self.palette, cx))
                    .small()
                    .icon(IconName::Trash)
                    .label("清空")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.browse.confirming = true;
                        view.active = None;
                        view.focus(window, cx);
                        cx.notify();
                    })),
            );
        let mut chips = chips();
        for i in 0..if self.browse.all_recent {
            total
        } else {
            total.min(RECENT)
        } {
            chips = chips.child(self.chip(&self.recent.terms[i].clone(), true, cx));
        }
        panel.child(heading).child(chips)
    }

    fn idle(&mut self, narrow: bool, cx: &Context<Self>) -> Vec<Div> {
        let mut sections = Vec::new();
        if let Some(message) = &self.notice {
            sections.push(self.note(message.clone()));
        }
        if !self.recent.terms.is_empty() {
            sections.push(self.history_panel(cx));
        }
        let hints = BrowseHints::entity(cx).read(cx);
        let hot = hints.hot.as_ref();
        if let Some(hot) = hot {
            let words = hot.words();
            let heading = self
                .heading("fire-flame", "热搜")
                .when(words.len() > RANKED, |heading| {
                    heading.child(self.expand_button(false, words.len(), cx))
                });
            let body = if words.is_empty() {
                self.hint_status(hot)
            } else {
                let visible = if self.browse.all_hot {
                    words
                } else {
                    &words[..words.len().min(RANKED)]
                };
                let columns = if narrow { 1 } else { 2 };
                let mut grid = div().grid().grid_cols(columns as u16).gap_x_2();
                for (index, word) in visible.iter().enumerate() {
                    let rank = index + 1;
                    let number = div()
                        .flex_none()
                        .size(ui::rem(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_features(ui::tabular_numbers())
                        .text_size(ui::rem(12.))
                        .text_color(rgb(self.palette.muted))
                        .when(rank <= 3, |number| {
                            number
                                .text_color(rgb(self.palette.accent))
                                .text_size(ui::rem(14.))
                                .font_weight(FontWeight::BOLD)
                        })
                        .child(rank.to_string());
                    grid = grid.child(
                        self.row(
                            Pick::Search(word.clone()),
                            format!("第 {rank} 名，{word}"),
                            number,
                            word.clone(),
                            cx,
                        )
                        .w_full()
                        .h(ui::rem(38.))
                        .px_1(),
                    );
                }
                grid
            };
            sections.push(div().flex_none().child(heading).child(body));
        }
        if let Some(discovery) = hints.discovery.as_ref()
            && let Some(words) = discovery.discovery_words(hot)
        {
            let body = if words.is_empty() {
                self.hint_status(discovery)
            } else {
                chips().children(words.into_iter().map(|word| self.chip(word, false, cx)))
            };
            sections.push(div().flex_none().child(self.heading("globe", "搜索发现")).child(body));
        }
        sections
    }

    fn hint_status(&self, hint: &BrowseHint<Vec<String>>) -> Div {
        self.note(match hint {
            BrowseHint::Ready(_) => "暂无内容",
            BrowseHint::Loading { .. } => "正在加载…",
            BrowseHint::Failed(_) => "加载失败",
        })
    }

    fn note(&self, message: impl Into<String>) -> Div {
        div()
            .px_2()
            .py_2()
            .text_xs()
            .text_color(rgb(self.palette.muted))
            .child(message.into())
    }

    fn typed(&mut self, term: &str, cx: &Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap_0p5();
        let link = LinkTarget::parse(term);
        let (choice, label) = if let Some(target) = link {
            (Pick::Link(target), format!("打开「{term}」"))
        } else if looks_like_url(term) {
            return self.note("无法识别这个链接，请粘贴支持的哔哩哔哩内容链接。");
        } else {
            (Pick::Search(term.to_owned()), format!("搜索「{term}」"))
        };
        let query = matches!(choice, Pick::Search(_));
        let glyph = if query { "search" } else { "external-link" };
        body = body.child(self.row(choice, label.clone(), icon(glyph, self.palette), label, cx));
        if !query || !self.recent.suggest {
            return body;
        }
        if let Some(uid) = uid(term) {
            let label = format!("打开 UID {uid} 的主页");
            body = body.child(self.row(
                Pick::Link(LinkTarget::Page(LinkTarget::user_home(uid))),
                label.clone(),
                icon("user-circle", self.palette),
                label,
                cx,
            ));
        }
        let words = suggestions(term, &self.recent.terms, &self.suggestions)
            .into_iter()
            .map(|(word, history)| (word.to_owned(), history))
            .collect::<Vec<_>>();
        for (word, history) in words {
            let index = self.choices.len();
            let color = rgb(self.palette.accent).into();
            let highlights = ui_core::format::search_matches(&word, term)
                .into_iter()
                .map(|range| (range, HighlightStyle { color: Some(color), ..Default::default() }))
                .collect();
            let title = ui::inline_text(word.clone(), highlights, Vec::new());
            let glyph = if history { "clock-rotate-right" } else { "search" };
            let pick = self
                .row(
                    Pick::Search(word.clone()),
                    format!("搜索 {word}"),
                    icon(glyph, self.palette),
                    title,
                    cx,
                )
                .flex_1();
            body = body.child(
                div().flex().items_center().gap_1().child(pick).child(
                    Button::new(("fill-suggestion", index))
                        .custom(ui::browse::ghost_colors(self.palette.muted, self.palette, cx))
                        .small()
                        .icon(
                            Icon::new(IconName::ArrowUp)
                                .rotate(gpui_kit::Radians(-std::f32::consts::FRAC_PI_4)),
                        )
                        .tooltip("填入搜索框")
                        .accessibility_label(format!("填入 {word}"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.input.update(cx, |input, cx| {
                                input.replace_all(word.clone(), window, cx);
                                input.focus(window, cx);
                            });
                        })),
                ),
            );
        }
        body
    }
}

fn uid(term: &str) -> Option<NonZeroU64> {
    let digits = term
        .split_at_checked(3)
        .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("uid"))
        .map_or(term, |(_, digits)| digits.trim_start());
    numeric_uid(digits)
}

fn chips() -> Div {
    div().flex().flex_wrap().gap_2().px_1().pb_1()
}

fn toolbar_join(palette: Palette, expansion: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let top = bounds.top();
            let bottom = bounds.bottom();
            let reach = bounds.size.height * 1.5;
            let mut fill = PathBuilder::fill();
            let mut edge = PathBuilder::stroke(px(1.));
            for (x, sign) in [(bounds.left(), -1.), (bounds.right(), 1.)] {
                let side = x - px(0.5) * sign;
                let start = point(side + reach * sign, top + px(0.5));
                let end = point(side, bottom);
                let corner = point(side, start.y);
                edge.move_to(start);
                edge.curve_to(end, corner);
                if sign < 0. {
                    fill.move_to(point(start.x, top));
                    fill.curve_to(end, corner);
                } else {
                    fill.line_to(end);
                    fill.curve_to(point(start.x, top), corner);
                }
            }
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(
                    path,
                    linear_gradient(
                        180.,
                        linear_color_stop(rgb(palette.popover).blend(palette.navigation_center()), 0.),
                        linear_color_stop(rgb(palette.popover), 1.),
                    ),
                );
            }
            if let Ok(path) = edge.build() {
                window.paint_path(path, palette.panel_border());
            }
        },
    )
    .w_full()
    .h(ui::rem(14. * expansion))
}

impl Render for SearchPrompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div();
        }
        let value = self.input.read(cx).value();
        let term = value.trim();
        let width = self.width / ui::scale(window);
        let mut content = div().flex().flex_col().min_w_0();
        self.choices.clear();
        if term.is_empty() {
            let sections = self.idle(width < 365., cx);
            if sections.is_empty() {
                return div();
            }
            for (index, section) in sections.into_iter().enumerate() {
                content = content.child(section.when(index > 0, |section| {
                    section
                        .border_t_1()
                        .border_color(rgb(self.palette.ink).opacity(0.10))
                        .mt_4()
                        .pt_3()
                }));
            }
        } else {
            self.active.get_or_insert(0);
            content = content.child(self.typed(term, cx));
        }
        self.reveal = false;
        let candidates = div()
            .id("search-candidates")
            .w_full()
            .max_h(window.viewport_size().height * 0.7)
            .text_size(ui::rem(13.))
            .pb_4()
            .px(ui::rem(if width < 420. { 8. } else { 16. }))
            .opacity(self.expansion)
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .child(content)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .into_any_element();
        let candidates = if self.expansion < 1. {
            MotionReveal::new("search-reveal", self.expansion, candidates).into_any_element()
        } else {
            candidates
        };
        div()
            .w_full()
            .min_w_0()
            .rounded_b_lg()
            .shadow_lg()
            .occlude()
            .child(toolbar_join(self.palette, self.expansion))
            .child(
                div()
                    .w_full()
                    .bg(self.palette.popover_fill())
                    .text_color(rgb(self.palette.ink))
                    .rounded_b_lg()
                    .border_x_1()
                    .border_b_1()
                    .border_color(self.palette.panel_border())
                    .overflow_hidden()
                    .child(candidates),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_matches_precede_remote_words_without_repeating_the_query() {
        let history = ["旅行摄影", "风景摄影", "摄影"].map(String::from);
        let remote = ["风景摄影", "摄影", "摄影入门", "CAMERA", "camera"].map(String::from);
        assert_eq!(
            suggestions("摄影", &history, &remote),
            [
                ("旅行摄影", true),
                ("风景摄影", true),
                ("摄影入门", false),
                ("CAMERA", false),
            ]
        );
    }

    #[test]
    fn numeric_terms_allow_a_profile_or_a_regular_search() {
        assert_eq!(uid("123"), uid("UID 123"));
        assert_eq!(uid("Uid123"), NonZeroU64::new(123));
        assert!(uid("UID 0").is_none());
        assert!(uid("123a").is_none());
    }
}
