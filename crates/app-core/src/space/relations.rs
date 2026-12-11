use std::{collections::BTreeSet, num::NonZeroU64};

use crate::{RequestError, space::SpaceSession};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowOrder {
    #[default]
    Recent,
    Frequent,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct GroupId(pub i64);

impl GroupId {
    pub const DEFAULT: Self = Self(0);
    pub const SPECIAL: Self = Self(-10);

    pub fn is_custom(self) -> bool {
        !matches!(self.0, 0 | -10 | -2)
    }
}

#[derive(Debug)]
pub struct FollowGroup {
    pub id: GroupId,
    pub name: String,
    pub count: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowState {
    #[default]
    None,
    Quiet,
    Following,
    Mutual,
    Blocked,
}

#[derive(Clone, Debug, Default)]
pub struct Relationship {
    pub state: FollowState,
    pub special: bool,
    pub followed_at: Option<i64>,
    pub groups: Vec<GroupId>,
}

impl Relationship {
    pub fn follows(&self) -> bool {
        matches!(self.state, FollowState::Quiet | FollowState::Following | FollowState::Mutual)
    }

    pub fn blocked(&self) -> bool {
        self.state == FollowState::Blocked
    }

    pub fn special(&self) -> bool {
        self.special
    }

    pub fn groups(&self) -> &[GroupId] {
        &self.groups
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelationList {
    Following {
        uid: NonZeroU64,
        order: FollowOrder,
    },
    Fans(NonZeroU64),
    MutualFans(NonZeroU64),
    QuietFollowing(NonZeroU64),
    Mutual(NonZeroU64),
    Blacklist,
    Group {
        owner: NonZeroU64,
        group: GroupId,
        order: FollowOrder,
    },
    SearchFollowing {
        owner: NonZeroU64,
        name: String,
    },
}

#[derive(Clone, Debug)]
pub struct RelationUser {
    pub uid: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
    pub signature: Option<String>,
    pub relationship: Relationship,
    pub live: bool,
}

#[derive(Debug)]
pub struct RelationPage {
    pub users: Vec<RelationUser>,
    pub has_more: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationshipChange {
    Follow,
    Unfollow,
    Block,
    Unblock,
    RemoveFan,
}

#[derive(Clone, Debug)]
pub enum ConnectionEdit {
    Relationship(RelationshipChange),
    Special(bool),
    AssignGroups(BTreeSet<GroupId>),
}

impl ConnectionEdit {
    pub fn apply(
        &self,
        session: &dyn SpaceSession,
        owner: NonZeroU64,
        targets: BTreeSet<NonZeroU64>,
    ) -> Vec<(NonZeroU64, Result<(), RequestError>)> {
        targets
            .into_iter()
            .map(|uid| {
                let edit = match self {
                    Self::Relationship(change) => RelationEdit::Relationship(uid, *change),
                    Self::Special(enable) => RelationEdit::Special(uid, *enable),
                    Self::AssignGroups(groups) => RelationEdit::AssignGroups(uid, groups.clone()),
                };
                (uid, session.edit_relations(owner, edit))
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub enum RelationEdit {
    Relationship(NonZeroU64, RelationshipChange),
    Special(NonZeroU64, bool),
    CreateGroup(String),
    RenameGroup(GroupId, String),
    DeleteGroup(GroupId),
    SortGroups(Vec<GroupId>),
    AssignGroups(NonZeroU64, BTreeSet<GroupId>),
    Report {
        target: NonZeroU64,
        content: BTreeSet<ReportContent>,
        reason: Option<ReportReason>,
    },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ReportContent {
    Avatar,
    Name,
    Signature,
}

impl ReportContent {
    pub const ALL: [Self; 3] = [Self::Avatar, Self::Name, Self::Signature];

    pub fn label(self) -> &'static str {
        match self {
            Self::Avatar => "头像违规",
            Self::Name => "昵称违规",
            Self::Signature => "签名违规",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReportReason {
    Explicit,
    Misinformation,
    Prohibited,
    Harassment,
    Fraud,
    UnauthorizedLinks,
}

impl ReportReason {
    pub const ALL: [Self; 6] = [
        Self::Explicit,
        Self::Misinformation,
        Self::Prohibited,
        Self::Harassment,
        Self::Fraud,
        Self::UnauthorizedLinks,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Explicit => "色情低俗",
            Self::Misinformation => "不实信息",
            Self::Prohibited => "违禁",
            Self::Harassment => "人身攻击",
            Self::Fraud => "赌博诈骗",
            Self::UnauthorizedLinks => "违规引流外链",
        }
    }
}
