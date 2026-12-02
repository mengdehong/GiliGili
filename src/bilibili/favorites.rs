mod categories;

use std::{
    fmt,
    num::NonZeroU64,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;
use serde_json::json;
use reqwest::{blocking::multipart::Form, header::{self, HeaderValue}};
use url::Url;

use super::{
    API, Api, Envelope, Episode, Flag, RequestError, SITE, WEB_ORIGIN, cover_url, http_error,
    image_url,
    links::{Bvid, FavoriteFolderLink, LinkTarget, VideoId, VideoLink},
    signing::sign_app_query,
    video::VideoAccount,
};

pub use categories::{
    FavoriteCategory, FavoriteEntry, FavoriteEntryPage, FavoriteEntryTarget, NoteKind,
};

pub const PAGE_SIZE: u64 = 20;
pub const MANUAL_SORT_LIMIT: u64 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavoriteScope {
    All(NonZeroU64),
    Folder(NonZeroU64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FavoriteOrder {
    #[default]
    Added,
    Views,
    Published,
}

impl FavoriteOrder {
    pub const ALL: [Self; 3] = [Self::Added, Self::Views, Self::Published];

    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "最近收藏",
            Self::Views => "最多播放",
            Self::Published => "最近投稿",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::Added => "mtime",
            Self::Views => "view",
            Self::Published => "pubtime",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubscriptionId {
    Folder(NonZeroU64),
    Season(NonZeroU64),
}

#[derive(Clone)]
pub struct Subscription {
    pub id: SubscriptionId,
    pub folder: Folder,
    pub available: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceId {
    id: NonZeroU64,
    kind: ResourceKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResourceKind {
    Video,
    Audio,
    Episode,
    Other(u32),
}

impl ResourceKind {
    fn from_code(code: u32) -> Self {
        match code {
            2 => Self::Video,
            12 => Self::Audio,
            24 => Self::Episode,
            code => Self::Other(code),
        }
    }

    fn code(self) -> u32 {
        match self {
            Self::Video => 2,
            Self::Audio => 12,
            Self::Episode => 24,
            Self::Other(code) => code,
        }
    }
}

impl ResourceId {
    pub(super) fn video(id: NonZeroU64) -> Self {
        Self {
            id,
            kind: ResourceKind::Video,
        }
    }
}

impl fmt::Display for ResourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.id, self.kind.code())
    }
}

#[derive(Clone)]
pub struct Folder {
    pub id: NonZeroU64,
    pub owner: Option<NonZeroU64>,
    pub title: String,
    pub intro: String,
    pub cover: Option<String>,
    pub media_count: u64,
    pub contains_video: bool,
    pub subscribed: Option<bool>,
    attr: u32,
}

impl Folder {
    pub fn is_default(&self) -> bool {
        self.attr & 2 == 0
    }

    pub fn is_public(&self) -> bool {
        self.attr & 1 == 0
    }

    pub fn capacity(&self) -> u64 {
        if self.is_default() { 50_000 } else { 1_000 }
    }

    pub fn is_full(&self) -> bool {
        self.media_count >= self.capacity()
    }

    pub fn link(&self) -> Url {
        FavoriteFolderLink(self.id).to_url()
    }
}

pub struct FolderDraft {
    pub title: String,
    pub intro: String,
    pub cover: Option<String>,
    pub public: bool,
}

#[derive(Clone)]
pub struct FavoriteResource {
    pub owner_id: Option<NonZeroU64>,
    pub id: Option<ResourceId>,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub target: Option<LinkTarget>,
}

impl FavoriteResource {
    pub fn episode(self) -> Option<Episode> {
        let LinkTarget::Video(link) = self.target? else {
            return None;
        };
        Some(Episode {
            link,
            title: self.title,
        })
    }
}

pub struct FavoritePage {
    pub(super) complete: bool,
    pub total: Option<u64>,
    pub items: Vec<FavoriteResource>,
    pub info: Option<Folder>,
    pub has_more: bool,
}

impl FavoritePage {
    pub fn complete(&self) -> bool {
        self.complete
    }

    pub fn page(mut self, page: u64) -> Self {
        if self.complete {
            let offset = page.saturating_sub(1).saturating_mul(PAGE_SIZE);
            self.has_more = offset.saturating_add(PAGE_SIZE) < self.items.len() as u64;
            self.items = self
                .items
                .into_iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
                .take(PAGE_SIZE as usize)
                .collect();
            self.complete = false;
        }
        self
    }
}

pub struct SubscriptionPage {
    pub items: Vec<Subscription>,
    pub has_more: bool,
}

#[derive(Clone, Copy)]
pub enum Transfer {
    Copy,
    Move,
}

struct ResourceMove {
    resource: ResourceId,
    after: Option<ResourceId>,
}

impl ResourceMove {
    fn plan(order: &[ResourceId]) -> impl Iterator<Item = Self> + '_ {
        let anchors = std::iter::once(None).chain(order.iter().copied().map(Some));
        order
            .iter()
            .copied()
            .zip(anchors)
            .map(|(resource, after)| Self { resource, after })
    }
}

impl Api {
    pub fn favorite_folders(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Vec<Folder>, RequestError> {
        self.folders_for_video(owner, cookie, None)
    }

    pub fn owned_favorite_folders(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Vec<Folder>, RequestError> {
        let mut folders = Vec::new();
        for page in 1_u64.. {
            let data: FolderList = self
                .get_envelope(
                    "/x/v3/fav/folder/created/list",
                    SITE,
                    [
                        ("up_mid", owner.to_string()),
                        ("pn", page.to_string()),
                        ("ps", PAGE_SIZE.to_string()),
                    ],
                    Some(cookie),
                )?
                .into_data()?;
            let entries = data.list.unwrap_or_default();
            if entries.is_empty() {
                break;
            }
            folders.extend(entries.into_iter().filter_map(|entry| {
                let mut folder = entry.folder()?;
                folder.owner = Some(owner);
                Some(folder)
            }));
            if !data.has_more {
                break;
            }
        }
        Ok(folders)
    }

    pub fn is_favorite_subscription(
        &self,
        account: &VideoAccount<'_>,
        target: SubscriptionId,
    ) -> Result<bool, RequestError> {
        for page in 1_u64.. {
            let result = self.favorite_subscriptions(account.mid, page, account.cookie)?;
            if result.items.iter().any(|item| item.id == target) {
                return Ok(true);
            }
            if !result.has_more {
                break;
            }
        }
        Ok(false)
    }

    pub(super) fn folders_for_video(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
        video: Option<NonZeroU64>,
    ) -> Result<Vec<Folder>, RequestError> {
        let mut query = vec![("up_mid", owner.to_string())];
        if let Some(id) = video {
            query.extend([
                ("rid", id.to_string()),
                ("type", ResourceKind::Video.code().to_string()),
            ]);
        }
        let data: FolderList = self
            .get_envelope(
                "/x/v3/fav/folder/created/list-all",
                SITE,
                query,
                Some(cookie),
            )?
            .into_data()?;
        Ok(data
            .list
            .unwrap_or_default()
            .into_iter()
            .filter_map(|wire| {
                let mut folder = wire.folder()?;
                folder.owner = Some(owner);
                Some(folder)
            })
            .collect())
    }

    pub fn favorite_page(
        &self,
        scope: FavoriteScope,
        keyword: &str,
        order: FavoriteOrder,
        page: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<FavoritePage, RequestError> {
        let (id, kind) = match scope {
            FavoriteScope::All(id) => (id, "1"),
            FavoriteScope::Folder(id) => (id, "0"),
        };
        let data: WireFavoritePage = self
            .get_envelope(
                "/x/v3/fav/resource/list",
                SITE,
                [
                    ("media_id", id.to_string()),
                    ("pn", page.to_string()),
                    ("ps", PAGE_SIZE.to_string()),
                    ("keyword", keyword.into()),
                    ("order", order.code().into()),
                    ("type", kind.into()),
                    ("tid", "0".into()),
                    ("platform", "web".into()),
                ],
                cookie,
            )?
            .into_data()?;
        Ok(data.into_page(false, page))
    }

    pub fn favorite_subscriptions(
        &self,
        owner: NonZeroU64,
        page: u64,
        cookie: &HeaderValue,
    ) -> Result<SubscriptionPage, RequestError> {
        let data: FolderList = self
            .get_envelope(
                "/x/v3/fav/folder/collected/list",
                SITE,
                [
                    ("up_mid", owner.to_string()),
                    ("pn", page.to_string()),
                    ("ps", PAGE_SIZE.to_string()),
                    ("platform", "web".into()),
                ],
                Some(cookie),
            )?
            .into_data()?;
        Ok(SubscriptionPage {
            items: data
                .list
                .unwrap_or_default()
                .into_iter()
                .filter_map(WireFolder::subscription)
                .collect(),
            has_more: data.has_more,
        })
    }

    pub fn subscribed_season_page(
        &self,
        id: NonZeroU64,
        page: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<FavoritePage, RequestError> {
        let data: WireFavoritePage = self
            .get_envelope(
                "/x/space/fav/season/list",
                SITE,
                [
                    ("season_id", id.to_string()),
                    ("pn", page.to_string()),
                    ("ps", PAGE_SIZE.to_string()),
                ],
                cookie,
            )?
            .into_data()?;
        Ok(data.into_page(true, page))
    }

    pub fn save_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: Option<&Folder>,
        draft: FolderDraft,
    ) -> Result<(), RequestError> {
        let mut fields = Vec::new();
        let (title, intro, cover) =
            if let Some(folder) = folder.filter(|folder| folder.is_default()) {
                (
                    folder.title.clone(),
                    folder.intro.clone(),
                    folder.cover.clone(),
                )
            } else {
                (draft.title, draft.intro, draft.cover)
            };
        if title.trim().is_empty() || title.chars().count() > 20 || intro.chars().count() > 200 {
            return Err(RequestError::Unavailable(
                "名称须为 1–20 个字符，简介最多 200 个字符。".into(),
            ));
        }
        fields.extend([
            ("title", title),
            ("intro", intro),
            ("privacy", u8::from(!draft.public).to_string()),
            ("cover", cover.unwrap_or_default()),
        ]);
        let endpoint = match folder {
            Some(folder) => {
                fields.push(("media_id", folder.id.to_string()));
                "/x/v3/fav/folder/edit"
            }
            None => "/x/v3/fav/folder/add",
        };
        self.web_post(endpoint, account.cookie, account.csrf()?, fields, [])
    }

    pub fn upload_favorite_cover(
        &self,
        account: &VideoAccount<'_>,
        path: &Path,
    ) -> Result<String, RequestError> {
        #[derive(Deserialize)]
        struct Upload {
            location: String,
        }

        let form = Form::new()
            .text("bucket", "medialist")
            .text("dir", "cover")
            .text("csrf", account.csrf()?.to_owned())
            .file("file", path)
            .map_err(|error| RequestError::Unavailable(format!("无法打开封面图片（{error}）。")))?;
        let response = self
            .transport
            .post(format!("{API}/x/upload/web/image"))
            .header(header::COOKIE, account.cookie)
            .header(header::ORIGIN, WEB_ORIGIN)
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "application/json")
            .send_multipart(form)
            .map_err(http_error)?;
        let data = Envelope::<Upload>::read(response)?.into_data()?;
        image_url(&data.location)
            .map(|url| url.to_string())
            .ok_or_else(|| RequestError::Retryable("服务器未返回有效的封面地址。".into()))
    }

    pub fn delete_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
    ) -> Result<(), RequestError> {
        self.web_post(
            "/x/v3/fav/folder/del",
            account.cookie,
            account.csrf()?,
            [
                ("media_ids", folder.to_string()),
                ("platform", "web".into()),
            ],
            [],
        )
    }

    pub fn clean_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
    ) -> Result<(), RequestError> {
        self.web_post(
            "/x/v3/fav/resource/clean",
            account.cookie,
            account.csrf()?,
            [("media_id", folder.to_string()), ("platform", "web".into())],
            [],
        )
    }

    pub fn sort_favorite_folders(
        &self,
        account: &VideoAccount<'_>,
        folders: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        self.post_favorite_sort(
            "/x/v3/fav/folder/sort",
            account,
            [("sort", joined(folders))],
        )
    }

    pub fn sort_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
        order: &[ResourceId],
    ) -> Result<(), RequestError> {
        if order.len() < 2 {
            return Ok(());
        }
        let sort = ResourceMove::plan(order)
            .map(|movement| {
                let after = movement
                    .after
                    .map_or_else(|| "0:0".into(), |id| id.to_string());
                format!("{after}:{}", movement.resource)
            })
            .collect::<Vec<_>>()
            .join(",");
        self.post_favorite_sort(
            "/x/v3/fav/resource/sort",
            account,
            [("media_id", folder.to_string()), ("sort", sort)],
        )
    }

    fn post_favorite_sort(
        &self,
        endpoint: &str,
        account: &VideoAccount<'_>,
        fields: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let mut signed = sign_app_query(fields.into_iter().chain([("csrf", csrf.into())]))?;
        signed.remove("csrf");
        self.web_post(endpoint, account.cookie, csrf, signed, [])
    }

    pub fn set_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        resources: &[ResourceId],
        add: &[NonZeroU64],
        remove: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        if resources.is_empty() || (add.is_empty() && remove.is_empty()) {
            return Ok(());
        }
        self.web_post(
            "/x/v3/fav/resource/batch-deal",
            account.cookie,
            account.csrf()?,
            [
                ("resources", joined(resources)),
                ("add_media_ids", joined(add)),
                ("del_media_ids", joined(remove)),
            ],
            [],
        )
    }

    pub fn transfer_favorite_resources(
        &self,
        account: &VideoAccount<'_>,
        operation: Transfer,
        source: NonZeroU64,
        destination: NonZeroU64,
        resources: &[ResourceId],
    ) -> Result<(), RequestError> {
        if source == destination || resources.is_empty() {
            return Ok(());
        }
        let mut fields = vec![
            ("src_media_id", source.to_string()),
            ("tar_media_id", destination.to_string()),
            (
                "resources",
                resources
                    .iter()
                    .rev()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            ("platform", "web".into()),
        ];
        let endpoint = match operation {
            Transfer::Copy => {
                fields.push(("mid", account.mid.to_string()));
                "/x/v3/fav/resource/copy"
            }
            Transfer::Move => "/x/v3/fav/resource/move",
        };
        self.web_post(endpoint, account.cookie, account.csrf()?, fields, [])
    }

    pub fn set_favorite_subscription(
        &self,
        account: &VideoAccount<'_>,
        id: SubscriptionId,
        subscribed: bool,
    ) -> Result<(), RequestError> {
        let mut fields = Vec::new();
        let endpoint = match id {
            SubscriptionId::Folder(id) => {
                fields.push(("media_id", id.to_string()));
                if subscribed {
                    "/x/v3/fav/folder/fav"
                } else {
                    "/x/v3/fav/folder/unfav"
                }
            }
            SubscriptionId::Season(id) => {
                fields.extend([("platform", "web".into()), ("season_id", id.to_string())]);
                if subscribed {
                    "/x/v3/fav/season/fav"
                } else {
                    "/x/v3/fav/season/unfav"
                }
            }
        };
        self.web_post(endpoint, account.cookie, account.csrf()?, fields, [])
    }

    pub fn share_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
        text: &str,
    ) -> Result<(), RequestError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| RequestError::Retryable("系统时间无效，无法分享收藏夹。".into()))?;
        self.favorite_json(
            "/x/dynamic/feed/create/dyn",
            account,
            &[
                ("platform", "web"),
                ("x-bili-device-req-json", r#"{"platform":"web","device":"pc"}"#),
                ("x-bili-web-req-json", r#"{"spm_id":"333.999"}"#),
            ],
            json!({
                "dyn_req": {
                    "content": { "contents": [{ "raw_text": text, "type": 1, "biz_id": "" }] },
                    "scene": 5,
                    "attach_card": null,
                    "upload_id": format!("0_{}_{}", now.as_secs(), 1000 + now.subsec_nanos() % 9000),
                    "meta": { "app_meta": { "from": "create.dynamic.web", "mobi_app": "web" } }
                },
                "web_repost_src": { "revs_id": { "dyn_type": 4300, "rid": folder } }
            }),
        )
    }

    pub(super) fn favorite_json(
        &self,
        endpoint: &str,
        account: &VideoAccount<'_>,
        params: &[(&str, &str)],
        body: serde_json::Value,
    ) -> Result<(), RequestError> {
        let response = self
            .transport
            .post(format!("{API}{endpoint}"))
            .header(header::COOKIE, account.cookie)
            .header(header::ORIGIN, WEB_ORIGIN)
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "application/json")
            .query_pairs(params.iter().copied().chain([("csrf", account.csrf()?)]))
            .send_json(&body)
            .map_err(http_error)?;
        Envelope::<serde::de::IgnoredAny>::read(response)?.checked()?;
        Ok(())
    }
}

