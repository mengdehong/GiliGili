use app_core::messages::{NoticeKind, UnreadCounts};

use super::MessagePrefs;

#[derive(Clone, Copy)]
pub(crate) enum BadgeSource {
    Private,
    Notice(NoticeKind),
}

impl BadgeSource {
    pub(crate) const ALL: [Self; 5] = [
        Self::Private,
        Self::Notice(NoticeKind::Reply),
        Self::Notice(NoticeKind::Mention),
        Self::Notice(NoticeKind::Like),
        Self::Notice(NoticeKind::System),
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Private => "私信",
            Self::Notice(kind) => kind.label(),
        }
    }

    pub(crate) fn flag(self, prefs: &mut MessagePrefs) -> &mut bool {
        match self {
            Self::Private => &mut prefs.private,
            Self::Notice(NoticeKind::Reply) => &mut prefs.reply,
            Self::Notice(NoticeKind::Mention) => &mut prefs.mention,
            Self::Notice(NoticeKind::Like) => &mut prefs.like,
            Self::Notice(NoticeKind::System) => &mut prefs.system,
        }
    }

    fn count(self, counts: &UnreadCounts) -> u64 {
        match self {
            Self::Private => counts.conversations,
            Self::Notice(kind) => counts.for_notice(kind),
        }
    }
}

pub(super) fn shown_count(counts: &UnreadCounts, mut prefs: MessagePrefs) -> u64 {
    BadgeSource::ALL
        .into_iter()
        .filter_map(|source| {
            let visible =
                !(matches!(source, BadgeSource::Notice(NoticeKind::Like)) && prefs.hide_likes);
            (visible && *source.flag(&mut prefs)).then(|| source.count(counts))
        })
        .fold(0, u64::saturating_add)
}
