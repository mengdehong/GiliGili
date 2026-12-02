use app_core::messages::MessagesSession;
mod rpc;

use std::{collections::HashMap, num::NonZeroU64};

use serde::Deserialize;
use serde_json::Value;

use super::{
    API, Conversation, ConversationId, Flag, Inbox, InboxCursor, InboxEntry, InboxMenu,
    InboxPosition, MessagesClient, ReadReceipt, RequestError, SessionGroup, VC, WireMessage,
    conversation_query, image_url, number, unavailable, web_fields, wire_number,
};

const SESSIONS: &str = "/session_svr/v1/session_svr";

impl MessagesClient {
    pub fn inbox(
        &self,
        group: SessionGroup,
        cursor: Option<&InboxCursor>,
    ) -> Result<Inbox, RequestError> {
        if cursor.is_some_and(|cursor| cursor.group != group || cursor.owner != self.owner()) {
            return Err(unavailable("这条分页记录属于其他会话列表。"));
        }
        if self.session.access_key().is_some() {
            return self.app_inbox(group, cursor);
        }
        self.web_inbox(group, cursor)
    }

    fn web_inbox(
        &self,
        group: SessionGroup,
        cursor: Option<&InboxCursor>,
    ) -> Result<Inbox, RequestError> {
        let end = match cursor.map(|cursor| &cursor.position) {
            None => None,
            Some(InboxPosition::Web(end)) => Some(*end),
            Some(InboxPosition::App(_)) => {
                return Err(unavailable("这条分页记录属于其他登录会话。"));
            }
        };
        let preferences = self.link_settings()?;
        let group_fold = setting(&preferences, "is_group_fold");
        let receive_group = setting(&preferences, "should_receive_group");
        let unfollow_fold = setting(&preferences, "show_unfollowed_msg");
        let dustbin_fold = setting(&preferences, "ai_intercept");
        let page =
            self.web_sessions(group, end, 20, !receive_group || group_fold, unfollow_fold)?;
        let sessions = page.session_list.unwrap_or_default();
        let next = page
            .has_more
            .enabled()
            .then(|| {
                sessions
                    .iter()
                    .filter_map(|session| session.session_ts)
                    .filter(|time| *time != 0)
                    .min()
            })
            .flatten()
            .filter(|time| end.is_none_or(|end| *time < end))
            .map(|time| InboxCursor {
                group,
                owner: self.owner(),
                position: InboxPosition::Web(time),
            });

        let mut entries = Vec::new();
        if group == SessionGroup::MAIN && cursor.is_none() {
            let enabled = [
                (SessionGroup::UNFOLLOWED, unfollow_fold),
                (SessionGroup::GROUP, receive_group && group_fold),
                (SessionGroup::DUSTBIN, dustbin_fold),
            ];
            for (group, _) in enabled.into_iter().filter(|(_, enabled)| *enabled) {
                let sessions = self.web_sessions(group, None, 1, group_fold, unfollow_fold)?;
                if let Some(session) = sessions
                    .session_list
                    .and_then(|items| items.into_iter().next())
                {
                    entries.push(InboxEntry::Group {
                        group,
                        title: group.title().into(),
                        preview: session.preview(),
                        avatar: None,
                        unread: session.unread(),
                    });
                }
            }
        }

        let sessions: Vec<_> = sessions
            .into_iter()
            .filter(|session| {
                if group != SessionGroup::MAIN {
                    return true;
                }
                !(session.session_type == 2 && (!receive_group || group_fold)
                    || session.session_type == 1
                        && unfollow_fold
                        && matches!(session.is_follow, Some(false))
                    || session.is_intercept.enabled() && !session.is_trust.enabled())
            })
            .collect();
        let uids = sessions
            .iter()
            .filter(|session| session.session_type == 1 && session.account_info.is_none())
            .filter_map(|session| session.talker_id)
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let cards = if uids.is_empty() {
            HashMap::new()
        } else {
            self.get(
                API,
                "/x/polymer/pc-electron/v1/user/cards",
                web_fields().chain([("uids", uids)]),
                false,
            )?
        };
        entries.extend(
            sessions
                .into_iter()
                .filter_map(|session| session.into_conversation(&cards))
                .map(InboxEntry::Conversation),
        );
        let dustbin = group == SessionGroup::DUSTBIN;
        Ok(Inbox {
            entries,
            next,
            menu: InboxMenu {
                read_all: dustbin,
                clear: dustbin,
                settings: group == SessionGroup::MAIN,
                contacts: group == SessionGroup::MAIN,
            },
        })
    }

