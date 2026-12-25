use super::*;
use crate::{
    composer::Draft,
    emote_picker::{self, Choice, Pack, Panel, Selection},
    rich_text::{self, Run},
};
use nsh_core::{SubmitBehavior, element::input};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Badge {
    Medal(String, bool),
    Guard(String),
    Admin,
    Wealth(String),
    Anchor,
}
impl Badge {
    pub fn label(&self) -> &str {
        match self {
            Self::Medal(s, _) | Self::Guard(s) | Self::Wealth(s) => s,
            Self::Admin => "房管",
            Self::Anchor => "主播",
        }
    }
    fn view(&self) -> View {
        let tone = match self {
            Self::Medal(_, false) => MUTED,
            Self::Guard(_) | Self::Wealth(_) => status::WARNING,
            _ => ACCENT,
        };
        UserCard::badge(self.label().to_owned(), tone, 1., 1.)
    }
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct Message {
    pub key: u64,
    pub author: String,
    pub reply: Option<String>,
    pub badges: Vec<Badge>,
    pub parts: Vec<Run<()>>,
}

pub fn message(row: &Message, font: f32) -> View {
    let head = line()
        .flex_wrap()
        .children(row.badges.iter().map(Badge::view))
        .child(
            text(row.author.clone())
                .number_of_lines(1)
                .text_size(px(font * 0.9))
                .line_height(px(font * 16. / 13.))
                .font_weight(TITLE_WEIGHT)
                .text_color(ACCENT),
        )
        .child(row.reply.as_ref().map(|s| caption(format!("回复 @{s}"))));
    view()
        .min_w_0()
        .flex_1()
        .child((!row.author.is_empty() || !row.badges.is_empty()).then_some(head))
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
pub struct Tail(Option<Rows>);
impl Tail {
    pub fn paused(&self) -> bool {
        self.0.is_some()
    }
    pub fn visible<'a>(&'a self, rows: &'a Rows) -> &'a Rows {
        self.0.as_ref().unwrap_or(rows)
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

fn feed(
    style: Style,
    rows: Memo<Rows>,
    actions: bool,
    tail: Signal<Tail>,
    send: impl Dispatch,
) -> View {
    let visible = computed(move || tail.with(|t| t.0.clone().unwrap_or_else(|| rows.get())));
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
                let key = row.key;
                let open = move || send(Action::Select(key));
                let body = message(
                    &row,
                    if actions {
                        style.get().typography.label
                    } else {
                        style.get().typography.body
                    },
                );
                Some(line().items_start().child(body).when(actions, |v| {
                    v.hover(|v| v.bg(HOVER))
                        .on_long_press(open)
                        .on_context_menu(move |_: &ContextMenuEvent| open())
                }))
            })
        },
    )
    .test_id("live-feed")
    .alignment(nsh_core::ListAlignment::Bottom)
    .flex_1()
    .element_ref(&scroll)
    .estimated_item_size(px(42.))
    .content_padding(px(10.))
    .row_gap(px(if actions { 4. } else { 6. }))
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
pub fn countdown(seconds: u64) -> String {
    match seconds {
        0 => "已结束".into(),
        1..=60 => format!("{seconds} 秒"),
        _ => format!("{} 分", seconds.div_ceil(60)),
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Ticker(Option<(u64, bool)>);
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

pub fn super_chat_card(item: &Highlight, scale: f32) -> View {
    view()
        .p(px(8.))
        .rounded(px(6.))
        .bg(rgb(item.tint()))
        .gap(px(3.))
        .child(
            text(format!(
                "¥{}   {}   {}",
                item.price,
                item.author,
                countdown(item.seconds)
            ))
            .text_color(rgb(0xffffff))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(13. * scale))
            .number_of_lines(1),
        )
        .child(
            text(item.text.clone())
                .text_size(px(14. * scale))
                .text_color(rgb(0xffffff))
                .number_of_lines(3),
        )
}

fn ticker(
    style: Style,
    items: Memo<Vec<Highlight>>,
    scale: f32,
    export: bool,
    send: impl Dispatch,
) -> View {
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
                    .text_size(px(13. * scale)),
            )
            .child(
                text(item.author.clone())
                    .flex_1()
                    .number_of_lines(1)
                    .text_size(px(13. * scale))
                    .text_color(rgb(0xffffff)),
            )
            .child(
                text(countdown(item.seconds))
                    .text_size(px(12. * scale))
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
                    line()
                        .child(
                            scroll().flex_1().max_h(px(80.)).child(
                                text(item.text.clone())
                                    .text_size(px(14. * scale))
                                    .text_color(INK),
                            ),
                        )
                        .child(export.then(|| button(style, "保存", Action::Save(key), send)))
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
pub fn clear_sent(text: &mut String, submitted: &str) -> bool {
    if text != submitted {
        return false;
    }
    text.clear();
    true
}
pub fn insert(text: &mut String, selection: Option<(u32, u32)>, label: &str) -> u32 {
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
    pub reply: Option<String>,
    pub feedback: Option<String>,
    pub emotes: Option<Data<Vec<Emote>>>,
    pub medal: Option<String>,
    pub toolbar: bool,
    pub shortcut: Option<String>,
}

pub fn composer(
    style: Style,
    model: Memo<Composer>,
    draft: Draft,
    desktop: bool,
    send: impl Fn(Action) + Copy + 'static,
) -> View {
    let toolbar = model.with_untracked(|m| m.toolbar);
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
    let framed = desktop && !toolbar;
    let scale = move || style.get().typography.body / 14.;
    let field = input()
        .test_id(if toolbar {
            "live-player-chat-input"
        } else {
            "live-input"
        })
        .element_ref(&draft.input)
        .flex_1()
        .min_w_0()
        .h(move || {
            px(if framed {
                22. * scale()
            } else if toolbar {
                26.
            } else {
                36.
            })
        })
        .px(px(if framed { 6. } else { 9. }))
        .rounded(px(if framed { 3. } else { 6. }))
        .when(!framed, |v| v.bg(INPUT))
        .text_color(INK)
        .text_size(move || px(if framed { 13. * scale() } else { 14. }))
        .placeholder_color(Hsla::from(MUTED.rgba()))
        .placeholder(move || {
            model.with(|m| match &m.gate {
                Gate::Unavailable(reason) => reason.clone(),
                _ if framed => "输入直播弹幕…".into(),
                _ => m
                    .shortcut
                    .as_ref()
                    .map(|s| format!("发条弹幕…   {s}"))
                    .unwrap_or_else(|| "发条弹幕…".to_owned()),
            })
        })
        .return_key_type(ReturnKeyType::Send)
        .submit_behavior(SubmitBehavior::Submit)
        .disabled(move || !available())
        .value(move || draft.text.get())
        .on_focus(move || {
            draft.focused.set(true);
            if toolbar {
                send(Action::FocusPlayerInput)
            } else if desktop {
                send(Action::InputFocusChanged)
            }
        })
        .on_blur(move || {
            draft.focused.set(false);
            if desktop {
                send(Action::InputFocusChanged)
            }
        })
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
    .h(px(if toolbar { 24. } else { 30. }));
    if toolbar {
        on_host_event("live-submit", move |_| submit(&draft.text.get_untracked()));
        return line()
            .size_full()
            .child(field)
            .child(submit_button.px(px(5.)));
    }
    let emotes = if desktop {
        controls::sized_icon_button(
            style,
            include_str!("../../../../assets/icons/iconoir/emoji-satisfied.svg"),
            "表情",
            24. * scale(),
            || false,
            || false,
            move || send(Action::Toggle(Tool::Emotes)),
        )
    } else {
        button(style, "表情", Action::Toggle(Tool::Emotes), send)
    };
    view()
        .flex_none()
        .p(move || px(if desktop { 7. * scale() } else { 8. }))
        .gap(px(if desktop { 3. } else { 4. }))
        .when(desktop, |v| v.bg(CHROME))
        .border_t_1()
        .border_color(BORDER)
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(dynamic(move || {
            model.get().reply.map(|s| {
                line()
                    .child(caption(format!("回复 @{s}")).flex_1())
                    .child(button(style, "取消回复", Action::CancelReply, send))
            })
        }))
        .child(
            line()
                .when(desktop, |v| {
                    v.bg(hairline)
                        .border_1()
                        .rounded(px(4.))
                        .border_color(move || {
                            if draft.focused.get() {
                                ACCENT.rgba()
                            } else {
                                hairline_strong()
                            }
                        })
                })
                .child(field)
                .child(
                    emotes
                        .element_ref(&trigger)
                        .test_id("live-emotes")
                        .disabled(move || !available()),
                ),
        )
        .child(
            line()
                .child(dynamic(move || {
                    model.get().medal.map(|s| {
                        if desktop {
                            controls::button(
                                style,
                                Some(icons::TROPHY),
                                s,
                                ButtonVariant::Ghost,
                                || false,
                                || false,
                                || true,
                                move || send(Action::Toggle(Tool::Medals)),
                            )
                            .px(px(6.))
                            .gap(px(3.))
                            .h(px(26. * scale()))
                            .max_w(px(110. * scale()))
                        } else {
                            button(style, s, Action::Toggle(Tool::Medals), send).max_w(px(100.))
                        }
                    })
                }))
                .child(caption(move || model.get().feedback.unwrap_or_default()).flex_1())
                .child((!desktop).then(|| {
                    caption(move || draft.text.with(|s| format!("{} 字", s.chars().count())))
                }))
                .child(submit_button.when(desktop, |v| {
                    v.min_w(move || px(60. * scale()))
                        .h(move || px(26. * scale()))
                        .rounded(px(6.))
                        .opacity(move || if available() { 1. } else { 0.45_f32 })
                })),
        )
        .child(dynamic(move || {
            let options = model.get();
            let mut choices = vec![];
            let panel = match options.emotes? {
                Data::Loading => Panel::Loading,
                Data::Failed(e) => Panel::Failed(e),
                Data::Ready(items) => {
                    let entries = items
                        .iter()
                        .map(|e| match &e.image {
                            Some(source) => Choice::Image {
                                source: source.clone(),
                                label: e.label.clone(),
                                large: false,
                            },
                            None => Choice::Text(e.label.clone()),
                        })
                        .collect();
                    choices = items;
                    Panel::Ready {
                        packs: vec![Pack {
                            name: "直播表情".into(),
                            cover: None,
                        }],
                        selected: 0,
                        items: entries,
                        disabled: options.gate != Gate::Ready,
                    }
                }
            };
            Some(emote_picker::popover(
                trigger,
                width,
                panel,
                move |pick| {
                    let Selection::Item(index) = pick else { return };
                    let Some(item) = choices.get(index) else {
                        return;
                    };
                    match &item.action {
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
                    }
                },
                move || send(Action::Close),
                move || send(Action::Retry),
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Emotes,
    Medals,
    Shields,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAction {
    Info,
    Copy,
    Reply,
    Block,
    Report,
    Reason(usize),
    Confirm,
}
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Ranking {
    pub period: usize,
    pub entries: Data<Vec<(String, String)>>,
}
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Medals {
    pub automatic: bool,
    pub filter: usize,
    pub hidden: Option<bool>,
    pub worn_only: Option<bool>,
    pub items: Vec<(NonZeroU64, String, bool)>,
    pub more: bool,
}
#[derive(Clone, PartialEq, Eq)]
pub enum Tools {
    Shields {
        keywords: Vec<String>,
        users: Vec<(NonZeroU64, String)>,
    },
    Medals(Medals),
    Message {
        row: Message,
        sender: Option<NonZeroU64>,
        report: bool,
        info: Option<String>,
    },
    Report {
        text: String,
        reasons: Vec<String>,
        selected: Option<usize>,
    },
}
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Auxiliary {
    pub body: Option<Tools>,
    pub status: Option<String>,
    pub retry: bool,
    pub busy: bool,
}

fn auxiliary(style: Style, model: Auxiliary, shield: Signal<String>, send: impl Dispatch) -> View {
    let mut body = view().gap(px(4.)).p(px(6.));
    let mut buttons = line().flex_wrap();
    let choice = |s: String, active: bool, a: Action| {
        controls::button(
            style,
            None,
            s,
            ButtonVariant::Ghost,
            || false,
            move || active,
            || true,
            move || send(a.clone()),
        )
        .h(px(30.))
    };
    match model.body {
        Some(Tools::Shields { keywords, users }) => {
            let add = move |user| send(Action::AddShield(shield.get_untracked(), user));
            body = body
                .child(
                    input()
                        .placeholder("关键词或用户 UID")
                        .on_focus(move || send(Action::InputFocusChanged))
                        .on_blur(move || send(Action::InputFocusChanged))
                        .value(move || shield.get())
                        .text_color(INK)
                        .bg(INPUT)
                        .h(px(32.))
                        .px(px(6.))
                        .on_change(move |s: &str| shield.set(s.to_owned()))
                        .on_submit(move |_: &str| add(false)),
                )
                .child(
                    line().children(["屏蔽关键词", "屏蔽 UID"].into_iter().enumerate().map(
                        |(i, s)| {
                            controls::pill_button(
                                style,
                                None,
                                s,
                                || false,
                                || false,
                                move || add(i == 1),
                            )
                        },
                    )),
                );
            for word in keywords {
                buttons = buttons.child(button(
                    style,
                    format!("{word} ×"),
                    Action::RemoveKeyword(word),
                    send,
                ));
            }
            for (id, name) in users {
                buttons = buttons.child(button(
                    style,
                    format!("{name} {id} ×"),
                    Action::RemoveUser(id),
                    send,
                ));
            }
        }
        Some(Tools::Medals(m)) => {
            let mut settings =
                line()
                    .flex_wrap()
                    .child(choice("自动佩戴".into(), m.automatic, Action::AutoWear));
            for (i, label) in ["全部粉丝牌", "只显示已点亮", "隐藏粉丝牌"]
                .into_iter()
                .enumerate()
            {
                settings = settings.child(choice(label.into(), m.filter == i, Action::Filter(i)))
            }
            for (hide, flag, label) in [
                (true, m.hidden, "空间隐藏直播勋章"),
                (false, m.worn_only, "只展示佩戴中的勋章"),
            ] {
                if let Some(v) = flag {
                    settings =
                        settings.child(choice(label.into(), v, Action::MedalDisplay(hide, !v)))
                }
            }
            body = body.child(settings);
            for (id, s, on) in m.items {
                body = body.child(line().child(caption(s).flex_1()).child(button(
                    style,
                    if on { "取下" } else { "佩戴" },
                    Action::Wear((!on).then_some(id)),
                    send,
                )))
            }
            if m.more {
                buttons = buttons.child(button(style, "加载更多", Action::MoreMedals, send))
            }
        }
        Some(Tools::Message {
            row,
            sender,
            report,
            info,
        }) => {
            body = body.child(message(&row, 14.));
            if let Some(s) = info {
                body = body.child(text(s).text_color(MUTED).text_size(px(12.)))
            } else {
                buttons = buttons
                    .child(button(
                        style,
                        "查看信息",
                        Action::Message(MessageAction::Info),
                        send,
                    ))
                    .child(button(
                        style,
                        "复制弹幕",
                        Action::Message(MessageAction::Copy),
                        send,
                    ));
                if let Some(uid) = sender {
                    buttons = buttons
                        .child(button(style, "发送者主页", Action::Space(uid), send))
                        .child(button(
                            style,
                            "回复",
                            Action::Message(MessageAction::Reply),
                            send,
                        ))
                        .child(button(
                            style,
                            "屏蔽发送者",
                            Action::Message(MessageAction::Block),
                            send,
                        ));
                }
                if report {
                    buttons = buttons.child(button(
                        style,
                        "举报弹幕",
                        Action::Message(MessageAction::Report),
                        send,
                    ));
                }
            }
        }
        Some(Tools::Report {
            text,
            reasons,
            selected,
        }) => {
            body = body.child(caption(format!("选择举报原因 · {text}")));
            for (i, s) in reasons.into_iter().enumerate() {
                buttons = buttons.child(choice(
                    s,
                    selected == Some(i),
                    Action::Message(MessageAction::Reason(i)),
                ))
            }
            if selected.is_some() && !model.busy {
                buttons = buttons.child(button(
                    style,
                    "确认举报",
                    Action::Message(MessageAction::Confirm),
                    send,
                ))
            }
        }
        None => {}
    }
    if model.retry {
        buttons = buttons.child(button(style, "重试", Action::Retry, send));
    }
    body = body.child(buttons).child(model.status.map(caption));
    sheet::popover_surface(
        view().max_h(px(238.)).child(
            line()
                .child(scroll().flex_1().max_h(px(230.)).child(body))
                .child(button(style, "关闭", Action::Close, send)),
        ),
    )
}

#[derive(Clone, PartialEq, Default)]
pub struct Chat {
    pub tab: Tab,
    pub status: String,
    pub rows: Rows,
    pub highlights: Vec<Highlight>,
    pub scale: f32,
    pub composer: Composer,
    pub tools: Option<Auxiliary>,
    pub ranking: Ranking,
    pub info: RoomInfo,
    pub related: Option<Related>,
}
pub fn chat_panel(
    style: Style,
    model: Memo<Chat>,
    draft: Draft,
    shield: Signal<String>,
    desktop: bool,
    send: impl Fn(Action) + Copy + 'static,
) -> View {
    let tab = computed(move || model.with(|m| m.tab));
    let rows = computed(move || model.with(|m| m.rows.clone()));
    let status = computed(move || model.with(|m| m.status.clone()));
    let compose = computed(move || model.with(|m| m.composer.clone()));
    let tools = computed(move || model.with(|m| m.tools.clone()));
    let highlights = computed(move || model.with(|m| m.highlights.clone()));
    let scale = computed(move || model.with(|m| if m.scale > 0. { m.scale } else { 1. }));
    let ranking = computed(move || model.with(|m| m.ranking.clone()));
    let details = computed(move || model.with(|m| (m.info.clone(), m.related.clone())));
    let tail = signal(Tail::default());
    effect(move || {
        if (tab.get() != Tab::Chat || rows.with(Vec::is_empty)) && tail.with(Tail::paused) {
            tail.update(Tail::latest);
        }
    });
    let top = if desktop {
        let chat = move || tab.get() == Tab::Chat;
        let size = style.get().typography.body * 1.8;
        line()
            .flex_none()
            .gap(px(0.))
            .px(px(6.))
            .bg(CHROME)
            .border_b_1()
            .border_color(BORDER)
            .child(tab_button(style, "聊天".into(), chat, move || {
                send(Action::Tab(Tab::Chat))
            }))
            .child(tab_button(
                style,
                "贡献榜".into(),
                move || !chat(),
                move || send(Action::Tab(Tab::Rank)),
            ))
            .child(view().flex_1())
            .child(when(chat, move || {
                line()
                    .gap(px(0.))
                    .child(controls::sized_icon_button(
                        style,
                        icons::SHIELD,
                        "屏蔽",
                        size,
                        || false,
                        || false,
                        move || send(Action::Toggle(Tool::Shields)),
                    ))
                    .child(
                        controls::sized_icon_button(
                            style,
                            icons::ERASE,
                            "清屏",
                            size,
                            || false,
                            || false,
                            move || send(Action::Clear),
                        )
                        .test_id("live-chat-clear"),
                    )
                    .child(
                        controls::sized_icon_button(
                            style,
                            icons::MOVE_DOWN,
                            "回到底部",
                            size,
                            || false,
                            || false,
                            move || tail.update(Tail::latest),
                        )
                        .test_id("live-chat-bottom"),
                    )
            }))
    } else {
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
        line().flex_none().child(tabs.flex_1())
    };
    view()
        .flex_1()
        .min_h_0()
        .child(top)
        .child(dynamic(move || match tab.get() {
            Tab::Chat => view()
                .flex_1()
                .min_h_0()
                .child(dynamic(move || {
                    ticker(style, highlights, scale.get(), desktop, send)
                }))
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
                    .otherwise(move || feed(style, rows, desktop, tail, send)),
                )
                .child(dynamic(move || {
                    tools.get().map(|m| auxiliary(style, m, shield, send))
                }))
                .child(composer(style, compose, draft, desktop, send)),
            Tab::Online | Tab::Rank => view().flex_1().min_h_0().child(dynamic(move || {
                let rank = ranking.get();
                let mut body = view().flex_1().min_h_0();
                if desktop || tab.get() == Tab::Rank {
                    body = body.child(
                        line().flex_wrap().children(
                            ["在线榜", "日榜", "周榜", "月榜"]
                                .into_iter()
                                .enumerate()
                                .skip(usize::from(!desktop))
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
                    .child(room_info(style, info, send, desktop))
                    .child(related.map(|m| related_strip(style, m, send)))
            })),
        }))
}
