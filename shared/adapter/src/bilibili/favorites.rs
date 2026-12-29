mod categories;

use std::{
    collections::HashSet,
    num::NonZeroU64,
    path::Path,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use chrono::DateTime;
use reqwest::{
    blocking::multipart::Form,
    header::{self, HeaderValue},
};
use serde::Deserialize;
use serde_json::json;

use super::{
    API, Api, Envelope, Flag, Origin, PagedBatch, RequestError, SITE, WEB_ORIGIN, cache,
    collect_pages_parallel, cover_url, http_error, image_url,
    links::{Bvid, LinkTarget, VideoId, VideoLink},
    network::HttpError,
    signing::sign_app_query,
    video::VideoAccount,
};

pub(super) use app_core::favorites::*;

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
                ("type", kind_code(ResourceKind::Video).to_string()),
            ]);
        }
        let data: FolderList = self
            .get_envelope("/x/v3/fav/folder/created/list-all", SITE, query, Some(cookie))?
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

    fn fetch_favorite_subscription_ids(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Arc<HashSet<SubscriptionId>>, RequestError> {
        const CONCURRENCY: usize = 6;
        let ids = collect_pages_parallel(CONCURRENCY, PAGE_SIZE, |page| {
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
            let entries = data.list.unwrap_or_default();
            let raw_empty = entries.is_empty();
            let items = entries
                .into_iter()
                .filter_map(|folder| folder.subscription().map(|subscription| subscription.id))
                .collect();
            Ok(PagedBatch {
                items,
                has_more: data.has_more && !raw_empty,
                total: data.count,
            })
        })?;
        Ok(Arc::new(ids.into_iter().collect()))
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
    items.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

#[derive(Deserialize)]
struct FolderList {
    count: Option<u64>,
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
            owner: self
                .mid
                .and_then(NonZeroU64::new)
                .or_else(|| self.upper.and_then(|upper| upper.mid).and_then(NonZeroU64::new)),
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
            default_folder: self.attr & 2 == 0,
            public: self.attr & 1 == 0,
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
        Some(Subscription { id, folder: self.folder()?, available })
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
        FavoritePage { complete, total, items, info, has_more }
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
    duration: Option<u64>,
    fav_time: Option<i64>,
    cnt_info: Option<WireResourceCounts>,
}

#[derive(Deserialize)]
struct WireResourceCounts {
    play: Option<u64>,
}

#[derive(Deserialize)]
struct WireOgv {
    ep_id: Option<u64>,
    season_id: Option<u64>,
}

impl WireResource {
    fn resource(self, season: bool) -> FavoriteResource {
        let kind = self.kind.map(resource_kind);
        let aid = self.id.and_then(NonZeroU64::new);
        let id = aid.zip(kind).map(|(id, kind)| ResourceId { id, kind });
        let target = if matches!(self.attr, Some(1 | 9)) {
            None
        } else {
            match kind {
                Some(ResourceKind::Audio) => aid.map(|id| page_target("audio/au", id)),
                Some(ResourceKind::Episode) => {
                    let episode = self.ogv.as_ref().and_then(|ogv| ogv.ep_id).and_then(NonZeroU64::new);
                    let season = self.ogv.and_then(|ogv| ogv.season_id).and_then(NonZeroU64::new);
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
        let owner_id = self
            .upper
            .as_ref()
            .and_then(|upper| upper.mid)
            .and_then(NonZeroU64::new);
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
            duration: self
                .duration
                .and_then(NonZeroU64::new)
                .map(|seconds| Duration::from_secs(seconds.get())),
            added_at: self
                .fav_time
                .filter(|&seconds| seconds > 0)
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0)),
            views: self.cnt_info.and_then(|counts| counts.play),
        }
    }
}

fn video_target(bvid: Option<String>, aid: Option<NonZeroU64>) -> Option<LinkTarget> {
    let id = bvid
        .as_deref()
        .and_then(Bvid::parse)
        .map(VideoId::Bv)
        .or_else(|| aid.map(VideoId::Av))?;
    Some(LinkTarget::Video(VideoLink { id, part: None, start: None }))
}

fn page_target(path: &str, id: NonZeroU64) -> LinkTarget {
    LinkTarget::Page(Origin::Web.with_path(&format!("{path}{id}")))
}

fn image(url: Option<&str>) -> Option<String> {
    url.filter(|url| !url.trim().is_empty())
        .and_then(cover_url)
        .map(|url| url.to_string())
}

impl Favorites for Api {
    fn favorite_folders(
        &self,
        owner: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Vec<Folder>, RequestError> {
        self.folders_for_video(owner, cookie, None)
    }

    fn owned_favorite_folders(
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

    fn is_favorite_subscription(
        &self,
        account: &VideoAccount<'_>,
        target: SubscriptionId,
    ) -> Result<bool, RequestError> {
        if app_core::network::ReadContext::current().cancelled() {
            return Err(http_error(HttpError::Cancelled));
        }
        let key = (account.mid, cache::credential(Some(account.cookie)));
        let ids = self.favorite_subscriptions.get(key, Instant::now, || {
            self.fetch_favorite_subscription_ids(account.mid, account.cookie)
        })?;
        Ok(ids.contains(&target))
    }

    fn favorite_page(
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
                    ("order", order_code(order).into()),
                    ("type", kind.into()),
                    ("tid", "0".into()),
                    ("platform", "web".into()),
                ],
                cookie,
            )?
            .into_data()?;
        Ok(data.into_page(false, page))
    }

    fn favorite_subscriptions(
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

    fn subscribed_season_page(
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

    fn save_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: Option<&Folder>,
        draft: FolderDraft,
    ) -> Result<Folder, RequestError> {
        let mut fields = Vec::new();
        let (title, intro, cover) = if let Some(folder) = folder.filter(|folder| folder.default_folder) {
            (folder.title.clone(), folder.intro.clone(), folder.cover.clone())
        } else {
            (draft.title, draft.intro, draft.cover)
        };
        if title.trim().is_empty() || title.chars().count() > 20 || intro.chars().count() > 200 {
            return Err(RequestError::Unavailable(
                "名称须为 1–20 个字符，简介最多 200 个字符。".into(),
            ));
        }
        fields.extend([
            ("title", title.clone()),
            ("intro", intro.clone()),
            ("privacy", u8::from(!draft.public).to_string()),
            ("cover", cover.clone().unwrap_or_default()),
        ]);
        let csrf = account.csrf()?;
        let mut saved = if let Some(folder) = folder {
            fields.push(("media_id", folder.id.to_string()));
            self.web_post("/x/v3/fav/folder/edit", account.cookie, csrf, fields, [])?;
            folder.clone()
        } else {
            let created: WireFolder = self
                .web_post_envelope("/x/v3/fav/folder/add", account.cookie, csrf, fields, [])?
                .into_data()?;
            let mut saved = created
                .folder()
                .ok_or_else(|| RequestError::InvalidResponse("新建收藏夹未返回有效编号。".into()))?;
            saved.owner = Some(account.mid);
            saved.default_folder = false;
            saved
        };
        saved.title = title;
        saved.intro = intro;
        saved.cover = cover;
        saved.public = draft.public;
        Ok(saved)
    }

    fn upload_favorite_cover(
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

    fn delete_favorite_folder(
        &self,
        account: &VideoAccount<'_>,
        folder: NonZeroU64,
    ) -> Result<(), RequestError> {
        self.web_post(
            "/x/v3/fav/folder/del",
            account.cookie,
            account.csrf()?,
            [("media_ids", folder.to_string()), ("platform", "web".into())],
            [],
        )
    }

    fn clean_favorite_folder(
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

    fn sort_favorite_folders(
        &self,
        account: &VideoAccount<'_>,
        folders: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        self.post_favorite_sort("/x/v3/fav/folder/sort", account, [("sort", joined(folders))])
    }

    fn sort_favorite_resources(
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
                let after = movement.after.map_or_else(|| "0:0".into(), |id| resource_key(&id));
                format!("{after}:{}", resource_key(&movement.resource))
            })
            .collect::<Vec<_>>()
            .join(",");
        self.post_favorite_sort(
            "/x/v3/fav/resource/sort",
            account,
            [("media_id", folder.to_string()), ("sort", sort)],
        )
    }

    fn set_favorite_resources(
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
                ("resources", resource_keys(resources.iter())),
                ("add_media_ids", joined(add)),
                ("del_media_ids", joined(remove)),
            ],
            [],
        )
    }

    fn transfer_favorite_resources(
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
            ("resources", resource_keys(resources.iter().rev())),
            ("platform", "web".into()),
        ];
        let endpoint = match operation {
            Transfer::Copy => {
                fields.push(("mid", account.mid.to_string()));
                "/x/v3/fav/resource/copy"
            }
            Transfer::Move => "/x/v3/fav/resource/move",
        };
        let result = self.web_post(endpoint, account.cookie, account.csrf()?, fields, []);
        let digest = cache::credential(Some(account.cookie));
        self.favorite_subscriptions
            .invalidate(|(mid, cookie)| *mid != account.mid && *cookie != digest);
        result
    }

    fn set_favorite_subscription(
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
        let result = self.web_post(endpoint, account.cookie, account.csrf()?, fields, []);
        let digest = cache::credential(Some(account.cookie));
        self.favorite_subscriptions
            .invalidate(|(mid, cookie)| *mid != account.mid && *cookie != digest);
        result
    }

    fn share_favorite_folder(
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
}
fn order_code(order: FavoriteOrder) -> &'static str {
    match order {
        FavoriteOrder::Added => "mtime",
        FavoriteOrder::Views => "view",
        FavoriteOrder::Published => "pubtime",
    }
}

