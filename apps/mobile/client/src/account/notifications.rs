use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    messages::{
        KeywordInputError, MessageAudienceSetting, MessageKeywords, MessagePreference,
        MessageToggle, MessagesClient,
    },
};
use std::num::NonZeroU64;
use ui_model::messages::{audience, toggle};

pub enum Section {
    Inbox,
    Keywords,
}

pub enum Edit {
    Set(MessagePreference),
    Add(String),
    Delete(String),
}

pub enum Options {
    Inbox(Vec<MessagePreference>),
    Keywords(MessageKeywords),
}

pub struct Snapshot {
    owner: NonZeroU64,
    pub options: Options,
}

fn session(app: &Application) -> Result<MessagesClient, RequestError> {
    app.selected_messages_client()?
        .ok_or_else(|| RequestError::SignIn("请登录主账号".into()))
}

pub fn read(app: &Application, section: Section) -> Result<Snapshot, RequestError> {
    let client = session(app)?;
    let owner = client.owner();
    let options = match section {
        Section::Inbox => Options::Inbox(client.settings()?),
        Section::Keywords => Options::Keywords(client.keywords()?),
    };
    app.verify_reader(Purpose::Main, Identity::Saved(owner))?;
    Ok(Snapshot { owner, options })
}

impl Snapshot {
    pub fn toggle(&self, key: MessageToggle) -> Option<bool> {
        match &self.options {
            Options::Inbox(items) => toggle(items, key),
            _ => None,
        }
    }

    pub fn audience(
        &self,
        key: MessageAudienceSetting,
    ) -> Option<app_core::messages::MessageAudience> {
        match &self.options {
            Options::Inbox(items) => audience(items, key),
            _ => None,
        }
    }

    pub fn keywords(&self) -> Option<&MessageKeywords> {
        match &self.options {
            Options::Keywords(words) => Some(words),
            _ => None,
        }
    }

    pub fn add(&self, text: &str) -> Result<Edit, String> {
        let words = self.keywords().ok_or("请重新加载屏蔽词")?;
        let value = words.candidate(text).map_err(|error| match error {
            KeywordInputError::Empty => "请输入要屏蔽的内容".into(),
            KeywordInputError::TooMany { max } => format!("最多可设置 {max} 条屏蔽词"),
            KeywordInputError::TooLong { max } => format!("每条屏蔽词最多 {max} 个字符"),
        })?;
        if words.words.iter().any(|word| word == value) {
            return Err("已添加这个屏蔽词".into());
        }
        Ok(Edit::Add(value.into()))
    }

    fn valid(&self, edit: &Edit) -> bool {
        match edit {
            Edit::Set(MessagePreference::Toggle(key, next)) => {
                self.toggle(*key).is_some_and(|old| old != *next)
            }
            Edit::Set(MessagePreference::Audience(key, next)) => {
                self.audience(*key).is_some_and(|old| old != *next)
            }
            Edit::Add(text) => matches!(self.add(text), Ok(Edit::Add(value)) if value == *text),
            Edit::Delete(text) => self
                .keywords()
                .is_some_and(|words| words.words.contains(text)),
        }
    }

    pub fn apply(&self, app: &Application, edit: Edit) -> Result<(), RequestError> {
        let client = session(app)?;
        if client.owner() != self.owner || !self.valid(&edit) {
            return Err(RequestError::Unavailable(
                "消息设置已变化，请刷新后重试".into(),
            ));
        }
        match edit {
            Edit::Set(option) => client.set_setting(option)?,
            Edit::Add(text) => client.add_keyword(&text)?,
            Edit::Delete(text) => client.delete_keyword(&text)?,
        }
        app.verify_reader(Purpose::Main, Identity::Saved(self.owner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_unchanged_and_hidden_fields_are_not_writable() {
        let state = Snapshot {
            owner: NonZeroU64::MIN,
            options: Options::Inbox(vec![
                MessagePreference::Toggle(MessageToggle::ReceiveUnfollowed, false),
                MessagePreference::Toggle(MessageToggle::FoldUnfollowed, true),
            ]),
        };
        let set = |key, on| Edit::Set(MessagePreference::Toggle(key, on));
        assert!(state.valid(&set(MessageToggle::ReceiveUnfollowed, true)));
        assert!(!state.valid(&set(MessageToggle::ReceiveUnfollowed, false)));
        assert!(!state.valid(&set(MessageToggle::FoldUnfollowed, false)));
        assert!(!state.valid(&set(MessageToggle::PrivateAlerts, false)));
        assert_eq!(state.audience(MessageAudienceSetting::Reply), None);
    }

    #[test]
    fn word_edits_respect_server_limits_and_membership() {
        let state = Snapshot {
            owner: NonZeroU64::MIN,
            options: Options::Keywords(MessageKeywords {
                words: vec!["abc".into()],
                max_count: 2,
                max_length: 3,
            }),
        };
        assert!(state.add("  abc ").is_err());
        assert!(state.add("😀😀").is_err());
        assert!(state.valid(&state.add(" 关键词 ").unwrap()));
        assert!(state.valid(&Edit::Delete("abc".into())));
        assert!(!state.valid(&Edit::Delete("old".into())));
    }
}