fn joined<T: ToString>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

#[derive(Deserialize)]
struct FolderList {
    list: Option<Vec<WireFolder>>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Deserialize)]
struct WireFolder {
    id: Option<u64>,
    media_id: Option<u64>,
    mid: Option<u64>,
    upper: Option<Owner>,
    #[serde(default)]
    attr: u32,
    title: Option<String>,
    intro: Option<String>,
    cover: Option<String>,
    media_count: Option<u64>,
    fav_state: Option<Flag>,
    state: Option<u8>,
    #[serde(rename = "type")]
    kind: Option<u8>,
}

impl WireFolder {
    fn folder(self) -> Option<Folder> {
        let subscribed = self.fav_state.map(Flag::enabled);
        Some(Folder {
            id: self
                .media_id
                .and_then(NonZeroU64::new)
                .or_else(|| self.id.and_then(NonZeroU64::new))?,
            owner: self.mid.and_then(NonZeroU64::new).or_else(|| {
                self.upper
                    .and_then(|upper| upper.mid)
                    .and_then(NonZeroU64::new)
            }),
            title: self.title.unwrap_or_else(|| "未命名收藏夹".into()),
            intro: self.intro.unwrap_or_default(),
            cover: self
                .cover
                .as_deref()
                .filter(|url| !url.is_empty())
                .and_then(image_url)
                .map(|url| url.to_string()),
            media_count: self.media_count.unwrap_or_default(),
            contains_video: subscribed.unwrap_or_default(),
            subscribed,
            attr: self.attr,
        })
    }

