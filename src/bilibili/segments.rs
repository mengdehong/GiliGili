use std::{collections::BTreeMap, num::NonZeroU64};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::http::header;
use url::Url;

use crate::bilibili::network::{HttpError, ResponseRead};
use super::{Api, RequestError, links::Bvid};

const DEFAULT_SERVER: &str = "https://bsbsb.top";
const CLIENT: &str = concat!("GiliGili/", env!("CARGO_PKG_VERSION"));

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
    pub fn from_wire(kind: &str) -> Option<Self> {
        match kind {
            "CLIP_TYPE_OP" => Some(Self::Opening),
            "CLIP_TYPE_ED" => Some(Self::Ending),
            _ => None,
        }
    }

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

fn endpoint(server: &str, route: &str) -> Result<Url, RequestError> {
    let mut url = server_url(server).map_err(|error| RequestError::Unavailable(error.into()))?;
    url.path_segments_mut()
        .expect("HTTPS URL can be a base")
        .pop_if_empty()
        .extend(["api", route]);
    Ok(url)
}

impl Api {
    pub fn community_segments(
        &self,
        server: &str,
        bvid: &Bvid,
        cid: NonZeroU64,
        refresh: bool,
    ) -> Result<Vec<CommunitySegment>, RequestError> {
        let categories = serde_json::to_string(&Category::ALL).expect("serialize categories");
        let request = self
            .transport
            .get(endpoint(server, "skipSegments")?.as_str())
            .header(header::ACCEPT, "application/json")
            .header("origin", "GiliGili")
            .header("x-ext-version", env!("CARGO_PKG_VERSION"))
            .query("videoID", bvid.as_str())
            .query("cid", cid.to_string())
            .query("categories", categories);
        let response = if refresh {
            request.header("x-skip-cache", "1").call()
        } else {
            request.call()
        };
        let mut response = match response {
            Ok(response) => response,
            Err(HttpError::StatusCode(404)) => return Ok(Vec::new()),
            Err(error) => return Err(request_error(error)),
        };
        let entries: Vec<Value> = response.read_json().map_err(request_error)?;
        decode_segments(entries, cid)
    }

    pub(super) fn default_community_segments(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
    ) -> Result<Vec<CommunitySegment>, RequestError> {
        self.community_segments(DEFAULT_SERVER, bvid, cid, false)
    }

    pub fn vote_segment(
        &self,
        server: &str,
        user_id: &str,
        uuid: &str,
        vote: Vote,
    ) -> Result<(), RequestError> {
        check_user_id(user_id)?;
        let request = self
            .transport
            .post(endpoint(server, "voteOnSponsorTime")?.as_str())
            .header("origin", "GiliGili")
            .header("x-ext-version", env!("CARGO_PKG_VERSION"))
            .query("UUID", uuid)
            .query("userID", user_id);
        let request = match vote {
            Vote::Up => request.query("type", "1"),
            Vote::Down => request.query("type", "0"),
            Vote::Category(category) => {
                let value = serde_json::to_value(category).expect("serialize category");
                request.query("category", value.as_str().expect("category name"))
            }
        };
        check_write_status(
            request
                .call()
                .map_err(request_error)?
                .status()
                .as_u16(),
        )
    }

    pub fn submit_segments(
        &self,
        server: &str,
        user_id: &str,
        bvid: &Bvid,
        cid: NonZeroU64,
        duration: f64,
        segments: &[SegmentSpec],
    ) -> Result<(), RequestError> {
        check_user_id(user_id)?;
        if !duration.is_finite()
            || duration <= 0.
            || segments.is_empty()
            || segments
                .iter()
                .any(|segment| segment.behavior().times(0.)[1] > duration)
        {
            return Err(RequestError::Unavailable("请检查片段时间。".into()));
        }
        #[derive(Serialize)]
        struct Submission {
            segment: [f64; 2],
            category: Category,
            #[serde(rename = "actionType")]
            action: Action,
        }
        let segments = segments
            .iter()
            .map(|spec| Submission {
                segment: spec.behavior.times(0.),
                category: spec.category,
                action: spec.behavior.action(),
            })
            .collect::<Vec<_>>();
        let response = self
            .transport
            .post(endpoint(server, "skipSegments")?.as_str())
            .header("origin", "GiliGili")
            .header("x-ext-version", env!("CARGO_PKG_VERSION"))
            .send_json(serde_json::json!({
                "videoID": bvid.as_str(),
                "cid": cid.to_string(),
                "userID": user_id,
                "userAgent": CLIENT,
                "videoDuration": duration,
                "segments": segments,
            }))
            .map_err(request_error)?;
        check_write_status(response.status().as_u16())
    }
}

