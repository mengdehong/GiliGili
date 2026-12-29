pub mod badge;

use std::collections::{BTreeMap, VecDeque};
use app_core::comments::Emote;
use app_core::messages::{
    EmoteSource, MessageAudience, MessageAudienceSetting, MessagePreference, MessageToggle, NoticeKind,
    Notification,
};

pub fn emote_tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(']')
        .filter_map(|part| {
            let token = &part[part.rfind('[')?..];
            (token.ends_with(']') && token.len() > 2).then_some(token)
        })
        .take(96)
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct NoticeEmotes {
    images: BTreeMap<String, Emote>,
    panel_size: Option<usize>,
}

impl NoticeEmotes {
    const EXTRA_LIMIT: usize = 512;

    pub fn images(&self) -> &BTreeMap<String, Emote> {
        &self.images
    }

    pub fn insert(&mut self, source: EmoteSource, emotes: Vec<Emote>) {
        let limit = match source {
            EmoteSource::Panel => {
                self.panel_size = Some(emotes.len());
                emotes.len()
            }
            EmoteSource::Comment(..) => self.remaining(),
        };
        self.images
            .extend(emotes.into_iter().take(limit).map(|e| (e.token.clone(), e)));
    }

    fn remaining(&self) -> usize {
        (self.panel_size.unwrap_or_default() + Self::EXTRA_LIMIT).saturating_sub(self.images.len())
    }
}

#[derive(Default)]
pub struct NoticeEmoteQueue {
    pending: VecDeque<(EmoteSource, Vec<String>)>,
    panel_requested: bool,
    loading: bool,
}

impl NoticeEmoteQueue {
    pub fn push(&mut self, notice: &Notification) {
        if notice.kind == NoticeKind::System {
            return;
        }
        let comment = notice.comment;
        let quote = match notice.kind {
            NoticeKind::Like if notice.content.trim().is_empty() => notice.title.as_str(),
            _ => notice.quoted_reply.as_deref().unwrap_or_default(),
        };
        for (text, source) in [
            (
                notice.content.as_str(),
                comment.map(|c| EmoteSource::Comment(c.subject, c.source)),
            ),
            (
                quote,
                comment.and_then(|c| c.quoted.map(|id| EmoteSource::Comment(c.subject, id))),
            ),
        ] {
            let tokens: Vec<_> = emote_tokens(text).map(str::to_owned).collect();
            if tokens.is_empty() {
                continue;
            }
            if !self.panel_requested {
                self.panel_requested = true;
                self.pending.push_back((EmoteSource::Panel, Vec::new()));
            }
            if let Some(source) = source
                && self.pending.len() < 64
            {
                self.pending.push_back((source, tokens));
            }
        }
    }

    pub fn start(&mut self, known: &NoticeEmotes) -> Option<EmoteSource> {
        if self.loading {
            return None;
        }
        while let Some((source, tokens)) = self.pending.pop_front() {
            let needed = match source {
                EmoteSource::Panel => known.panel_size.is_none(),
                EmoteSource::Comment(..) => {
                    known.remaining() > 0 && tokens.iter().any(|token| !known.images.contains_key(token))
                }
            };
            if needed {
                self.loading = true;
                return Some(source);
            }
        }
        None
    }

    pub fn finish(&mut self) {
        self.loading = false;
    }
}

pub const AUDIENCES: [(MessageAudience, &str); 3] = [
    (MessageAudience::Everyone, "所有人"),
    (MessageAudience::Followed, "关注的人"),
    (MessageAudience::Nobody, "不提醒"),
];

pub const ACCOUNT_SETTINGS: &str = "互动提醒与私信拦截";
pub const INTERACTION_REMINDERS: &str = "互动提醒";
pub const DIRECT_MESSAGES: &str = "私信与拦截";
pub const KEYWORDS: &str = "消息屏蔽词";

