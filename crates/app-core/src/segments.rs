use std::{collections::BTreeMap, num::NonZeroU64};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::{RequestError, links::Bvid};

pub const DEFAULT_SERVER: &str = "https://bsbsb.top";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Sponsor,
    Selfpromo,
    ExclusiveAccess,
    Interaction,
    PoiHighlight,
    Intro,
    Outro,
    Preview,
    Padding,
    Filler,
    MusicOfftopic,
    Jumpscare,
}

impl Category {
    pub const ALL: [Self; 12] = [
        Self::Sponsor,
        Self::Selfpromo,
        Self::ExclusiveAccess,
        Self::Interaction,
        Self::PoiHighlight,
        Self::Intro,
        Self::Outro,
        Self::Preview,
        Self::Padding,
        Self::Filler,
        Self::MusicOfftopic,
        Self::Jumpscare,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sponsor => "赞助",
            Self::Selfpromo => "自我推广",
            Self::ExclusiveAccess => "品牌合作",
            Self::Interaction => "三连提醒",
            Self::PoiHighlight => "精彩时刻",
            Self::Intro => "开场动画",
            Self::Outro => "片尾",
            Self::Preview => "回顾概要",
            Self::Padding => "填充内容",
            Self::Filler => "离题闲聊",
            Self::MusicOfftopic => "音乐中的非音乐部分",
            Self::Jumpscare => "惊吓片段",
        }
    }

    pub fn actions(self) -> &'static [Action] {
        use Action::{Full, Mute, Poi, Skip};
        match self {
            Self::Sponsor | Self::Selfpromo => &[Skip, Mute, Full],
            Self::ExclusiveAccess => &[Full],
            Self::Interaction | Self::Intro | Self::Outro | Self::Preview | Self::Filler => {
                &[Skip, Mute]
            }
            Self::Padding | Self::MusicOfftopic => &[Skip],
            Self::PoiHighlight => &[Poi],
            Self::Jumpscare => &[Mute],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Skip,
    Mute,
    Full,
    Poi,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Skip => "跳过",
            Self::Mute => "静音",
            Self::Full => "整段标记",
            Self::Poi => "精彩时刻",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    AlwaysSkip,
    #[default]
    SkipOnce,
    Manual,
    ShowOnly,
    Disabled,
}

impl Policy {
    pub const ALL: [Self; 5] = [
        Self::AlwaysSkip,
        Self::SkipOnce,
        Self::Manual,
        Self::ShowOnly,
        Self::Disabled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::AlwaysSkip => "总是跳过",
            Self::SkipOnce => "跳过一次",
            Self::Manual => "手动跳过",
            Self::ShowOnly => "仅显示",
            Self::Disabled => "禁用",
        }
    }
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub enabled: bool,
    pub server: String,
    pub user_id: String,
    pub min_duration: f64,
    pub categories: BTreeMap<Category, Policy>,
    pub opening: Policy,
    pub ending: Policy,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: false,
            server: DEFAULT_SERVER.into(),
            user_id: String::new(),
            min_duration: 0.,
            categories: BTreeMap::new(),
            opening: Policy::default(),
            ending: Policy::default(),
        }
    }
}

impl Preferences {
    pub fn for_category(&self, category: Category) -> Policy {
        self.categories.get(&category).copied().unwrap_or_default()
    }

    pub fn for_pgc(&self, kind: PgcKind) -> Policy {
        match kind {
            PgcKind::Opening => self.opening,
            PgcKind::Ending => self.ending,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    start: f64,
    end: f64,
}

impl Interval {
    pub fn new(start: f64, end: f64) -> Option<Self> {
        (start.is_finite() && end.is_finite() && start >= 0. && end > start)
            .then_some(Self { start, end })
    }

    pub fn start(self) -> f64 {
        self.start
    }

    pub fn end(self) -> f64 {
        self.end
    }

    pub fn contains(self, position: f64) -> bool {
        self.start <= position && position < self.end
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Behavior {
    Skip(Interval),
    Mute(Interval),
    Full,
    Poi(f64),
}

impl Behavior {
    pub fn action(self) -> Action {
        match self {
            Self::Skip(_) => Action::Skip,
            Self::Mute(_) => Action::Mute,
            Self::Full => Action::Full,
            Self::Poi(_) => Action::Poi,
        }
    }

    pub fn interval(self) -> Option<Interval> {
        match self {
            Self::Skip(interval) | Self::Mute(interval) => Some(interval),
            Self::Full | Self::Poi(_) => None,
        }
    }

    pub fn times(self, duration: f64) -> [f64; 2] {
        match self {
            Self::Skip(interval) | Self::Mute(interval) => [interval.start, interval.end],
            Self::Full => [0., duration],
            Self::Poi(point) => [point, point],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentSpec {
    category: Category,
    behavior: Behavior,
}

impl SegmentSpec {
    pub fn new(category: Category, action: Action, [start, end]: [f64; 2]) -> Option<Self> {
        if !category.actions().contains(&action) {
            return None;
        }
        let behavior = match action {
            Action::Skip => Behavior::Skip(Interval::new(start, end)?),
            Action::Mute => Behavior::Mute(Interval::new(start, end)?),
            Action::Full if start == 0. && end.is_finite() && end >= 0. => Behavior::Full,
            Action::Poi if start.is_finite() && start >= 0. && start == end => Behavior::Poi(start),
            _ => return None,
        };
        Some(Self { category, behavior })
    }

    pub fn category(self) -> Category {
        self.category
    }

    pub fn behavior(self) -> Behavior {
        self.behavior
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommunitySegment {
    pub spec: SegmentSpec,
    pub uuid: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PgcKind {
    Opening,
    Ending,
}

impl PgcKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Opening => "番剧片头",
            Self::Ending => "番剧片尾",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PgcSegment {
    pub kind: PgcKind,
    pub interval: Interval,
}

#[derive(Clone, Copy)]
pub enum Vote {
    Up,
    Down,
    Category(Category),
}

pub fn server_url(server: &str) -> Result<Url, &'static str> {
    let server = Url::parse(server.trim()).map_err(|_| "请输入有效的 HTTPS 服务器地址。")?;
    if server.scheme() != "https"
        || server.host().is_none()
        || !server.username().is_empty()
        || server.password().is_some()
        || server.query().is_some()
        || server.fragment().is_some()
    {
        return Err("请输入不含账号、查询参数或片段的 HTTPS 服务器地址。");
    }
    Ok(server)
}

pub fn valid_user_id(user_id: &str) -> bool {
    user_id.chars().count() >= 30
        && !user_id
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
}

pub trait Segments {
    fn community_segments(
        &self,
        server: &str,
        bvid: &Bvid,
        cid: NonZeroU64,
        refresh: bool,
    ) -> Result<Vec<CommunitySegment>, RequestError>;

    fn vote_segment(
        &self,
        server: &str,
        user_id: &str,
        uuid: &str,
        vote: Vote,
    ) -> Result<(), RequestError>;

    fn submit_segments(
        &self,
        server: &str,
        user_id: &str,
        bvid: &Bvid,
        cid: NonZeroU64,
        duration: f64,
        segments: &[SegmentSpec],
    ) -> Result<(), RequestError>;
}
