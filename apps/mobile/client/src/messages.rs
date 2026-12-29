use std::{
    collections::{BTreeMap, HashMap, HashSet},
    hash::Hash,
    io::Write,
    num::NonZeroU64,
};

use crate::rich::{Picture, Prose, Run};
use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    comments::{Emote, EmoteSize},
    messages::*,
    space::relations::{FollowOrder, RelationList},
};
use chrono::Datelike;
use ui_model::messages::badge::{BadgeSource, MessagePrefs};

pub use app_core::messages::{ConversationId, ReportReason, SessionGroup, ShareCard, ShareSource};

pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_REPORT_DESCRIPTION_CHARS: usize = 200;
const NOTIFICATION_PREVIEW_LIMIT: usize = 160;
const REDACTED_NOTIFICATION_BODY: &str = "你收到一条新消息";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionFilter {
    All,
    Unfollowed,
    Stranger,
    Group,
    Dustbin,
    Assistant,
}

impl SessionFilter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Unfollowed,
        Self::Stranger,
        Self::Group,
        Self::Dustbin,
        Self::Assistant,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Unfollowed => "未关注",
            Self::Stranger => "陌生人",
            Self::Group => "应援团",
            Self::Dustbin => "拦截",
            Self::Assistant => "应援团助手",
        }
    }

    pub fn page(self) -> Page {
        match self {
            Self::All => Page::Inbox(SessionGroup::MAIN),
            Self::Unfollowed => Page::Inbox(SessionGroup::UNFOLLOWED),
            Self::Stranger => Page::Inbox(SessionGroup::STRANGER),
            Self::Group => Page::Inbox(SessionGroup::GROUP),
            Self::Dustbin => Page::Inbox(SessionGroup::DUSTBIN),
            Self::Assistant => Page::Assistant,
        }
    }

    pub fn from_page(page: &Page) -> Option<Self> {
        match page {
            Page::Inbox(SessionGroup::MAIN) => Some(Self::All),
            Page::Inbox(SessionGroup::UNFOLLOWED) => Some(Self::Unfollowed),
            Page::Inbox(SessionGroup::STRANGER) => Some(Self::Stranger),
            Page::Inbox(SessionGroup::GROUP) => Some(Self::Group),
            Page::Inbox(SessionGroup::DUSTBIN) => Some(Self::Dustbin),
            Page::Assistant => Some(Self::Assistant),
            _ => None,
        }
    }
}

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
    ReportMessage(Box<Message>),
    ReportConversation(ConversationId, String),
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
            Self::ReportMessage(_) => "举报消息",
            Self::ReportConversation(..) => "举报对象",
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
    pub system: bool,
    pub title: String,
    pub content: String,
    pub cover: Option<String>,
    pub runs: Vec<Run>,
    pub system_segments: Vec<SystemNoticeSegment>,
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
            avatar = c
                .avatar
                .as_deref()
                .and_then(|url| crate::rich::thumbnail(url, 128));
            commands.push(Command::Read(c.id));
            commands.push(Command::Pin(c.id, !c.pinned));
            if c.id.is_direct() {
                commands.push(Command::Mute(c.id, !c.muted));
                commands.push(Command::ReportConversation(c.id, c.name.clone()));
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
            system: false,
            cover: None,
            runs: Vec::new(),
            system_segments: Vec::new(),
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
        let system = matches!(body, MessageBody::System(_));
        let outgoing = outgoing && !system;
        let mut system_segments = Vec::new();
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
                let text = segments.iter().map(SystemNoticeSegment::text).collect();
                system_segments = segments;
                (text, None)
            }
            body => (body.preview(), None),
        };
        let runs = if system {
            Vec::new()
        } else {
            inline_runs(&content, emotes)
        };
        Self::Item(Box::new(MessageItem {
            avatar: None,
            cover,
            runs,
            system_segments,
            outgoing,
            system,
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
    Ok(emote_list(app, owner)?
        .into_iter()
        .map(|e| (e.token.clone(), e))
        .collect())
}

pub fn emote_list(app: &Application, owner: NonZeroU64) -> Result<Vec<Emote>, RequestError> {
    session(app, Some(owner))?.emotes()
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
                        if m.can_report(owner) {
                            commands.push(Command::ReportMessage(Box::new(m.clone())));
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

fn image_extension(bytes: &[u8]) -> Result<&'static str, RequestError> {
    if bytes.is_empty() {
        return Err(RequestError::Unavailable("图片文件为空。".into()));
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(RequestError::Unavailable(
            "单张图片大小不能超过 20 MiB。".into(),
        ));
    }
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => Ok(".png"),
        Ok(image::ImageFormat::Jpeg) => Ok(".jpg"),
        Ok(image::ImageFormat::WebP) => Ok(".webp"),
        Ok(image::ImageFormat::Gif) => Ok(".gif"),
        _ => Err(RequestError::Unavailable(
            "请选择 PNG、JPEG、WebP 或 GIF 图片。".into(),
        )),
    }
}

pub fn send_image_bytes(
    app: &Application,
    owner: NonZeroU64,
    id: ConversationId,
    bytes: &[u8],
) -> Result<(), RequestError> {
    let extension = image_extension(bytes)?;
    let client = session(app, Some(owner))?;
    let mut temp = tempfile::Builder::new()
        .prefix("giligili-dm-")
        .suffix(extension)
        .tempfile()
        .map_err(|_| RequestError::Retryable("无法创建临时图片文件。".into()))?;
    temp.write_all(bytes)
        .and_then(|_| temp.flush())
        .map_err(|_| RequestError::Retryable("无法写入临时图片文件。".into()))?;
    client.send(id, Outgoing::Image(temp.path().to_path_buf()))
}

pub fn send_share_card(
    app: &Application,
    owner: NonZeroU64,
    id: ConversationId,
    card: ShareCard,
) -> Result<(), RequestError> {
    if card.title.trim().is_empty() || card.url.trim().is_empty() {
        return Err(RequestError::Unavailable("分享卡片信息不完整。".into()));
    }
    let client = session(app, Some(owner))?;
    client.send(id, Outgoing::Share(card))
}

pub fn report(
    app: &Application,
    owner: NonZeroU64,
    id: ConversationId,
    message: Option<Message>,
    reason: ReportReason,
    description: &str,
) -> Result<(), RequestError> {
    let description = description.trim();
    if description.chars().count() > MAX_REPORT_DESCRIPTION_CHARS {
        return Err(RequestError::Unavailable(format!(
            "补充说明不能超过 {MAX_REPORT_DESCRIPTION_CHARS} 字。"
        )));
    }
    if let Some(ref msg) = message
        && !msg.can_report(owner)
    {
        return Err(RequestError::Unavailable("这条私信无法举报。".into()));
    }
    let client = session(app, Some(owner))?;
    client.report(id, message.as_ref(), reason, description)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub id: ConversationId,
    pub name: String,
    pub avatar: Option<String>,
    pub subtitle: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactFilter {
    Recent,
    Following,
    Fans,
}

impl ContactFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::Recent => "最近会话",
            Self::Following => "关注",
            Self::Fans => "粉丝",
        }
    }
}

