use std::{sync::Arc, time::SystemTime};

use nsh_client::live_chat::{self, Highlight, Row, Status as Connection};

use super::*;
use crate::kit::focus::{focus_border_width, shows_focus};
use crate::kit::sheet::{SheetConfig, adaptive_sheet, sheet_row};
use crate::policy::UiContext;
use crate::tokens::TypeScale;
use app_core::{
    accounts::Purpose,
    live_interaction::{EmoteAction, OutgoingDanmaku},
};
use nsh_client::catalog::engagement::{self, Follow};
use ui_nsh_widgets::{
    composer::Draft,
    live as widgets,
    live::{Action, Data},
    rich_text::Run,
    tokens::ControlContext,
};

fn wall_now() -> SystemTime {
    let ms = nsh_core::time::unix_ms();
    if !ms.is_finite() || ms <= 0.0 {
        return SystemTime::UNIX_EPOCH;
    }
    SystemTime::UNIX_EPOCH
        .checked_add(Duration::try_from_secs_f64(ms / 1000.0).unwrap_or_default())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

#[derive(Clone, Copy)]
pub(super) struct Chat {
    owner: Owner,
    pub enabled: Signal<bool>,
    pub room: Signal<Option<NonZeroU64>>,
    pub interactions: interactions::Interactions,
    overlay: Signal<LiveOverlay>,
    status: Signal<widgets::ChatStatus>,
    rows: Signal<Vec<Arc<Row>>>,
    highlights: Signal<Vec<Arc<Highlight>>>,
    read: Task,
    expiry: Task,
    focus: Signal<usize>,
    length: Stored<usize>,
    transcript_rows: Stored<Vec<Arc<Row>>>,
    list: ElementRef,
    profile: Signal<Option<(String, Option<String>)>>,
    follow: Signal<Option<Follow>>,
    pub actor: Signal<Option<NonZeroU64>>,
    draft: Draft,
    anchor_id: Signal<Option<NonZeroU64>>,
    details: Signal<widgets::RoomInfo>,
    details_open: Signal<bool>,
    nearby: Stored<live::Browse>,
    emotes: Signal<Option<Data<Vec<widgets::Emote>>>>,
    related: Signal<Option<widgets::Related>>,
    emote_read: Task,
    related_read: Task,
    cooldown: Signal<bool>,
    clock: Signal<SystemTime>,
    generation: Stored<u64>,
    connect_epoch: Stored<u32>,
    sending: Signal<bool>,
    changing: Signal<bool>,
    lookup: Task,
    relation: Task,
    account: Task,
}

impl Chat {
    pub fn new(shell: Shell, overlay: Signal<LiveOverlay>) -> Self {
        let chat = Self {
            owner: Owner::current(),
            enabled: signal(!shell.tv),
            room: signal(None),
            interactions: interactions::Interactions::new(),
            overlay,
            status: signal(widgets::ChatStatus::Connecting),
            rows: signal(Vec::new()),
            highlights: signal(Vec::new()),
            read: Task::new(),
            expiry: Task::new(),
            focus: signal(0),
            length: stored(0),
            transcript_rows: stored(Vec::new()),
            list: element_ref(),
            profile: signal(None),
            follow: signal(None),
            actor: signal(None),
            draft: Draft::new(),
            anchor_id: signal(None),
            details: signal(Default::default()),
            details_open: signal(false),
            nearby: stored(live::Browse::Hot),
            emotes: signal(None),
            related: signal(None),
            emote_read: Task::new(),
            related_read: Task::new(),
            cooldown: signal(false),
            clock: signal(wall_now()),
            generation: stored(0),
            connect_epoch: stored(1),
            sending: signal(false),
            changing: signal(false),
            lookup: Task::new(),
            relation: Task::new(),
            account: Task::new(),
        };
        let active = computed(move || {
            if chat.enabled.get() && lifecycle() != Lifecycle::Background && !shell.in_pip.get() {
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
        if self.overlay.get_untracked() == LiveOverlay::ChatTranscript {
            self.overlay.set(LiveOverlay::None);
        }
        self.connect_epoch
            .replace(self.connect_epoch.get().wrapping_add(1).max(1));
        self.rows.set(vec![]);
        self.highlights.set(vec![]);
        self.status.set(widgets::ChatStatus::Connecting);
        let Some(room) = room else { return };
        self.read.start(async move {
            let client = shell.client.get();
            let result = client
                .read(Priority::Interactive, move |app| {
                    live_chat::subscribe(app, room)
                })
                .await;
            let mut stream = match result {
                Ok(subscription) => subscription,
                Err(e) => {
                    self.status.set(widgets::ChatStatus::Notice(describe(&e)));
                    return;
                }
            };
            let mut applied_shields = self.interactions.shields_version.get_untracked();
            stream.set_shields(self.interactions.shields.get_untracked().to_shields());
            let mut first = true;
            loop {
                let available = stream.next().await;
                let current_shields = self.interactions.shields_version.get_untracked();
                if current_shields != applied_shields {
                    stream.set_shields(self.interactions.shields.get_untracked().to_shields());
                    applied_shields = current_shields;
                }
                if available {
                    if !first {
                        timer(Duration::from_millis(250)).await;
                        let latest_shields = self.interactions.shields_version.get_untracked();
                        if latest_shields != applied_shields {
                            stream.set_shields(
                                self.interactions.shields.get_untracked().to_shields(),
                            );
                            applied_shields = latest_shields;
                        }
                    }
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
                    Connection::Receiving => widgets::ChatStatus::Ready,
                    Connection::Connecting => widgets::ChatStatus::Connecting,
                    Connection::Retrying => widgets::ChatStatus::Retrying,
                    Connection::Closed | Connection::Unavailable
                        if snapshot.diagnostic.is_some() =>
                    {
                        widgets::ChatStatus::Notice(format!(
                            "消息暂不可用 · {}",
                            snapshot.diagnostic.unwrap_or_default()
                        ))
                    }
                    status => widgets::ChatStatus::Notice(status.label().to_owned()),
                };
                if self.status.with_untracked(|current| *current != status) {
                    self.status.set(status);
                }
                if self.rows.with_untracked(|current| {
                    current.len() != snapshot.rows.len()
                        || current.last().map(|r| r.key) != snapshot.rows.last().map(|r| r.key)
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
        self.clock.set(wall_now());
        self.expiry.start(async move {
            while let Some(next) = self
                .highlights
                .with_untracked(|items| items.iter().map(|h| h.expires_at).min())
            {
                timer(
                    next.duration_since(wall_now())
                        .unwrap_or_default()
                        .min(Duration::from_secs(1)),
                )
                .await;
                let now = wall_now();
                self.clock.set(now);
                self.highlights
                    .update(|items| items.retain(|h| h.expires_at > now));
            }
        });
    }

    pub fn open(self) {
        self.focus.set(0);
    }

    pub fn key(self, r: Room, key: &str, close: impl FnOnce()) {
        let step = step_key(key, false);
        let index = self.focus.get_untracked();
        let last = self.length.get().saturating_sub(1);
        let next = match step {
            "back" | "left" => return close(),
            "ok" => {
                if let Some(row) = self
                    .transcript_rows
                    .with(|items| items.iter().rev().nth(index).cloned())
                {
                    self.interactions.open_message_actions(r, row);
                    return;
                }
                return close();
            }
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

    fn danmaku_seq(epoch: u32, key: u64) -> u64 {
        ((u64::from(epoch)) << 24) | (key & 0x00ff_ffff)
    }

    pub fn latest_danmaku_seq(self) -> u64 {
        let epoch = self.connect_epoch.get();
        self.rows.with(|rows| {
            rows.last().map_or_else(
                || u64::from(epoch) << 24,
                |row| Self::danmaku_seq(epoch, row.key),
            )
        })
    }

    pub fn live_danmaku_since(
        self,
        floor: u64,
        actor: Option<NonZeroU64>,
        limit: usize,
    ) -> Vec<nsh_client::overlay::LiveComment> {
        let epoch = self.connect_epoch.get();
        self.rows.with(|rows| {
            let mut out: Vec<_> = rows
                .iter()
                .rev()
                .filter_map(|row| {
                    let seq = Self::danmaku_seq(epoch, row.key);
                    (!row.historical && seq > floor && !row.text.trim().is_empty()).then(|| {
                        nsh_client::overlay::LiveComment {
                            seq,
                            text: row.text.clone(),
                            mode: "scroll",
                            color: 0xffffff,
                            own: actor.is_some() && row.sender == actor,
                        }
                    })
                })
                .take(limit)
                .collect();
            out.reverse();
            out
        })
    }

    #[cfg(test)]
    pub(super) fn push_test_row(self, key: u64, text: &str, sender: Option<NonZeroU64>) {
        self.push_test_row_with_kind(key, text, sender, false);
    }

    #[cfg(test)]
    pub(super) fn push_test_history_row(self, key: u64, text: &str, sender: Option<NonZeroU64>) {
        self.push_test_row_with_kind(key, text, sender, true);
    }

    #[cfg(test)]
    fn push_test_row_with_kind(
        self,
        key: u64,
        text: &str,
        sender: Option<NonZeroU64>,
        historical: bool,
    ) {
        self.rows.update(|rows| {
            rows.push(Arc::new(Row {
                key,
                medal: None,
                parts: vec![app_core::danmaku::Part::Text(text.to_owned())],
                author: "观众".into(),
                text: text.to_owned(),
                sender,
                report: None,
                historical,
            }));
        });
    }

    pub fn has_fullscreen_notice(self) -> bool {
        !self.highlights.with(Vec::is_empty)
            || match self.status.get() {
                widgets::ChatStatus::Ready | widgets::ChatStatus::Connecting => false,
                widgets::ChatStatus::Retrying => true,
                widgets::ChatStatus::Notice(message) => !message.is_empty(),
            }
    }

    pub fn fullscreen_notice(
        self,
        ctx: Memo<UiContext>,
        controls: Signal<bool>,
        on_open: impl Fn() + Copy + 'static,
    ) -> View {
        view()
            .absolute()
            .test_id("live-chat-notice")
            .role(AccessibilityRole::Button)
            .label("查看最近直播消息")
            .right(move || px(ctx.get().fullscreen_hud_insets().right))
            .w(move || {
                let policy = ctx.get();
                let factor = if policy.is_phone() && !policy.is_landscape() {
                    0.72
                } else {
                    0.36
                };
                px((policy.safe_width() * factor).min(if policy.is_tv() { 420. } else { 320. }))
            })
            .top(move || {
                let policy = ctx.get();
                px(policy.fullscreen_hud_insets().top
                    + if !controls.get() {
                        tokens::space::MD
                    } else if policy.is_tv() {
                        84.
                    } else {
                        58.
                    })
            })
            .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::HUD_BAR_ALPHA))
            .border_1()
            .border_color(tokens::hairline)
            .p(px(tokens::space::SM + 2.))
            .gap(px(tokens::space::XS + 1.))
            .rounded(px(tokens::radius::MD))
            .on_press(on_open)
            .child(dynamic(move || match self.status.get() {
                widgets::ChatStatus::Ready | widgets::ChatStatus::Connecting => None,
                widgets::ChatStatus::Retrying => Some(
                    view()
                        .flex_row()
                        .items_center()
                        .label("正在重连直播消息")
                        .child(ui_nsh_widgets::controls::loading_spinner(13., || {
                            rgb(tokens::player::MUTED)
                        }))
                        .into_element(),
                ),
                widgets::ChatStatus::Notice(message) if !message.is_empty() => Some(
                    text(message)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(rgb(tokens::player::MUTED))
                        .number_of_lines(1)
                        .into_element(),
                ),
                widgets::ChatStatus::Notice(_) => None,
            }))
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
    }

    pub fn transcript(self, r: Room, close: impl Fn() + Copy + 'static) -> View {
        let ctx = r.shell.ui_ctx;
        let items = self.rows.get_untracked();
        let n = items.len();
        self.length.replace(n);
        self.transcript_rows.replace(items.clone());
        let rows = stored(items);
        let body_font = computed(move || TypeScale::for_distance(ctx.get().distance).body);
        let config = SheetConfig::new("live-transcript", "最近消息")
            .with_subtitle("按确认键可屏蔽用户或弹幕")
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
                    let current = computed(move || {
                        let i = at.index();
                        rows.with(|items| items.iter().rev().nth(i).map(|row| message(row)))
                    });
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
                        .on_press(move || {
                            let i = at.index();
                            if let Some(selected) =
                                rows.with(|items| items.iter().rev().nth(i).cloned())
                            {
                                self.interactions.open_message_actions(r, selected);
                            }
                        })
                        .child(dynamic(move || {
                            current
                                .get()
                                .map(|row| widgets::message(&row, body_font.get()))
                        }))
                })
                .key_at(move |i| rows.with(|items| items.iter().rev().nth(i).map(|row| row.key)))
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
    pub(super) fn generation_id(self) -> u64 {
        self.generation.get()
    }

    pub(super) fn spawn_write(self, job: impl Future<Output = ()> + 'static) {
        spawn_in(self.owner, job);
    }

    pub(super) fn anchor_uid(self) -> Option<NonZeroU64> {
        self.anchor_id.get_untracked()
    }

    pub(super) fn filter_retained(self) {
        let rules = self.interactions.shields.get_untracked();
        self.rows
            .update(|rows| rows.retain(|row| !rules.blocks_row(row)));
        self.highlights
            .update(|items| items.retain(|item| !rules.blocks_highlight(item)));
    }

    pub(super) fn apply_room_info(self, info: &app_core::streams::LiveRoomInfo) {
        self.details.update(|d| {
            d.room = Some(info.id);
        });
    }

    pub(super) fn prefetch_account(self, r: Room) {
        if self.actor.get_untracked().is_some() {
            return;
        }
        let shell = r.shell;
        shell.load(
            self.account,
            Priority::Interactive,
            live_chat::actor,
            move |result| {
                self.actor.set(result.ok().flatten());
                if !shell.tv {
                    self.interactions.maybe_auto_wear(r);
                }
            },
        );
    }

    pub(super) fn anchor(self, r: Room, info: &app_core::streams::LiveRoomInfo) {
        let shell = r.shell;
        let room_id = info.id;
        let uid = info.anchor;
        let previous_uid = self.anchor_id.get_untracked();
        if !shell.tv {
            if let Some(area) = info.area
                && let (Ok(parent), Ok(child)) = (area.parent_id.try_into(), area.id.try_into())
            {
                self.nearby.replace(live::Browse::Area {
                    parent,
                    child: Some(child),
                });
            }
            self.apply_room_info(info);
        }
        if uid.is_some() && previous_uid == uid {
            return;
        }
        if uid.is_some() {
            self.anchor_id.set(uid);
        }
        self.interactions
            .sync_shields(shell, room_id, move || self.filter_retained());
        self.prefetch_account(r);
        if !shell.tv && self.actor.get_untracked().is_some() && uid.is_some() {
            self.interactions.maybe_auto_wear(r);
        }
        if shell.tv {
            return;
        }
        let Some(uid) = uid else { return };
        shell.load(
            self.lookup,
            Priority::Interactive,
            move |app| nsh_client::creator::profile(app, uid),
            move |result| {
                if let Ok(p) = result {
                    self.details.update(|d| d.description = p.description);
                    self.profile.set(Some((p.name, p.avatar)))
                }
            },
        );
        shell.load(
            self.relation,
            Priority::Interactive,
            move |app| engagement::follow_status(app, uid),
            move |result| self.follow.set(result.ok()),
        );
    }

    #[cfg(test)]
    pub(super) fn seed_follow(self, state: Follow) {
        self.anchor_id.set(Some(state.owner));
        self.follow.set(Some(state));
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
        self.spawn_write(async move {
            let result = client
                .write(move |app| engagement::toggle_follow(app, state))
                .await;
            if self.generation.get() != generation {
                return;
            }
            self.changing.set(false);
            match result {
                Ok(next) => self.follow.set(Some(next)),
                Err(RequestError::PermissionDenied) => {
                    r.notify("无法更改关注状态，请检查主账号".into())
                }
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
        self.details_open.set(false);
        self.emotes.set(None);
        self.related.set(None);
        self.nearby.replace(live::Browse::Hot);
        self.changing.set(false);
        self.sending.set(false);
        self.cooldown.set(false);
        self.transcript_rows.replace(Vec::new());
        self.interactions.reset();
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

    pub(super) fn close_details(self) -> bool {
        if self.details_open.get_untracked() {
            self.details_open.set(false);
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
        self.spawn_write(async move {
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
            Action::AudioOnly => r.run_more_action(MoreAction::AudioOnly),
            Action::Share => r.set_overlay(LiveOverlay::Share),
            Action::ToggleDetails => {
                self.close_popup();
                let next = !self.details_open.get_untracked();
                self.details_open.set(next);
                if next && self.related.with_untracked(Option::is_none) {
                    self.related(r, false);
                }
            }
            Action::Send(_) | Action::SendEmote(_) => self.send(r, action),
            Action::Message(key) => {
                if let Some(row) = self
                    .rows
                    .with_untracked(|rows| rows.iter().find(|row| row.key == key).cloned())
                {
                    self.interactions.open_message_actions(r, row);
                }
            }
            Action::Feedback(s) => r.notify(s),
            Action::Related(following) => self.related(r, following),
            Action::Open(room) => r.switch_room(room),
            Action::ToggleEmotes => {
                if !self.close_popup() {
                    self.picker(r)
                }
            }
            Action::Retry => self.picker(r),
            Action::Close => {
                self.close_popup();
            }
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
                let answer = crate::kit::status::copy_text(content, "已复制");
                spawn_in(r.shell.owner, async move { r.notify(answer.await.into()) });
            }
            Action::Space(id) => {
                r.shell.open_web(
                    crate::features::web::WebRequest::link(format!(
                        "https://space.bilibili.com/{id}"
                    ))
                    .title("主播主页")
                    .on_error(move |msg| r.notify(msg.to_owned())),
                );
            }
            Action::Browser => {
                let url = format!("https://live.bilibili.com/{}", r.room.get_untracked());
                r.shell.open_external_url(
                    url,
                    Some(std::rc::Rc::new(move |msg| r.notify(msg.to_owned()))),
                );
            }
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
            status: if r.is_loading() {
                ""
            } else if self.room.get().is_some() {
                "直播中"
            } else if self.details.with(|m| m.room.is_some()) {
                "未开播"
            } else {
                "连接失败"
            }
            .into(),
            area: r.info.get(),
            follow,
            audio_only: (!r.shell.tv).then(|| r.audio_only.get()),
            share: true,
            details_open: self.details_open.get(),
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
                status: if !self.enabled.get() {
                    widgets::ChatStatus::Notice("直播消息已关闭".into())
                } else if self.room.get().is_none() {
                    if let Some(error) = r.error_message() {
                        widgets::ChatStatus::Notice(error)
                    } else if r.is_loading() {
                        widgets::ChatStatus::Connecting
                    } else {
                        widgets::ChatStatus::Ready
                    }
                } else {
                    self.status.get()
                },
                composer: widgets::Composer {
                    gate,
                    emotes: self.emotes.get(),
                },
            }
        });
        let side = move || drawer || r.split();
        let compact = move || {
            let ctx = ctx.get();
            let keyboard = keyboard_height().0;
            keyboard > ctx.safe_area.bottom
                && ctx.viewport.height.0 - ctx.safe_area.top - keyboard < 240.
        };
        let cover_stage = move || side() || compact();
        let body = if drawer {
            crate::kit::transition::sheet(ctx, crate::kit::sheet::SheetPresentation::RightDrawer)
        } else {
            view()
        };
        let body = body
            .absolute()
            .right(px(0.))
            .bottom(px(0.))
            .top(move || px(if cover_stage() { 0. } else { r.stage_height() }))
            .w(move || {
                px(if drawer {
                    ctx.get().safe_width().min(380.)
                } else if side() {
                    r.sidebar()
                } else {
                    ctx.get().viewport.width.0
                })
            })
            .pt(move || {
                px(if cover_stage() {
                    ctx.get().safe_area.top
                } else {
                    0.
                })
            })
            .pb(move || px(ctx.get().safe_area.bottom.max(keyboard_height().0)))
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
                (!compact()).then(|| widgets::anchor_bar(style, self.header(r), send))
            }))
            .child(when(
                move || {
                    self.details_open.get() && keyboard_height().0 <= ctx.get().safe_area.bottom
                },
                move || {
                    dynamic(move || {
                        widgets::details_drawer(style, self.details.get(), self.related.get(), send)
                    })
                },
            ))
            .child(widgets::chat_panel(style, model, self.draft, send));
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

    pub(super) fn share_sheet(self, r: Room) -> View {
        let ctx = r.shell.ui_ctx;
        let room = r.room.get_untracked();
        let config = SheetConfig::new("live-share-sheet", "分享").translucent();
        let mut body = view().flex_1().gap(px(tokens::space::XS));
        if !r.shell.tv && r.shell.caps.secure_storage {
            body = body.child(
                sheet_row(
                    ctx,
                    Some(SEND),
                    "通过私信分享",
                    None,
                    || false,
                    || false,
                    false,
                    true,
                    move || {
                        r.shell.note_touch_input();
                        r.set_overlay(LiveOverlay::ShareDm);
                    },
                )
                .test_id("live-share-dm"),
            );
        }
        if r.shell.caps.clipboard {
            body = body
                .child(
                    sheet_row(
                        ctx,
                        Some(LINK),
                        "复制直播间链接",
                        None,
                        || false,
                        || false,
                        false,
                        true,
                        move || {
                            r.shell.note_touch_input();
                            r.set_overlay(LiveOverlay::None);
                            self.dispatch(r, Action::CopyLink);
                        },
                    )
                    .test_id("live-share-copy-link"),
                )
                .child(
                    sheet_row(
                        ctx,
                        Some(COPY),
                        "复制房间号",
                        Some(SharedString::from(room.to_string())),
                        || false,
                        || false,
                        false,
                        true,
                        move || {
                            r.shell.note_touch_input();
                            r.set_overlay(LiveOverlay::None);
                            self.dispatch(r, Action::CopyRoom);
                        },
                    )
                    .test_id("live-share-copy-room"),
                );
        }
        body = body.child(
            sheet_row(
                ctx,
                Some(EXTERNAL),
                "在浏览器中打开",
                None,
                || false,
                || false,
                false,
                true,
                move || {
                    r.shell.note_touch_input();
                    r.set_overlay(LiveOverlay::None);
                    self.dispatch(r, Action::Browser);
                },
            )
            .test_id("live-share-browser"),
        );
        adaptive_sheet(ctx, config, move || r.back(), body)
    }
}

fn message(row: &Row) -> widgets::Message {
    widgets::Message {
        key: row.key,
        sender: row.sender,
        author: row.author.clone(),
        medal: row.medal.clone(),
        parts: row
            .parts
            .iter()
            .map(|part| match part {
                app_core::danmaku::Part::Text(t) => Run::Plain(t.clone()),
                app_core::danmaku::Part::Emote { label, url } => Run::Emote {
                    label: label.clone(),
                    source: nsh_client::rich::emote_source(url).unwrap_or_else(|| url.to_string()),
                    large: row.parts.len() == 1,
                },
            })
            .collect(),
    }
}
