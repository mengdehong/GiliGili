use std::time::SystemTime;
use app_core::{
    danmaku::Part,
    live_events::SuperChat,
    live_interaction::{EmoteAction, MedalDisplayOption, ShieldEdit, ShieldUser},
};
use ui_core::preferences::media::ChatMedals;
use ui_nsh_widgets::{
    live::{self, Action, Badge, Data, MessageAction, Tool, Tools},
    rich_text::Run,
};
use super::*;
use crate::{RoomStatus, messages::SuperChatTime};

#[derive(Default)]
pub(super) struct Timeline {
    rows: live::Rows,
    medals: ChatMedals,
    anchor: Option<NonZeroU64>,
}

fn author(sender: &DanmakuSender) -> String {
    if sender.name.is_empty() {
        format!("UID {}", sender.uid)
    } else {
        sender.name.clone()
    }
}

fn message(key: u64, m: &LiveDanmaku, medals: ChatMedals, anchor: Option<NonZeroU64>) -> live::Message {
    let mut badges = Vec::new();
    if m.sender.as_ref().is_some_and(|s| Some(s.uid) == anchor) {
        badges.push(Badge::Anchor)
    }
    if let Some(medal) = &m.medal
        && (medals == ChatMedals::All || medals == ChatMedals::Lit && medal.lit)
    {
        badges.push(Badge::Medal(format!("{} {}", medal.name, medal.level), medal.lit))
    }
    live::Message {
        key,
        author: m.sender.as_ref().map(author).unwrap_or_default(),
        badges,
        reply: m.reply_to.as_ref().map(author),
        parts: m
            .parts()
            .map(|part| match part {
                Part::Text(s) => Run::Plain(s),
                Part::Emote { label, url } => Run::Emote {
                    label,
                    source: url.to_string(),
                    large: m.image.is_some(),
                },
            })
            .collect(),
    }
}

pub(crate) fn highlight(chat: &SuperChat, now: SystemTime) -> live::Highlight {
    live::Highlight {
        key: chat.id.get(),
        text: chat.message.clone(),
        author: chat.author.clone(),
        price: chat.price,
        seconds: SuperChatTime::remaining(chat, now).map_or(0, |t| t.seconds()),
    }
}

impl<T> Load<T> {
    fn data<U>(&self, map: impl FnOnce(&T) -> U) -> Data<U> {
        match self {
            Load::Failed(e) => Data::Failed(e.clone()),
            Load::Ready(t) => Data::Ready(map(t)),
            _ => Data::Loading,
        }
    }
    fn status(&self) -> Option<String> {
        match self {
            Load::Failed(e) => Some(e.clone()),
            Load::Ready(_) => None,
            _ => Some("正在加载…".into()),
        }
    }
}

impl LiveView {
    pub(crate) fn like_label(&self) -> String {
        let likes = &self.chat.session.likes;
        let pending = likes.pending.saturating_add(likes.sending);
        if pending > 0 {
            format!("点赞 ×{pending}")
        } else if let Some((n, _)) = &likes.confirmed {
            format!("点赞 +{n}")
        } else {
            "点赞".into()
        }
    }

