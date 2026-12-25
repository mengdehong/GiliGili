use std::{collections::BTreeMap, num::NonZeroU64};

use serde::{Deserialize, Deserializer, Serialize};
use url::Url;

use crate::{RequestError, links::Bvid};

mod connection;
mod playback;

pub use connection::{Attempt, Connection, ConnectionError, LOOKUP_TIMEOUT};
pub use playback::{Clip, Clips, Effect, SegmentRun};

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

    pub fn policy(self, policies: &BTreeMap<Self, Policy>) -> Policy {
        policies.get(&self).copied().unwrap_or_else(|| match self {
            Self::PoiHighlight => Policy::ShowOnly,
            _ => Policy::default(),
        })
    }

    pub fn policies(self) -> &'static [Policy] {
        match self.actions() {
            [Action::Full] | [Action::Poi] => &[Policy::ShowOnly, Policy::Disabled],
            _ => &Policy::ALL,
        }
    }

    pub fn visible_policy(self, policy: Policy) -> Policy {
        if self.policies().contains(&policy) {
            policy
        } else {
            Policy::ShowOnly
        }
    }

    pub fn policy_label(self, policy: Policy) -> &'static str {
        match self.actions() {
            [action] => policy.action_label(*action),
            _ => policy.community_label(),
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
    pub fn action_label(self, action: Action) -> &'static str {
        match (action, self) {
            (_, Self::Disabled) => "关闭",
            (Action::Poi | Action::Full, _) => "仅标记",
            (Action::Mute, Self::AlwaysSkip) => "总是静音",
            (Action::Mute, Self::SkipOnce) => "静音一次",
            (Action::Mute, Self::Manual) => "手动静音",
            _ => self.community_label(),
        }
    }

    fn community_label(self) -> &'static str {
        match self {
            Self::ShowOnly => "仅标记",
            Self::Disabled => "关闭",
            _ => self.label(),
        }
    }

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
    #[serde(deserialize_with = "deserialize_server")]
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
            server: String::new(),
            user_id: String::new(),
            min_duration: 0.,
            categories: BTreeMap::new(),
            opening: Policy::default(),
            ending: Policy::default(),
        }
    }
}

impl Preferences {
    pub const DEFAULT_SERVER: &'static str = "https://bsb.prts.cc";

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled && !self.enabled && self.server.trim().is_empty() {
            self.server = Self::DEFAULT_SERVER.to_owned();
        }
        self.enabled = enabled;
    }

    pub fn configured_server(&self) -> Option<Url> {
        server_url(&self.server).ok()
    }

    pub fn for_category(&self, category: Category) -> Policy {
        category.policy(&self.categories)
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

pub fn deserialize_server<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let server = String::deserialize(deserializer)?;
    if server_url(&server).is_ok_and(|url| {
        matches!(url.host_str(), Some("bsbsb.top" | "www.bsbsb.top"))
            && url.port().is_none()
            && url.path() == "/"
    }) {
        Ok(String::new())
    } else {
        Ok(server)
    }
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
        server: &Url,
        bvid: &Bvid,
        cid: NonZeroU64,
        refresh: bool,
    ) -> Result<Vec<CommunitySegment>, ConnectionError>;

    fn probe_server(&self, server: &Url) -> Result<(), ConnectionError>;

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

#[cfg(test)]
mod tests {
    use serde::{
        Deserialize,
        de::value::{Error, MapDeserializer},
    };

    use super::{Category, PgcKind, Policy, Preferences};