pub const PRIVATE_ALERTS: (MessageToggle, &str, &str) = (MessageToggle::PrivateAlerts, "私信提醒", "");
pub const LIKE_ALERTS: (MessageToggle, &str, &str) = (MessageToggle::LikeAlerts, "点赞提醒", "");
pub const AUDIENCE_REMINDERS: [(MessageAudienceSetting, NoticeKind, &str); 2] = [
    (MessageAudienceSetting::Reply, NoticeKind::Reply, "接收谁的评论消息提醒"),
    (MessageAudienceSetting::Mention, NoticeKind::Mention, "接收谁的提及消息提醒"),
];
pub const INBOX_TOGGLES: [(MessageToggle, &str, &str); 5] = [
    (
        MessageToggle::InterceptSuspicious,
        "疑似不良消息拦截",
        "将疑似不良消息移至单独的列表",
    ),
    (MessageToggle::ReceiveGroup, "接收应援团消息", ""),
    (MessageToggle::FoldGroup, "收起应援团消息", "将应援团消息折叠到我的应援团"),
    (MessageToggle::ReceiveUnfollowed, "接收未关注人消息", ""),
    (
        MessageToggle::FoldUnfollowed,
        "折叠未关注人消息",
        "在单独的分组中查看未关注人消息",
    ),
];

pub fn nested_toggle(items: &[MessagePreference], key: MessageToggle) -> Option<bool> {
    let parent = match key {
        MessageToggle::FoldGroup => MessageToggle::ReceiveGroup,
        MessageToggle::FoldUnfollowed => MessageToggle::ReceiveUnfollowed,
        _ => return Some(false),
    };
    items.contains(&MessagePreference::Toggle(parent, true)).then_some(true)
}

pub fn keyword_summary(count: usize) -> String {
    match count {
        0 => "未设置".into(),
        count => format!("{count} 个词"),
    }
}

pub fn inbox_summary(items: &[MessagePreference]) -> String {
    let mut parts = Vec::new();
    for (key, on, off) in [
        (MessageToggle::InterceptSuspicious, "不良拦截", "未开启拦截"),
        (MessageToggle::ReceiveUnfollowed, "允许私信", "拒收未关注人私信"),
    ] {
        if items.contains(&MessagePreference::Toggle(key, true)) {
            parts.push(on);
        } else if items.contains(&MessagePreference::Toggle(key, false)) {
            parts.push(off);
        }
    }
    if parts.is_empty() {
        "查看设置".into()
    } else {
        parts.join(" · ")
    }
}

pub fn toggle(items: &[MessagePreference], key: MessageToggle) -> Option<bool> {
    nested_toggle(items, key)?;
    items.iter().find_map(|item| match item {
        MessagePreference::Toggle(setting, enabled) if *setting == key => Some(*enabled),
        _ => None,
    })
}

pub fn audience(items: &[MessagePreference], key: MessageAudienceSetting) -> Option<MessageAudience> {
    items.iter().find_map(|item| match item {
        MessagePreference::Audience(setting, audience) if *setting == key => Some(*audience),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_controls_require_their_own_enabled_parent() {
        use MessageToggle::*;
        for (parent, child) in [(ReceiveGroup, FoldGroup), (ReceiveUnfollowed, FoldUnfollowed)] {
            assert_eq!(nested_toggle(&[], child), None);
            assert_eq!(nested_toggle(&[MessagePreference::Toggle(parent, false)], child), None);
            assert_eq!(nested_toggle(&[MessagePreference::Toggle(parent, true)], child), Some(true));
            assert_eq!(nested_toggle(&[], parent), Some(false));
        }
    }

    #[test]
    fn cloud_entries_describe_saved_options_and_empty_keywords() {
        assert_eq!(keyword_summary(0), "未设置");
        assert_eq!(keyword_summary(3), "3 个词");
        assert_eq!(inbox_summary(&[]), "查看设置");
        assert_eq!(
            inbox_summary(&[
                MessagePreference::Toggle(MessageToggle::ReceiveUnfollowed, true),
                MessagePreference::Toggle(MessageToggle::InterceptSuspicious, true),
            ]),
            "不良拦截 · 允许私信"
        );
    }

    #[test]
    fn inbox_summary_does_not_infer_missing_settings() {
        assert_eq!(
            inbox_summary(&[MessagePreference::Toggle(MessageToggle::ReceiveUnfollowed, true)]),
            "允许私信"
        );
        assert_eq!(
            inbox_summary(&[MessagePreference::Toggle(MessageToggle::InterceptSuspicious, false)]),
            "未开启拦截"
        );
    }
}