    fn subscription(self) -> Option<Subscription> {
        let available = self.state != Some(1);
        let id = match self.kind {
            Some(21) => SubscriptionId::Season(self.id.and_then(NonZeroU64::new)?),
            Some(11) | None => SubscriptionId::Folder(
                self.media_id
                    .and_then(NonZeroU64::new)
                    .or_else(|| self.id.and_then(NonZeroU64::new))?,
            ),
            _ => return None,
        };
        Some(Subscription {
            id,
            folder: self.folder()?,
            available,
        })
    }
}

#[derive(Deserialize)]
struct WireFavoritePage {
    info: Option<WireFolder>,
    medias: Option<Vec<WireResource>>,
    has_more: Option<bool>,
}

impl WireFavoritePage {
    fn into_page(self, season: bool, page: u64) -> FavoritePage {
        let mut total = self.info.as_ref().and_then(|info| info.media_count);
        let info = self.info.and_then(WireFolder::folder);
        let items: Vec<_> = self
            .medias
            .unwrap_or_default()
            .into_iter()
            .map(|wire| wire.resource(season))
            .collect();
        let complete = season && items.len() as u64 > PAGE_SIZE;
        if complete {
            total = Some(items.len() as u64);
        }
        let more_by_count = page.saturating_mul(PAGE_SIZE) < total.unwrap_or(0);
        let has_more = if complete {
            more_by_count
        } else {
            self.has_more.unwrap_or(more_by_count)
        };
        FavoritePage {
            complete,
            total,
            items,
            info,
            has_more,
        }
    }
}

