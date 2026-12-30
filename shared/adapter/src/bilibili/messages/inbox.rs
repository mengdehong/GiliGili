use app_core::messages::MessagesSession;
mod rpc;

use std::{
    collections::HashMap,
    num::NonZeroU64,
    sync::{Mutex, PoisonError},
    thread,
};

use serde::Deserialize;
use serde_json::Value;

use super::{
    API, Conversation, ConversationId, Flag, Inbox, InboxCursor, InboxEntry, InboxMenu, InboxPosition,
    MessagesClient, ReadReceipt, RequestError, SessionGroup, VC, WireMessage, conversation_query,
    image_url, number, unavailable, web_fields, wire_number,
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
        self.web_inbox_from(VC, API, group, cursor)
    }

    fn web_inbox_from(
        &self,
        vc_base: &str,
        api_base: &str,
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
        let preferences = self.link_settings_from(vc_base)?;
        let group_fold = setting(&preferences, "is_group_fold");
        let receive_group = setting(&preferences, "should_receive_group");
        let unfollow_fold = setting(&preferences, "show_unfollowed_msg");
        let dustbin_fold = setting(&preferences, "ai_intercept");
        let folded_groups: Vec<_> = if group == SessionGroup::MAIN && cursor.is_none() {
            [
                (SessionGroup::UNFOLLOWED, unfollow_fold),
                (SessionGroup::GROUP, receive_group && group_fold),
                (SessionGroup::DUSTBIN, dustbin_fold),
            ]
            .into_iter()
            .filter_map(|(sub_group, enabled)| enabled.then_some(sub_group))
            .collect()
        } else {
            Vec::new()
        };

        let load_main = || -> Result<(Option<InboxCursor>, Vec<InboxEntry>), RequestError> {
            let page = self.web_sessions_from(
                vc_base,
                group,
                end,
                20,
                !receive_group || group_fold,
                unfollow_fold,
            )?;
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
                    api_base,
                    "/x/polymer/pc-electron/v1/user/cards",
                    web_fields().chain([("uids", uids)]),
                    false,
                )?
            };
            let conversations = sessions
                .into_iter()
                .filter_map(|session| session.into_conversation(&cards))
                .map(InboxEntry::Conversation)
                .collect();
            Ok((next, conversations))
        };

        let (group_entries, (next, conversations)) = if folded_groups.is_empty() {
            (Vec::new(), load_main()?)
        } else {
            let parent = app_core::network::ReadContext::current();
            let scope = parent.child_scope();
            let context = scope.context(parent.priority);
            let first_error: Mutex<Option<RequestError>> = Mutex::new(None);
            let record_error = |error: RequestError| {
                let mut guard = first_error.lock().unwrap_or_else(PoisonError::into_inner);
                if guard.is_none() {
                    *guard = Some(error);
                    scope.cancel();
                }
            };
            let (folded_results, main_result) = thread::scope(|threads| {
                let mut handles = Vec::with_capacity(folded_groups.len());
                for &sub_group in &folded_groups {
                    let context = context.clone();
                    let record_error = &record_error;
                    handles.push(threads.spawn(move || {
                        let result = context.run(|| {
                            self.web_sessions_from(
                                vc_base,
                                sub_group,
                                None,
                                1,
                                group_fold,
                                unfollow_fold,
                            )
                        });
                        match result {
                            Ok(sessions) => Some((sub_group, sessions)),
                            Err(error) => {
                                record_error(error);
                                None
                            }
                        }
                    }));
                }
                let main_result = match context.run(load_main) {
                    Ok(main) => Some(main),
                    Err(error) => {
                        record_error(error);
                        None
                    }
                };
                let mut folded_results = Vec::with_capacity(handles.len());
                for handle in handles {
                    match handle.join() {
                        Ok(item) => folded_results.push(item),
                        Err(_) => {
                            record_error(RequestError::Retryable("加载会话分组失败，请重试。".into()));
                            folded_results.push(None);
                        }
                    }
                }
                (folded_results, main_result)
            });
            if let Some(error) = first_error.into_inner().unwrap_or_else(PoisonError::into_inner) {
                return Err(error);
            }
            let Some(main) = main_result else {
                return Err(RequestError::Retryable("加载会话列表失败，请重试。".into()));
            };
            let mut entries = Vec::with_capacity(folded_results.len());
            for item in folded_results {
                let Some((sub_group, sessions)) = item else {
                    return Err(RequestError::Retryable("加载会话分组失败，请重试。".into()));
                };
                if let Some(session) = sessions.session_list.and_then(|items| items.into_iter().next()) {
                    entries.push(InboxEntry::Group {
                        group: sub_group,
                        title: sub_group.title().into(),
                        preview: session.preview(),
                        avatar: None,
                        unread: session.unread(),
                    });
                }
            }
            (entries, main)
        };

        let mut entries = Vec::with_capacity(group_entries.len() + conversations.len());
        entries.extend(group_entries);
        entries.extend(conversations);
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

    fn web_sessions_from(
        &self,
        base: &str,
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
            base,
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
            return self.post(VC, &format!("{SESSIONS}/batch_update_dustbin_ack"), [], false);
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
        let card = self.account_info.as_ref().or_else(|| users.get(&uid.to_string()));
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

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, Instant, SystemTime},
    };

    use app_core::{
        NetworkPrefs,
        accounts::{Account, Cookies, LoginMethod, Session},
        cache::{CacheStats, Key, ResponseCache},
    };
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    use super::*;

    struct NoCache;
    impl ResponseCache for NoCache {
        fn stats(&self) -> CacheStats {
            CacheStats {
                image_bytes: 0,
                network_bytes: 0,
                memory_bytes: 0,
                disk_bytes: 0,
                max_bytes: 0,
            }
        }
        fn generation(&self) -> u64 {
            0
        }
        fn clear(&self) {}
        fn set_max_bytes(&self, _: u64) {}
        fn set_persist_enabled(&self, _: bool) {}
        fn lookup(&self, _: Key) -> (u64, Option<Arc<[u8]>>) {
            (0, None)
        }
        fn store(&self, _: u64, _: Key, _: Arc<[u8]>, _: SystemTime) {}
    }

    #[test]
    fn web_inbox_loads_folded_groups_in_parallel_with_deterministic_order_and_error_cancellation() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let fail_session_type = Arc::new(AtomicUsize::new(0));

        let addr = rt.block_on({
            let active = active.clone();
            let peak = peak.clone();
            let fail_session_type = fail_session_type.clone();
            async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                tokio::spawn(async move {
                    loop {
                        let Ok((socket, _)) = listener.accept().await else {
                            break;
                        };
                        let _ = socket.set_nodelay(true);
                        let active = active.clone();
                        let peak = peak.clone();
                        let fail_session_type = fail_session_type.clone();
                        tokio::spawn(async move {
                            let (reader, mut writer) = socket.into_split();
                            let mut reader = BufReader::new(reader);
                            loop {
                                let mut req = String::new();
                                if matches!(reader.read_line(&mut req).await, Ok(0) | Err(_)) {
                                    break;
                                }
                                let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
                                loop {
                                    let mut line = String::new();
                                    match reader.read_line(&mut line).await {
                                        Ok(0) | Err(_) => return,
                                        Ok(_) if line == "\r\n" || line == "\n" => break,
                                        Ok(_) => {}
                                    }
                                }
                                let body = if path.starts_with("/link_setting/") {
                                    br#"{"code":0,"data":{"is_group_fold":1,"should_receive_group":1,"show_unfollowed_msg":1,"ai_intercept":1}}"#.to_vec()
                                } else if path.starts_with("/session_svr/") {
                                    let st = path
                                        .split("session_type=")
                                        .nth(1)
                                        .and_then(|s| s.split('&').next())
                                        .and_then(|s| s.parse::<usize>().ok())
                                        .unwrap_or(1);
                                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                                    peak.fetch_max(now, Ordering::SeqCst);
                                    let fail = fail_session_type.load(Ordering::SeqCst);
                                    let body = if fail != 0 && st == fail {
                                        br#"{"code":-101,"message":"need login"}"#.to_vec()
                                    } else {
                                        let delay = if fail != 0 { 400 } else { 40 };
                                        tokio::time::sleep(Duration::from_millis(delay)).await;
                                        format!(
                                            r#"{{"code":0,"data":{{"has_more":0,"session_list":[{{"talker_id":{st}00,"session_type":1,"session_ts":1700000000000000,"unread_count":{st},"is_follow":1,"last_msg":{{"msg_type":1,"content":"{{\"content\":\"msg-{st}\"}}"}}}}]}}}}"#
                                        )
                                        .into_bytes()
                                    };
                                    active.fetch_sub(1, Ordering::SeqCst);
                                    body
                                } else {
                                    br#"{"code":0,"data":{"100":{"name":"User100","face":"https://i0.hdslb.com/100.jpg"}}}"#.to_vec()
                                };
                                let mut resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                                    body.len()
                                )
                                .into_bytes();
                                resp.extend_from_slice(&body);
                                if writer.write_all(&resp).await.is_err() {
                                    break;
                                }
                            }
                        });
                    }
                });
                addr
            }
        });

        let prefs = NetworkPrefs { retry_count: 0, ..Default::default() };
        let mut api = crate::bilibili::Api::with_network(
            &prefs,
            Arc::new(NoCache),
            crate::MediaBudget::Standard,
            "0.0.0",
        );
        api.transport = crate::bilibili::network::Transport::for_local_http_test(&prefs);
        let session = Session::new(
            Account {
                mid: NonZeroU64::new(42).unwrap(),
                name: "u".into(),
                method: LoginMethod::Cookie,
            },
            Cookies::from_pairs(["SESSDATA=test", "bili_jct=csrf"]).unwrap(),
            None,
        );
        let cookie = session.cookie_header(None);
        let _ = api.wbi_keys.get(Some(&cookie), Instant::now, || Ok([b'a'; 64]));
        let client = MessagesClient::new(api, session, None);
        let base = format!("http://{addr}");

        let inbox = client.web_inbox_from(&base, &base, SessionGroup::MAIN, None).unwrap();
        assert!(peak.load(Ordering::SeqCst) >= 2);
        assert_eq!(inbox.entries.len(), 4);
        assert!(matches!(
            inbox.entries[0],
            InboxEntry::Group { group: SessionGroup::UNFOLLOWED, unread: 2, .. }
        ));
        assert!(matches!(
            inbox.entries[1],
            InboxEntry::Group { group: SessionGroup::GROUP, unread: 3, .. }
        ));
        assert!(matches!(
            inbox.entries[2],
            InboxEntry::Group { group: SessionGroup::DUSTBIN, unread: 5, .. }
        ));
        assert!(matches!(
            &inbox.entries[3],
            InboxEntry::Conversation(conversation) if conversation.name == "User100"
        ));

        fail_session_type.store(3, Ordering::SeqCst);
        let err = client
            .web_inbox_from(&base, &base, SessionGroup::MAIN, None)
            .unwrap_err();
        assert!(matches!(err, RequestError::SignIn(_)), "{err:?}");
    }
}
