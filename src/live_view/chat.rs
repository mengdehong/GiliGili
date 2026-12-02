mod panels;
mod render;

use std::{num::NonZeroU64, time::Duration};

use giligili::bilibili::{
    Api, RequestError,
    accounts::Purpose,
    live_events::{DanmakuSender, LiveDanmaku},
    live_interaction::{
        FanMedal, LiveClient, LiveEmote, MedalDisplay, OutgoingDanmaku, RankEntry, RankPeriod,
        ReplyTo, ReportReason, Shields, TraceHeartbeat,
    },
};
use gpui_kit::{
    AppContext, Context, Entity, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
    px,
};

use crate::{account_view::selected_session, playback::Phase};

use super::{LiveView, State};

type Response<T> = Result<T, RequestError>;

pub(super) struct Chat {
    composer: Entity<InputState>,
    shield_input: Entity<InputState>,
    scroll: ScrollHandle,
    session: RoomSession,
    _subscriptions: [Subscription; 2],
}

#[derive(Default)]
struct RoomSession {
    room: Option<NonZeroU64>,
    pane: Option<Pane>,
    selected: Option<Selection>,
    reply: Option<(DanmakuSender, ReplyTo)>,
    clients: Option<Clients>,
    accounts: Option<Task<()>>,
    history_update: Option<Task<()>>,
    send: Option<Task<()>>,
    report: Option<Task<()>>,
    feedback: Option<String>,
    emotes: Load<Vec<LiveEmote>>,
    shields: Load<Shields>,
    shield_write: Option<Task<()>>,
    medals: MedalPanel,
    auto_wear_attempted: bool,
    rank: Load<Vec<RankEntry>>,
    period: RankPeriod,
    likes: Likes,
    trace: Option<Task<()>>,
    trace_feedback: Option<String>,
}

#[derive(Default)]
struct Likes {
    pending: u32,
    sending: u32,
    debounce: Option<Task<()>>,
    request: Option<Task<()>>,
}

struct Clients {
    main: Response<LiveClient>,
    history: Response<LiveClient>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Emotes,
    Shields,
    Medals,
    Rank,
}

enum Selection {
    Menu(LiveDanmaku),
    Info(LiveDanmaku),
    Report {
        message: LiveDanmaku,
        reason: Option<ReportReason>,
    },
}

#[derive(Default)]
enum Load<T> {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    fn ready(&self) -> Option<&T> {
        if let Self::Ready(value) = self {
            Some(value)
        } else {
            None
        }
    }

    fn needs_load(&self) -> bool {
        matches!(self, Self::Idle | Self::Failed(_))
    }
}

impl<T> From<Response<T>> for Load<T> {
    fn from(result: Response<T>) -> Self {
        match result {
            Ok(data) => Self::Ready(data),
            Err(error) => Self::Failed(error.to_string()),
        }
    }
}

#[derive(Default)]
struct MedalPanel {
    list: Load<MedalList>,
    display: Load<MedalDisplay>,
    write: Option<Task<()>>,
    read_more: Option<Task<()>>,
    more_error: Option<String>,
}

struct MedalList {
    medals: Vec<FanMedal>,
    next_page: Option<u32>,
}

