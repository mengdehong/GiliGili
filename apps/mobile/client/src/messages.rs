use std::num::NonZeroU64;

use crate::rich::{Picture, Prose, Run};
use app_core::comments::{Emote, EmoteSize};
use app_core::{Application, RequestError, messages::*};
use chrono::Datelike;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Inbox(SessionGroup),
    Chat(ConversationId, String),
    Assistant,
    Notices(NoticeKind),
}

impl Page {
    pub fn title(&self) -> &str {
        match self {
            Self::Inbox(group) => group.title(),
            Self::Chat(_, name) => name,
            Self::Assistant => "应援团助手",
            Self::Notices(kind) => kind.label(),
        }
    }

    pub fn chronological(&self) -> bool {
        matches!(self, Self::Chat(..) | Self::Assistant)
    }
}

#[derive(Clone)]
pub enum Cursor {
    Inbox(InboxCursor),
    History(HistoryCursor),
    Assistant(AssistantCursor),
    Notices(NoticeCursor),
}

#[derive(Clone)]
pub enum Action {
    Open(Page),
    Target(MessageTarget),
    Image(Picture),
}

#[derive(Clone)]
pub enum Command {
    Read(ConversationId),
    Pin(ConversationId, bool),
    Mute(ConversationId, bool),
    Remove(ConversationId),
    Local(ConversationId, NonZeroU64),
    Recall(Box<Message>),
    DeleteNotice(Box<Notification>),
    MuteLike(Box<Notification>),
    Link(MessageAction),
}

impl Command {
    pub fn label(&self) -> &str {
        match self {
            Self::Read(_) => "标记已读",
            Self::Pin(_, true) => "置顶",
            Self::Pin(_, false) => "取消置顶",
            Self::Mute(_, true) => "设为免打扰",
            Self::Mute(_, false) => "取消免打扰",
            Self::Remove(_) => "删除会话",
            Self::Local(..) => "从本机删除",
            Self::Recall(_) => "撤回",
            Self::DeleteNotice(_) => "删除通知",
            Self::MuteLike(n) => {
                if n.muted {
                    "接收点赞提醒"
                } else {
                    "不再提醒此内容的点赞"
                }
            }
            Self::Link(action) => &action.label,
        }
    }

    pub fn confirm(&self) -> bool {
        matches!(
            self,
            Self::Remove(_) | Self::Local(..) | Self::Recall(_) | Self::DeleteNotice(_)
        )
    }

    pub fn run(self, app: &Application, owner: NonZeroU64) -> Result<(), RequestError> {
        let client = session(app, Some(owner))?;
        match self {
            Self::Read(id) => client.mark_read(id),
            Self::Pin(id, value) => client.set_pinned(id, value),
            Self::Mute(id, value) if id.is_direct() => client.set_muted(id, value),
            Self::Remove(id) => client.delete_conversation(id),
            Self::Local(id, key) => app.delete_local_message(owner, id, key),
            Self::Recall(m) if m.can_recall(owner) => client.recall(m.conversation, &m),
            Self::Recall(_) => Err(RequestError::Unavailable("已超过撤回时限".into())),
            Self::DeleteNotice(n) if n.owner == owner => client.delete_notification(&n),
            Self::MuteLike(n) if n.owner == owner && n.kind == NoticeKind::Like => {
                client.set_like_muted(&n, !n.muted)
            }
            _ => Err(RequestError::PermissionDenied),
        }
    }
}

pub enum Receipt {
    Chat(ReadReceipt),
    System(Box<Notification>),
}

impl Receipt {
    pub fn acknowledge(self, app: &Application) -> Result<(), RequestError> {
        match self {
            Self::Chat(r) => session(app, Some(r.owner))?.mark_history_read(r),
            Self::System(n) => session(app, Some(n.owner))?.mark_notice_read(&n),
        }
    }
}

fn links(segments: &[SystemNoticeSegment]) -> Vec<Command> {
    segments
        .iter()
        .filter_map(|segment| {
            let SystemNoticeSegment::Link { label, target } = segment else {
                return None;
            };
            Some(Command::Link(MessageAction {
                label: label.clone(),
                target: target.clone(),
            }))
        })
        .collect()
}

#[derive(Clone)]
pub enum Row {
    Notice(Box<Notification>),
    Item(Box<MessageItem>),
}

