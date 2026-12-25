mod requests;
mod bridge;
pub(super) use bridge::highlight;

use std::{num::NonZeroU64, time::Duration};

use app_core::{
    RequestError,
    accounts::Purpose,
    live_events::{DanmakuSender, LiveDanmaku},
    live_interaction::{
        FanMedal, LiveClient, LiveEmote, MedalDisplay, OutgoingDanmaku, RankEntry, RankPeriod, ReplyTo,
        ReportReason, Shields,
    },
};
use gpui_kit::{Focusable, Context, Task, Window, div, prelude::*, component::WindowExt, px, IntoElement};

use media_core::playback::Phase;
use ui_kit::ui::{
    self,
    player::compose::{self, EditorFocus},
};
use ui_core::shortcuts::Shortcut;

use super::{LiveView, State};

type Response<T> = Result<T, RequestError>;
const LIKE_CONFIRMATION_DURATION: Duration = Duration::from_secs(1);
const SEND_CONFIRMATION_DURATION: Duration = Duration::from_millis(1600);

pub(super) struct Chat {
    player_focus: EditorFocus,
    keyboard_focus: gpui_kit::FocusHandle,
    timeline: bridge::Timeline,
    session: RoomSession,
}

enum ChatPost {
    Sidebar { draft: String, reply: Option<ReplyTo> },
    Player(String),
    Emote(String),
}

impl ChatPost {
    fn outgoing(&self) -> OutgoingDanmaku<'_> {
        match self {
            Self::Sidebar { draft, reply } => {
                OutgoingDanmaku::Text { message: draft.trim(), reply: reply.as_ref() }
            }
            Self::Player(draft) => OutgoingDanmaku::Text { message: draft.trim(), reply: None },
            Self::Emote(unique) => OutgoingDanmaku::Emote(unique),
        }
    }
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
    send_confirmation: Option<Task<()>>,
    report: Option<Task<()>>,
    feedback: Option<String>,
    emotes: Load<Vec<LiveEmote>>,
    shields: Load<Shields>,
    shield_write: Option<Task<()>>,
    shield_input_error: Option<&'static str>,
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
    confirmed: Option<(u32, Task<()>)>,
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
    Menu {
        message: LiveDanmaku,
    },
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

impl RoomSession {
    fn main_client(&self, authenticated: bool) -> Result<(&LiveClient, NonZeroU64), String> {
        let Some(room) = self.room else {
            return Err("直播间尚未就绪".into());
        };
        let Some(clients) = &self.clients else {
            return Err("正在读取直播账号…".into());
        };
        match &clients.main {
            Ok(client) if !authenticated || client.uid().is_some() => Ok((client, room)),
            Ok(_) => Err("请先登录主账号。".into()),
            Err(error) => Err(error.to_string()),
        }
    }
}

impl Chat {
    pub(super) fn new(cx: &mut Context<LiveView>) -> Self {
        Self {
            player_focus: EditorFocus::new(cx),
            keyboard_focus: cx.focus_handle().tab_stop(true),
            timeline: Default::default(),
            session: RoomSession::default(),
        }
    }

    pub(super) fn reset(&mut self) {
        self.session = RoomSession::default();
        self.timeline = Default::default();
    }

    pub(super) fn shields(&self) -> Option<&Shields> {
        self.session.shields.ready()
    }
}

