//! The preview follows new messages. Opening the transcript freezes its rows
//! so that arrivals never move the selected message under the reader.
use std::{sync::Arc, time::SystemTime};

use mobile_client::live_chat::{self, Highlight, Row, Status as Connection};

use super::*;
use crate::kit::focus::{focus_border_width, shows_focus};
use crate::kit::sheet::{SheetConfig, adaptive_sheet};
use crate::policy::UiContext;
use crate::tokens::TypeScale;

#[derive(Clone, Copy)]
pub(super) struct Chat {
    pub enabled: Signal<bool>,
    pub room: Signal<Option<NonZeroU64>>,
    pub reading: Signal<bool>,
    status: Signal<String>,
    rows: Signal<Vec<Arc<Row>>>,
    highlights: Signal<Vec<Arc<Highlight>>>,
    read: Task,
    expiry: Task,
    focus: Signal<usize>,
    length: Stored<usize>,
    list: ElementRef,
}

impl Chat {
    pub fn new(shell: Shell) -> Self {
        let chat = Self {
            enabled: signal(false),
            room: signal(None),
            reading: signal(false),
            status: signal(String::new()),
            rows: signal(Vec::new()),
            highlights: signal(Vec::new()),
            read: Task::new(),
            expiry: Task::new(),
            focus: signal(0),
            length: stored(0),
            list: element_ref(),
        };
        let active = computed(move || {
            if chat.enabled.get() && lifecycle() == Lifecycle::Active && !shell.in_pip.get() {
                chat.room.get()
            } else {
                None
            }
        });
        effect(move || {
            let room = active.get();
            untracked(|| chat.connect(shell, room));
        });
        chat
    }

    fn connect(self, shell: Shell, room: Option<NonZeroU64>) {
        self.read.cancel();
        self.expiry.cancel();
        self.reading.set(false);
        self.rows.set(vec![]);
        self.highlights.set(vec![]);
        self.status.set("等待直播消息…".into());
        let Some(room) = room else { return };
        self.read.start(async move {
            let client = shell.client.get();
            let result = client
                .read(Priority::Background, move |app| {
                    live_chat::subscribe(app, room)
                })
                .await;
            let mut stream = match result {
                Ok(subscription) => subscription,
                Err(e) => {
                    self.status.set(describe(&e));
                    return;
                }
            };
            let mut first = true;
            loop {
                let available = stream.next().await;
                if available {
                    timer(Duration::from_millis(250)).await;
                    stream.drain();
                }
                let snapshot = stream.snapshot(128);
                if first && (!snapshot.rows.is_empty() || !snapshot.highlights.is_empty()) {
                    log::info!(
                        "live messages received rows={} highlights={}",
                        snapshot.rows.len(),
                        snapshot.highlights.len()
                    );
                    first = false;
                }
                let status = match snapshot.status {
                    Connection::Receiving => String::new(),
                    Connection::Closed | Connection::Unavailable
                        if snapshot.diagnostic.is_some() =>
                    {
                        format!("消息暂不可用 · {}", snapshot.diagnostic.unwrap_or_default())
                    }
                    status => status.label().to_owned(),
                };
                self.status.set(status);
                self.rows.set(snapshot.rows);
                if self
                    .highlights
                    .with_untracked(|current| current != &snapshot.highlights)
                {
                    self.highlights.set(snapshot.highlights);
                    self.expire();
                }
                if !available {
                    break;
                }
            }
        });
    }

    fn expire(self) {
        self.expiry.cancel();
        if self.highlights.with_untracked(Vec::is_empty) {
            return;
        }
        self.expiry.start(async move {
            while let Some(next) = self
                .highlights
                .with_untracked(|items| items.iter().map(|h| h.expires_at).min())
            {
                timer(next.duration_since(SystemTime::now()).unwrap_or_default()).await;
                let now = SystemTime::now();
                self.highlights
                    .update(|items| items.retain(|h| h.expires_at > now));
            }
        });
    }

    pub fn open(self) {
        self.focus.set(0);
        self.reading.set(true);
    }

    pub fn key(self, key: &str) {
        let step = step_key(key, false);
        let index = self.focus.get_untracked();
        let last = self.length.get().saturating_sub(1);
        let next = match step {
            "back" | "left" | "ok" => return self.reading.set(false),
            "up" => index.saturating_sub(1),
            "down" => (index + 1).min(last),
            "pageUp" => index.saturating_sub(5),
            "pageDown" => (index + 5).min(last),
            _ => return,
        };
        self.focus.set(next);
        self.list
            .scroll_to_index(next as u32, Percentage(0.5), px(0.), false);
    }