#[derive(Clone)]
pub struct MessageItem {
    pub avatar: Option<String>,
    pub outgoing: bool,
    pub title: String,
    pub content: String,
    pub cover: Option<String>,
    pub runs: Vec<Run>,
    pub timestamp: String,
    pub unread: u64,
    commands: Vec<Command>,
    action: Option<Action>,
}

impl Row {
    pub fn opens(&self, page: &Page) -> bool {
        let Self::Item(item) = self else {
            return false;
        };
        matches!(&item.action, Some(Action::Open(target)) if target == page)
    }

    pub fn action(&self) -> Option<Action> {
        match self {
            Self::Notice(n) => n.target.clone().map(Action::Target),
            Self::Item(item) => item.action.clone(),
        }
    }

    pub fn commands(&self) -> Vec<Command> {
        match self {
            Self::Notice(n) => {
                let mut commands = links(&n.system_segments);
                if n.id().is_some() {
                    if n.kind == NoticeKind::Like {
                        commands.push(Command::MuteLike(n.clone()));
                    }
                    commands.push(Command::DeleteNotice(n.clone()));
                }
                commands
            }
            Self::Item(item) => item.commands.clone(),
        }
    }

    fn entry(entry: InboxEntry) -> Self {
        let mut avatar = None;
        let mut commands = Vec::new();
        if let InboxEntry::Conversation(c) = &entry {
            avatar = c.avatar.clone();
            commands.push(Command::Read(c.id));
            commands.push(Command::Pin(c.id, !c.pinned));
            if c.id.is_direct() {
                commands.push(Command::Mute(c.id, !c.muted));
            }
            commands.push(Command::Remove(c.id));
        }
        let (title, content, unread, timestamp, action) = match entry {
            InboxEntry::Conversation(c) => (
                c.name.clone(),
                c.preview,
                c.unread,
                time(c.timestamp, true),
                Action::Open(Page::Chat(c.id, c.name)),
            ),
            InboxEntry::Group {
                group,
                title,
                preview,
                unread,
                ..
            } => (
                title,
                preview,
                unread,
                String::new(),
                Action::Open(Page::Inbox(group)),
            ),
            InboxEntry::Link {
                title,
                preview,
                unread,
                target,
                ..
            } => (
                title,
                preview,
                unread,
                String::new(),
                Action::Target(target),
            ),
        };
        Self::Item(Box::new(MessageItem {
            avatar,
            outgoing: false,
            cover: None,
            runs: Vec::new(),
            title,
            content,
            unread,
            timestamp,
            commands,
            action: Some(action),
        }))
    }

    fn message(
        outgoing: bool,
        title: String,
        timestamp: u64,
        body: MessageBody,
        emotes: &BTreeMap<String, Emote>,
        mut commands: Vec<Command>,
    ) -> Self {
        let mut cover = None;
        let (content, action) = match body {
            MessageBody::Image { url, width, height } => {
                let picture = crate::catalog::image_source(&url).map(|url| {
                    Action::Image(Picture {
                        url,
                        size: (width > 0 && height > 0).then_some((width, height)),
                    })
                });
                ("[图片]".to_owned(), picture)
            }
            MessageBody::Card {
                title,
                description,
                target,
                expired: false,
                cover: image,
            } => {
                cover = crate::catalog::cover_url(image.as_deref(), 400, false);
                (
                    format!("{title}\n{description}").trim().to_owned(),
                    target.map(Action::Target),
                )
            }
            MessageBody::Service(notice) => {
                let mut content = format!("{}\n{}", notice.title, notice.text);
                for (key, value) in notice.details {
                    content.push_str(&format!("\n{key}  {value}"));
                }
                if notice.unavailable {
                    content.push_str("\n[内容已失效]");
                } else {
                    commands.extend(notice.actions.into_iter().map(Command::Link));
                }
                (content, None)
            }
            MessageBody::System(segments) => {
                commands.extend(links(&segments));
                (
                    segments.iter().map(SystemNoticeSegment::text).collect(),
                    None,
                )
            }
            body => (body.preview(), None),
        };
        Self::Item(Box::new(MessageItem {
            avatar: None,
            cover,
            runs: inline_runs(&content, emotes),
            outgoing,
            title,
            content,
            timestamp: time(timestamp, false),
            unread: 0,
            commands,
            action,
        }))
    }
}