impl Chat {
    pub(super) fn new(window: &mut Window, cx: &mut Context<LiveView>) -> Self {
        let composer = cx.new(|cx| InputState::new(window, cx).placeholder("发送直播弹幕"));
        let shield_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入关键词或用户 UID"));
        let compose_events = cx.subscribe_in(&composer, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.send_chat(None, window, cx);
            }
        });
        let shield_events = cx.subscribe_in(&shield_input, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.add_shield(false, window, cx);
            }
        });
        Self {
            composer,
            shield_input,
            scroll: ScrollHandle::new(),
            session: RoomSession::default(),
            _subscriptions: [compose_events, shield_events],
        }
    }

    pub(super) fn reset(&mut self, window: Option<&mut Window>, cx: &mut Context<LiveView>) {
        self.session = RoomSession::default();
        self.scroll = ScrollHandle::new();
        if let Some(window) = window {
            self.composer
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.shield_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    pub(super) fn follow_tail(&self) {
        if self.scroll.offset().y + self.scroll.max_offset().y <= px(2.) {
            self.scroll.scroll_to_bottom();
        }
    }

    pub(super) fn shields(&self) -> Option<&Shields> {
        self.session.shields.ready()
    }
}

impl LiveView {
    pub(super) fn start_chat(
        &mut self,
        room: NonZeroU64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat.session.room == Some(room) {
            return;
        }
        self.chat.reset(Some(window), cx);
        self.chat.session.room = Some(room);
        let api = cx.global::<Api>().clone();
        self.chat.session.accounts = Some(Self::chat_request(
            window,
            cx,
            move || {
                Ok(Clients {
                    main: client(api.clone(), Purpose::Main),
                    history: client(api, Purpose::History),
                })
            },
            |view, clients, window, cx| {
                view.chat.session.accounts.take();
                view.chat.session.clients = clients.ok();
                if view
                    .chat
                    .session
                    .clients
                    .as_ref()
                    .and_then(|accounts| accounts.main.as_ref().ok())
                    .and_then(LiveClient::uid)
                    .is_some()
                {
                    view.load_shields(window, cx);
                    view.maybe_auto_wear(window, cx);
                }
                if let Some(pane) = view.chat.session.pane {
                    view.load_pane(pane, window, cx);
                }
                view.sync_trace(window, cx);
            },
        ));
    }

    pub(super) fn refresh_history(
        &mut self,
        room: NonZeroU64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_trace();
        if self.chat.session.clients.is_none() {
            self.chat.reset(Some(window), cx);
            self.start_chat(room, window, cx);
            return;
        }
        let api = cx.global::<Api>().clone();
        self.chat.session.history_update = Some(Self::chat_request(
            window,
            cx,
            move || client(api, Purpose::History),
            |view, history, window, cx| {
                view.chat.session.history_update.take();
                if let Some(clients) = &mut view.chat.session.clients {
                    clients.history = history;
                }
                view.sync_trace(window, cx);
            },
        ));
    }

    fn chat_request<T: Send + 'static>(
        window: &Window,
        cx: &mut Context<Self>,
        request: impl FnOnce() -> Response<T> + Send + 'static,
        complete: impl FnOnce(&mut Self, Response<T>, &mut Window, &mut Context<Self>) + 'static,
    ) -> Task<()> {
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request() })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                complete(view, result, window, cx);
                cx.notify();
            });
        })
    }

    fn main_client(&mut self, authenticated: bool) -> Option<(LiveClient, NonZeroU64)> {
        let room = self.chat.session.room?;
        let Some(clients) = self.chat.session.clients.as_ref() else {
            self.chat.session.feedback = Some("正在读取直播账号…".into());
            return None;
        };
        match &clients.main {
            Ok(client) if !authenticated || client.uid().is_some() => Some((client.clone(), room)),
            Ok(_) => {
                self.chat.session.feedback = Some("请先登录主账号。".into());
                None
            }
            Err(error) => {
                self.chat.session.feedback = Some(error.to_string());
                None
            }
        }
    }

    pub(super) fn focus_chat_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat.composer.update(cx, |input, cx| input.focus(window, cx));
    }

    fn send_chat(&mut self, emote: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.session.send.is_some() {
            return;
        }
        let draft = self.chat.composer.read(cx).value().to_string();
        if emote.is_none() && draft.trim().is_empty() {
            return;
        }
        let Some((client, room)) = self.main_client(true) else {
            cx.notify();
            return;
        };
        let reply = self
            .chat
            .session
            .reply
            .as_ref()
            .map(|(_, reply)| reply.clone());
        let as_text = emote.is_none();
        let submitted = draft.clone();
        self.chat.session.feedback = None;
        self.chat.session.send = Some(Self::chat_request(
            window,
            cx,
            move || {
                let outgoing = match emote.as_deref() {
                    Some(unique) => OutgoingDanmaku::Emote(unique),
                    None => OutgoingDanmaku::Text {
                        message: submitted.trim(),
                        reply: reply.as_ref(),
                    },
                };
                client.send(room, outgoing)
            },
            move |view, result, window, cx| {
                view.chat.session.send.take();
                if result.is_ok()
                    && as_text
                    && view.chat.composer.read(cx).value().as_ref() == draft
                {
                    view.chat
                        .composer
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    view.chat.session.reply = None;
                }
                view.chat.session.feedback = Some(feedback(result, "弹幕已发送"));
            },
        ));
        cx.notify();
    }

    fn mention(&mut self, message: &LiveDanmaku, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.session.send.is_none() {
            if let Some(sender) = message.sender.clone() {
                let reply = ReplyTo {
                    uid: sender.uid,
                    id: message.id.clone(),
                };
                self.chat.session.reply = Some((sender, reply));
                self.chat.session.selected = None;
                self.chat
                    .composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
        }
        cx.notify();
    }

    fn report_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Selection::Report {
            message,
            reason: Some(reason),
        }) = &self.chat.session.selected
        else {
            return;
        };
        if self.chat.session.report.is_some() {
            return;
        }
        let report = message.clone();
        let reason = *reason;
        let Some((client, room)) = self.main_client(true) else {
            cx.notify();
            return;
        };
        self.chat.session.report = Some(Self::chat_request(
            window,
            cx,
            move || client.report(room, &report, reason),
            |view, result, _, _| {
                view.chat.session.report.take();
                if result.is_ok() {
                    view.chat.session.selected = None;
                }
                view.chat.session.feedback = Some(feedback(result, "举报已提交"));
            },
        ));
        cx.notify();
    }

    fn like_room(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.main_client(true).is_none() {
            cx.notify();
            return;
        }
        let likes = &mut self.chat.session.likes;
        likes.pending = likes.pending.saturating_add(1);
        likes.debounce = Some(cx.spawn_in(window, async |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.chat.session.likes.debounce.take();
                view.flush_likes(window, cx);
            });
        }));
        cx.notify();
    }

    fn flush_likes(&mut self, window: &Window, cx: &mut Context<Self>) {
        let likes = &self.chat.session.likes;
        if likes.request.is_some() || likes.debounce.is_some() || likes.pending == 0 {
            return;
        }
        let Some((client, room)) = self.main_client(true) else {
            return;
        };
        let anchor = self.info.as_ref().and_then(|info| info.anchor);
        let likes = &mut self.chat.session.likes;
        let count = std::mem::take(&mut likes.pending);
        likes.sending = count;
        self.chat.session.feedback = None;
        likes.request = Some(cx.spawn_in(window, async move |view, cx| {
            let signer = client.clone();
            let prepared = cx
                .background_executor()
                .spawn(async move { signer.prepare_like(room, anchor, count) })
                .await;
            let result = match prepared {
                Ok(prepared) => {
                    cx.background_executor()
                        .spawn(async move { client.like(prepared) })
                        .await
                }
                Err(error) => Err(error),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.chat.session.likes.request.take();
                view.chat.session.likes.sending = 0;
                view.chat.session.feedback = Some(match result {
                    Ok(()) => format!("已点赞 {count} 次"),
                    Err(error) => error.to_string(),
                });
                view.flush_likes(window, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn stop_trace(&mut self) {
        self.chat.session.trace.take();
        self.chat.session.trace_feedback = None;
    }

    pub(super) fn sync_trace(&mut self, window: &Window, cx: &mut Context<Self>) {
        let playing = matches!(&self.state, State::Active(active) if !active.paused && active.status.phase == Phase::Playing);
        if !playing {
            self.stop_trace();
            return;
        }
        if self.chat.session.trace.is_some() || self.chat.session.history_update.is_some() {
            return;
        }
        let Some(info) = &self.info else { return };
        let (Some(anchor), Some(area)) = (info.anchor, info.area) else {
            return;
        };
        let Some(Ok(client)) = self
            .chat
            .session
            .clients
            .as_ref()
            .map(|clients| &clients.history)
        else {
            return;
        };
        if client.uid().is_none() {
            return;
        }
        let client = client.clone();
        let room = info.id;
        self.chat.session.trace = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor().clone();
            let run = async {
                let mut trace = executor
                    .spawn(async move { client.begin_trace(room, anchor, area) })
                    .await?;
                let mut heartbeat: Option<TraceHeartbeat> = None;
                loop {
                    if let Some(previous) = &heartbeat {
                        executor.timer(previous.interval()).await;
                    }
                    let (mut session, request) = executor
                        .spawn(async move {
                            let request = match heartbeat {
                                Some(previous) => trace.prepare_advance(&previous),
                                None => trace.prepare_start(),
                            }?;
                            Ok::<_, RequestError>((trace, request))
                        })
                        .await?;
                    let (next, response) = executor
                        .spawn(async move {
                            let response = session.submit(request)?;
                            Ok::<_, RequestError>((session, response))
                        })
                        .await?;
                    trace = next;
                    if view
                        .update(cx, |view, cx| {
                            if view.chat.session.trace_feedback.is_none() {
                                view.chat.session.trace_feedback = Some("观看状态已上报".into());
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        return Ok::<_, RequestError>(());
                    }
                    heartbeat = Some(response);
                }
            }
            .await;
            if let Err(error) = run {
                let _ = view.update(cx, |view, cx| {
                    view.chat.session.trace_feedback = Some(format!("观看上报失败。{error}"));
                    cx.notify();
                });
            }
        }));
    }
}

fn client(api: Api, purpose: Purpose) -> Response<LiveClient> {
    let (session, buvid) = selected_session(purpose)?;
    Ok(LiveClient::new(api, session.as_ref(), buvid.as_ref()))
}

fn feedback(result: Response<()>, success: &str) -> String {
    result.map_or_else(|error| error.to_string(), |()| success.into())
}