    fn web_sessions(
        &self,
        group: SessionGroup,
        end: Option<u64>,
        size: u8,
        group_fold: bool,
        unfollow_fold: bool,
    ) -> Result<WebInbox, RequestError> {
        let session_type = match group {
            SessionGroup::MAIN => "1",
            SessionGroup::UNFOLLOWED => "2",
            SessionGroup::GROUP => "3",
            SessionGroup::DUSTBIN => "5",
            _ => return Err(unavailable("当前账号无法打开这个会话分组。")),
        };
        self.get(
            VC,
            &format!("{SESSIONS}/get_sessions"),
            web_fields()
                .chain([
                    ("session_type", session_type.into()),
                    ("group_fold", u8::from(group_fold).to_string()),
                    ("unfollow_fold", u8::from(unfollow_fold).to_string()),
                    ("sort_rule", "2".into()),
                    ("size", size.to_string()),
                ])
                .chain(end.map(|end| ("end_ts", end.to_string()))),
            true,
        )
    }

    pub(super) fn session_detail(&self, id: ConversationId) -> Result<WebSession, RequestError> {
        self.get(
            VC,
            &format!("{SESSIONS}/session_detail"),
            conversation_query(id).into_iter().chain(web_fields()),
            false,
        )
    }

    pub fn mark_read(&self, id: ConversationId) -> Result<(), RequestError> {
        let detail = self.session_detail(id)?;
        let Some(sequence) = detail.max_seqno.and_then(NonZeroU64::new) else {
            return Ok(());
        };
        self.update_ack(id, sequence, detail.ack_seqno)
    }

    pub fn mark_history_read(&self, receipt: ReadReceipt) -> Result<(), RequestError> {
        if receipt.owner != self.owner() {
            return Err(unavailable("这条已读回执属于其他账号。"));
        }
        let detail = self.session_detail(receipt.id)?;
        self.update_ack(receipt.id, receipt.sequence, detail.ack_seqno)
    }

    pub fn conversation_unread(&self, id: ConversationId) -> Result<u64, RequestError> {
        self.session_detail(id).map(|detail| detail.unread())
    }

    fn update_ack(
        &self,
        id: ConversationId,
        sequence: NonZeroU64,
        acknowledged: Option<u64>,
    ) -> Result<(), RequestError> {
        if acknowledged.is_some_and(|acked| acked >= sequence.get()) {
            return Ok(());
        }
        self.post(
            VC,
            &format!("{SESSIONS}/update_ack"),
            conversation_query(id)
                .into_iter()
                .chain(web_fields())
                .chain([("ack_seqno", sequence.to_string())]),
            false,
        )
    }

    pub fn mark_all_read(&self, group: SessionGroup) -> Result<(), RequestError> {
        if self.session.access_key().is_some() {
            return self.app_group_action("ClearUnread", group);
        }
        if group == SessionGroup::DUSTBIN {
            return self.post(
                VC,
                &format!("{SESSIONS}/batch_update_dustbin_ack"),
                [],
                false,
            );
        }
        Err(unavailable("服务器未提供此列表的一键已读操作。"))
    }

