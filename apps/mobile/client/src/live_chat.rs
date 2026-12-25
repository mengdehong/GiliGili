//! Read-only live messages. The task displaying the room owns the subscription.
use std::{collections::VecDeque, num::NonZeroU64, sync::Arc, time::SystemTime};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    live_events::{Events, LiveDanmaku, LiveEvent, SuperChat},
    live_interaction::{OutgoingDanmaku, Shields},
};
use async_channel::Receiver;

const ROWS: usize = 256;
const HIGHLIGHTS: usize = 60;
const RECENT_IDS: usize = 512;
const BATCH: usize = 64;

#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub key: u64,
    pub medal: Option<String>,
    pub parts: Vec<app_core::danmaku::Part>,
    pub author: String,
    pub text: String,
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

struct Entry {
    row: Arc<Row>,
    sender: Option<NonZeroU64>,
}

/// Contains the only receiver. Dropping it closes the adapter's bounded
/// channel, which stops its websocket, heartbeat and reconnect task.
pub struct Subscription {
    events: Receiver<Events>,
    rows: VecDeque<Entry>,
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
                self.apply(event, SystemTime::now());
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
        let now = SystemTime::now();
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
        let now = SystemTime::now();
        let rows = limit.min(ROWS);
        Snapshot {
            rows: self
                .rows
                .iter()
                .skip(self.rows.len().saturating_sub(rows))
                .map(|entry| entry.row.clone())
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

    /// Schedule one UI wakeup at this time if highlights are visible. Call
    /// snapshot again when it fires. Expiry does not need incoming messages
    /// or a continuously running timer.
    pub fn next_expiry(&self) -> Option<SystemTime> {
        let now = SystemTime::now();
        self.highlights
            .iter()
            .filter(|item| item.expires_at > now)
            .map(|item| item.expires_at)
            .min()
    }

    /// Reuses desktop keyword/author matching, including hiding already
    /// retained messages. Changing shields never writes to the server.
    pub fn set_shields(&mut self, shields: Shields) {
        self.shields = shields;
        self.rows
            .retain(|entry| !blocked(&entry.row.text, entry.sender, &self.shields));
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
            Ok(LiveEvent::Danmaku(message)) => {
                self.status = Status::Receiving;
                self.diagnostic = None;
                self.message(*message);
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

    fn message(&mut self, mut message: LiveDanmaku) {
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
        };
        if self.rows.len() == ROWS {
            self.rows.pop_front();
        }
        self.rows.push_back(Entry {
            row: Arc::new(row),
            sender,
        });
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
        sub.message(*item);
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
    fn shields_remove_retained_messages_and_prevent_new_ones() {
        let (_tx, rx) = async_channel::bounded(128);
        let mut sub = Subscription::new(rx);
        let now = SystemTime::now();
        sub.apply(message("保留的合成文本", None), now);
        sub.set_shields(Shields {
            keywords: vec!["合成".into()],
            users: Vec::new(),
        });
        assert!(sub.snapshot(ROWS).rows.is_empty());
        sub.apply(message("合成新文本", None), now);
        assert!(sub.snapshot(ROWS).rows.is_empty());
        sub.set_shields(Shields {
            keywords: Vec::new(),
            users: vec![ShieldUser {
                uid: NonZeroU64::MIN,
                name: String::new(),
            }],
        });
        sub.apply(message("其他内容", None), now);
        assert!(sub.snapshot(ROWS).rows.is_empty());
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
}
