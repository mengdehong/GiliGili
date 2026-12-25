use super::*;
use crate::{
    composer::Draft,
    rich_text::{self, Run},
};
use nsh_core::{SubmitBehavior, element::input};
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq, Default)]
pub struct Message {
    pub key: u64,
    pub author: String,
    pub medal: Option<String>,
    pub parts: Vec<Run<()>>,
}

pub fn message(row: &Message, font: f32) -> View {
    let head = line()
        .flex_wrap()
        .child(row.medal.clone().map(|s| UserCard::badge(s, ACCENT)))
        .child(
            text(row.author.clone())
                .number_of_lines(1)
                .text_size(px(font * 0.9))
                .line_height(px(font * 16. / 13.))
                .font_weight(TITLE_WEIGHT)
                .text_color(ACCENT),
        );
    view()
        .min_w_0()
        .flex_1()
        .child((!row.author.is_empty() || row.medal.is_some()).then_some(head))
        .child(
            rich_text::paragraph(row.parts.clone(), font, false, |_| {})
                .line_height(px(font * 18. / 13.))
                .test_id("live-message"),
        )
}

pub type Rows = Vec<Arc<Message>>;

pub fn map_rows<T>(
    previous: &Rows,
    items: impl Iterator<Item = (u64, T)>,
    map: impl Fn(u64, T) -> Message,
) -> Rows {
    let mut previous = previous.iter().peekable();
    items
        .map(|(id, m)| {
            while previous.peek().is_some_and(|r| r.key < id) {
                previous.next();
            }
            previous
                .next_if(|row| row.key == id)
                .cloned()
                .unwrap_or_else(|| Arc::new(map(id, m)))
        })
        .collect()
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) struct Tail(Option<Rows>);
impl Tail {
    pub fn paused(&self) -> bool {
        self.0.is_some()
    }
    pub fn visible(&self, latest: impl FnOnce() -> Rows) -> Rows {
        self.0.clone().unwrap_or_else(latest)
    }
    pub fn scroll(&mut self, rows: &Rows, distance: f32) {
        if distance <= 2. || rows.is_empty() {
            self.latest()
        } else if !self.paused() {
            self.0 = Some(rows.clone())
        }
    }
    pub fn latest(&mut self) {
        self.0 = None
    }
}

