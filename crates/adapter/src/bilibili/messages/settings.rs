use app_core::messages::MessagesSession;
use app_core::messages::{
    ChatSettings, MessageAudience, MessageAudienceSetting, MessagePreference, MessageSetting,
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

const AUDIENCES: [(u64, MessageAudience); 3] = [
    (0, MessageAudience::Everyone),
    (1, MessageAudience::Followed),
    (2, MessageAudience::Nobody),
];

#[derive(Clone, Copy)]
enum WireSetting {
    Toggle(MessageToggle, u64),
    Audience(MessageAudienceSetting),
}

impl WireSetting {
    fn decode(self, value: &Value) -> Option<MessagePreference> {
        let number = number(value);
        match self {
            Self::Toggle(key, off) => {
                let enabled = match number {
                    Some(1) => true,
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
            (Self::Toggle(key, off), MessagePreference::Toggle(setting, enabled))
                if key == setting =>
            {
                Some(if enabled { 1 } else { off })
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

const MESSAGES: [(WireSetting, &str, &str, &str); 9] = [
    (
        WireSetting::Toggle(MessageToggle::PrivateAlerts, 3),
        "msg_notify",
        "私信提醒",
        "设置私信未读消息的提醒方式",
    ),
    (
        WireSetting::Audience(MessageAudienceSetting::Reply),
        "set_comment",
        "回复我的消息提醒",
        "接收谁的评论消息提醒",
    ),
    (
        WireSetting::Audience(MessageAudienceSetting::Mention),
        "set_at",
        "@我的消息提醒",
        "接收谁的提及消息提醒",
    ),
    (
        WireSetting::Audience(MessageAudienceSetting::Like),
        "set_like",
        "收到的赞提醒",
        "接收谁的点赞消息提醒",
    ),
    (
        WireSetting::Toggle(MessageToggle::InterceptSuspicious, 0),
        "ai_intercept",
        "疑似不良消息拦截",
        "将疑似不良消息移至单独的列表",
    ),
    (
        WireSetting::Toggle(MessageToggle::ReceiveGroup, 0),
        "should_receive_group",
        "接收应援团消息",
        "接收已加入的应援团的消息",
    ),
    (
        WireSetting::Toggle(MessageToggle::FoldGroup, 0),
        "is_group_fold",
        "收起应援团消息",
        "将应援团消息折叠到我的应援团",
    ),
    (
        WireSetting::Toggle(MessageToggle::ReceiveUnfollowed, 0),
        "receive_unfollow_msg",
        "接收未关注人消息",
        "允许未关注的用户发送私信",
    ),
    (
        WireSetting::Toggle(MessageToggle::FoldUnfollowed, 0),
        "show_unfollowed_msg",
        "折叠未关注人消息",
        "在单独的分组中查看未关注人消息",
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

    pub fn settings(&self) -> Result<Vec<MessageSetting>, RequestError> {
        let wire = self.link_settings()?;
        let fields = wire
            .as_object()
            .ok_or_else(|| RequestError::InvalidResponse("无法读取账号消息设置。".into()))?;
        MESSAGES
            .iter()
            .filter_map(|&(setting, field, title, description)| {
                let value = fields.get(field).filter(|value| !value.is_null())?;
                Some(
                    setting
                        .decode(value)
                        .map(|preference| MessageSetting {
                            title: title.into(),
                            description: description.into(),
                            preference,
                        })
                        .ok_or_else(|| {
                            RequestError::InvalidResponse(format!("无法读取「{title}」的当前值。"))
                        }),
                )
            })
            .collect()
    }

    pub fn set_setting(&self, preference: MessagePreference) -> Result<(), RequestError> {
        let (field, value) = MESSAGES
            .iter()
            .find_map(|&(setting, field, _, _)| {
                setting.encode(preference).map(|value| (field, value))
            })
            .ok_or_else(|| unavailable("无法更改这项消息设置。"))?;
        self.post(
            VC,
            &format!("{LINK_SETTINGS}/set"),
            web_fields().chain([(field, value.to_string())]),
            false,
        )
    }

    pub fn keywords(&self) -> Result<Vec<String>, RequestError> {
        #[derive(Deserialize)]
        struct Keyword {
            content: String,
        }
        #[derive(Deserialize)]
        struct Keywords {
            words: Option<Vec<Keyword>>,
        }
        let list: Keywords = self.get(VC, &format!("{FILTER_PATH}/get_block_words"), [], false)?;
        Ok(list
            .words
            .unwrap_or_default()
            .into_iter()
            .map(|word| word.content)
            .collect())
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
        let csrf = self.csrf()?;
        self.post_json(
            VC,
            &format!("{FILTER_PATH}/{path}"),
            [],
            json!({"content": keyword, "csrf": csrf}),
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