impl LiveView {
    pub(super) fn start_chat(&mut self, room: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.session.room == Some(room) {
            return;
        }
        self.chat.reset();
        self.chat.session.room = Some(room);
        let api = ui_core::services::application(cx);
        self.chat.session.accounts = Some(Self::chat_request(
            window,
            cx,
            move || {
                Ok(Clients {
                    main: api.live_client(Purpose::Main),
                    history: api.live_client(Purpose::History),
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
                    .and_then(|client| client.uid())
                    .is_some()
                {
                    view.load_shields(window, cx);
                    view.load_medal_list(None, window, cx);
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
            self.chat.reset();
            self.start_chat(room, window, cx);
            return;
        }
        let api = ui_core::services::application(cx);
        self.chat.session.history_update = Some(Self::chat_request(
            window,
            cx,
            move || api.live_client(Purpose::History),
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
            let result = cx.background_executor().spawn(async move { request() }).await;
            let _ = view.update_in(cx, |view, window, cx| {
                complete(view, result, window, cx);
                cx.notify();
            });
        })
    }

    fn main_client(&mut self, authenticated: bool) -> Option<(LiveClient, NonZeroU64)> {
        match self.chat.session.main_client(authenticated) {
            Ok((client, room)) => Some((client.clone(), room)),
            Err(message) => {
                self.chat.session.feedback = Some(message);
                None
            }
        }
    }

    pub(super) fn editing_player_chat(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.chat.player_focus.scope.is_focused(window)
            || self.chat.player_focus.scope.contains_focused(window, cx)
            || self
                .host
                .player_input()
                .is_some_and(|app| app.focus_handle(cx).is_focused(window))
    }

    pub(super) fn focus_player_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_control_panel();
        if self.chat.session.main_client(true).is_ok()
            && let Some(app) = self.host.player_input()
        {
            window.focus(&app.focus_handle(cx), cx);
            self.host.player_event("focus", nsh_core::JsonValue::Null, cx);
        } else {
            window.focus(&self.chat.player_focus.scope, cx);
        }
        self.show_controls(window, cx);
        cx.notify();
    }

    pub(super) fn dismiss_player_chat(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.editing_player_chat(window, cx) {
            return false;
        }
        self.chat.player_focus.restore(&self.focus, window, cx);
        cx.notify();
        true
    }

    pub(super) fn chat_region(&self) -> &gpui_kit::FocusHandle {
        &self.chat.keyboard_focus
    }

    pub(super) fn chat_composer_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        ui_kit::ui::player::input::editing_input(window)
            && self
                .host
                .chat_app()
                .is_some_and(|app| app.focus_handle(cx).is_focused(window))
    }

    pub(super) fn focus_chat_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.session.pane == Some(Pane::Rank) {
            self.toggle_chat_pane(Pane::Rank, window, cx);
        }
        self.host.focus(window, cx);
    }

    pub(super) fn dismiss_chat_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(pane) = self.chat.session.pane.filter(|pane| *pane != Pane::Rank) else {
            return false;
        };
        self.toggle_chat_pane(pane, window, cx);
        true
    }

    pub(super) fn dismiss_chat_message(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.chat.session.report.is_some() || self.chat.session.selected.take().is_none() {
            return false;
        }
        window.focus(&self.chat.keyboard_focus, cx);
        cx.notify();
        true
    }

    pub(crate) fn player_chat_editor(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> compose::ToolbarEditor {
        let palette = self.palette.player();
        let model = ui_nsh_widgets::live::Composer {
            gate: self.composer_gate(),
            toolbar: true,
            shortcut: self.shortcut_hints.get(Shortcut::ComposeDanmaku).map(|s| s.to_string()),
            ..Default::default()
        };
        let app = self.editor_view(model, window, cx);
        let editing = Self::input_active(&app, window, cx);
        let editor = || {
            div()
                .id("live-toolbar-editor")
                .track_focus(&self.chat.player_focus.scope)
                .key_context(ui_core::shortcuts::DANMAKU_INPUT_CONTEXT)
                .on_action(cx.listener(|view, _: &ui_core::shortcuts::SendDanmaku, _, cx| {
                    view.host.player_event("live-submit", nsh_core::JsonValue::Null, cx)
                }))
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    div()
                        .size_full()
                        .when(editing, |v| v.key_context("Input"))
                        .child(app.clone()),
                )
        };
        if width >= 600. * ui::scale(window) {
            return compose::ToolbarEditor::Inline(editor().into_any_element());
        }
        let trigger = self
            .live_icon("live-edit-danmaku", "pencil", "编辑弹幕", Some(Shortcut::ComposeDanmaku), cx)
            .track_focus(&self.chat.player_focus.trigger)
            .on_click(cx.listener(|view, _, window, cx| view.focus_player_chat(window, cx)));
        let popup = compose::popup(
            trigger,
            self.editing_player_chat(window, cx).then(editor),
            (width - 24.).max(1.),
            px(0.),
            palette,
        );
        compose::ToolbarEditor::Trigger(popup.into_any_element())
    }

    pub(super) fn send_player_chat(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_chat(ChatPost::Player(text), window, cx);
    }

    fn send_chat(&mut self, post: ChatPost, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.session.send.is_some()
            || self.chat.session.send_confirmation.is_some()
            || matches!(post.outgoing(), OutgoingDanmaku::Text { message: "", .. })
        {
            return;
        }
        let Some((client, room)) = self.main_client(true) else {
            cx.notify();
            return;
        };
        let player = matches!(post, ChatPost::Player(_));
        if !player {
            self.chat.session.feedback = None;
            self.chat.session.send_confirmation = None;
        }
        self.chat.session.send = Some(Self::chat_request(
            window,
            cx,
            move || {
                client.send(room, post.outgoing())?;
                Ok(post)
            },
            move |view, result, window, cx| {
                view.chat.session.send.take();
                match result {
                    Ok(post) => view.chat_sent(post, window, cx),
                    Err(error) if player => view.player_hint(error.to_string(), window, cx),
                    Err(error) => view.chat.session.feedback = Some(error.to_string()),
                }
            },
        ));
        cx.notify();
    }

    fn chat_sent(&mut self, post: ChatPost, window: &mut Window, cx: &mut Context<Self>) {
        match post {
            ChatPost::Player(draft) => {
                self.host.player_event("sent", draft.into(), cx);
                self.player_hint("已发送", window, cx);
            }
            ChatPost::Sidebar { draft, .. } => {
                self.host.chat_event("sent", draft.into(), cx);
                self.chat.session.reply = None;
            }
            _ => {}
        }
        self.chat.session.send_confirmation = Some(cx.spawn(async |view, cx| {
            cx.background_executor().timer(SEND_CONFIRMATION_DURATION).await;
            let _ = view.update(cx, |view, cx| {
                view.chat.session.send_confirmation = None;
                cx.notify();
            });
        }));
    }

    fn mention(&mut self, message: &LiveDanmaku, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.session.send.is_none()
            && let Some(sender) = message.sender.clone()
        {
            let reply = ReplyTo { uid: sender.uid, id: message.id.clone() };
            self.chat.session.reply = Some((sender, reply));
            self.chat.session.selected = None;
            self.host.focus(window, cx);
        }
        cx.notify();
    }

    fn report_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Selection::Report { message, reason: Some(reason) }) = &self.chat.session.selected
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
        self.chat.session.feedback = None;
        self.chat.session.report = Some(Self::chat_request(
            window,
            cx,
            move || client.report(room, &report, reason),
            |view, result, window, cx| {
                view.chat.session.report.take();
                match result {
                    Ok(()) => {
                        view.dismiss_chat_message(window, cx);
                        window.push_notification("举报已提交", cx);
                    }
                    Err(error) => view.chat.session.feedback = Some(error.to_string()),
                }
            },
        ));
        cx.notify();
    }

    fn like_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.main_client(true).is_none() {
            if let Some(message) = self.chat.session.feedback.take() {
                window.push_notification(message, cx);
                cx.notify();
            }
            return;
        }
        self.chat.session.feedback = None;
        let likes = &mut self.chat.session.likes;
        likes.pending = likes.pending.saturating_add(1);
        likes.debounce = Some(cx.spawn_in(window, async |view, cx| {
            cx.background_executor().timer(Duration::from_millis(800)).await;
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
        likes.request = Some(cx.spawn_in(window, async move |view, cx| {
            let signer = client.clone();
            let prepared = cx
                .background_executor()
                .spawn(async move { signer.prepare_like(room, anchor, count) })
                .await;
            let result = match prepared {
                Ok(prepared) => cx.background_executor().spawn(async move { prepared() }).await,
                Err(error) => Err(error),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                let likes = &mut view.chat.session.likes;
                likes.request.take();
                likes.sending = 0;
                match result {
                    Ok(()) => {
                        let clear = cx.spawn(async |view, cx| {
                            cx.background_executor().timer(LIKE_CONFIRMATION_DURATION).await;
                            let _ = view.update(cx, |view, cx| {
                                view.chat.session.likes.confirmed = None;
                                cx.notify();
                            });
                        });
                        likes.confirmed = Some((count, clear));
                    }
                    Err(error) => window.push_notification(error.to_string(), cx),
                }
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
        let Some(Ok(client)) = self.chat.session.clients.as_ref().map(|clients| &clients.history) else {
            return;
        };
        if client.uid().is_none() {
            return;
        }
        let client = client.clone();
        let room = info.id;
        self.chat.session.trace = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor().clone();
            let run: Response<()> = async {
                let mut trace = executor
                    .spawn(async move { client.begin_trace(room, anchor, area) })
                    .await?;
                let mut interval = None;
                loop {
                    if let Some(delay) = interval {
                        executor.timer(delay).await;
                    }
                    let pending = executor.spawn(async move { trace.prepare() }).await?;
                    let (next, delay) = executor.spawn(async move { pending() }).await?;
                    trace = next;
                    interval = Some(delay);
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

#[cfg(test)]
mod tests;