fn feed(style: Style, rows: Memo<Rows>, tail: Signal<Tail>) -> View {
    let visible = computed(move || tail.with(|t| t.visible(|| rows.get())));
    let scroll = element_ref();
    effect(move || {
        if !rows.with(Vec::is_empty) && !tail.with(Tail::paused) {
            scroll.scroll_to_end(false);
        }
    });
    let list = list(
        move || visible.with(Vec::len),
        move |at| {
            let current = computed(move || {
                let i = at.index();
                visible.with(|r| r.get(i).cloned())
            });
            dynamic(move || {
                let row = current.get()?;
                Some(
                    line()
                        .items_start()
                        .child(message(&row, style.get().typography.body)),
                )
            })
        },
    )
    .test_id("live-feed")
    .alignment(nsh_core::ListAlignment::Bottom)
    .flex_1()
    .element_ref(&scroll)
    .estimated_item_size(px(42.))
    .content_padding(px(10.))
    .row_gap(px(6.))
    .on_scroll(move |e: &ScrollEvent| {
        let remaining = e.content_size.height.0 - e.size.height.0 - e.offset.y.0;
        if tail.with_untracked(Tail::paused) != (remaining > 2.) {
            rows.with_untracked(|r| tail.update(|t| t.scroll(r, remaining)));
        }
    });
    view().flex_1().min_h_0().child(list).child(when(
        move || tail.with(Tail::paused),
        move || {
            view()
                .absolute()
                .bottom(px(8.))
                .w_full()
                .items_center()
                .pointer_events(PointerEvents::BoxNone)
                .child(
                    controls::pill_button(
                        style,
                        None,
                        "回到最新 ↓",
                        || false,
                        || false,
                        move || tail.update(Tail::latest),
                    )
                    .bg(POPOVER)
                    .test_id("live-latest"),
                )
        },
    ))
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Highlight {
    pub key: u64,
    pub author: String,
    pub text: String,
    pub price: u32,
    pub seconds: u64,
}
impl Highlight {
    pub fn tint(&self) -> u32 {
        match self.price {
            0..=49 => 0x3273b9,
            50..=99 => 0x168477,
            100..=499 => 0xa76916,
            500..=999 => 0xb5512b,
            _ => 0xb43150,
        }
    }
}
pub(crate) fn countdown(seconds: u64) -> String {
    match seconds {
        0 => "已结束".into(),
        1..=60 => format!("{seconds} 秒"),
        _ => format!("{} 分", seconds.div_ceil(60)),
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ticker(Option<(u64, bool)>);
impl Ticker {
    pub fn select(&mut self, key: u64, expanded: bool) {
        self.0 = Some((key, expanded))
    }
    pub fn current(self, items: &[Highlight]) -> Option<(usize, bool)> {
        self.0
            .and_then(|(id, open)| Some((items.iter().position(|item| item.key == id)?, open)))
            .or_else(|| (!items.is_empty()).then_some((0, false)))
    }
}

fn ticker(style: Style, items: Memo<Vec<Highlight>>) -> View {
    let selected = signal(Ticker::default());
    view().flex_none().child(dynamic(move || {
        let items = items.get();
        let (i, expanded) = selected.get().current(&items)?;
        let item = items.get(i)?;
        let key = item.key;
        let select = move |key, open| selected.update(|s| s.select(key, open));
        let nav = |index: usize, icon, label| {
            let id = items.get(index)?.key;
            Some(controls::sized_icon_button(
                style,
                icon,
                label,
                16.,
                || false,
                || false,
                move || select(id, expanded),
            ))
        };
        let title = format!(
            "¥{}  {}  {}",
            item.price,
            item.author,
            countdown(item.seconds)
        );
        let trigger = line()
            .flex_1()
            .rounded(px(6.))
            .bg(rgb(item.tint()))
            .p(px(6.))
            .role(AccessibilityRole::Button)
            .label(title.clone())
            .test_id("live-super-chat")
            .on_press(move || select(key, !expanded))
            .child(
                text(format!("¥{}", item.price))
                    .text_color(rgb(0xffffff))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.)),
            )
            .child(
                text(item.author.clone())
                    .flex_1()
                    .number_of_lines(1)
                    .text_size(px(13.))
                    .text_color(rgb(0xffffff)),
            )
            .child(
                text(countdown(item.seconds))
                    .text_size(px(12.))
                    .text_color(rgb(0xffffff)),
            )
            .child(icons::icon(
                if expanded {
                    icons::CHEVRON_UP
                } else {
                    icons::CHEVRON_DOWN
                },
                13.,
                || rgb(0xffffff),
            ));
        Some(
            view()
                .p(px(6.))
                .gap(px(5.))
                .child(
                    line()
                        .child(i.checked_sub(1).and_then(|n| nav(n, icons::BACK, "上一条")))
                        .child(trigger)
                        .child(nav(i + 1, icons::CHEVRON_RIGHT, "下一条")),
                )
                .child(expanded.then(|| {
                    line().child(
                        scroll()
                            .flex_1()
                            .max_h(px(80.))
                            .child(text(item.text.clone()).text_size(px(14.)).text_color(INK)),
                    )
                })),
        )
    }))
}

#[derive(Clone, PartialEq, Eq, Default)]
pub enum Gate {
    Unavailable(String),
    #[default]
    Ready,
    Sending,
    Cooldown,
}
impl Gate {
    pub fn can_send(&self, s: &str, composing: bool) -> bool {
        *self == Self::Ready && !composing && !s.trim().is_empty()
    }
}
pub(crate) fn insert(text: &mut String, selection: Option<(u32, u32)>, label: &str) -> u32 {
    use nsh_core::text_edit::{byte_to_utf16, utf16_to_byte};
    let (start, end) = selection.map_or((text.len(), text.len()), |(a, b)| {
        (utf16_to_byte(text, a.min(b)), utf16_to_byte(text, a.max(b)))
    });
    text.replace_range(start..end, label);
    byte_to_utf16(text, start + label.len())
}

#[derive(Clone, PartialEq, Eq)]
pub enum EmoteAction {
    Insert,
    Send(String),
    Locked(String),
}
#[derive(Clone, PartialEq, Eq)]
pub struct Emote {
    pub label: String,
    pub image: Option<String>,
    pub action: EmoteAction,
}
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Data<T> {
    #[default]
    Loading,
    Failed(String),
    Ready(T),
}

#[derive(Default, Clone, PartialEq, Eq)]
pub struct Composer {
    pub gate: Gate,
    pub emotes: Option<Data<Vec<Emote>>>,
}

fn composer(
    style: Style,
    model: Memo<Composer>,
    draft: Draft,
    send: impl Fn(Action) + Copy + 'static,
) -> View {
    let composing = signal(false);
    let selection = stored(None);
    let available = move || !model.with(|m| matches!(m.gate, Gate::Unavailable(_)));
    let active = move || {
        draft
            .text
            .with(|s| model.with(|m| m.gate.can_send(s, composing.get())))
    };
    let submit = move |s: &str| {
        if model.with_untracked(|m| m.gate.can_send(s, composing.get_untracked())) {
            send(Action::Send(s.to_owned()))
        }
    };
    let trigger = element_ref();
    let width = signal(300.);
    let field = input()
        .test_id("live-input")
        .element_ref(&draft.input)
        .flex_1()
        .min_w_0()
        .h(px(36.))
        .px(px(9.))
        .rounded(px(6.))
        .bg(INPUT)
        .text_color(INK)
        .text_size(px(14.))
        .placeholder_color(Hsla::from(MUTED.rgba()))
        .placeholder(move || {
            model.with(|m| match &m.gate {
                Gate::Unavailable(reason) => reason.clone(),
                _ => "发条弹幕…".to_owned(),
            })
        })
        .return_key_type(ReturnKeyType::Send)
        .submit_behavior(SubmitBehavior::Submit)
        .disabled(move || !available())
        .value(move || draft.text.get())
        .on_focus(move || draft.focused.set(true))
        .on_blur(move || draft.focused.set(false))
        .on_composition_change(move |e: &Composition| composing.set(e.composing))
        .on_selection_change(move |s: &nsh_core::element::Selection| {
            selection.replace(Some((s.start, s.end)));
        })
        .on_change(move |s: &str| draft.text.set(s.to_owned()))
        .on_submit(submit);
    let submit_button = controls::button(
        style,
        None,
        move || {
            model.with(|m| match m.gate {
                Gate::Cooldown => "已发送",
                Gate::Sending => "发送中",
                _ => "发送",
            })
        },
        ButtonVariant::Primary,
        || false,
        || false,
        active,
        move || submit(&draft.text.get_untracked()),
    )
    .test_id("live-send")
    .h(px(30.));
    view()
        .flex_none()
        .p(px(8.))
        .gap(px(4.))
        .border_t_1()
        .border_color(BORDER)
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(
            line().child(field).child(
                button(style, "表情", Action::ToggleEmotes, send)
                    .element_ref(&trigger)
                    .test_id("live-emotes")
                    .disabled(move || !available()),
            ),
        )
        .child(
            line()
                .justify_end()
                .child(caption(move || {
                    draft.text.with(|s| format!("{} 字", s.chars().count()))
                }))
                .child(submit_button),
        )
        .child(dynamic(move || {
            let options = model.get();
            Some(emote_picker::popover(
                style,
                trigger,
                width,
                options.emotes?,
                options.gate != Gate::Ready,
                move |item| match &item.action {
                    EmoteAction::Locked(reason) => send(Action::Feedback(reason.clone())),
                    EmoteAction::Send(id) => send(Action::SendEmote(id.clone())),
                    EmoteAction::Insert => {
                        if composing.get_untracked() {
                            return;
                        }
                        let mut text = draft.text.get_untracked();
                        let caret = insert(&mut text, selection.get(), &item.label);
                        draft.text.set(text);
                        selection.replace(Some((caret, caret)));
                        send(Action::Close);
                        draft.input.focus();
                        draft.input.set_selection(caret, caret);
                    }
                },
                send,
            ))
        }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Chat,
    Online,
    Rank,
    Notice,
}
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Ranking {
    pub period: usize,
    pub entries: Data<Vec<(String, String)>>,
}

#[derive(Clone, PartialEq, Default)]
pub struct Chat {
    pub tab: Tab,
    pub status: String,
    pub rows: Rows,
    pub highlights: Vec<Highlight>,
    pub composer: Composer,
    pub ranking: Ranking,
    pub info: RoomInfo,
    pub related: Option<Related>,
}
pub fn chat_panel(
    style: Style,
    model: Memo<Chat>,
    draft: Draft,
    send: impl Fn(Action) + Copy + 'static,
) -> View {
    let tab = computed(move || model.with(|m| m.tab));
    let rows = computed(move || model.with(|m| m.rows.clone()));
    let status = computed(move || model.with(|m| m.status.clone()));
    let compose = computed(move || model.with(|m| m.composer.clone()));
    let highlights = computed(move || model.with(|m| m.highlights.clone()));
    let ranking = computed(move || model.with(|m| m.ranking.clone()));
    let details = computed(move || model.with(|m| (m.info.clone(), m.related.clone())));
    let tail = signal(Tail::default());
    effect(move || {
        if (tab.get() != Tab::Chat || rows.with(Vec::is_empty)) && tail.with(Tail::paused) {
            tail.update(Tail::latest);
        }
    });
    let tabs = ScrollableTabs::new().view(
        style,
        || {
            ["聊天", "在线", "贡献榜", "公告"]
                .map(TabItem::new)
                .to_vec()
        },
        move || tab.get() as usize,
        || None,
        move |i| {
            if let Some(t) = [Tab::Chat, Tab::Online, Tab::Rank, Tab::Notice].get(i) {
                send(Action::Tab(*t))
            }
        },
    );
    view()
        .flex_1()
        .min_h_0()
        .child(line().flex_none().child(tabs.flex_1()))
        .child(dynamic(move || match tab.get() {
            Tab::Chat => view()
                .flex_1()
                .min_h_0()
                .child(ticker(style, highlights))
                .child(when(
                    move || !status.with(String::is_empty) && !rows.with(Vec::is_empty),
                    move || caption(move || status.get()).px(px(8.)),
                ))
                .child(
                    when(
                        move || rows.with(Vec::is_empty),
                        move || {
                            Notice::Empty.panel(
                                style,
                                move || {
                                    if status.with(String::is_empty) {
                                        "等待直播间弹幕…".to_owned()
                                    } else {
                                        status.get()
                                    }
                                },
                                None,
                            )
                        },
                    )
                    .otherwise(move || feed(style, rows, tail)),
                )
                .child(composer(style, compose, draft, send)),
            Tab::Online | Tab::Rank => view().flex_1().min_h_0().child(dynamic(move || {
                let rank = ranking.get();
                let mut body = view().flex_1().min_h_0();
                if tab.get() == Tab::Rank {
                    body = body.child(
                        line().flex_wrap().children(
                            [(1, "日榜"), (2, "周榜"), (3, "月榜")]
                                .into_iter()
                                .map(|(i, s)| {
                                    controls::check_button(
                                        style,
                                        s,
                                        || false,
                                        move || rank.period == i,
                                        || true,
                                        move || send(Action::Rank(i)),
                                    )
                                }),
                        ),
                    );
                }
                let content = match rank.entries {
                    Data::Loading => Notice::Loading.panel(style, "正在加载榜单…", None),
                    Data::Failed(e) => Notice::Error.action(
                        style,
                        e,
                        "重试",
                        || false,
                        move || send(Action::Rank(rank.period)),
                    ),
                    Data::Ready(items) if items.is_empty() => {
                        Notice::Empty.panel(style, "当前榜单暂无数据", None)
                    }
                    Data::Ready(items) => {
                        let len = items.len();
                        let items = stored(items);
                        view().flex_1().child(
                            list(len, move |at| {
                                dynamic(move || {
                                    let i = at.index();
                                    let (name, score) =
                                        items.with(|items| items.get(i).cloned())?;
                                    Some(
                                        line()
                                            .h(px(34.))
                                            .child(caption((i + 1).to_string()))
                                            .child(
                                                text(name)
                                                    .text_color(INK)
                                                    .flex_1()
                                                    .number_of_lines(1),
                                            )
                                            .child(caption(score)),
                                    )
                                })
                            })
                            .flex_1()
                            .content_padding(px(10.))
                            .estimated_item_size(px(34.)),
                        )
                    }
                };
                body.child(content)
            })),
            Tab::Notice => view().flex_1().min_h_0().child(dynamic(move || {
                let (info, related) = details.get();
                scroll()
                    .flex_1()
                    .child(room_info(style, info, send))
                    .child(related.map(|m| related_strip(style, m, send)))
            })),
        }))
}