fn check_user_id(user_id: &str) -> Result<(), RequestError> {
    if !valid_user_id(user_id) {
        return Err(RequestError::Unavailable(
            "请在设置中填写有效的私人用户 ID。".into(),
        ));
    }
    Ok(())
}

fn check_write_status(code: u16) -> Result<(), RequestError> {
    if (200..300).contains(&code) {
        return Ok(());
    }
    Err(request_error(HttpError::StatusCode(code)))
}

#[derive(Deserialize)]
struct WireSegment {
    segment: [f64; 2],
    category: Category,
    #[serde(rename = "actionType")]
    action: Action,
    #[serde(rename = "UUID")]
    uuid: Option<String>,
    cid: String,
    description: Option<String>,
}

fn decode_segments(
    entries: Vec<Value>,
    cid: NonZeroU64,
) -> Result<Vec<CommunitySegment>, RequestError> {
    let mut segments: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| {
            if !entry.is_object() {
                return Some(Err(RequestError::Retryable(
                    "空降助手返回的数据格式有误。".into(),
                )));
            }
            let entry: WireSegment = serde_json::from_value(entry).ok()?;
            if entry.cid.parse() != Ok(cid) {
                return None;
            }
            Some(Ok(CommunitySegment {
                spec: SegmentSpec::new(entry.category, entry.action, entry.segment)?,
                uuid: entry.uuid.filter(|id| !id.trim().is_empty()),
                description: entry
                    .description
                    .filter(|description| !description.trim().is_empty()),
            }))
        })
        .collect::<Result<_, _>>()?;
    segments.sort_by(|left, right| {
        left.spec.behavior.times(0.)[0].total_cmp(&right.spec.behavior.times(0.)[0])
    });
    Ok(segments)
}

fn request_error(error: HttpError) -> RequestError {
    RequestError::Retryable(match error {
        HttpError::StatusCode(403) => "空降助手的审核拒绝了本次请求（HTTP 403）。".into(),
        HttpError::StatusCode(409) => "空降助手已收到相同的片段（HTTP 409）。".into(),
        HttpError::StatusCode(429) => "提交过于频繁，请稍后再试（HTTP 429）。".into(),
        HttpError::StatusCode(code) => format!("空降助手返回 HTTP {code}。"),
        HttpError::Timeout => "请求空降助手超时。".into(),
        HttpError::InvalidResponse => "空降助手返回的数据格式有误。".into(),
        _ => "无法完成对空降助手的请求。".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_server_prefix_and_rejects_addresses_with_credentials() {
        assert_eq!(
            endpoint("https://bsbsb.top/test/", "skipSegments")
                .unwrap()
                .as_str(),
            "https://bsbsb.top/test/api/skipSegments"
        );
        assert!(server_url("https://secret@bsbsb.top").is_err());
        assert!(server_url("http://bsbsb.top").is_err());
    }

    #[test]
    fn decodes_valid_records_and_filters_wrong_parts_and_invalid_combinations() {
        let decoded = decode_segments(vec![
            serde_json::json!({"cid":"7","UUID":"one","segment":[2.,4.],"category":"jumpscare","actionType":"mute"}),
            serde_json::json!({"cid":"8","UUID":"two","segment":[6.,8.],"category":"sponsor","actionType":"skip"}),
            serde_json::json!({"cid":"7","UUID":"three","segment":[6.,8.],"category":"jumpscare","actionType":"skip"}),
            serde_json::json!({"cid":"7","segment":[0.,0.],"category":"exclusive_access","actionType":"full"}),
            serde_json::json!({"cid":"7","segment":[5.,5.],"category":"poi_highlight","actionType":"poi"}),
        ], NonZeroU64::new(7).unwrap()).unwrap();
        assert_eq!(
            decoded
                .iter()
                .map(|record| record.spec.behavior().action())
                .collect::<Vec<_>>(),
            [Action::Full, Action::Mute, Action::Poi]
        );
        assert_eq!(decoded[1].uuid.as_deref(), Some("one"));
    }
}
