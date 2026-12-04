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
}

#[derive(Clone, Debug)]
pub struct MessageSetting {
    pub title: String,
    pub description: String,
    pub preference: MessagePreference,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessagePreference {
    Toggle(MessageToggle, bool),
    Audience(MessageAudienceSetting, MessageAudience),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageToggle {
    PrivateAlerts,
    InterceptSuspicious,
    ReceiveGroup,
    FoldGroup,
    ReceiveUnfollowed,
    FoldUnfollowed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAudienceSetting {
    Reply,
    Mention,
    Like,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAudience {
    Everyone,
    Followed,
    Nobody,
}