    pub fn clear_inbox(&self, group: SessionGroup) -> Result<(), RequestError> {
        if self.session.access_key().is_some() {
            return self.app_group_action("DeleteSessionList", group);
        }
        if group == SessionGroup::DUSTBIN {
            return self.post(VC, &format!("{SESSIONS}/batch_rm_dustbin"), [], false);
        }
        Err(unavailable("服务器未提供清空此会话列表的操作。"))
    }

    pub fn set_pinned(&self, id: ConversationId, pinned: bool) -> Result<(), RequestError> {
        self.post(
            VC,
            &format!("{SESSIONS}/set_top"),
            conversation_query(id)
                .into_iter()
                .chain(web_fields())
                .chain([("op_type", u8::from(!pinned).to_string())]),
            true,
        )
    }

    pub fn delete_conversation(&self, id: ConversationId) -> Result<(), RequestError> {
        self.post(
            VC,
            &format!("{SESSIONS}/remove_session"),
            conversation_query(id).into_iter().chain(web_fields()),
            true,
        )
    }
}

fn setting(preferences: &Value, key: &str) -> bool {
    preferences[key]
        .as_bool()
        .or_else(|| number(&preferences[key]).map(|value| value != 0))
        .unwrap_or_default()
}

#[derive(Deserialize)]
struct WebInbox {
    session_list: Option<Vec<WebSession>>,
    #[serde(default)]
    has_more: Flag,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct WebSession {
    #[serde(deserialize_with = "wire_number")]
    talker_id: Option<u64>,
    session_type: u8,
    #[serde(deserialize_with = "wire_number")]
    session_ts: Option<u64>,
    #[serde(deserialize_with = "wire_number")]
    top_ts: Option<u64>,
    #[serde(deserialize_with = "wire_number")]
    max_seqno: Option<u64>,
    #[serde(deserialize_with = "wire_number")]
    ack_seqno: Option<u64>,
    unread_count: u64,
    biz_msg_unread_count: u64,
    #[serde(rename = "is_dnd")]
    pub(super) muted: Flag,
    #[serde(deserialize_with = "wire_flag")]
    is_follow: Option<bool>,
    is_intercept: Flag,
    is_trust: Flag,
    account_info: Option<UserCard>,
    group_name: Option<String>,
    group_cover: Option<String>,
    last_msg: Option<WireMessage>,
}

#[derive(Deserialize)]
struct UserCard {
    name: Option<String>,
    #[serde(alias = "pic_url")]
    face: Option<String>,
}

impl WebSession {
    pub(super) fn pinned(&self) -> bool {
        self.top_ts.is_some_and(|time| time > 0)
    }

    fn unread(&self) -> u64 {
        self.unread_count.max(self.biz_msg_unread_count)
    }

    fn preview(&self) -> String {
        self.last_msg
            .as_ref()
            .map(|msg| msg.body().preview())
            .unwrap_or_default()
    }

    fn into_conversation(self, users: &HashMap<String, UserCard>) -> Option<Conversation> {
        let uid = NonZeroU64::new(self.talker_id?)?;
        let group = self.session_type == 2;
        let id = if group {
            ConversationId::Group(uid)
        } else {
            ConversationId::Direct(uid)
        };
        let card = self
            .account_info
            .as_ref()
            .or_else(|| users.get(&uid.to_string()));
        let (name, avatar) = if group {
            (self.group_name.as_ref(), self.group_cover.as_ref())
        } else {
            (
                card.and_then(|card| card.name.as_ref()),
                card.and_then(|card| card.face.as_ref()),
            )
        };
        Some(Conversation {
            id,
            name: name
                .filter(|name| !name.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| uid.to_string()),
            avatar: avatar.and_then(|avatar| image_url(avatar)).map(Into::into),
            preview: self.preview(),
            unread: self.unread(),
            pinned: self.pinned(),
            muted: self.muted.enabled(),
            timestamp: self.session_ts.unwrap_or_default() / 1_000_000,
        })
    }
}

fn wire_flag<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<bool>, D::Error> {
    Option::<Flag>::deserialize(deserializer).map(|flag| flag.map(Flag::enabled))
}
