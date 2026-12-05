use app_core::messages::MessagesSession;
use app_core::messages::{
    ChatSettings, MessageAudience, MessageAudienceSetting, MessageKeywords, MessagePreference,
    MessageToggle, ReportReason,
};

use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    ConversationId, Flag, Message, MessagesClient, RequestError, VC, number, unavailable,
    web_fields,
};
use app_core::space::relations::{RelationEdit, RelationshipChange};

const LINK_SETTINGS: &str = "/link_setting/v1/link_setting";
const FILTER_PATH: &str = "/x/im/link_setting";
const DEFAULT_KEYWORD_MAX_LENGTH: usize = 20;
const DEFAULT_KEYWORD_MAX_COUNT: usize = 200;

#[derive(Deserialize)]
struct WireKeyword {
    content: String,
}

#[derive(Deserialize)]
struct WireKeywords {
    words: Option<Vec<WireKeyword>>,
    max_word_length: Option<usize>,
    max_words_size: Option<usize>,
}

impl From<WireKeywords> for MessageKeywords {
    fn from(wire: WireKeywords) -> Self {
        Self {
            words: wire
                .words
                .unwrap_or_default()
                .into_iter()
                .map(|word| word.content)
                .collect(),
            max_length: wire
                .max_word_length
                .filter(|&limit| limit != 0)
                .unwrap_or(DEFAULT_KEYWORD_MAX_LENGTH),
            max_count: wire
                .max_words_size
                .filter(|&limit| limit != 0)
                .unwrap_or(DEFAULT_KEYWORD_MAX_COUNT),
        }
    }
}

const AUDIENCES: [(u64, MessageAudience); 3] = [
    (0, MessageAudience::Everyone),
    (1, MessageAudience::Followed),
    (2, MessageAudience::Nobody),
];

#[derive(Clone, Copy)]
enum WireSetting {
    Toggle {
        key: MessageToggle,
        on: u64,
        off: u64,
    },
    Audience(MessageAudienceSetting),
}

impl WireSetting {
    fn decode(self, value: &Value) -> Option<MessagePreference> {
        let number = number(value);
        match self {
            Self::Toggle { key, on, off } => {
                let enabled = match number {
                    Some(number) if number == on => true,
                    Some(number) if number == off => false,
                    _ => value.as_bool()?,
                };
                Some(MessagePreference::Toggle(key, enabled))
            }
            Self::Audience(key) => AUDIENCES.iter().find_map(|&(code, audience)| {
                (Some(code) == number).then_some(MessagePreference::Audience(key, audience))
            }),
        }
    }

    fn encode(self, value: MessagePreference) -> Option<u64> {
        match (self, value) {
            (Self::Toggle { key, on, off }, MessagePreference::Toggle(setting, enabled))
                if key == setting =>
            {
                Some(if enabled { on } else { off })
            }
            (Self::Audience(key), MessagePreference::Audience(setting, audience))
                if key == setting =>
            {
                AUDIENCES
                    .iter()
                    .find_map(|&(code, option)| (option == audience).then_some(code))
            }
            _ => None,
        }
    }
}

const MESSAGES: [(WireSetting, &str); 9] = [
    (
        WireSetting::Toggle {
            key: MessageToggle::PrivateAlerts,
            on: 1,
            off: 3,
        },
        "msg_notify",
    ),
    (
        WireSetting::Audience(MessageAudienceSetting::Reply),
        "set_comment",
    ),
    (
        WireSetting::Audience(MessageAudienceSetting::Mention),
        "set_at",
    ),
    (
        WireSetting::Toggle {
            key: MessageToggle::LikeAlerts,
            on: 0,
            off: 5,
        },
        "set_like",
    ),
    (
        WireSetting::Toggle {
            key: MessageToggle::InterceptSuspicious,
            on: 1,
            off: 0,
        },
        "ai_intercept",
    ),
    (
        WireSetting::Toggle {
            key: MessageToggle::ReceiveGroup,
            on: 1,
            off: 0,
        },
        "should_receive_group",
    ),
    (
        WireSetting::Toggle {
            key: MessageToggle::FoldGroup,
            on: 1,
            off: 0,
        },
        "is_group_fold",
    ),
    (
        WireSetting::Toggle {
            key: MessageToggle::ReceiveUnfollowed,
            on: 1,
            off: 0,
        },
        "receive_unfollow_msg",
    ),
    (
        WireSetting::Toggle {
            key: MessageToggle::FoldUnfollowed,
            on: 1,
            off: 0,
        },
        "show_unfollowed_msg",
    ),
];

