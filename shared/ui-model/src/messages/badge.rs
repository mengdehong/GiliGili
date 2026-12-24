use app_core::messages::{NoticeKind, UnreadCounts};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct MessagePrefs {
    pub private: bool,
    pub reply: bool,
    pub mention: bool,
    pub like: bool,
    pub system: bool,
    pub notification_preview: bool,
}

impl Default for MessagePrefs {
    fn default() -> Self {
        Self {
            private: true,
            reply: true,
            mention: true,
            like: true,
            system: true,
            notification_preview: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeSource {
    Private,
    Notice(NoticeKind),
}

impl BadgeSource {
    pub const ALL: [Self; 5] = [
        Self::Private,
        Self::Notice(NoticeKind::Reply),
        Self::Notice(NoticeKind::Mention),
        Self::Notice(NoticeKind::Like),
        Self::Notice(NoticeKind::System),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Private => "私信",
            Self::Notice(kind) => kind.label(),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Private => "私信",
            Self::Notice(NoticeKind::Reply) => "回复",
            Self::Notice(NoticeKind::Mention) => "@我",
            Self::Notice(NoticeKind::Like) => "点赞",
            Self::Notice(NoticeKind::System) => "通知",
        }
    }

    pub fn flag(self, prefs: &mut MessagePrefs) -> &mut bool {
        match self {
            Self::Private => &mut prefs.private,
            Self::Notice(NoticeKind::Reply) => &mut prefs.reply,
            Self::Notice(NoticeKind::Mention) => &mut prefs.mention,
            Self::Notice(NoticeKind::Like) => &mut prefs.like,
            Self::Notice(NoticeKind::System) => &mut prefs.system,
        }
    }

    pub fn enabled(self, mut prefs: MessagePrefs) -> bool {
        *self.flag(&mut prefs)
    }

    pub fn shown_count(self, counts: &UnreadCounts, prefs: MessagePrefs) -> u64 {
        if !self.enabled(prefs) {
            return 0;
        }
        match self {
            Self::Private => counts.conversations,
            Self::Notice(kind) => counts.for_notice(kind),
        }
    }
}

impl MessagePrefs {
    pub fn visible(self, counts: UnreadCounts) -> UnreadCounts {
        let count = |kind| BadgeSource::Notice(kind).shown_count(&counts, self);
        UnreadCounts {
            conversations: BadgeSource::Private.shown_count(&counts, self),
            reply: count(NoticeKind::Reply),
            mention: count(NoticeKind::Mention),
            like: count(NoticeKind::Like),
            system: count(NoticeKind::System),
        }
    }
}

pub fn shown_count(counts: &UnreadCounts, prefs: MessagePrefs) -> u64 {
    BadgeSource::ALL
        .into_iter()
        .map(|source| source.shown_count(counts, prefs))
        .fold(0, u64::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_choices_apply_to_tabs_and_total() {
        let likes = BadgeSource::Notice(NoticeKind::Like);
        let counts = UnreadCounts {
            conversations: 3,
            reply: 2,
            like: 5,
            ..Default::default()
        };
        let mut prefs = MessagePrefs::default();
        assert_eq!(likes.shown_count(&counts, prefs), 5);
        assert_eq!(shown_count(&counts, prefs), 10);
        prefs.like = false;
        prefs.private = false;
        assert_eq!(likes.shown_count(&counts, prefs), 0);
        assert_eq!(BadgeSource::Private.shown_count(&counts, prefs), 0);
        assert_eq!(shown_count(&counts, prefs), 2);
        let visible = prefs.visible(counts);
        assert_eq!(visible.reply, 2);
        assert_eq!(visible.conversations, 0);
        assert_eq!(visible.like, 0);
        assert_eq!(counts.like, 5);
    }
}
