use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    ConversationId, Flag, Message, MessagesClient, RequestError, VC, number, unavailable,
    web_fields,
};
use crate::bilibili::space::relations::{RelationEdit, RelationshipChange};

const LINK_SETTINGS: &str = "/link_setting/v1/link_setting";
const FILTER_PATH: &str = "/x/im/link_setting";

#[derive(Clone, Copy, Debug)]
pub struct ChatSettings {
    pub push: Option<bool>,
    pub muted: bool,
    pub pinned: bool,
    pub blocked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportReason {
    Explicit,
    Political,
    Illegal,
    Spam,
    Harassment,
    Fraud,
    Other,
}

impl ReportReason {
    pub const ALL: [Self; 7] = [
        Self::Explicit,
        Self::Political,
        Self::Illegal,
        Self::Spam,
        Self::Harassment,
        Self::Fraud,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Explicit => "色情低俗",
            Self::Political => "政治敏感",
            Self::Illegal => "违法有害",
            Self::Spam => "广告骚扰",
            Self::Harassment => "人身攻击",
            Self::Fraud => "诈骗",
            Self::Other => "其他问题",
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Explicit => 1,
            Self::Political => 2,
            Self::Illegal => 3,
            Self::Spam => 4,
            Self::Harassment => 5,
            Self::Fraud => 6,
            Self::Other => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MessageSetting {
    pub title: String,
    pub description: String,
    pub options: Vec<SettingOption>,
    field: &'static str,
}

#[derive(Clone, Debug)]
pub struct SettingOption {
    pub label: String,
    pub selected: bool,
    field: &'static str,
    value: u64,
}

const PEOPLE: [(u64, &str); 3] = [(0, "所有人"), (1, "关注的人"), (2, "不提醒")];
const SWITCH: [(u64, &str); 2] = [(1, "开启"), (0, "关闭")];
const NOTIFY: [(u64, &str); 2] = [(1, "开启"), (3, "关闭")];
const MESSAGES: [(&str, &str, &str, &[(u64, &str)]); 9] = [
    (
        "msg_notify",
        "私信提醒",
        "设置私信未读消息的提醒方式",
        &NOTIFY,
    ),
    (
        "set_comment",
        "回复我的消息提醒",
        "接收谁的评论消息提醒",
        &PEOPLE,
    ),
    ("set_at", "@我的消息提醒", "接收谁的提及消息提醒", &PEOPLE),
    ("set_like", "收到的赞提醒", "接收谁的点赞消息提醒", &PEOPLE),
    (
        "ai_intercept",
        "疑似不良消息拦截",
        "将疑似不良消息移至单独的列表",
        &SWITCH,
    ),
    (
        "should_receive_group",
        "接收应援团消息",
        "接收已加入的应援团的消息",
        &SWITCH,
    ),
    (
        "is_group_fold",
        "收起应援团消息",
        "将应援团消息折叠到我的应援团",
        &SWITCH,
    ),
    (
        "receive_unfollow_msg",
        "接收未关注人消息",
        "允许未关注的用户发送私信",
        &SWITCH,
    ),
    (
        "show_unfollowed_msg",
        "折叠未关注人消息",
        "在单独的分组中查看未关注人消息",
        &SWITCH,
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
                ("reason_type", reason.code().to_string()),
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
        Ok(MESSAGES
            .iter()
            .filter_map(|&(field, title, description, options)| {
                let selected =
                    number(&wire[field]).or_else(|| wire[field].as_bool().map(u64::from))?;
                Some(MessageSetting {
                    title: title.into(),
                    description: description.into(),
                    field,
                    options: options
                        .iter()
                        .map(|&(value, label)| SettingOption {
                            label: label.into(),
                            selected: selected == value,
                            field,
                            value,
                        })
                        .collect(),
                })
            })
            .collect())
    }

    pub fn set_setting(
        &self,
        setting: &MessageSetting,
        option: &SettingOption,
    ) -> Result<(), RequestError> {
        if setting.field != option.field
            || !setting
                .options
                .iter()
                .any(|item| item.value == option.value)
        {
            return Err(unavailable("这个选项不属于该消息设置。"));
        }
        self.post(
            VC,
            &format!("{LINK_SETTINGS}/set"),
            web_fields().chain([(setting.field, option.value.to_string())]),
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