impl MessagesClient {
    pub fn chat_settings(&self, id: ConversationId) -> Result<ChatSettings, RequestError> {
        #[derive(Deserialize)]
        struct PushSettings {
            follow_status: Option<u64>,
            push_setting: Option<u8>,
            #[serde(default)]
            show_push_setting: Flag,
        }
        #[derive(Deserialize)]
        struct MutedSettings {
            uid_settings: Option<Vec<MutedAccount>>,
        }
        #[derive(Deserialize)]
        struct MutedAccount {
            setting: u8,
        }

        let detail = self.session_detail(id)?;
        if !id.is_direct() {
            return Ok(ChatSettings {
                push: None,
                pinned: detail.pinned(),
                muted: detail.muted.enabled(),
                blocked: false,
            });
        }
        let push: PushSettings = self.get(
            VC,
            &format!("{LINK_SETTINGS}/get_session_ss"),
            web_fields().chain([("talker_uid", id.uid().to_string())]),
            false,
        )?;
        let mute: MutedSettings = self.get(
            VC,
            &format!("{LINK_SETTINGS}/get_msg_dnd"),
            web_fields().chain([
                ("own_uid", self.owner().to_string()),
                ("uids_str", id.uid().to_string()),
            ]),
            false,
        )?;
        Ok(ChatSettings {
            push: push
                .show_push_setting
                .enabled()
                .then(|| push.push_setting == Some(0)),
            pinned: detail.pinned(),
            muted: mute
                .uid_settings
                .and_then(|items| items.into_iter().next())
                .is_some_and(|item| item.setting == 1),
            blocked: push.follow_status.is_some_and(|status| status & 128 != 0),
        })
    }

    pub fn set_muted(&self, id: ConversationId, muted: bool) -> Result<(), RequestError> {
        require_direct(id)?;
        self.post(
            VC,
            &format!("{LINK_SETTINGS}/set_msg_dnd"),
            web_fields().chain([
                ("uid", self.owner().to_string()),
                ("dnd_uid", id.uid().to_string()),
                ("setting", u8::from(muted).to_string()),
            ]),
            false,
        )
    }

    pub fn set_push(&self, id: ConversationId, enabled: bool) -> Result<(), RequestError> {
        require_direct(id)?;
        self.post(
            VC,
            &format!("{LINK_SETTINGS}/set_push_ss"),
            web_fields().chain([
                ("talker_uid", id.uid().to_string()),
                ("setting", u8::from(!enabled).to_string()),
            ]),
            false,
        )
    }

    pub fn set_blocked(&self, id: ConversationId, blocked: bool) -> Result<(), RequestError> {
        require_direct(id)?;
        let action = if blocked {
            RelationshipChange::Block
        } else {
            RelationshipChange::Unblock
        };
        self.space
            .edit_relations(self.owner(), RelationEdit::Relationship(id.uid(), action))
    }

    pub fn report(
        &self,
        id: ConversationId,
        message: Option<&Message>,
        reason: ReportReason,
        description: &str,
    ) -> Result<(), RequestError> {
        let description = description.trim();
        if reason == ReportReason::Other && description.is_empty() {
            return Err(unavailable("请输入具体举报原因。"));
        }
        let accused = match message {
            Some(message) if message.conversation == id && message.can_report(self.owner()) => {
                message.sender.expect("reportable message has a sender")
            }
            Some(_) => return Err(unavailable("这条消息无法举报。")),
            None if id.is_direct() && id.uid() == self.owner() => {
                return Err(unavailable("无法举报自己。"));
            }
            None => id.uid(),
        };
        let key = message
            .and_then(|message| message.key)
            .map(|key| key.to_string())
            .unwrap_or_default();
        let group_id = if id.is_direct() { 0 } else { id.uid().get() };
        self.post(
            VC,
            "/x/bplus/im/report/add",
            [
                ("biz_code", "4".into()),
                ("accused_uid", accused.to_string()),
                ("object_id", accused.to_string()),
                ("reason_type", report_code(reason).to_string()),
                (
                    "reason_desc",
                    if description.is_empty() {
                        reason.label().into()
                    } else {
                        description.into()
                    },
                ),
                (
                    "module",
                    if !id.is_direct() {
                        "603"
                    } else if message.is_some() {
                        "604"
                    } else {
                        "607"
                    }
                    .into(),
                ),
                (
                    "comment",
                    json!({"group_id": group_id, "msg_key": key}).to_string(),
                ),
                ("extra", json!({"msg_keys": []}).to_string()),
            ],
            false,
        )
    }

