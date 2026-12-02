use std::{collections::BTreeSet, num::NonZeroU64, sync::Mutex};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use ureq::http::header;
use url::Url;

use crate::bilibili::network::ResponseRead;
use super::{SPACE, SpaceClient, checked, endpoint_url};
use crate::bilibili::{Envelope, RequestError, cover_url, http_error, links::LinkTarget};

const PAGE_SIZE: u32 = 20;
const DEVICE: &str = r#"{"platform":"web","device":"pc","spmid":"333.1387"}"#;
const SPACE_LOCATION: &str = "333.1387";
static RELATION_WRITE: Mutex<()> = Mutex::new(());

const PROFILE_SCOPE: &str = "只能操作当前主账号的关注关系。";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowOrder {
    #[default]
    Recent,
    Frequent,
}

impl FollowOrder {
    fn query(self) -> &'static str {
        match self {
            Self::Recent => "",
            Self::Frequent => "attention",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(transparent)]
pub struct GroupId(i64);

impl GroupId {
    pub fn is_custom(self) -> bool {
        !matches!(self.0, 0 | -10 | -2)
    }
}

#[derive(Debug, Deserialize)]
pub struct FollowGroup {
    #[serde(rename = "tagid")]
    pub id: GroupId,
    pub name: String,
    pub count: u64,
}

#[derive(Debug, Default, Deserialize)]
pub struct Relationship {
    #[serde(default)]
    attribute: i16,
    #[serde(default)]
    special: u8,
    #[serde(rename = "mtime")]
    pub followed_at: Option<i64>,
    #[serde(rename = "tag")]
    groups: Option<Vec<GroupId>>,
}

impl Relationship {
    pub fn follows(&self) -> bool {
        matches!(self.attribute, 1 | 2 | 6)
    }

    pub fn blocked(&self) -> bool {
        self.attribute == 128
    }

    pub fn special(&self) -> bool {
        self.special == 1
    }