#[derive(Clone)]
pub enum ContactCursor {
    Recent(InboxCursor),
    Relation(NonZeroU64),
}

pub struct ContactPage {
    pub owner: NonZeroU64,
    pub items: Vec<Contact>,
    pub next: Option<ContactCursor>,
}

pub fn contacts(
    app: &Application,
    expected: Option<NonZeroU64>,
    filter: ContactFilter,
    query: &str,
    cursor: Option<ContactCursor>,
) -> Result<ContactPage, RequestError> {
    let client = session(app, expected)?;
    let owner = client.owner();
    let trimmed = query.trim();
    match filter {
        ContactFilter::Recent => {
            let inbox_cursor = match cursor {
                Some(ContactCursor::Recent(c)) => Some(c),
                None => None,
                Some(_) => return Err(RequestError::Unavailable("联系人分页位置无效".into())),
            };
            let result = client.inbox(SessionGroup::MAIN, inbox_cursor.as_ref())?;
            let mut items: Vec<_> = result
                .entries
                .into_iter()
                .filter_map(|entry| match entry {
                    InboxEntry::Conversation(c) => Some(Contact {
                        id: c.id,
                        name: c.name,
                        avatar: c
                            .avatar
                            .as_deref()
                            .and_then(|url| crate::rich::thumbnail(url, 128)),
                        subtitle: c.preview,
                    }),
                    _ => None,
                })
                .collect();
            if !trimmed.is_empty() {
                let needle = trimmed.to_lowercase();
                items.retain(|item| {
                    item.name.to_lowercase().contains(&needle)
                        || item.id.uid().to_string().contains(&needle)
                });
            }
            Ok(ContactPage {
                owner,
                items,
                next: result.next.map(ContactCursor::Recent),
            })
        }
        ContactFilter::Following | ContactFilter::Fans => {
            let page = match cursor {
                Some(ContactCursor::Relation(p)) => p,
                None => NonZeroU64::MIN,
                Some(_) => return Err(RequestError::Unavailable("联系人分页位置无效".into())),
            };
            let space = app.space_client()?;
            if space.uid() != Some(owner) {
                return Err(RequestError::Unavailable("主账号已变更".into()));
            }
            let target = match filter {
                ContactFilter::Fans => RelationList::Fans(owner),
                ContactFilter::Following if trimmed.is_empty() => RelationList::Following {
                    uid: owner,
                    order: FollowOrder::Recent,
                },
                ContactFilter::Following => RelationList::SearchFollowing {
                    owner,
                    name: trimmed.to_owned(),
                },
                ContactFilter::Recent => unreachable!(),
            };
            let result = space.relation_list(&target, page)?;
            app.verify_reader(Purpose::Main, Identity::Saved(owner))?;
            let mut items: Vec<_> = result
                .users
                .into_iter()
                .map(|u| Contact {
                    id: ConversationId::Direct(u.uid),
                    name: u.name,
                    avatar: u
                        .avatar
                        .as_deref()
                        .and_then(|url| crate::rich::thumbnail(url, 128)),
                    subtitle: u.signature.unwrap_or_default(),
                })
                .collect();
            if filter == ContactFilter::Fans && !trimmed.is_empty() {
                let needle = trimmed.to_lowercase();
                items.retain(|item| {
                    item.name.to_lowercase().contains(&needle)
                        || item.id.uid().to_string().contains(&needle)
                });
            }
            let next = result
                .has_more
                .then(|| page.checked_add(1))
                .flatten()
                .map(ContactCursor::Relation);
            Ok(ContactPage { owner, items, next })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationTarget {
    Direct(NonZeroU64),
    Notice(NoticeKind),
}

impl NotificationTarget {
    pub fn encode(self) -> String {
        match self {
            Self::Direct(uid) => format!("giligili:dm:{uid}"),
            Self::Notice(NoticeKind::Reply) => "giligili:notice:reply".into(),
            Self::Notice(NoticeKind::Mention) => "giligili:notice:mention".into(),
            Self::Notice(NoticeKind::Like) => "giligili:notice:like".into(),
            Self::Notice(NoticeKind::System) => "giligili:notice:system".into(),
        }
    }

    pub fn decode(id: &str) -> Option<Self> {
        if let Some(uid) = id.strip_prefix("giligili:dm:") {
            return uid.parse::<NonZeroU64>().ok().map(Self::Direct);
        }
        match id {
            "giligili:notice:reply" => Some(Self::Notice(NoticeKind::Reply)),
            "giligili:notice:mention" => Some(Self::Notice(NoticeKind::Mention)),
            "giligili:notice:like" => Some(Self::Notice(NoticeKind::Like)),
            "giligili:notice:system" => Some(Self::Notice(NoticeKind::System)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationAlert {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub target: NotificationTarget,
}

impl NotificationAlert {
    pub fn format_body(&self, preview_body: bool) -> String {
        if !preview_body {
            return REDACTED_NOTIFICATION_BODY.to_owned();
        }
        let collapsed = self
            .preview
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let mut chars = collapsed.chars().filter(|c| !c.is_control());
        let mut body: String = chars.by_ref().take(NOTIFICATION_PREVIEW_LIMIT).collect();
        if chars.next().is_some() {
            body.push('…');
        }
        if body.is_empty() {
            REDACTED_NOTIFICATION_BODY.to_owned()
        } else {
            body
        }
    }
}

struct UnreadSource<K> {
    count: Option<u64>,
    seen: HashSet<K>,
}

impl<K> Default for UnreadSource<K> {
    fn default() -> Self {
        Self {
            count: None,
            seen: HashSet::new(),
        }
    }
}

impl<K: Eq + Hash> UnreadSource<K> {
    fn update<V>(
        &mut self,
        count: u64,
        read: impl FnOnce() -> Result<Vec<(K, Option<V>)>, RequestError>,
    ) -> Option<V> {
        if count == 0 || self.count.is_some_and(|previous| count <= previous) {
            self.count = Some(count);
            return None;
        }
        let items = read().ok()?;
        let had_baseline = self.count.replace(count).is_some();
        let mut latest = None;
        for (key, value) in items {
            if self.seen.insert(key) && had_baseline && latest.is_none() {
                latest = value;
            }
        }
        latest
    }
}

#[derive(Default)]
pub struct UnreadTracker {
    owner: Option<NonZeroU64>,
    private: UnreadSource<(ConversationId, u64)>,
    notices: HashMap<NoticeKind, UnreadSource<(u64, u64)>>,
}

impl UnreadTracker {
    pub fn reset(&mut self) {
        self.owner = None;
        self.private = UnreadSource::default();
        self.notices.clear();
    }

    pub fn poll(
        &mut self,
        app: &Application,
        prefs: MessagePrefs,
        emit_alerts: bool,
    ) -> Result<(UnreadCounts, Vec<NotificationAlert>), RequestError> {
        let Some(client) = app.selected_messages_client()? else {
            self.reset();
            return Ok((UnreadCounts::default(), Vec::new()));
        };
        self.poll_client(&client, prefs, emit_alerts)
    }

    pub fn poll_client(
        &mut self,
        client: &MessagesClient,
        prefs: MessagePrefs,
        emit_alerts: bool,
    ) -> Result<(UnreadCounts, Vec<NotificationAlert>), RequestError> {
        let owner = client.owner();
        if self.owner != Some(owner) {
            self.reset();
            self.owner = Some(owner);
        }
        let counts = client.unread()?;
        if !emit_alerts {
            return Ok((counts, Vec::new()));
        }
        let visible = prefs.visible(counts);
        let mut alerts = Vec::new();
        if BadgeSource::Private.enabled(prefs)
            && let Some((target_id, sender, preview)) =
                self.private.update(visible.conversations, || {
                    let mut conversations: Vec<_> = client
                        .inbox(SessionGroup::MAIN, None)?
                        .entries
                        .into_iter()
                        .filter_map(|entry| match entry {
                            InboxEntry::Conversation(conversation) => Some(conversation),
                            _ => None,
                        })
                        .collect();
                    conversations.sort_by_key(|c| std::cmp::Reverse(c.timestamp));
                    Ok(conversations
                        .into_iter()
                        .map(|c| {
                            let info =
                                (c.unread > 0 && !c.muted).then_some((c.id, c.name, c.preview));
                            ((c.id, c.timestamp), info)
                        })
                        .collect())
                })
        {
            let target = NotificationTarget::Direct(target_id.uid());
            let title = if sender.trim().is_empty() {
                "新私信".to_owned()
            } else {
                format!("新私信 · {sender}")
            };
            alerts.push(NotificationAlert {
                id: target.encode(),
                title,
                preview,
                target,
            });
        }
        for kind in NoticeKind::ALL {
            if !BadgeSource::Notice(kind).enabled(prefs) {
                continue;
            }
            let source = self.notices.entry(kind).or_default();
            if let Some(preview) = source.update(visible.for_notice(kind), || {
                Ok(client
                    .notifications(kind, None)?
                    .items
                    .into_iter()
                    .filter_map(|notice| {
                        let id = notice.id()?;
                        let preview = (!notice.muted).then(|| {
                            if notice.content.trim().is_empty() {
                                notice.title
                            } else {
                                notice.content
                            }
                        });
                        Some(((id, notice.likes), preview))
                    })
                    .collect())
            }) {
                let target = NotificationTarget::Notice(kind);
                alerts.push(NotificationAlert {
                    id: target.encode(),
                    title: kind.label().to_owned(),
                    preview,
                    target,
                });
            }
        }
        Ok((counts, alerts))
    }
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
                Command::ReportConversation(_, _),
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
    fn image_validation_accepts_supported_formats_and_rejects_invalid_bytes() {
        assert!(image_extension(&[]).is_err());
        assert!(image_extension(b"not an image").is_err());
        let png = [
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R',
        ];
        assert_eq!(image_extension(&png).unwrap(), ".png");
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'];
        assert_eq!(image_extension(&jpeg).unwrap(), ".jpg");
        let gif = *b"GIF89a\x01\x00\x01\x00";
        assert_eq!(image_extension(&gif).unwrap(), ".gif");
    }

    #[test]
    fn session_filters_and_notification_targets_round_trip() {
        for filter in SessionFilter::ALL {
            assert_eq!(SessionFilter::from_page(&filter.page()), Some(filter));
        }
        let uid = NonZeroU64::new(42).unwrap();
        let dm = NotificationTarget::Direct(uid);
        assert_eq!(NotificationTarget::decode(&dm.encode()), Some(dm));
        for kind in NoticeKind::ALL {
            let notice = NotificationTarget::Notice(kind);
            assert_eq!(NotificationTarget::decode(&notice.encode()), Some(notice));
        }
        assert_eq!(NotificationTarget::decode("unknown"), None);
    }

    #[test]
    fn unread_tracker_establishes_baseline_and_redacts_when_preview_disabled() {
        let mut source = UnreadSource::default();
        let item = |id: u64| (id, Some(format!("消息 {id}")));
        assert_eq!(source.update(1, || Ok(vec![item(1)])), None);
        assert_eq!(
            source.update(2, || Ok(vec![item(2), item(1)])),
            Some("消息 2".into())
        );
        assert_eq!(source.update(2, || unreachable!()), None::<String>);
        assert_eq!(source.update(0, || unreachable!()), None::<String>);
        assert_eq!(source.update(1, || Ok(vec![item(2)])), None);

        let alert = NotificationAlert {
            id: "giligili:dm:42".into(),
            title: "新私信 · 测试".into(),
            preview: "  敏感\t正文\n内容  ".into(),
            target: NotificationTarget::Direct(NonZeroU64::new(42).unwrap()),
        };
        assert_eq!(alert.format_body(false), REDACTED_NOTIFICATION_BODY);
        assert_eq!(alert.format_body(true), "敏感 正文 内容");
    }

    #[test]
    fn share_card_and_report_mutations_validate_inputs_before_network() {
        let client = crate::catalog::engagement::test_client();
        let owner = NonZeroU64::MIN;
        let peer = ConversationId::Direct(NonZeroU64::new(2).unwrap());
        let invalid_card = ShareCard {
            title: "   ".into(),
            description: String::new(),
            cover: None,
            url: "https://www.bilibili.com/video/BV1xx411c7mD".into(),
            source: ShareSource::Dynamic,
        };
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| send_share_card(
                app,
                owner,
                peer,
                invalid_card
            ))),
            Err(RequestError::Unavailable(_))
        ));
        let valid_card = ShareCard {
            title: "视频标题".into(),
            description: String::new(),
            cover: None,
            url: "https://www.bilibili.com/video/BV1xx411c7mD".into(),
            source: ShareSource::Live,
        };
        assert!(matches!(
            futures_executor::block_on(
                client.write(move |app| send_share_card(app, owner, peer, valid_card))
            ),
            Err(RequestError::SignIn(_))
        ));
        let too_long = "字".repeat(MAX_REPORT_DESCRIPTION_CHARS + 1);
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| report(
                app,
                owner,
                peer,
                None,
                ReportReason::Spam,
                &too_long
            ))),
            Err(RequestError::Unavailable(_))
        ));
        assert!(matches!(
            futures_executor::block_on(client.write(move |app| report(
                app,
                owner,
                peer,
                None,
                ReportReason::Spam,
                "广告"
            ))),
            Err(RequestError::SignIn(_))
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

    #[test]
    fn system_messages_are_never_outgoing_and_keep_segments() {
        let row = Row::message(
            true,
            "我".into(),
            0,
            MessageBody::System(vec![
                SystemNoticeSegment::Text("对方主动回复或关注你前，最多发送1条消息".into()),
                SystemNoticeSegment::Link {
                    label: "了解更多".into(),
                    target: MessageTarget::FanGroupAssistant,
                },
            ]),
            &BTreeMap::new(),
            Vec::new(),
        );
        let Row::Item(item) = &row else {
            panic!("expected message item");
        };
        assert!(item.system);
        assert!(!item.outgoing);
        assert_eq!(item.system_segments.len(), 2);
        assert_eq!(row.commands().len(), 1);
    }
}