fn time(seconds: u64, compact: bool) -> String {
    i64::try_from(seconds)
        .ok()
        .filter(|s| *s > 0)
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|t| {
            let t = t.with_timezone(&chrono::Local);
            let today = chrono::Local::now().date_naive();
            t.format(
                match (compact, t.date_naive() == today, t.year() == today.year()) {
                    (true, true, _) => "%H:%M",
                    (true, _, true) => "%m-%d",
                    (true, _, false) => "%Y-%m-%d",
                    (false, _, true) => "%m-%d %H:%M",
                    _ => "%Y-%m-%d %H:%M",
                },
            )
            .to_string()
        })
        .unwrap_or_default()
}

fn session(
    app: &Application,
    expected: Option<NonZeroU64>,
) -> Result<MessagesClient, RequestError> {
    app.selected_messages_client()?
        .filter(|client| expected.is_none_or(|owner| owner == client.owner()))
        .ok_or_else(|| RequestError::SignIn("请登录主账号".into()))
}

pub type Emotes = BTreeMap<String, Emote>;

pub fn emotes(app: &Application, owner: NonZeroU64) -> Result<Emotes, RequestError> {
    Ok(session(app, Some(owner))?
        .emotes()?
        .into_iter()
        .map(|e| (e.token.clone(), e))
        .collect())
}

pub fn inline_runs(content: &str, emotes: &Emotes) -> Vec<Run> {
    if emotes.is_empty() || !content.contains('[') {
        return Vec::new();
    }
    let used: Emotes = content
        .split_inclusive(']')
        .filter_map(|part| {
            let token = &part[part.rfind('[')?..];
            emotes.get(token).map(|e| (token.to_owned(), e.clone()))
        })
        .take(96)
        .collect();
    if used.is_empty() {
        Vec::new()
    } else {
        Prose::preview(content, &used).runs
    }
}

pub struct Batch {
    pub receipt: Option<Receipt>,
    pub owner: NonZeroU64,
    pub rows: Vec<Row>,
    pub next: Option<Cursor>,
}

pub fn read(
    app: &Application,
    page: Page,
    expected: Option<NonZeroU64>,
    cursor: Option<Cursor>,
) -> Result<Batch, RequestError> {
    let client = session(app, expected)?;
    let owner = client.owner();
    let mut receipt = None;
    let (rows, next) = match (page, cursor.as_ref()) {
        (Page::Inbox(group), None | Some(Cursor::Inbox(_))) => {
            let result = client.inbox(
                group,
                if let Some(Cursor::Inbox(c)) = &cursor {
                    Some(c)
                } else {
                    None
                },
            )?;
            (
                result.entries.into_iter().map(Row::entry).collect(),
                result.next.map(Cursor::Inbox),
            )
        }
        (Page::Chat(id, name), None | Some(Cursor::History(_))) => {
            let result = app.message_history(
                &client,
                id,
                if let Some(Cursor::History(c)) = &cursor {
                    Some(c)
                } else {
                    None
                },
            )?;
            if cursor.is_none() {
                receipt = result.receipt.map(Receipt::Chat);
            }
            let emotes = result
                .emotes
                .into_iter()
                .map(|(token, url)| {
                    (
                        token.clone(),
                        Emote {
                            label: token.clone(),
                            token,
                            url,
                            size: EmoteSize::Small,
                        },
                    )
                })
                .collect();
            let rows = result
                .messages
                .into_iter()
                .map(|m| {
                    let title = match m.sender {
                        Some(uid) if uid == owner => "我".into(),
                        Some(uid) if !id.is_direct() => uid.to_string(),
                        Some(_) => name.clone(),
                        None => "系统".into(),
                    };
                    let mut commands = Vec::new();
                    if let Some(key) = m.key
                        && m.owner == owner
                        && m.conversation == id
                    {
                        commands.push(Command::Local(id, key));
                        if m.can_recall(owner) {
                            commands.push(Command::Recall(Box::new(m.clone())));
                        }
                    }
                    Row::message(
                        m.sender == Some(owner),
                        title,
                        m.timestamp,
                        m.body,
                        &emotes,
                        commands,
                    )
                })
                .collect();
            (rows, result.next.map(Cursor::History))
        }
        (Page::Assistant, None | Some(Cursor::Assistant(_))) => {
            let result =
                client.assistant_messages(if let Some(Cursor::Assistant(c)) = &cursor {
                    Some(c)
                } else {
                    None
                })?;
            (
                result
                    .messages
                    .into_iter()
                    .map(|m| {
                        Row::message(
                            false,
                            "应援团助手".into(),
                            m.timestamp,
                            m.body,
                            &BTreeMap::new(),
                            Vec::new(),
                        )
                    })
                    .collect(),
                result.next.map(Cursor::Assistant),
            )
        }
        (Page::Notices(kind), None | Some(Cursor::Notices(_))) => {
            let result = client.notifications(
                kind,
                if let Some(Cursor::Notices(c)) = &cursor {
                    Some(c)
                } else {
                    None
                },
            )?;
            if kind == NoticeKind::System && cursor.is_none() {
                receipt = result
                    .items
                    .first()
                    .cloned()
                    .map(Box::new)
                    .map(Receipt::System);
            }
            (
                result
                    .items
                    .into_iter()
                    .map(|mut n| {
                        if let Ok(t) =
                            chrono::NaiveDateTime::parse_from_str(&n.timestamp, "%Y-%m-%d %H:%M")
                            && t.year() == chrono::Local::now().year()
                        {
                            n.timestamp = t.format("%m-%d %H:%M").to_string();
                        }
                        Row::Notice(Box::new(n))
                    })
                    .collect(),
                result.next.map(Cursor::Notices),
            )
        }
        _ => return Err(RequestError::Unavailable("消息分页位置无效".into())),
    };
    Ok(Batch {
        owner,
        rows,
        next,
        receipt,
    })
}