    pub fn groups(&self) -> &[GroupId] {
        self.groups.as_deref().unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelationList {
    Following {
        uid: NonZeroU64,
        order: FollowOrder,
    },
    Fans(NonZeroU64),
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

#[derive(Debug)]
pub struct RelationUser {
    pub uid: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
    pub signature: Option<String>,
}

#[derive(Debug)]
pub struct RelationPage {
    pub users: Vec<RelationUser>,
    pub has_more: bool,
}

#[derive(Deserialize)]
struct RawUser {
    mid: Option<u64>,
    uname: Option<String>,
    face: Option<String>,
    sign: Option<String>,
}

#[derive(Default, Deserialize)]
struct RawPage {
    list: Option<Vec<RawUser>>,
    total: Option<u64>,
}

impl RawPage {
    fn into_page(self, page: NonZeroU64, limit: Option<u64>) -> RelationPage {
        let raw = self.list.unwrap_or_default();
        let read = page.get().saturating_mul(u64::from(PAGE_SIZE));
        let has_more = !raw.is_empty()
            && limit.is_none_or(|limit| read < limit)
            && self
                .total
                .map_or(raw.len() >= PAGE_SIZE as usize, |total| read < total);
        let users = raw
            .into_iter()
            .filter_map(|user| {
                let uid = NonZeroU64::new(user.mid?)?;
                Some(RelationUser {
                    uid,
                    name: user
                        .uname
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| format!("UID {uid}")),
                    avatar: user.face.as_deref().and_then(cover_url).map(Into::into),
                    signature: user.sign.filter(|signature| !signature.trim().is_empty()),
                })
            })
            .collect();
        RelationPage { users, has_more }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum RelationshipChange {
    Follow,
    Unfollow,
    Block,
    Unblock,
    RemoveFan,
}

impl RelationshipChange {
    fn code(self) -> &'static str {
        match self {
            Self::Follow => "1",
            Self::Unfollow => "2",
            Self::Block => "5",
            Self::Unblock => "6",
            Self::RemoveFan => "7",
        }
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
#[repr(u8)]
pub enum ReportContent {
    Avatar = 1,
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
#[repr(u8)]
pub enum ReportReason {
    Explicit = 1,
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

impl SpaceClient {
    pub fn relationship(
        &self,
        owner: NonZeroU64,
        target: NonZeroU64,
    ) -> Result<Relationship, RequestError> {
        self.require_other(owner, target)?;
        self.get_for(
            "/x/relation",
            LinkTarget::user_home(target).as_str(),
            &[
                ("fid", &target.to_string()),
                ("web_location", SPACE_LOCATION),
            ],
        )
    }

    pub fn followed_by(&self, owner: NonZeroU64, target: NonZeroU64) -> Result<bool, RequestError> {
        self.require_other(owner, target)?;
        #[derive(Deserialize)]
        struct Directions {
            be_relation: Relationship,
        }
        let directions: Directions = self.get_wbi(
            "/x/space/wbi/acc/relation",
            LinkTarget::user_home(target).as_str(),
            [
                ("mid", target.to_string()),
                ("web_location", SPACE_LOCATION.into()),
            ],
        )?;
        Ok(matches!(directions.be_relation.attribute, 2 | 6))
    }

    pub fn relation_list(
        &self,
        target: &RelationList,
        page: NonZeroU64,
    ) -> Result<RelationPage, RequestError> {
        let pn = page.to_string();
        let ps = PAGE_SIZE.to_string();
        let raw: RawPage = match target {
            RelationList::Following { uid, order } => {
                if *order == FollowOrder::Frequent {
                    self.require_owner(*uid)?;
                }
                self.get_for(
                    "/x/relation/followings",
                    LinkTarget::user_home(*uid).as_str(),
                    &[
                        ("vmid", &uid.to_string()),
                        ("pn", &pn),
                        ("ps", &ps),
                        ("order", "desc"),
                        ("order_type", order.query()),
                        ("gaia_source", "main_web"),
                        ("web_location", SPACE_LOCATION),
                    ],
                )?
            }
            RelationList::Fans(uid) => self.get_for(
                "/x/relation/fans",
                LinkTarget::user_home(*uid).as_str(),
                &[
                    ("vmid", &uid.to_string()),
                    ("pn", &pn),
                    ("ps", &ps),
                    ("order", "desc"),
                    ("gaia_source", "main_web"),
                    ("web_location", SPACE_LOCATION),
                ],
            )?,
            RelationList::Mutual(uid) => {
                let owner = self.auth()?.account().mid;
                self.require_other(owner, *uid)?;
                self.get_for(
                    "/x/relation/same/followings",
                    LinkTarget::user_home(*uid).as_str(),
                    &[
                        ("vmid", &uid.to_string()),
                        ("pn", &pn),
                        ("csrf", self.csrf()?),
                        ("web_location", "333.789"),
                        ("x-bili-device-req-json", DEVICE),
                    ],
                )?
            }
            RelationList::Blacklist => self.get(
                "/x/relation/blacks",
                &[
                    ("pn", &pn),
                    ("ps", &ps),
                    ("re_version", "0"),
                    ("csrf", self.csrf()?),
                ],
            )?,
            RelationList::Group {
                owner,
                group,
                order,
            } => {
                self.require_owner(*owner)?;
                let response: Envelope<Vec<RawUser>> = self.get_response(
                    "/x/relation/tag",
                    LinkTarget::user_home(*owner).as_str(),
                    &[
                        ("mid", &owner.to_string()),
                        ("tagid", &group.0.to_string()),
                        ("pn", &pn),
                        ("ps", &ps),
                        ("order_type", order.query()),
                    ],
                    false,
                )?;
                RawPage {
                    list: checked(response)?,
                    total: None,
                }
            }
            RelationList::SearchFollowing { owner, name } => {
                self.require_owner(*owner)?;
                self.get_wbi(
                    "/x/relation/followings/search",
                    LinkTarget::user_home(*owner).as_str(),
                    [
                        ("vmid", owner.to_string()),
                        ("pn", pn),
                        ("ps", ps),
                        ("order", "desc".into()),
                        ("order_type", FollowOrder::Frequent.query().into()),
                        ("gaia_source", "main_web".into()),
                        ("name", name.clone()),
                        ("web_location", SPACE_LOCATION.into()),
                    ],
                )?
            }
        };
        let limit = match target {
            RelationList::Fans(uid) if self.uid() == Some(*uid) => Some(1_000),
            RelationList::Fans(_) => Some(100),
            _ => None,
        };
        Ok(raw.into_page(page, limit))
    }

    pub fn relationship_counts(&self, uid: NonZeroU64) -> Result<(u64, u64), RequestError> {
        #[derive(Deserialize)]
        struct Counts {
            following: u64,
            follower: u64,
        }
        let counts: Counts = self.get_for(
            "/x/relation/stat",
            LinkTarget::user_home(uid).as_str(),
            &[("vmid", &uid.to_string()), ("web_location", SPACE_LOCATION)],
        )?;
        Ok((counts.following, counts.follower))
    }

    pub fn follow_groups(&self, owner: NonZeroU64) -> Result<Vec<FollowGroup>, RequestError> {
        self.require_owner(owner)?;
        self.get_for(
            "/x/relation/tags",
            LinkTarget::user_home(owner).as_str(),
            &[],
        )
    }

    pub fn edit_relations(
        &self,
        owner: NonZeroU64,
        edit: RelationEdit,
    ) -> Result<(), RequestError> {
        self.require_owner(owner)?;
        let _write = RELATION_WRITE.try_lock().map_err(|_| {
            RequestError::Retryable("另一项关注关系操作正在提交，请稍后重试。".into())
        })?;
        match edit {
            RelationEdit::Relationship(target, change) => {
                self.require_other(owner, target)?;
                let extend = json!({ "entity": "user", "entity_id": target.get() }).to_string();
                self.post_relation(
                    "/x/relation/modify",
                    target,
                    &[
                        ("fid", &target.to_string()),
                        ("act", change.code()),
                        ("re_src", "11"),
                        ("gaia_source", "web_main"),
                        ("spmid", SPACE_LOCATION),
                        ("extend_content", &extend),
                    ],
                )
            }
            RelationEdit::Special(target, enable) => {
                self.require_other(owner, target)?;
                self.post_relation(
                    if enable {
                        "/x/relation/tag/special/add"
                    } else {
                        "/x/relation/tag/special/del"
                    },
                    target,
                    &[("fid", &target.to_string())],
                )
            }
            RelationEdit::CreateGroup(name) => self.post_relation(
                "/x/relation/tag/create",
                owner,
                &[("tag", group_name(&name)?)],
            ),
            RelationEdit::RenameGroup(id, name) => {
                require_custom(id)?;
                self.post_relation(
                    "/x/relation/tag/update",
                    owner,
                    &[("tagid", &id.0.to_string()), ("name", group_name(&name)?)],
                )
            }
            RelationEdit::DeleteGroup(id) => {
                require_custom(id)?;
                self.post_relation(
                    "/x/relation/tag/del",
                    owner,
                    &[("tagid", &id.0.to_string())],
                )
            }
            RelationEdit::SortGroups(ids) => {
                for &id in &ids {
                    require_custom(id)?;
                }
                if ids.is_empty() {
                    return Ok(());
                }
                self.post_relation(
                    "/x/relation/tags/update_sort",
                    owner,
                    &[("tagids", &group_ids(ids))],
                )
            }
            RelationEdit::AssignGroups(target, ids) => {
                self.require_other(owner, target)?;
                for &id in &ids {
                    require_custom(id)?;
                }
                let tags = if ids.is_empty() {
                    "0".into()
                } else {
                    group_ids(ids)
                };
                self.post_relation(
                    "/x/relation/tags/addUsers",
                    target,
                    &[("fids", &target.to_string()), ("tagids", &tags)],
                )
            }
            RelationEdit::Report {
                target,
                content,
                reason,
            } => {
                self.require_other(owner, target)?;
                if content.is_empty() {
                    return Err(RequestError::Unavailable("请选择至少一项举报内容。".into()));
                }
                let content = content
                    .iter()
                    .map(|item| (*item as u8).to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                let uid = target.to_string();
                let reason = reason.map(|reason| (reason as u8).to_string());
                let mut fields = vec![("mid", uid.as_str()), ("reason", &content)];
                if let Some(reason) = reason.as_deref() {
                    fields.push(("reason_v2", reason));
                }
                #[derive(Deserialize)]
                struct ReportResponse {
                    status: bool,
                    message: Option<String>,
                }
                let response: ReportResponse =
                    self.relation_form(&format!("{SPACE}/ajax/report/add"), target, &fields)?;
                if response.status {
                    Ok(())
                } else {
                    Err(RequestError::Retryable(
                        response
                            .message
                            .unwrap_or_else(|| "举报失败，请稍后重试。".into()),
                    ))
                }
            }
        }
    }

    fn require_owner(&self, owner: NonZeroU64) -> Result<(), RequestError> {
        if self.auth()?.account().mid == owner {
            Ok(())
        } else {
            Err(RequestError::Unavailable(PROFILE_SCOPE.into()))
        }
    }

    fn require_other(&self, owner: NonZeroU64, target: NonZeroU64) -> Result<(), RequestError> {
        self.require_owner(owner)?;
        if owner == target {
            Err(RequestError::Unavailable("不能对自己执行此操作。".into()))
        } else {
            Ok(())
        }
    }

    fn post_relation(
        &self,
        endpoint: &str,
        target: NonZeroU64,
        fields: &[(&str, &str)],
    ) -> Result<(), RequestError> {
        let mut url = Url::parse(&endpoint_url(endpoint)).expect("valid relation endpoint");
        url.query_pairs_mut()
            .append_pair("x-bili-device-req-json", DEVICE);
        if endpoint == "/x/relation/modify" {
            url.query_pairs_mut()
                .append_pair("statistics", r#"{"appId":100,"platform":5}"#);
        }
        let response: Envelope<serde_json::Value> =
            self.relation_form(url.as_str(), target, fields)?;
        checked(response).map(drop)
    }

    fn relation_form<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        target: NonZeroU64,
        fields: &[(&str, &str)],
    ) -> Result<T, RequestError> {
        let csrf = self.csrf()?;
        let cookie = self
            .cookie
            .as_ref()
            .expect("authenticated space client has a cookie");
        self.api
            .transport
            .post(endpoint)
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, SPACE)
            .header(header::REFERER, LinkTarget::user_home(target).as_str())
            .header(header::ACCEPT, "application/json")
            .send_form(fields.iter().copied().chain([("csrf", csrf)]))
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)
    }
}

fn require_custom(id: GroupId) -> Result<(), RequestError> {
    if id.is_custom() {
        Ok(())
    } else {
        Err(RequestError::Unavailable("请选择自定义关注分组。".into()))
    }
}

fn group_ids(ids: impl IntoIterator<Item = GroupId>) -> String {
    ids.into_iter()
        .map(|id| id.0.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn group_name(name: &str) -> Result<&str, RequestError> {
    let name = name.trim();
    if (1..=16).contains(&name.chars().count()) {
        Ok(name)
    } else {
        Err(RequestError::Unavailable(
            "分组名称需要 1 至 16 个字符。".into(),
        ))
    }
}