fn resource_kind(code: u32) -> ResourceKind {
    match code {
        2 => ResourceKind::Video,
        12 => ResourceKind::Audio,
        24 => ResourceKind::Episode,
        code => ResourceKind::Other(code),
    }
}

fn kind_code(kind: ResourceKind) -> u32 {
    match kind {
        ResourceKind::Video => 2,
        ResourceKind::Audio => 12,
        ResourceKind::Episode => 24,
        ResourceKind::Other(code) => code,
    }
}

fn resource_key(resource: &ResourceId) -> String {
    format!("{}:{}", resource.id, kind_code(resource.kind))
}

fn resource_keys<'a>(resources: impl Iterator<Item = &'a ResourceId>) -> String {
    resources.map(resource_key).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::{Duration, NonZeroU64, ResourceId, ResourceMove, WireFavoritePage};

    #[test]
    fn favorite_rows_keep_metadata_optional_for_unavailable_items() {
        let page: WireFavoritePage = serde_json::from_str(
            r#"{"medias": [
                {"id": 10, "type": 2, "duration": 495, "fav_time": 1700000000, "cnt_info": {"play": 0}},
                {"id": 11, "type": 2, "attr": 9, "duration": 0, "fav_time": 0}
            ]}"#,
        )
        .unwrap();
        let page = page.into_page(false, 1);
        let video = &page.items[0];
        assert_eq!(video.duration, Some(Duration::from_secs(495)));
        assert_eq!(video.added_at.unwrap().timestamp(), 1_700_000_000);
        assert_eq!(video.views, Some(0));
        assert_eq!(video.clone().episode().unwrap().duration, video.duration);

        let unavailable = &page.items[1];
        assert!(unavailable.id.is_some());
        assert!(unavailable.target.is_none());
        assert_eq!(
            (unavailable.duration, unavailable.added_at, unavailable.views),
            (None, None, None)
        );
    }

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
                    let index = current.iter().position(|id| *id == movement.resource).unwrap();
                    current.remove(index);
                    let index = movement
                        .after
                        .map_or(0, |after| current.iter().position(|id| *id == after).unwrap() + 1);
                    current.insert(index, movement.resource);
                }
                assert_eq!(current, desired);
            }
        }
    }
}