#[derive(Deserialize)]
struct Owner {
    mid: Option<u64>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct WireResource {
    id: Option<u64>,
    #[serde(rename = "type")]
    kind: Option<u32>,
    title: Option<String>,
    cover: Option<String>,
    upper: Option<Owner>,
    bvid: Option<String>,
    bv_id: Option<String>,
    attr: Option<u32>,
    ogv: Option<WireOgv>,
    link: Option<String>,
}

#[derive(Deserialize)]
struct WireOgv {
    ep_id: Option<u64>,
    season_id: Option<u64>,
}

impl WireResource {
    fn resource(self, season: bool) -> FavoriteResource {
        let kind = self.kind.map(ResourceKind::from_code);
        let aid = self.id.and_then(NonZeroU64::new);
        let id = aid.zip(kind).map(|(id, kind)| ResourceId { id, kind });
        let target = if matches!(self.attr, Some(1 | 9)) {
            None
        } else {
            match kind {
                Some(ResourceKind::Audio) => aid.map(|id| page_target("audio/au", id)),
                Some(ResourceKind::Episode) => {
                    let episode = self
                        .ogv
                        .as_ref()
                        .and_then(|ogv| ogv.ep_id)
                        .and_then(NonZeroU64::new);
                    let season = self
                        .ogv
                        .and_then(|ogv| ogv.season_id)
                        .and_then(NonZeroU64::new);
                    episode
                        .or(aid)
                        .map(|id| page_target("bangumi/play/ep", id))
                        .or_else(|| season.map(|id| page_target("bangumi/play/ss", id)))
                }
                Some(ResourceKind::Video) => video_target(self.bvid.or(self.bv_id), aid),
                None if season => video_target(self.bvid.or(self.bv_id), aid),
                _ => self.link.as_deref().and_then(LinkTarget::parse),
            }
        };
        let owner_id = self.upper.as_ref().and_then(|upper| upper.mid).and_then(NonZeroU64::new);
        let mut subtitle = self.upper.and_then(|upper| upper.name).unwrap_or_default();
        if matches!(self.attr, Some(1 | 9)) {
            subtitle = "已失效".into();
        }
        FavoriteResource {
            id,
            owner_id,
            title: self.title.unwrap_or_else(|| "未命名视频".into()),
            subtitle,
            cover: image(self.cover.as_deref()),
            target,
        }
    }
}

fn video_target(bvid: Option<String>, aid: Option<NonZeroU64>) -> Option<LinkTarget> {
    let id = bvid
        .as_deref()
        .and_then(Bvid::parse)
        .map(VideoId::Bv)
        .or_else(|| aid.map(VideoId::Av))?;
    Some(LinkTarget::Video(VideoLink {
        id,
        part: None,
        start: None,
    }))
}

fn page_target(path: &str, id: NonZeroU64) -> LinkTarget {
    LinkTarget::Page(Url::parse(&format!("{SITE}{path}{id}")).expect("valid resource ID"))
}

fn image(url: Option<&str>) -> Option<String> {
    url.filter(|url| !url.trim().is_empty())
        .and_then(cover_url)
        .map(|url| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::{NonZeroU64, ResourceId, ResourceMove};

    #[test]
    fn resource_sort_converges_after_partial_save_even_if_the_order_changes() {
        let [a, b, c, d] = [1, 2, 3, 4].map(|id| ResourceId::video(NonZeroU64::new(id).unwrap()));
        let first = [d, a, b, c];
        for desired in [first, [a, c, b, d], [a, b, c, d]] {
            for applied in 0..=first.len() {
                let mut current = vec![a, b, c, d];
                for movement in ResourceMove::plan(&first)
                    .take(applied)
                    .chain(ResourceMove::plan(&desired))
                {
                    let index = current
                        .iter()
                        .position(|id| *id == movement.resource)
                        .unwrap();
                    current.remove(index);
                    let index = movement.after.map_or(0, |after| {
                        current.iter().position(|id| *id == after).unwrap() + 1
                    });
                    current.insert(index, movement.resource);
                }
                assert_eq!(current, desired);
            }
        }
    }
}
