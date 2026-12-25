use std::{sync::Arc, time::SystemTime};

use mobile_client::live_chat::{self, Highlight, Row, Status as Connection};

use super::*;
use crate::kit::focus::{focus_border_width, shows_focus};
use crate::kit::sheet::{SheetConfig, adaptive_sheet};
use crate::policy::UiContext;
use crate::tokens::TypeScale;
use app_core::{
    accounts::Purpose,
    live_interaction::{EmoteAction, OutgoingDanmaku, RankPeriod},
};
use mobile_client::catalog::engagement::{self, Follow};
use nsh_core::element::{ClipboardWrite, set_clipboard_text};
use ui_nsh_widgets::{
    composer::Draft,
    live as widgets,
    live::{Action, Data, Tab},
    rich_text::Run,
    tokens::ControlContext,
};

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
    draft: Draft,
    anchor_id: Signal<Option<NonZeroU64>>,
    details: Signal<widgets::RoomInfo>,
    nearby: Stored<live::Browse>,
    tab: Signal<Tab>,
    rank: Signal<widgets::Ranking>,
    emotes: Signal<Option<Data<Vec<widgets::Emote>>>>,
    related: Signal<Option<widgets::Related>>,
    rank_read: Task,
    emote_read: Task,
    related_read: Task,
    cooldown: Signal<bool>,
    clock: Signal<SystemTime>,
    generation: Stored<u64>,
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
            draft: Draft::new(),
            anchor_id: signal(None),
            details: signal(Default::default()),
            nearby: stored(live::Browse::Hot),
            tab: signal(Tab::Chat),
            rank: signal(Default::default()),
            emotes: signal(None),
            related: signal(None),
            rank_read: Task::new(),
            emote_read: Task::new(),
            related_read: Task::new(),
            cooldown: signal(false),
            clock: signal(SystemTime::now()),
            generation: stored(0),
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
        self.clock.set(SystemTime::now());
        self.expiry.start(async move {
            while let Some(next) = self
                .highlights
                .with_untracked(|items| items.iter().map(|h| h.expires_at).min())
            {
                timer(
                    next.duration_since(SystemTime::now())
                        .unwrap_or_default()
                        .min(Duration::from_secs(1)),
                )
                .await;
                let now = SystemTime::now();
                self.clock.set(now);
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
                        .child(dynamic(move || {
                            row().map(|row| {
                                widgets::message(
                                    &message(&row),
                                    TypeScale::for_distance(ctx.get().distance).body,
                                )
                            })
                        }))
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
    pub(super) fn anchor(self, shell: Shell, info: &app_core::streams::LiveRoomInfo) {
        let uid = info.anchor;
        self.nearby.replace(
            info.area
                .and_then(|area| {
                    Some(live::Browse::Area {
                        parent: area.parent_id.try_into().ok()?,
                        child: Some(area.id.try_into().ok()?),
                    })
                })
                .unwrap_or(live::Browse::Hot),
        );
        self.anchor_id.set(uid);
        self.details.set(widgets::RoomInfo {
            room: Some(info.id),
            title: info.title.clone(),
            tags: info.area_name.clone().into_iter().collect(),
            ..Default::default()
        });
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
                    self.details.update(|d| d.description = p.description);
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
        let generation = self.generation.get();
        self.changing.set(true);
        let client = r.shell.client.get();
        spawn(async move {
            let result = client
                .write(move |app| engagement::toggle_follow(app, state))
                .await;
            if self.generation.get() != generation {
                return;
            }
            self.changing.set(false);
            match result {
                Ok(next) => self.follow.set(Some(next)),
                Err(e) => r.notify(describe(&e)),
            }
        });
    }

    pub(super) fn reset(self) {
        self.generation
            .replace(self.generation.get().wrapping_add(1));
        for task in [
            self.lookup,
            self.relation,
            self.account,
            self.emote_read,
            self.rank_read,
            self.related_read,
            self.expiry,
            self.read,
        ] {
            task.cancel()
        }
        self.room.set(None);
        self.profile.set(None);
        self.follow.set(None);
        self.actor.set(None);
        self.anchor_id.set(None);
        self.details.set(Default::default());
        self.tab.set(Tab::Chat);
        self.emotes.set(None);
        self.related.set(None);
        self.nearby.replace(live::Browse::Hot);
        self.rank.set(Default::default());
        self.changing.set(false);
        self.sending.set(false);
        self.cooldown.set(false);
        self.draft.clear();
    }

    pub(super) fn close_popup(self) -> bool {
        if self.emotes.with_untracked(Option::is_some) {
            self.emote_read.cancel();
            self.emotes.set(None);
            true
        } else {
            false
        }
    }

    fn send(self, r: Room, post: Action) {
        let (Some(room), Some(actor)) = (self.room.get_untracked(), self.actor.get_untracked())
        else {
            return;
        };
        if self.sending.get_untracked() || self.cooldown.get_untracked() {
            return;
        }
        self.sending.set(true);
        let client = r.shell.client.get();
        let generation = self.generation.get();
        spawn(async move {
            let result = client
                .write(move |app| match post {
                    Action::Send(text) => {
                        live_chat::send(app, room, actor, &text)?;
                        Ok(Some(text))
                    }
                    Action::SendEmote(unique) => {
                        let live = app.live_client(Purpose::Main)?;
                        if live.uid() != Some(actor) {
                            return Err(RequestError::SignIn("账号已变更".into()));
                        }
                        live.send(room, OutgoingDanmaku::Emote(&unique))?;
                        Ok(None)
                    }
                    _ => Err(RequestError::Unavailable("无效弹幕".into())),
                })
                .await;
            if self.generation.get() != generation {
                return;
            }
            self.sending.set(false);
            match result {
                Ok(sent) => {
                    if sent.is_some_and(|s| self.draft.text.with_untracked(|d| d == &s)) {
                        self.draft.text.set(String::new())
                    }
                    self.close_popup();
                    self.cooldown.set(true);
                    timer(Duration::from_millis(1600)).await;
                    if self.generation.get() == generation {
                        self.cooldown.set(false)
                    }
                }
                Err(e) => r.notify(describe(&e)),
            }
        });
    }

    fn picker(self, r: Room) {
        let Some(room) = self.room.get_untracked() else {
            return;
        };
        self.emotes.set(Some(Data::Loading));
        r.shell.load(
            self.emote_read,
            Priority::Background,
            move |app| app.live_client(Purpose::Main)?.emotes(room),
            move |result| {
                self.emotes.set(Some(match result {
                    Ok(items) => Data::Ready(
                        items
                            .into_iter()
                            .map(|e| widgets::Emote {
                                label: e.label,
                                image: e.image.map(|url| url.into()),
                                action: match e.action {
                                    EmoteAction::Insert => widgets::EmoteAction::Insert,
                                    EmoteAction::Locked(s) => widgets::EmoteAction::Locked(s),
                                    EmoteAction::Send(s) => widgets::EmoteAction::Send(s),
                                },
                            })
                            .collect(),
                    ),
                    Err(e) => Data::Failed(describe(&e)),
                }))
            },
        );
    }

    fn ranking(self, r: Room, period: usize) {
        let Some(&range) = RankPeriod::ALL.get(period) else {
            return;
        };
        self.rank.set(widgets::Ranking {
            period,
            entries: Data::Loading,
        });
        let (Some(room), Some(anchor)) =
            (self.room.get_untracked(), self.anchor_id.get_untracked())
        else {
            self.rank
                .update(|m| m.entries = Data::Failed("直播间尚未就绪".into()));
            return;
        };
        r.shell.load(
            self.rank_read,
            Priority::Background,
            move |app| app.live_client(Purpose::Main)?.ranking(room, anchor, range),
            move |result| {
                self.rank.update(|m| {
                    m.entries = match result {
                        Ok(items) => Data::Ready(
                            items
                                .into_iter()
                                .map(|entry| {
                                    (
                                        entry
                                            .name
                                            .or_else(|| entry.uid.map(|id| format!("UID {id}")))
                                            .unwrap_or_else(|| "用户".into()),
                                        entry.score.map(number).unwrap_or_default(),
                                    )
                                })
                                .collect(),
                        ),
                        Err(e) => Data::Failed(describe(&e)),
                    }
                });
            },
        );
    }

    fn related(self, r: Room, following: bool) {
        let room = self
            .details
            .with_untracked(|m| m.room)
            .unwrap_or_else(|| r.room.get_untracked());
        let mut related = widgets::Related {
            nearby: if self.nearby.get() == live::Browse::Hot {
                "热门直播"
            } else {
                "同分区热门"
            }
            .into(),
            following,
            status: Some("正在加载直播…".into()),
            ..Default::default()
        };
        self.related.set(Some(related.clone()));
        let source = if following {
            live::Browse::Following
        } else {
            self.nearby.get()
        };
        r.shell.load(
            self.related_read,
            Priority::Background,
            move |app| live::page(app, source, std::num::NonZeroU32::MIN),
            move |result| {
                match result {
                    Ok(page) => {
                        let mut seen = std::collections::HashSet::new();
                        related.cards = page
                            .rooms
                            .into_iter()
                            .filter(|c| c.live && c.room != room && seen.insert(c.room))
                            .take(2)
                            .map(|c| widgets::RoomCard {
                                id: c.room,
                                title: c.title,
                                streamer: c.streamer.unwrap_or_default(),
                                cover: c.first_frame.or(c.cover),
                                online: c.online.map(number),
                            })
                            .collect();
                        related.status = related.cards.is_empty().then(|| "暂无其他直播".into());
                    }
                    Err(e) => {
                        related.retry = e.can_retry();
                        related.status = Some(describe(&e))
                    }
                }
                self.related.set(Some(related));
            },
        );
    }

    fn dispatch(self, r: Room, action: Action) {
        match action {
            Action::Follow => self.toggle_follow(r),
            Action::Send(_) | Action::SendEmote(_) => self.send(r, action),
            Action::Feedback(s) => r.notify(s),
            Action::Tab(tab) => {
                self.close_popup();
                self.tab.set(tab);
                match tab {
                    Tab::Online => self.ranking(r, 0),
                    Tab::Rank => self.ranking(r, 1),
                    Tab::Notice if self.related.with_untracked(Option::is_none) => {
                        self.related(r, false)
                    }
                    _ => {}
                }
            }
            Action::Rank(i) => self.ranking(r, i),
            Action::Related(following) => self.related(r, following),
            Action::Open(room) => r.switch_room(room),
            Action::Toggle(widgets::Tool::Emotes) => {
                if !self.close_popup() {
                    self.picker(r)
                }
            }
            Action::Retry => self.picker(r),
            Action::Close => {
                self.close_popup();
            }
            Action::Refresh => r.load(true),
            Action::CopyRoom | Action::CopyLink | Action::CopyRelated(_, _) => {
                let id = match action {
                    Action::CopyRelated(id, _) => id,
                    _ => r.room.get_untracked(),
                };
                let content = if matches!(action, Action::CopyRoom | Action::CopyRelated(_, true)) {
                    id.to_string()
                } else {
                    format!("https://live.bilibili.com/{id}")
                };
                let answer = set_clipboard_text(content);
                spawn(async move {
                    r.notify(
                        match answer.await {
                            ClipboardWrite::Written => "已复制",
                            ClipboardWrite::Requested => "已请求复制",
                            ClipboardWrite::Failed => "复制失败",
                        }
                        .into(),
                    )
                });
            }
            Action::Space(_) | Action::Browser => {
                let url = if let Action::Space(id) = action {
                    format!("https://space.bilibili.com/{id}")
                } else {
                    format!("https://live.bilibili.com/{}", r.room.get_untracked())
                };
                spawn(async move {
                    if !open_url(url).await {
                        r.notify("无法打开链接".into())
                    }
                });
            }
            _ => {}
        }
    }

    fn header(self, r: Room) -> widgets::Header {
        let (name, avatar) = self
            .profile
            .get()
            .unwrap_or_else(|| ("主播主页".into(), None));
        let follow = match self.follow.get() {
            Some(f) if f.actor != f.owner && !f.blocked => widgets::Follow::Available {
                following: f.following,
                busy: self.changing.get(),
            },
            None if self.actor.get().is_none() && self.anchor_id.get().is_some() => {
                widgets::Follow::Available {
                    following: false,
                    busy: false,
                }
            }
            _ => widgets::Follow::Hidden,
        };
        widgets::Header {
            title: r.title.get(),
            name,
            avatar,
            space: self.anchor_id.get(),
            status: if r.loading.get() {
                "连接中"
            } else if self.room.get().is_some() {
                "直播中"
            } else if self.details.with(|m| m.room.is_some()) {
                "未开播"
            } else {
                "连接失败"
            }
            .into(),
            area: Some(r.info.get()),
            follow,
            compact: true,
            show_title: true,
            share: r.shell.clipboard,
            ..Default::default()
        }
    }

    pub(super) fn panel(self, r: Room, drawer: bool) -> View {
        let ctx = r.shell.ui_ctx;
        let style = computed(move || ctx.get().controls());
        let send = move |action| self.dispatch(r, action);
        let cache = stored(widgets::Rows::new());
        let rows = computed(move || {
            self.rows.with(|items| {
                cache.with(|previous| {
                    let next = widgets::map_rows(
                        previous,
                        items.iter().map(|row| (row.key, row)),
                        |_, row| message(row),
                    );
                    *previous = next.clone();
                    next
                })
            })
        });
        let model = computed(move || {
            let gate = if self.room.get().is_none() {
                widgets::Gate::Unavailable("直播间尚未就绪".into())
            } else if self.actor.get().is_none() {
                widgets::Gate::Unavailable("登录后发送弹幕".into())
            } else if self.sending.get() {
                widgets::Gate::Sending
            } else if self.cooldown.get() {
                widgets::Gate::Cooldown
            } else {
                widgets::Gate::Ready
            };
            let now = self.clock.get();
            widgets::Chat {
                rows: rows.get(),
                highlights: self.highlights.with(|items| {
                    items
                        .iter()
                        .map(|h| {
                            let remaining = h.expires_at.duration_since(now).unwrap_or_default();
                            widgets::Highlight {
                                key: h.key,
                                author: h.author.clone(),
                                text: h.text.clone(),
                                price: h.price,
                                seconds: remaining.as_secs()
                                    + u64::from(remaining.subsec_nanos() > 0),
                            }
                        })
                        .collect()
                }),
                tab: self.tab.get(),
                ranking: self.rank.get(),
                related: self.related.get(),
                info: self.details.get(),
                status: if !self.enabled.get() {
                    "直播消息已关闭".into()
                } else if self.room.get().is_none() {
                    r.error.get().unwrap_or_else(|| "正在连接直播间…".into())
                } else {
                    self.status.get()
                },
                composer: widgets::Composer {
                    gate,
                    emotes: self.emotes.get(),
                    ..Default::default()
                },
                ..Default::default()
            }
        });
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
            .bg(tokens::SURFACE)
            .border_l(move || {
                px(if side() {
                    1. / pixel_ratio().max(1.)
                } else {
                    0.
                })
            })
            .border_color(tokens::hairline_strong)
            .child(dynamic(move || {
                widgets::anchor_bar(style, self.header(r), send)
            }))
            .child(widgets::chat_panel(
                style,
                model,
                self.draft,
                signal(String::new()),
                false,
                send,
            ));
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

fn message(row: &Row) -> widgets::Message {
    widgets::Message {
        key: row.key,
        author: row.author.clone(),
        reply: None,
        badges: row
            .medal
            .iter()
            .map(|m| widgets::Badge::Medal(m.clone(), true))
            .collect(),
        parts: row
            .parts
            .iter()
            .map(|part| match part {
                app_core::danmaku::Part::Text(t) => Run::Plain(t.clone()),
                app_core::danmaku::Part::Emote { label, url } => Run::Emote {
                    label: label.clone(),
                    source: url.to_string(),
                    large: row.parts.len() == 1,
                },
            })
            .collect(),
    }
}