    pub fn settings(&self) -> Result<Vec<MessagePreference>, RequestError> {
        decode_settings(&self.link_settings()?)
    }

    pub fn set_setting(&self, preference: MessagePreference) -> Result<(), RequestError> {
        let (field, value) =
            encode_setting(preference).ok_or_else(|| unavailable("无法更改这项消息设置。"))?;
        self.post(
            VC,
            &format!("{LINK_SETTINGS}/set"),
            web_fields().chain([(field, value.to_string())]),
            false,
        )
    }

    pub fn keywords(&self) -> Result<MessageKeywords, RequestError> {
        let wire: WireKeywords =
            self.get(VC, &format!("{FILTER_PATH}/get_block_words"), [], false)?;
        Ok(wire.into())
    }

    pub fn add_keyword(&self, keyword: &str) -> Result<(), RequestError> {
        self.update_keyword("add_block_word", keyword)
    }

    pub fn delete_keyword(&self, keyword: &str) -> Result<(), RequestError> {
        self.update_keyword("del_block_word", keyword)
    }

    fn update_keyword(&self, path: &str, keyword: &str) -> Result<(), RequestError> {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return Err(unavailable("请输入消息屏蔽词。"));
        }
        let csrf = self.csrf()?.to_owned();
        self.post_json(
            VC,
            &format!("{FILTER_PATH}/{path}"),
            [("csrf", csrf)],
            json!({"content": keyword}),
        )
    }

    pub(super) fn link_settings(&self) -> Result<Value, RequestError> {
        self.get(
            VC,
            &format!("{LINK_SETTINGS}/get"),
            web_fields().chain([
                ("msg_notify", "1".into()),
                ("show_unfollowed_msg", "1".into()),
            ]),
            false,
        )
    }
}

fn decode_settings(wire: &Value) -> Result<Vec<MessagePreference>, RequestError> {
    let fields = wire
        .as_object()
        .ok_or_else(|| RequestError::InvalidResponse("无法读取账号消息设置。".into()))?;
    MESSAGES
        .iter()
        .filter_map(|&(setting, field)| {
            let value = fields.get(field).filter(|value| !value.is_null())?;
            Some(setting.decode(value).ok_or_else(|| {
                RequestError::InvalidResponse(format!("无法读取账号消息设置字段 {field}。"))
            }))
        })
        .collect()
}

fn encode_setting(preference: MessagePreference) -> Option<(&'static str, u64)> {
    MESSAGES
        .iter()
        .find_map(|&(setting, field)| setting.encode(preference).map(|value| (field, value)))
}

fn require_direct(id: ConversationId) -> Result<(), RequestError> {
    if id.is_direct() {
        Ok(())
    } else {
        Err(unavailable("这项设置仅适用于单人私信。"))
    }
}

fn report_code(value: ReportReason) -> u8 {
    match value {
        ReportReason::Explicit => 1,
        ReportReason::Political => 2,
        ReportReason::Illegal => 3,
        ReportReason::Spam => 4,
        ReportReason::Harassment => 5,
        ReportReason::Fraud => 6,
        ReportReason::Other => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_limits_use_the_response_when_present() {
        let wire = serde_json::from_value::<WireKeywords>(json!({
            "words": [{"content": "first"}],
            "max_word_length": 10,
            "max_words_size": 100,
        }))
        .unwrap();
        let keywords = MessageKeywords::from(wire);

        assert_eq!(keywords.words, ["first"]);
        assert_eq!((keywords.max_length, keywords.max_count), (10, 100));
    }

    #[test]
    fn missing_keyword_limits_use_the_web_defaults() {
        for response in [
            json!({}),
            json!({"max_word_length": null, "max_words_size": null}),
            json!({"max_word_length": 0, "max_words_size": 0}),
        ] {
            let keywords =
                MessageKeywords::from(serde_json::from_value::<WireKeywords>(response).unwrap());
            assert_eq!((keywords.max_length, keywords.max_count), (20, 200));
        }
    }

    #[test]
    fn message_settings_load_with_like_alerts_disabled() {
        for (value, enabled) in [(5, false), (0, true)] {
            let likes = MessagePreference::Toggle(MessageToggle::LikeAlerts, enabled);
            let preferences =
                decode_settings(&json!({"set_comment": 1, "set_like": value})).unwrap();
            assert_eq!(
                preferences,
                [
                    MessagePreference::Audience(
                        MessageAudienceSetting::Reply,
                        MessageAudience::Followed
                    ),
                    likes,
                ]
            );
            assert_eq!(encode_setting(likes), Some(("set_like", value)));
        }
    }
}