    fn stored_preferences<'de>(fields: impl IntoIterator<Item = (&'de str, &'de str)>) -> Preferences {
        Preferences::deserialize(MapDeserializer::<_, Error>::new(fields.into_iter())).unwrap()
    }

    #[test]
    fn new_preferences_and_missing_server_are_unconfigured() {
        for preferences in [Preferences::default(), stored_preferences([])] {
            assert_eq!(preferences.server, "");
            assert!(preferences.configured_server().is_none());
        }
    }

    #[test]
    fn enabling_community_segments_configures_an_empty_server() {
        for mut prefs in [
            Preferences::default(),
            stored_preferences([("server", "  ")]),
            stored_preferences([("server", "https://bsbsb.top")]),
        ] {
            assert!(!prefs.enabled);
            prefs.set_enabled(true);
            assert!(prefs.enabled);
            assert_eq!(prefs.server, Preferences::DEFAULT_SERVER);
            assert!(prefs.configured_server().is_some());
            prefs.set_enabled(false);
            assert!(!prefs.enabled);
            assert_eq!(prefs.server, Preferences::DEFAULT_SERVER);
        }
    }

    #[test]
    fn toggling_community_segments_preserves_a_custom_server() {
        let server = "https://custom.example/sponsorblock";
        let mut prefs = stored_preferences([("server", server)]);
        for enabled in [true, false, true] {
            prefs.set_enabled(enabled);
            assert_eq!(prefs.server, server);
        }
    }

    #[test]
    fn stored_legacy_server_migrates_and_preserves_user_id() {
        let user_id = "existing-sponsorblock-user-id-1234";
        for server in [
            "https://bsbsb.top",
            "https://www.bsbsb.top/",
            "  HTTPS://BSBSB.TOP:443/  ",
        ] {
            let preferences = stored_preferences([("server", server), ("user_id", user_id)]);
            assert_eq!(preferences.server, "", "{server}");
            assert_eq!(preferences.user_id, user_id, "{server}");
        }
    }

    #[test]
    fn stored_custom_server_is_unchanged() {
        for server in [
            "",
            "https://bsb.prts.cc",
            "  https://custom.example/  ",
            "https://bsbsb.top.example.org/",
            "https://bsbsb.top/sponsorblock",
            "https://www.bsbsb.top:8443/",
            "http://bsbsb.top/",
            "https://user@bsbsb.top/",
            "https://bsbsb.top/?key=value",
            "https://bsbsb.top/#fragment",
        ] {
            assert_eq!(stored_preferences([("server", server)]).server, server);
        }
    }

    #[test]
    fn configured_server_uses_only_valid_saved_addresses() {
        let preferences = stored_preferences([("server", " https://bsb.prts.cc/sponsorblock ")]);
        assert_eq!(
            preferences.configured_server().unwrap().as_str(),
            "https://bsb.prts.cc/sponsorblock",
        );
        for server in ["", "not a URL", "http://bsb.prts.cc", "https://user@bsb.prts.cc"] {
            assert!(stored_preferences([("server", server)]).configured_server().is_none());
        }
    }

    #[test]
    fn poi_highlights_default_to_show_only() {
        assert_eq!(Preferences::default().for_category(Category::PoiHighlight), Policy::ShowOnly,);
    }

    #[test]
    fn marker_only_categories_preserve_existing_preferences_without_offering_skips() {
        for category in [Category::ExclusiveAccess, Category::PoiHighlight] {
            assert_eq!(category.policies(), &[Policy::ShowOnly, Policy::Disabled]);
            assert_eq!(category.visible_policy(Policy::Manual), Policy::ShowOnly);
            assert_eq!(category.visible_policy(Policy::Disabled), Policy::Disabled);
        }
        assert_eq!(Category::Jumpscare.policy_label(Policy::Manual), "手动静音");
        assert_eq!(Category::Sponsor.policies(), Policy::ALL);
    }

    #[test]
    fn explicit_poi_highlight_policies_take_precedence() {
        let mut preferences = Preferences::default();
        for policy in Policy::ALL {
            preferences.categories.insert(Category::PoiHighlight, policy);
            assert_eq!(preferences.for_category(Category::PoiHighlight), policy);
        }
    }

    #[test]
    fn other_categories_and_pgc_segments_default_to_skip_once() {
        let preferences = Preferences::default();
        for category in Category::ALL {
            if category != Category::PoiHighlight {
                assert_eq!(preferences.for_category(category), Policy::SkipOnce, "{category:?}",);
            }
        }
        for kind in [PgcKind::Opening, PgcKind::Ending] {
            assert_eq!(preferences.for_pgc(kind), Policy::SkipOnce, "{kind:?}");
        }
    }
}