pub fn send(
    app: &Application,
    owner: NonZeroU64,
    id: ConversationId,
    text: String,
) -> Result<(), RequestError> {
    let client = session(app, Some(owner))?;
    if text.trim().is_empty() {
        return Err(RequestError::Unavailable("请输入消息内容".into()));
    }
    client.send(id, Outgoing::Text(text.trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_actions_respect_peer_type_and_current_settings() {
        let commands = |id| {
            let row = Row::entry(InboxEntry::Conversation(Conversation {
                id,
                name: "测试".into(),
                avatar: None,
                preview: String::new(),
                unread: 1,
                pinned: true,
                muted: false,
                timestamp: 0,
            }));
            assert!(row.opens(&Page::Chat(id, "测试".into())));
            assert!(!row.opens(&Page::Assistant));
            row.commands()
        };
        let id = NonZeroU64::MIN;
        let direct = commands(ConversationId::Direct(id));
        assert!(matches!(
            &direct[..],
            [
                Command::Read(_),
                Command::Pin(_, false),
                Command::Mute(_, true),
                Command::Remove(_)
            ]
        ));
        assert!(direct.last().is_some_and(Command::confirm));
        assert!(matches!(
            &commands(ConversationId::Group(id))[..],
            [Command::Read(_), Command::Pin(_, false), Command::Remove(_)]
        ));
    }

    #[test]
    fn history_keeps_unmapped_tokens_and_renders_known_emotes() {
        let token = "[微笑]".to_owned();
        let emotes = BTreeMap::from([(
            token.clone(),
            Emote {
                label: token.clone(),
                token,
                url: "https://i0.hdslb.com/test.png".into(),
                size: EmoteSize::Small,
            },
        )]);
        let row = Row::message(
            false,
            String::new(),
            0,
            MessageBody::Text("[微笑][未知]".into()),
            &emotes,
            vec![],
        );
        assert!(matches!(row, Row::Item(item) if matches!(
            item.runs.as_slice(),
            [Run::Emote { label, .. }, Run::Text(rest)] if label == "[微笑]" && rest == "[未知]"
        )));
    }

    #[test]
    fn service_messages_keep_all_available_actions_and_disable_expired_ones() {
        let notice = |unavailable| {
            Row::message(
                false,
                String::new(),
                0,
                MessageBody::Service(ServiceNotice {
                    title: "服务通知".into(),
                    text: String::new(),
                    details: Vec::new(),
                    unavailable,
                    actions: NoticeKind::ALL
                        .into_iter()
                        .map(|kind| MessageAction {
                            label: kind.label().into(),
                            target: MessageTarget::Notices(kind),
                        })
                        .collect(),
                }),
                &BTreeMap::new(),
                Vec::new(),
            )
        };
        let commands = notice(false).commands();
        assert_eq!(
            commands.iter().map(Command::label).collect::<Vec<_>>(),
            NoticeKind::ALL.map(NoticeKind::label)
        );
        assert!(notice(true).commands().is_empty());
    }
}