    pub fn preview(self, ctx: Memo<UiContext>, controls: Signal<bool>) -> View {
        let line = move |offset| {
            let row = move || {
                self.rows
                    .with(|rows| rows.iter().rev().nth(offset).cloned())
            };
            when(
                move || {
                    row().is_some()
                        && (offset == 0 || ctx.get().window != policy::WindowClass::ShortWide)
                },
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::SM - 2.))
                        .child(
                            text(move || row().map_or_else(String::new, |r| r.author.clone()))
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                                .text_color(rgb(tokens::ACCENT))
                                .number_of_lines(1)
                                .max_w(move || px(if ctx.get().is_tv() { 116. } else { 88. })),
                        )
                        .child(
                            text(move || row().map_or_else(String::new, |r| r.text.clone()))
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).label)
                                })
                                .text_color(rgb(tokens::player::INK))
                                .number_of_lines(1)
                                .flex_1(),
                        )
                },
            )
        };
        view()
            .absolute()
            .test_id("live-chat")
            .role(AccessibilityRole::Button)
            .label("查看最近直播消息")
            .left(move || px(ctx.get().fullscreen_hud_insets().left))
            .w(move || {
                let policy = ctx.get();
                let factor = if policy.is_phone() && !policy.is_landscape() {
                    0.84
                } else {
                    0.45
                };
                px((policy.safe_width() * factor).min(if policy.is_tv() { 512. } else { 412. }))
            })
            .bottom(move || {
                let policy = ctx.get();
                px(policy.fullscreen_hud_insets().bottom
                    + if !controls.get() {
                        tokens::space::LG
                    } else if policy.is_tv() {
                        116.
                    } else {
                        96.
                    })
            })
            .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::HUD_BAR_ALPHA))
            .border_1()
            .border_color(tokens::hairline())
            .p(px(tokens::space::SM + 2.))
            .gap(px(tokens::space::XS + 1.))
            .rounded(px(tokens::radius::MD))
            .on_press(move || self.open())
            .child(when(
                move || !self.status.get().is_empty(),
                move || {
                    text(move || self.status.get())
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(rgb(tokens::player::MUTED))
                        .number_of_lines(1)
                },
            ))
            .child(when(
                move || !self.highlights.with(Vec::is_empty),
                move || {
                    text(move || {
                        self.highlights.with(|items| {
                            items.first().map_or_else(String::new, |item| {
                                format!("{}   {}", item.author, item.text)
                            })
                        })
                    })
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                    .text_color(rgb(tokens::status::WARNING))
                    .number_of_lines(2)
                },
            ))
            .child(line(2))
            .child(line(1))
            .child(line(0))
    }

    pub fn transcript(self, ctx: Memo<UiContext>) -> View {
        let items = self.rows.get_untracked();
        let n = items.len();
        self.length.replace(n);
        let close = move || self.reading.set(false);
        let rows = stored(items);
        let config = SheetConfig::new("live-transcript", "最近消息")
            .with_subtitle("已暂停滚动")
            .with_back()
            .translucent();

        let body = view()
            .flex_1()
            .child(
                (n == 0)
                    .then(|| crate::kit::status::Notice::Empty.panel(ctx, "暂无直播消息", None)),
            )
            .child(
                list(n, move |at| {
                    let row = move || {
                        let i = at.index();
                        rows.with(|items| items.iter().rev().nth(i).cloned())
                    };
                    let focused = move || shows_focus(ctx.get(), self.focus.get() == at.index());
                    view()
                        .p(px(tokens::space::SM + 2.))
                        .rounded(px(tokens::radius::MD))
                        .border(move || px(focus_border_width(ctx.get())))
                        .border_color(move || {
                            if focused() {
                                rgb(tokens::FOCUS_RING)
                            } else {
                                tokens::transparent()
                            }
                        })
                        .bg(move || {
                            if focused() {
                                rgb(tokens::FOCUS_FILL)
                            } else {
                                tokens::transparent()
                            }
                        })
                        .gap(px(tokens::space::XS + 2.))
                        .child(when(
                            move || row().is_some_and(|row| !row.author.is_empty()),
                            move || {
                                text(move || row().map_or_else(String::new, |r| r.author.clone()))
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).meta)
                                    })
                                    .text_color(rgb(tokens::ACCENT))
                                    .number_of_lines(1)
                            },
                        ))
                        .child(
                            text(move || row().map_or_else(String::new, |r| r.text.clone()))
                                .text_color(rgb(tokens::player::INK))
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).body)
                                }),
                        )
                })
                .content_padding(px(tokens::space::SM))
                .row_gap(px(tokens::space::XS + 1.))
                .estimated_item_size(px(85.))
                .element_ref(&self.list)
                .flex_1(),
            );

        adaptive_sheet(ctx, config, close, body)
    }
}
