//! Read-only live messages. The task displaying the room owns the subscription.
use std::{collections::VecDeque, num::NonZeroU64, sync::Arc, time::SystemTime};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    live_events::{Events, LiveDanmaku, LiveEvent, SuperChat},
    live_interaction::{
        LiveInteraction, OutgoingDanmaku, ReportReason, ShieldEdit, ShieldUser, Shields,
    },
};
use async_channel::Receiver;

const ROWS: usize = 256;
const HIGHLIGHTS: usize = 60;
const RECENT_IDS: usize = 512;
const BATCH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShieldUserEntry {
    pub uid: NonZeroU64,
    pub name: String,
}

impl From<ShieldUser> for ShieldUserEntry {
    fn from(value: ShieldUser) -> Self {
        Self {
            uid: value.uid,
            name: value.name,
        }
    }
}

impl From<ShieldUserEntry> for ShieldUser {
    fn from(value: ShieldUserEntry) -> Self {
        Self {
            uid: value.uid,
            name: value.name,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShieldRules {
    pub keywords: Vec<String>,
    pub users: Vec<ShieldUserEntry>,
}

impl ShieldRules {
    pub fn from_shields(shields: Shields) -> Self {
        Self {
            keywords: shields.keywords,
            users: shields.users.into_iter().map(Into::into).collect(),
        }
    }

    pub fn to_shields(&self) -> Shields {
        Shields {
            keywords: self.keywords.clone(),
            users: self.users.iter().cloned().map(Into::into).collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.keywords.is_empty() && self.users.is_empty()
    }

    pub fn count(&self) -> usize {
        self.keywords.len() + self.users.len()
    }

    pub fn contains_keyword(&self, keyword: &str) -> bool {
        self.keywords.iter().any(|word| word == keyword)
    }

    pub fn contains_user(&self, uid: NonZeroU64) -> bool {
        self.users.iter().any(|user| user.uid == uid)
    }

    pub fn is_duplicate(&self, edit: &ShieldEdit) -> bool {
        match edit {
            ShieldEdit::AddKeyword(keyword) => self.contains_keyword(keyword),
            ShieldEdit::AddUser(user) => self.contains_user(user.uid),
            ShieldEdit::RemoveKeyword(_) | ShieldEdit::RemoveUser(_) => false,
        }
    }

    pub fn apply(&mut self, edit: &ShieldEdit, updated: Option<ShieldUser>) -> bool {
        match edit {
            ShieldEdit::AddKeyword(keyword) => {
                if keyword.is_empty() || self.contains_keyword(keyword) {
                    return false;
                }
                self.keywords.push(keyword.clone());
                true
            }
            ShieldEdit::RemoveKeyword(keyword) => {
                let before = self.keywords.len();
                self.keywords.retain(|current| current != keyword);
                self.keywords.len() != before
            }
            ShieldEdit::AddUser(user) => {
                if self.contains_user(user.uid) {
                    return false;
                }
                let entry = updated
                    .filter(|resolved| resolved.uid == user.uid)
                    .map(Into::into)
                    .unwrap_or_else(|| ShieldUserEntry::from(user.clone()));
                self.users.push(entry);
                true
            }
            ShieldEdit::RemoveUser(user) => {
                let before = self.users.len();
                self.users.retain(|current| current.uid != user.uid);
                self.users.len() != before
            }
        }
    }

    pub fn blocks_row(&self, row: &Row) -> bool {
        self.keywords
            .iter()
            .any(|word| !word.is_empty() && row.text.contains(word))
            || row
                .sender
                .is_some_and(|uid| self.users.iter().any(|user| user.uid == uid))
    }

    pub fn blocks_highlight(&self, highlight: &Highlight) -> bool {
        self.keywords
            .iter()
            .any(|word| !word.is_empty() && highlight.text.contains(word))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub key: u64,
    pub medal: Option<String>,
    pub parts: Vec<app_core::danmaku::Part>,
    pub author: String,
    pub text: String,
    pub sender: Option<NonZeroU64>,
    pub report: Option<LiveDanmaku>,
    pub historical: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Highlight {
    pub key: u64,
    pub author: String,
    pub text: String,
    pub price: u32,
    pub expires_at: SystemTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Receiving,
    Retrying,
    Unavailable,
    Closed,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Connecting => "正在连接直播消息…",
            Self::Receiving => "直播消息",
            Self::Retrying => "消息连接中断，正在重连…",
            Self::Unavailable => "暂时无法接收直播消息",
            Self::Closed => "直播消息连接已结束",
        }
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub rows: Vec<Arc<Row>>,
    pub highlights: Vec<Arc<Highlight>>,
    pub status: Status,
    pub diagnostic: Option<&'static str>,
}

/// Contains the only receiver. Dropping it closes the adapter's bounded
/// channel, which stops its websocket, heartbeat and reconnect task.
pub struct Subscription {
    events: Receiver<Events>,
    rows: VecDeque<Arc<Row>>,
    highlights: Vec<Arc<Highlight>>,
    ids: VecDeque<String>,
    shields: Shields,
    status: Status,
    diagnostic: Option<&'static str>,
    key: u64,
}

pub fn actor(app: &Application) -> Result<Option<NonZeroU64>, RequestError> {
    Ok(app.live_client(Purpose::Main)?.uid())
}

pub fn send(
    app: &Application,
    room: NonZeroU64,
    actor: NonZeroU64,
    draft: &str,
) -> Result<(), RequestError> {
    let live = app.live_client(Purpose::Main)?;
    if live.uid() != Some(actor) {
        return Err(RequestError::SignIn("账号已变更".into()));
    }
    live.send(
        room,
        OutgoingDanmaku::Text {
            message: draft.trim(),
            reply: None,
        },
    )
}

pub fn shields(app: &Application, room: NonZeroU64) -> Result<ShieldRules, RequestError> {
    let live = app.live_client(Purpose::Main)?;
    shields_with(live.as_ref(), room)
}

fn shields_with(live: &dyn LiveInteraction, room: NonZeroU64) -> Result<ShieldRules, RequestError> {
    if live.uid().is_none() {
        return Ok(ShieldRules::default());
    }
    live.shields(room).map(ShieldRules::from_shields)
}

pub fn edit_shield(
    app: &Application,
    room: NonZeroU64,
    actor: NonZeroU64,
    edit: &ShieldEdit,
) -> Result<Option<ShieldUser>, RequestError> {
    let live = app.live_client(Purpose::Main)?;
    edit_shield_with(live.as_ref(), room, actor, edit)
}

fn edit_shield_with(
    live: &dyn LiveInteraction,
    room: NonZeroU64,
    actor: NonZeroU64,
    edit: &ShieldEdit,
) -> Result<Option<ShieldUser>, RequestError> {
    if live.uid() != Some(actor) {
        return Err(RequestError::SignIn("账号已变更".into()));
    }
    live.edit_shield(room, edit)
}

pub fn report(
    app: &Application,
    room: NonZeroU64,
    actor: NonZeroU64,
    message: &LiveDanmaku,
    reason: ReportReason,
) -> Result<(), RequestError> {
    let live = app.live_client(Purpose::Main)?;
    report_with(live.as_ref(), room, actor, message, reason)
}

fn report_with(
    live: &dyn LiveInteraction,
    room: NonZeroU64,
    actor: NonZeroU64,
    message: &LiveDanmaku,
    reason: ReportReason,
) -> Result<(), RequestError> {
    if live.uid() != Some(actor) {
        return Err(RequestError::SignIn("账号已变更".into()));
    }
    live.report(room, message, reason)
}

pub fn subscribe(app: &Application, room: NonZeroU64) -> Result<Subscription, RequestError> {
    let account = app.playback_account()?;
    Ok(Subscription::new(app.live_events().live_events(
        room,
        account.uid,
        account.cookie,
    )))
}

impl Subscription {
    fn new(events: Receiver<Events>) -> Self {
        Self {
            events,
            rows: VecDeque::new(),
            highlights: Vec::new(),
            ids: VecDeque::new(),
            shields: Shields {
                keywords: Vec::new(),
                users: Vec::new(),
            },
            status: Status::Connecting,
            diagnostic: None,
            key: 0,
        }
    }

    /// Waits for one event without blocking the caller's thread. A room task
    /// can then await its UI timer, drain and publish one snapshot per batch.
    pub async fn next(&mut self) -> bool {
        match self.events.recv().await {
            Ok(event) => {
                self.apply(event, media_core::time::system_now());
                true
            }
            Err(_) => {
                self.status = Status::Closed;
                false
            }
        }
    }

    /// Bounded work even if the room is producing messages continuously.
    /// The adapter itself retains at most 128 pending events.
    pub fn drain(&mut self) -> usize {
        let now = media_core::time::system_now();
        let mut count = 0;
        while count < BATCH {
            match self.events.try_recv() {
                Ok(event) => {
                    self.apply(event, now);
                    count += 1;
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.status = Status::Closed;
                    break;
                }
                Err(async_channel::TryRecvError::Empty) => break,
            }
        }
        self.highlights.retain(|item| item.expires_at > now);
        count
    }

    /// Copies only shared references to the most recent requested rows. Pass
    /// a small limit for a floating preview and 256 for the chat directory.
    pub fn snapshot(&self, limit: usize) -> Snapshot {
        let now = media_core::time::system_now();
        let rows = limit.min(ROWS);
        Snapshot {
            rows: self
                .rows
                .iter()
                .skip(self.rows.len().saturating_sub(rows))
                .cloned()
                .collect(),
            highlights: self
                .highlights
                .iter()
                .rev()
                .filter(|item| item.expires_at > now)
                .take(limit.min(HIGHLIGHTS))
                .cloned()
                .collect(),
            status: self.status,
            diagnostic: self.diagnostic,
        }
    }

    pub fn set_shields(&mut self, shields: Shields) {
        self.shields = shields;
        self.rows
            .retain(|entry| !blocked(&entry.text, entry.sender, &self.shields));
        self.highlights
            .retain(|item| !blocked(&item.text, None, &self.shields));
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.highlights.clear();
    }

    fn apply(&mut self, event: Events, now: SystemTime) {
        self.highlights.retain(|item| item.expires_at > now);
        match event {
            Ok(LiveEvent::Connected) => {
                self.status = Status::Receiving;
                self.diagnostic = None;
            }
            Ok(LiveEvent::Danmaku(message)) => {
                self.status = Status::Receiving;
                self.diagnostic = None;
                self.message(*message, false);
            }
            Ok(LiveEvent::HistoryDanmaku(message)) => {
                self.status = Status::Receiving;
                self.diagnostic = None;
                self.message(*message, true);
            }
            Ok(LiveEvent::SuperChat(message)) => {
                self.status = Status::Receiving;
                self.diagnostic = None;
                self.highlight(message, now);
            }
            Err(error) => {
                self.diagnostic = Some(error.diagnostic());
                self.status = if error.can_auto_retry() {
                    Status::Retrying
                } else {
                    Status::Unavailable
                }
            }
        }
    }

    fn message(&mut self, mut message: LiveDanmaku, historical: bool) {
        let sender = message.sender.as_ref().map(|sender| sender.uid);
        if message.text.trim().is_empty() || blocked(&message.text, sender, &self.shields) {
            return;
        }
        if let Some(id) = message
            .id
            .take()
            .filter(|id| !id.is_empty() && id.len() <= 256)
        {
            if self.ids.contains(&id) {
                return;
            }
            if self.ids.len() == RECENT_IDS {
                self.ids.pop_front();
            }
            self.ids.push_back(id);
        }
        self.key = self.key.wrapping_add(1);
        let report =
            (message.sender.is_some() && message.report.is_some()).then(|| message.clone());
        message.text = limited(&message.text, 240);
        let row = Row {
            parts: message.parts().take(48).collect(),
            medal: message
                .medal
                .map(|m| format!("{} {}", limited(&m.name, 12), m.level)),
            key: self.key,
            author: message
                .sender
                .map_or_else(String::new, |sender| limited(&sender.name, 80)),
            text: message.text,
            sender,
            report,
            historical,
        };
        if self.rows.len() == ROWS {
            self.rows.pop_front();
        }
        self.rows.push_back(Arc::new(row));
    }

    fn highlight(&mut self, message: SuperChat, now: SystemTime) {
        if message.expires_at <= now
            || message.message.trim().is_empty()
            || blocked(&message.message, None, &self.shields)
        {
            return;
        }
        let item = Highlight {
            key: message.id.get(),
            author: limited(&message.author, 80),
            text: limited(&message.message, 500),
            price: message.price,
            expires_at: message.expires_at,
        };
        if let Some(existing) = self
            .highlights
            .iter_mut()
            .find(|entry| entry.key == item.key)
        {
            *existing = Arc::new(item);
        } else {
            if self.highlights.len() == HIGHLIGHTS {
                self.highlights.remove(0);
            }
            self.highlights.push(Arc::new(item));
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.events.close();
    }
}

fn limited(value: &str, count: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n')
        .take(count)
        .collect()
}

fn blocked(text: &str, sender: Option<NonZeroU64>, shields: &Shields) -> bool {
    shields
        .keywords
        .iter()
        .any(|word| !word.is_empty() && text.contains(word))
        || sender.is_some_and(|uid| shields.users.iter().any(|user| user.uid == uid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::live_events::{DanmakuSender, LiveDanmaku};
    use app_core::live_interaction::ShieldUser;
    use std::time::Duration;

    fn message(text: &str, id: Option<&str>) -> Events {
        Ok(LiveEvent::Danmaku(Box::new(LiveDanmaku {
            text: text.into(),
            sender: Some(DanmakuSender {
                uid: NonZeroU64::MIN,
                name: "合成作者".into(),
            }),
            medal: None,
            image: None,
            emotes: Vec::new(),
            id: id.map(str::to_owned),
            reply_to: None,
            report: None,
        })))
    }

    #[test]
    fn chat_keeps_medal_and_inline_emotes_in_reading_order() {
        let (_tx, rx) = async_channel::bounded(1);
        let mut sub = Subscription::new(rx);
        let Ok(LiveEvent::Danmaku(mut item)) = message("前[笑]后", None) else {
            unreachable!()
        };
        item.medal = Some(app_core::live_events::DanmakuMedal {
            name: "测试".into(),
            level: 4,
            lit: true,
        });
        item.emotes.push((
            "[笑]".into(),
            url::Url::parse("https://a.invalid/emote.png").unwrap(),
        ));
        sub.message(*item, false);
        let snapshot = sub.snapshot(1);
        let row = &snapshot.rows[0];
        assert_eq!(row.medal.as_deref(), Some("测试 4"));
        use app_core::danmaku::Part;
        assert!(
            matches!(row.parts.as_slice(),[Part::Text(a),Part::Emote{label,..},Part::Text(b)] if a=="前" && label=="[笑]" && b=="后")
        );
    }

    #[test]
    fn backlog_rows_and_reconnect_duplicates_stay_bounded() {
        let (tx, rx) = async_channel::bounded(128);
        let mut sub = Subscription::new(rx);
        for _ in 0..100 {
            assert!(tx.try_send(message("合成", None)).is_ok());
        }
        assert_eq!(sub.drain(), BATCH);
        assert_eq!(sub.snapshot(ROWS).rows.len(), BATCH);
        assert_eq!(sub.drain(), 36);
        let now = SystemTime::now();
        for i in 0..600 {
            sub.apply(message(&"🙂".repeat(300), Some(&i.to_string())), now);
        }
        let snapshot = sub.snapshot(ROWS);
        assert_eq!(snapshot.rows.len(), ROWS);
        assert_eq!(sub.ids.len(), RECENT_IDS);
        assert!(
            snapshot
                .rows
                .iter()
                .all(|row| row.text.chars().count() == 240)
        );
        let key = sub.key;
        sub.apply(message("重连后的重复", Some("599")), now);
        assert_eq!(sub.key, key);
        sub.clear();
        sub.apply(message("清空后迟到的重复", Some("599")), now);
        assert!(sub.snapshot(ROWS).rows.is_empty());
        drop(sub);
        assert!(tx.is_closed());
    }

    #[test]
    fn waiting_reader_stops_after_the_sender_closes() {
        use std::{
            future::Future,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let (tx, rx) = async_channel::bounded(128);
        let mut sub = Subscription::new(rx);
        let mut cx = Context::from_waker(Waker::noop());
        {
            let mut next = pin!(sub.next());
            assert!(next.as_mut().poll(&mut cx).is_pending());
            assert!(tx.try_send(message("首条", None)).is_ok());
            assert!(matches!(next.as_mut().poll(&mut cx), Poll::Ready(true)));
        }
        assert_eq!(sub.snapshot(5).rows.len(), 1);
        drop(tx);
        assert!(matches!(
            pin!(sub.next()).as_mut().poll(&mut cx),
            Poll::Ready(false)
        ));
        assert_eq!(sub.snapshot(5).status, Status::Closed);
    }

    #[test]
    fn highlights_expire_and_updates_keep_one_identity() {
        let (_tx, rx) = async_channel::bounded(128);
        let mut sub = Subscription::new(rx);
        let now = SystemTime::now();
        let event = |text: &str, expires_at| {
            Ok(LiveEvent::SuperChat(SuperChat {
                id: NonZeroU64::MIN,
                author: "合成".into(),
                message: text.into(),
                price: 30,
                expires_at,
            }))
        };
        sub.apply(event("旧内容", now + Duration::from_secs(60)), now);
        sub.apply(event("更新", now + Duration::from_secs(30)), now);
        assert_eq!(sub.snapshot(ROWS).highlights.len(), 1);
        assert!(sub.snapshot(ROWS).highlights[0].text == "更新");
        sub.apply(message("刷新", None), now + Duration::from_secs(31));
        assert!(sub.snapshot(ROWS).highlights.is_empty());
        sub.apply(event("过期内容", now), now);
        assert!(sub.snapshot(ROWS).highlights.is_empty());
    }

    #[test]
    fn reportable_rows_preserve_original_credentials_and_sender_uid() {
        let (_tx, rx) = async_channel::bounded(4);
        let mut sub = Subscription::new(rx);
        let long_text = "甲".repeat(260);
        let report = app_core::live_events::DanmakuReport {
            id: "dm-1".into(),
            signature: "sig-abc".into(),
            timestamp: 1700000000,
            kind: 0,
        };
        sub.apply(
            Ok(LiveEvent::Danmaku(Box::new(LiveDanmaku {
                text: long_text.clone(),
                sender: Some(DanmakuSender {
                    uid: NonZeroU64::new(77).unwrap(),
                    name: "发送者".into(),
                }),
                medal: None,
                image: None,
                emotes: Vec::new(),
                id: Some("dm-1".into()),
                reply_to: None,
                report: Some(report),
            }))),
            SystemTime::now(),
        );
        let snap = sub.snapshot(4);
        assert_eq!(snap.rows.len(), 1);
        let row = &snap.rows[0];
        assert_eq!(row.sender, NonZeroU64::new(77));
        assert_eq!(row.text.chars().count(), 240);
        let raw = row.report.as_ref().unwrap();
        assert_eq!(raw.text, long_text);
        assert_eq!(raw.report.as_ref().unwrap().signature, "sig-abc");
    }

    #[test]
    fn shield_rules_sync_dedup_and_filter_rows_and_highlights() {
        let mut rules = ShieldRules::from_shields(Shields {
            keywords: vec!["广告".into()],
            users: vec![ShieldUser {
                uid: NonZeroU64::new(10).unwrap(),
                name: "甲".into(),
            }],
        });
        assert_eq!(rules.count(), 2);
        assert!(rules.is_duplicate(&ShieldEdit::AddKeyword("广告".into())));
        assert!(!rules.apply(&ShieldEdit::AddKeyword("广告".into()), None));
        assert!(rules.apply(&ShieldEdit::AddKeyword("刷屏".into()), None));
        assert!(rules.apply(
            &ShieldEdit::AddUser(ShieldUser {
                uid: NonZeroU64::new(20).unwrap(),
                name: String::new(),
            }),
            Some(ShieldUser {
                uid: NonZeroU64::new(20).unwrap(),
                name: "乙".into(),
            }),
        ));
        assert_eq!(rules.users[1].name, "乙");

        let (_tx, rx) = async_channel::bounded(8);
        let mut sub = Subscription::new(rx);
        let now = SystemTime::now();
        sub.apply(message("普通消息", None), now);
        sub.apply(message("这是刷屏内容", None), now);
        assert_eq!(sub.snapshot(ROWS).rows.len(), 2);
        sub.set_shields(rules.to_shields());
        let remaining = sub.snapshot(ROWS).rows;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].text, "普通消息");
        assert!(!rules.blocks_row(&remaining[0]));
        sub.apply(message("新的刷屏消息", None), now);
        assert_eq!(sub.snapshot(ROWS).rows.len(), 1);

        assert!(rules.apply(&ShieldEdit::RemoveKeyword("刷屏".into()), None));
        assert!(rules.apply(
            &ShieldEdit::RemoveUser(ShieldUser {
                uid: NonZeroU64::new(20).unwrap(),
                name: "乙".into(),
            }),
            None,
        ));
        assert_eq!(rules.count(), 2);
        sub.set_shields(rules.to_shields());
        sub.apply(message("解除后的刷屏", None), now);
        assert_eq!(sub.snapshot(ROWS).rows.len(), 2);

        sub.set_shields(Shields {
            keywords: Vec::new(),
            users: vec![ShieldUser {
                uid: NonZeroU64::MIN,
                name: String::new(),
            }],
        });
        assert!(sub.snapshot(ROWS).rows.is_empty());
        sub.apply(message("被屏蔽用户的消息", None), now);
        assert!(sub.snapshot(ROWS).rows.is_empty());
    }

    #[test]
    fn cloud_shield_and_report_verify_actor_identity() {
        struct MockInteraction {
            uid: Option<NonZeroU64>,
            reported: std::sync::Mutex<Vec<(NonZeroU64, ReportReason)>>,
        }
        impl LiveInteraction for MockInteraction {
            fn uid(&self) -> Option<NonZeroU64> {
                self.uid
            }
            fn emotes(
                &self,
                _: NonZeroU64,
            ) -> Result<Vec<app_core::live_interaction::LiveEmote>, RequestError> {
                Ok(Vec::new())
            }
            fn send(&self, _: NonZeroU64, _: OutgoingDanmaku<'_>) -> Result<(), RequestError> {
                Ok(())
            }
            fn shields(&self, _: NonZeroU64) -> Result<Shields, RequestError> {
                Ok(Shields {
                    keywords: vec!["词".into()],
                    users: Vec::new(),
                })
            }
            fn edit_shield(
                &self,
                _: NonZeroU64,
                edit: &ShieldEdit,
            ) -> Result<Option<ShieldUser>, RequestError> {
                match edit {
                    ShieldEdit::AddUser(u) => Ok(Some(ShieldUser {
                        uid: u.uid,
                        name: "已解析".into(),
                    })),
                    _ => Ok(None),
                }
            }
            fn report(
                &self,
                room: NonZeroU64,
                _: &LiveDanmaku,
                reason: ReportReason,
            ) -> Result<(), RequestError> {
                self.reported.lock().unwrap().push((room, reason));
                Ok(())
            }
            fn medals(
                &self,
                _: NonZeroU64,
                _: Option<NonZeroU64>,
                _: u32,
            ) -> Result<app_core::live_interaction::MedalPage, RequestError> {
                Ok(app_core::live_interaction::MedalPage {
                    items: Vec::new(),
                    has_more: false,
                })
            }
            fn wear(&self, _: NonZeroU64, _: Option<NonZeroU64>) -> Result<(), RequestError> {
                Ok(())
            }
            fn medal_display(
                &self,
                _: NonZeroU64,
            ) -> Result<app_core::live_interaction::MedalDisplay, RequestError> {
                Ok(app_core::live_interaction::MedalDisplay {
                    hide_profile: None,
                    only_wearing: None,
                })
            }
            fn set_medal_display(
                &self,
                _: NonZeroU64,
                _: app_core::live_interaction::MedalDisplayOption,
                _: bool,
            ) -> Result<(), RequestError> {
                Ok(())
            }
            fn ranking(
                &self,
                _: NonZeroU64,
                _: NonZeroU64,
                _: app_core::live_interaction::RankPeriod,
            ) -> Result<Vec<app_core::live_interaction::RankEntry>, RequestError> {
                Ok(Vec::new())
            }
            fn prepare_like(
                &self,
                _: NonZeroU64,
                _: Option<NonZeroU64>,
                _: u32,
            ) -> Result<app_core::live_interaction::LiveLike, RequestError> {
                Ok(Box::new(|| Ok(())))
            }
            fn begin_trace(
                &self,
                _: NonZeroU64,
                _: NonZeroU64,
                _: app_core::streams::LiveArea,
            ) -> Result<Box<dyn app_core::live_interaction::TraceSession>, RequestError>
            {
                Err(RequestError::Unavailable("unused".into()))
            }
        }

        let room = NonZeroU64::new(50).unwrap();
        let guest = MockInteraction {
            uid: None,
            reported: Default::default(),
        };
        assert!(shields_with(&guest, room).unwrap().is_empty());

        let authed = MockInteraction {
            uid: NonZeroU64::new(5),
            reported: Default::default(),
        };
        assert_eq!(shields_with(&authed, room).unwrap().keywords, vec!["词"]);
        let add_user = ShieldEdit::AddUser(ShieldUser {
            uid: NonZeroU64::new(9).unwrap(),
            name: String::new(),
        });
        assert!(edit_shield_with(&authed, room, NonZeroU64::new(6).unwrap(), &add_user).is_err());
        let resolved = edit_shield_with(&authed, room, NonZeroU64::new(5).unwrap(), &add_user)
            .unwrap()
            .unwrap();
        assert_eq!(resolved.name, "已解析");

        let dm = LiveDanmaku {
            text: "测试".into(),
            sender: None,
            medal: None,
            image: None,
            emotes: Vec::new(),
            id: None,
            reply_to: None,
            report: None,
        };
        assert!(
            report_with(
                &authed,
                room,
                NonZeroU64::new(6).unwrap(),
                &dm,
                ReportReason::Spam
            )
            .is_err()
        );
        report_with(
            &authed,
            room,
            NonZeroU64::new(5).unwrap(),
            &dm,
            ReportReason::Spam,
        )
        .unwrap();
        assert!(*authed.reported.lock().unwrap() == vec![(room, ReportReason::Spam)]);
    }

    #[test]
    fn history_danmaku_is_marked_historical_and_deduplicates_against_live_events() {
        let (tx, rx) = async_channel::unbounded();
        let mut sub = Subscription::new(rx);
        let mk = |id: &str, text: &str| LiveDanmaku {
            text: text.into(),
            sender: None,
            medal: None,
            image: None,
            emotes: Vec::new(),
            id: Some(id.into()),
            reply_to: None,
            report: None,
        };
        tx.try_send(Ok(LiveEvent::HistoryDanmaku(Box::new(mk(
            "id-1",
            "旧消息",
        )))))
        .unwrap();
        tx.try_send(Ok(LiveEvent::Danmaku(Box::new(mk("id-1", "旧消息")))))
            .unwrap();
        tx.try_send(Ok(LiveEvent::Danmaku(Box::new(mk("id-2", "新消息")))))
            .unwrap();
        sub.drain();
        let snap = sub.snapshot(10);
        assert_eq!(snap.rows.len(), 2);
        assert_eq!(snap.rows[0].text, "旧消息");
        assert!(snap.rows[0].historical);
        assert_eq!(snap.rows[1].text, "新消息");
        assert!(!snap.rows[1].historical);
    }
}