    fn auxiliary(&self) -> Option<live::Auxiliary> {
        let state = &self.chat.session;
        let prefs = self.prefs.live_display;
        let mut panel = live::Auxiliary::default();
        panel.body = match &state.selected {
            Some(Selection::Report { message, reason }) => {
                panel.busy = state.report.is_some();
                Some(Tools::Report {
                    text: message.text.clone(),
                    reasons: ReportReason::ALL.iter().map(|r| r.label().into()).collect(),
                    selected: ReportReason::ALL.iter().position(|r| Some(*r) == *reason),
                })
            }
            Some(selection @ (Selection::Menu { message: m, .. } | Selection::Info(m))) => {
                let info = matches!(selection, Selection::Info(_)).then(|| {
                    [
                        m.sender.as_ref().map(|s| format!("UID {}", s.uid)),
                        m.medal.as_ref().map(|m| format!("粉丝牌 {} {}", m.name, m.level)),
                        m.id.as_ref().map(|id| format!("弹幕编号 {id}")),
                        m.report.as_ref().map(|r| format!("时间戳 {}", r.timestamp)),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ")
                });
                Some(Tools::Message {
                    row: message(0, m, prefs.chat_medals, self.info.as_ref().and_then(|i| i.anchor)),
                    sender: m.sender.as_ref().map(|s| s.uid),
                    report: m.report.is_some(),
                    info,
                })
            }
            None => match state.pane? {
                Pane::Emotes | Pane::Rank => return None,
                Pane::Shields => {
                    panel.busy = state.shield_write.is_some();
                    panel.status = state
                        .shield_input_error
                        .map(str::to_owned)
                        .or_else(|| state.shields.status());
                    panel.retry = state.shields.needs_load();
                    state.shields.ready().map(|s| Tools::Shields {
                        keywords: s.keywords.clone(),
                        users: s.users.iter().map(|u| (u.uid, u.name.clone())).collect(),
                    })
                }
                Pane::Medals => {
                    let medals = &state.medals;
                    panel.busy = medals.write.is_some() || medals.read_more.is_some();
                    panel.status = medals
                        .more_error
                        .clone()
                        .or_else(|| medals.list.status())
                        .or_else(|| medals.display.status());
                    panel.retry = medals.list.needs_load() || medals.display.needs_load();
                    let display = medals.display.ready();
                    let list = medals.list.ready();
                    Some(Tools::Medals(live::Medals {
                        automatic: prefs.auto_wear_medal,
                        filter: prefs.chat_medals as usize,
                        hidden: display.and_then(|d| d.hide_profile),
                        worn_only: display.and_then(|d| d.only_wearing),
                        items: list
                            .into_iter()
                            .flat_map(|l| &l.medals)
                            .map(|m| {
                                (m.id, format!("{} {} · {}", m.name, m.level, m.anchor_name), m.wearing)
                            })
                            .collect(),
                        more: list.is_some_and(|l| l.next_page.is_some()),
                    }))
                }
            },
        };
        Some(panel)
    }

    pub(super) fn composer_gate(&self) -> live::Gate {
        let state = &self.chat.session;
        match state.main_client(true) {
            Err(s) => live::Gate::Unavailable(s),
            Ok(_) if state.send.is_some() => live::Gate::Sending,
            Ok(_) if state.send_confirmation.is_some() => live::Gate::Cooldown,
            Ok(_) => live::Gate::Ready,
        }
    }

    pub(crate) fn chat_model(&mut self) -> live::Chat {
        let prefs = self.prefs.live_display;
        let anchor = self.info.as_ref().and_then(|i| i.anchor);
        let state = &self.chat.session;
        let timeline = &mut self.chat.timeline;
        if timeline.anchor != anchor || timeline.medals != prefs.chat_medals {
            timeline.rows.clear();
            timeline.anchor = anchor;
            timeline.medals = prefs.chat_medals;
        }
        let rows = live::map_rows(
            &timeline.rows,
            self.messages.chat(state.shields.ready()).map(|(id, m)| (id as u64, m)),
            |id, m| message(id, m, prefs.chat_medals, anchor),
        );
        timeline.rows = rows.clone();
        let now = SystemTime::now();
        let mut highlights = self
            .visible_chats(now)
            .rev()
            .map(|m| highlight(m, now))
            .collect::<Vec<_>>();
        highlights.sort_by_key(|h| h.seconds == 0);
        let gate = self.composer_gate();
        let tab = if state.notice {
            live::Tab::Notice
        } else if state.pane != Some(Pane::Rank) {
            live::Tab::Chat
        } else if state.period == RankPeriod::Online {
            live::Tab::Online
        } else {
            live::Tab::Rank
        };
        let status =
            self.message_error()
                .map(str::to_owned)
                .unwrap_or_else(|| match self.room_status() {
                    RoomStatus::Live => String::new(),
                    RoomStatus::Connecting => "正在连接直播消息…".into(),
                    s => s.label().into(),
                });
        let composer = live::Composer {
            toolbar: false,
            shortcut: None,
            gate,
            reply: state.reply.as_ref().map(|(s, _)| author(s)),
            feedback: state.feedback.clone().or_else(|| state.trace_feedback.clone()),
            medal: Some(
                state
                    .medals
                    .list
                    .ready()
                    .and_then(|list| list.medals.iter().find(|m| m.wearing))
                    .map_or_else(|| "勋章".into(), |m| format!("{} {}", m.name, m.level)),
            ),
            emotes: (state.pane == Some(Pane::Emotes)).then(|| {
                state.emotes.data(|items| {
                    items
                        .iter()
                        .map(|e| live::Emote {
                            label: e.label.clone(),
                            image: e.image.as_ref().map(ToString::to_string),
                            action: match &e.action {
                                EmoteAction::Locked(s) => live::EmoteAction::Locked(s.clone()),
                                EmoteAction::Insert => live::EmoteAction::Insert,
                                EmoteAction::Send(s) => live::EmoteAction::Send(s.clone()),
                            },
                        })
                        .collect()
                })
            }),
        };
        let ranking = live::Ranking {
            period: state.period as usize,
            entries: state.rank.data(|items| {
                items
                    .iter()
                    .map(|e| {
                        (
                            e.name
                                .clone()
                                .or_else(|| e.uid.map(|uid| format!("UID {uid}")))
                                .unwrap_or_else(|| "用户".into()),
                            e.score.map(ui::abbreviated_count).unwrap_or_default(),
                        )
                    })
                    .collect()
            }),
        };
        live::Chat {
            tab,
            status,
            rows,
            highlights,
            scale: f32::from(prefs.super_chat_scale) / 100.,
            composer,
            tools: self.auxiliary(),
            ranking,
            info: self.room_info(),
            related: None,
        }
    }

    pub(crate) fn chat_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.chat.session;
        match action {
            Action::Like => self.like_room(window, cx),
            Action::Send(draft) => {
                let reply = state.reply.as_ref().map(|(_, r)| r.clone());
                self.send_chat(ChatPost::Sidebar { draft, reply }, window, cx);
            }
            Action::SendEmote(id) => self.send_chat(ChatPost::Emote(id), window, cx),
            Action::CancelReply if state.send.is_none() => state.reply = None,
            Action::Feedback(s) => state.feedback = Some(s),
            Action::Tab(tab) if state.report.is_none() => {
                state.selected = None;
                state.notice = tab == live::Tab::Notice;
                state.pane = None;
                if matches!(tab, live::Tab::Rank | live::Tab::Online) {
                    state.pane = Some(Pane::Rank);
                    let period = if tab == live::Tab::Online {
                        RankPeriod::Online
                    } else if state.period == RankPeriod::Online {
                        RankPeriod::Day
                    } else {
                        state.period
                    };
                    self.load_rank(period, window, cx);
                }
            }
            Action::Rank(i) => {
                if let Some(&period) = RankPeriod::ALL.get(i) {
                    self.load_rank(period, window, cx)
                }
            }
            Action::Toggle(tool) => self.toggle_chat_pane(
                match tool {
                    Tool::Emotes => Pane::Emotes,
                    Tool::Medals => Pane::Medals,
                    Tool::Shields => Pane::Shields,
                },
                window,
                cx,
            ),
            Action::Close => {
                if !self.dismiss_chat_message(window, cx) {
                    self.dismiss_chat_pane(window, cx);
                }
            }
            Action::Retry => {
                if let Some(pane) = state.pane {
                    self.load_pane(pane, window, cx)
                }
            }
            Action::Clear => {
                state.selected = None;
                self.clear_chat(cx)
            }
            Action::Save(id) => {
                let chat = self
                    .visible_chats(SystemTime::now())
                    .find(|m| m.id.get() == id)
                    .cloned();
                if let Some(chat) = chat {
                    self.export_chat(chat, window, cx)
                }
            }
            Action::Select(id) if state.report.is_none() => {
                if let Some(message) = self.messages.chat_message(id as usize) {
                    state.selected = Some(Selection::Menu { message: message.clone() });
                    state.pane = None;
                } else {
                    state.feedback = Some("弹幕已过期".into())
                }
            }
            Action::Message(action) if state.report.is_none() => match action {
                MessageAction::Reason(i) => {
                    if let Some(Selection::Report { reason, .. }) = &mut state.selected {
                        *reason = ReportReason::ALL.get(i).copied()
                    }
                }
                MessageAction::Confirm => self.report_chat(window, cx),
                _ => {
                    let Some(Selection::Menu { message }) = &state.selected else {
                        return;
                    };
                    let message = message.clone();
                    match action {
                        MessageAction::Info => state.selected = Some(Selection::Info(message)),
                        MessageAction::Copy => crate::host::copy(message.text, window, cx),
                        MessageAction::Reply => self.mention(&message, window, cx),
                        MessageAction::Block => {
                            if let Some(s) = message.sender {
                                self.edit_live_shield(
                                    ShieldEdit::AddUser(ShieldUser { uid: s.uid, name: s.name }),
                                    None,
                                    window,
                                    cx,
                                )
                            }
                        }
                        MessageAction::Report if message.report.is_some() => {
                            state.selected = Some(Selection::Report { message, reason: None })
                        }
                        _ => {}
                    }
                }
            },
            Action::AddShield(s, user) => self.add_shield(s, user, window, cx),
            Action::RemoveKeyword(word) => {
                self.edit_live_shield(ShieldEdit::RemoveKeyword(word), None, window, cx)
            }
            Action::RemoveUser(uid) => self.edit_live_shield(
                ShieldEdit::RemoveUser(ShieldUser { uid, name: String::new() }),
                None,
                window,
                cx,
            ),
            Action::AutoWear => self.toggle_auto_wear(window, cx),
            Action::Wear(id) => self.wear_medal(id, window, cx),
            Action::MoreMedals => self.load_more_medals(window, cx),
            Action::Filter(i) => {
                if let Some(&v) = [ChatMedals::All, ChatMedals::Lit, ChatMedals::Hidden].get(i) {
                    self.edit_display(|d| d.chat_medals = v, cx)
                }
            }
            Action::MedalDisplay(hide, v) => self.change_medal_display(
                if hide {
                    MedalDisplayOption::HideProfile
                } else {
                    MedalDisplayOption::OnlyWearing
                },
                v,
                window,
                cx,
            ),
            _ => {}
        }
    }
}
