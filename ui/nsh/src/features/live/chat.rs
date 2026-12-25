use std::{sync::Arc, time::SystemTime};

use mobile_client::live_chat::{self, Highlight, Row, Status as Connection};

use super::*;
use crate::kit::focus::{focus_border_width, shows_focus};
use crate::kit::sheet::{SheetConfig, adaptive_sheet};
use crate::policy::UiContext;
use crate::tokens::TypeScale;
use mobile_client::catalog::engagement::{self, Follow};
use nsh_core::{ResizeMode, element::ImageSrc};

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
    profile: Signal<Option<(String, Option<String>)>>,
    follow: Signal<Option<Follow>>,
    actor: Signal<Option<NonZeroU64>>,
    draft: Signal<String>,
    sending: Signal<bool>,
    changing: Signal<bool>,
    lookup: Task,
    relation: Task,
    account: Task,
}

impl Chat {
    pub fn new(shell: Shell) -> Self {
        let chat = Self {
            enabled: signal(!shell.tv),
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
            profile: signal(None),
            follow: signal(None),
            actor: signal(None),
            draft: signal(String::new()),
            sending: signal(false),
            changing: signal(false),
            lookup: Task::new(),
            relation: Task::new(),
            account: Task::new(),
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
        self.status.set(Connection::Connecting.label().into());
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
                if self.status.with_untracked(|current| *current != status) {
                    self.status.set(status);
                }
                if self.rows.with_untracked(|current| {
                    current.last().map(|r| r.key) != snapshot.rows.last().map(|r| r.key)
                }) {
                    self.rows.set(snapshot.rows);
                }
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
                                .text_color(rgb(0xa8b6cb))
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
            .border_color(tokens::hairline)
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
                    .text_color(tokens::status::WARNING)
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
                                tokens::FOCUS_RING.rgba()
                            } else {
                                tokens::transparent()
                            }
                        })
                        .bg(move || {
                            if focused() {
                                tokens::FOCUS_FILL.rgba()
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
                                    .text_color(tokens::ACCENT)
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

impl Chat {
    pub(super) fn anchor(self, shell: Shell, uid: Option<NonZeroU64>) {
        shell.load(
            self.account,
            Priority::Background,
            live_chat::actor,
            move |result| self.actor.set(result.ok().flatten()),
        );
        let Some(uid) = uid else { return };
        shell.load(
            self.lookup,
            Priority::Background,
            move |app| mobile_client::creator::profile(app, uid),
            move |result| {
                if let Ok(p) = result {
                    self.profile.set(Some((p.name, p.avatar)))
                }
            },
        );
        shell.load(
            self.relation,
            Priority::Background,
            move |app| engagement::follow_status(app, uid),
            move |result| self.follow.set(result.ok()),
        );
    }

    fn toggle_follow(self, r: Room) {
        if self.changing.get_untracked() {
            return;
        }
        let Some(state) = self.follow.get_untracked() else {
            r.notify("登录主账号后可关注主播".into());
            return;
        };
        self.changing.set(true);
        let client = r.shell.client.get();
        spawn(async move {
            let result = client
                .write(move |app| engagement::toggle_follow(app, state))
                .await;
            self.changing.set(false);
            match result {
                Ok(next) => self.follow.set(Some(next)),
                Err(e) => r.notify(describe(&e)),
            }
        });
    }

    fn send(self, r: Room, draft: String) {
        let (Some(room), Some(actor)) = (self.room.get_untracked(), self.actor.get_untracked())
        else {
            return;
        };
        if self.sending.get_untracked() || draft.trim().is_empty() {
            return;
        }
        self.sending.set(true);
        let client = r.shell.client.get();
        spawn(async move {
            let result = client
                .write(move |app| live_chat::send(app, room, actor, &draft))
                .await;
            self.sending.set(false);
            match result {
                Ok(()) => self.draft.set(String::new()),
                Err(e) => r.notify(describe(&e)),
            }
        });
    }

    fn composer(self, r: Room) -> View {
        let ready =
            move || self.actor.get().is_some() && self.room.get().is_some() && !self.sending.get();
        let active = move || ready() && self.draft.with(|t| !t.trim().is_empty());
        view()
            .flex_row()
            .flex_none()
            .gap(px(8.))
            .p(px(12.))
            .border_t(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline)
            .child(
                nsh_core::element::input()
                    .test_id("live-input")
                    .flex_1()
                    .min_w_0()
                    .h(px(36.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .bg(rgb(0x252932))
                    .text_size(px(14.))
                    .text_color(rgb(0xf5f6fa))
                    .placeholder(move || {
                        if self.actor.get().is_some() {
                            "发条弹幕…"
                        } else {
                            "登录后发送弹幕"
                        }
                    })
                    .placeholder_color(Hsla::from(rgb(0x999fac)))
                    .disabled(move || !ready())
                    .return_key_type(ReturnKeyType::Send)
                    .value(move || self.draft.get())
                    .on_change(move |s: &str| self.draft.set(s.to_owned()))
                    .on_submit(move |s: &str| self.send(r, s.to_owned())),
            )
            .child(
                view()
                    .test_id("live-send")
                    .role(AccessibilityRole::Button)
                    .label("发送弹幕")
                    .disabled(move || !active())
                    .h(px(36.))
                    .px(px(14.))
                    .rounded(px(8.))
                    .justify_center()
                    .bg(move || {
                        if active() {
                            tokens::ACCENT.rgba()
                        } else {
                            rgb(0x252932)
                        }
                    })
                    .on_press(move || {
                        if active() {
                            self.send(r, self.draft.get_untracked())
                        }
                    })
                    .child(text("发送").text_size(px(14.)).text_color(move || {
                        if active() {
                            rgb(0xffffff)
                        } else {
                            rgb(0x89919f)
                        }
                    })),
            )
    }

    fn header(self, r: Room) -> View {
        let followed = move || self.follow.get().is_some_and(|s| s.following);
        view()
            .flex_none()
            .flex_row()
            .items_center()
            .p(px(12.))
            .gap(px(10.))
            .border_b(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline)
            .child(dynamic(move || {
                rich::avatar(self.profile.get().and_then(|p| p.1).as_deref(), 36.).into_element()
            }))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        text(move || self.profile.get().map_or_else(|| r.title.get(), |p| p.0))
                            .text_size(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xf3f5f9))
                            .number_of_lines(1),
                    )
                    .child(
                        text(move || r.info.get())
                            .number_of_lines(1)
                            .text_color(rgb(0x9da5b3))
                            .text_size(px(12.)),
                    ),
            )
            .child(when(
                move || {
                    self.follow.get().map_or(self.actor.get().is_none(), |s| {
                        s.actor != s.owner && !s.blocked
                    })
                },
                move || {
                    view()
                        .test_id("live-follow")
                        .role(AccessibilityRole::Button)
                        .label(move || {
                            if followed() {
                                "取消关注"
                            } else {
                                "关注主播"
                            }
                        })
                        .px(px(12.))
                        .h(px(30.))
                        .rounded(px(8.))
                        .justify_center()
                        .bg(move || {
                            if followed() {
                                rgb(0x292e37)
                            } else {
                                tokens::ACCENT.rgba()
                            }
                        })
                        .on_press(move || self.toggle_follow(r))
                        .child(
                            text(move || if followed() { "已关注" } else { "+ 关注" })
                                .text_size(px(13.))
                                .text_color(rgb(0xffffff)),
                        )
                },
            ))
    }

    fn flow(self) -> View {
        let frozen = signal(None::<Vec<Arc<Row>>>);
        let rows = computed(move || frozen.get().unwrap_or_else(|| self.rows.get()));
        effect(move || {
            if !self.enabled.get() || self.room.get().is_none() {
                frozen.set(None);
            }
        });
        let scroll = element_ref();
        effect(move || {
            if frozen.with(Option::is_none) && !self.rows.with(Vec::is_empty) {
                scroll.scroll_to_end(false);
            }
        });
        view()
            .flex_1()
            .min_h_0()
            .child(
                list(
                    move || rows.with(Vec::len),
                    move |at| {
                        let current = computed(move || {
                            let index = at.index();
                            rows.with(|items| items.get(index).cloned())
                        });
                        dynamic(move || {
                            let row = current.get()?;
                            Some(
                                text("")
                                    .text_size(px(14.))
                                    .line_height(px(21.))
                                    .text_color(rgb(0xecf0f6))
                                    .child(row.medal.as_ref().map(|m| {
                                        text(format!("{m}  "))
                                            .text_size(px(11.))
                                            .text_color(rgb(0x9abbb8))
                                    }))
                                    .child(
                                        text(format!("{}  ", row.author))
                                            .text_color(rgb(0xa8b6cb))
                                            .text_size(px(13.)),
                                    )
                                    .children(row.parts.iter().map(|part| {
                                        match part {
                                            app_core::danmaku::Part::Text(s) => {
                                                text(s.clone()).into_element()
                                            }
                                            app_core::danmaku::Part::Emote { label, url } => {
                                                image(ImageSrc::from(url.to_string()))
                                                    .size(px(20.))
                                                    .object_fit(ResizeMode::Contain)
                                                    .label(label.clone())
                                                    .into_element()
                                            }
                                        }
                                    })),
                            )
                        })
                    },
                )
                .test_id("live-feed")
                .initial_scroll_index(self.rows.with_untracked(Vec::len).saturating_sub(1))
                .flex_1()
                .element_ref(&scroll)
                .estimated_item_size(px(30.))
                .content_padding(px(12.))
                .row_gap(px(7.))
                .on_scroll_drag_start(move |_: &Point<Points>| {
                    if frozen.with_untracked(Option::is_none) {
                        frozen.set(Some(self.rows.get_untracked()))
                    }
                })
                .on_scroll(move |e: &ScrollEvent| {
                    if e.offset.y.0 + e.size.height.0 >= e.content_size.height.0 - 2.
                        && frozen.with_untracked(Option::is_some)
                    {
                        frozen.set(None)
                    }
                }),
            )
            .child(when(
                move || frozen.with(Option::is_some),
                move || {
                    view()
                        .absolute()
                        .bottom(px(10.))
                        .w_full()
                        .items_center()
                        .pointer_events(PointerEvents::BoxNone)
                        .child(
                            view()
                                .rounded_full()
                                .px(px(14.))
                                .py(px(7.))
                                .bg(rgb(0x353b47))
                                .on_press(move || frozen.set(None))
                                .child(
                                    text("回到最新 ↓")
                                        .text_size(px(13.))
                                        .text_color(rgb(0xffffff)),
                                ),
                        )
                },
            ))
    }

    pub(super) fn panel(self, r: Room, drawer: bool) -> View {
        let ctx = r.shell.ui_ctx;
        let side = move || drawer || r.split();
        let body = view()
            .absolute()
            .right(px(0.))
            .bottom(px(0.))
            .top(move || px(if side() { 0. } else { r.stage_height() }))
            .w(move || {
                px(if drawer {
                    ctx.get().safe_width().min(380.)
                } else if side() {
                    r.sidebar()
                } else {
                    ctx.get().viewport.width.0
                })
            })
            .pt(move || px(if side() { ctx.get().safe_area.top } else { 0. }))
            .pb(move || px(ctx.get().safe_area.bottom))
            .pr(move || px(ctx.get().safe_area.right))
            .bg(rgb(0x15181e).opacity(if drawer { 0.92 } else { 1. }))
            .border_l(move || {
                px(if side() {
                    1. / pixel_ratio().max(1.)
                } else {
                    0.
                })
            })
            .border_color(tokens::hairline_strong)
            .child(self.header(r))
            .child(when(
                move || !self.highlights.with(Vec::is_empty),
                move || {
                    view()
                        .mx(px(12.))
                        .mt(px(8.))
                        .p(px(8.))
                        .rounded(px(8.))
                        .bg(rgb(0x46382c))
                        .child(
                            text(move || {
                                self.highlights.with(|h| {
                                    h.first().map_or_else(String::new, |h| {
                                        format!("{}  ¥{}   {}", h.author, h.price, h.text)
                                    })
                                })
                            })
                            .text_size(px(13.))
                            .text_color(rgb(0xffdfab))
                            .number_of_lines(2),
                        )
                },
            ))
            .child(when(
                move || !self.status.get().is_empty() || !self.enabled.get(),
                move || {
                    text(move || {
                        if self.enabled.get() {
                            self.status.get()
                        } else {
                            "直播消息已关闭".to_owned()
                        }
                    })
                    .mx(px(12.))
                    .mt(px(10.))
                    .text_size(px(12.))
                    .text_color(rgb(0x969eac))
                },
            ))
            .child(self.flow())
            .child(self.composer(r));
        if drawer {
            view()
                .absolute()
                .inset_0()
                .child(view().absolute().inset_0().on_press(move || r.back()))
                .child(body)
        } else {
            body
        }
    }
}
