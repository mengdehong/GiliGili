pub mod accounts;
pub mod article;
mod cache;
pub mod comments;
pub mod danmaku;
pub mod download;
pub mod dynamics;
pub mod favorites;
pub mod feed;
mod grpc;
pub mod interactive;
pub mod links;
pub mod list;
pub mod live_browse;
pub mod live_events;
pub mod live_interaction;
pub mod messages;
mod network;
#[cfg(feature = "memory-soak")]
pub(crate) mod soak;
pub mod pgc;
pub mod pgc_browse;
pub mod pgc_reviews;
pub mod search;
pub mod segments;
mod signing;
pub mod space;
pub mod streams;
pub mod subtitles;
pub mod timeline;
mod updates;
pub mod video;
mod watch_sync;

use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use reqwest::{
    blocking::Response,
    header::{self, HeaderValue},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use url::Url;

use app_core::{CoverSize, SupporterAccess};
use app_core::network::{NetworkFailure, NetworkPrefs};
pub(crate) use app_core::{
    Collection, Episode, RequestError, SITE, VideoDetail, VideoPart, bili_image_host, https_url,
    image_url, original_image_url,
};

use self::links::{Bvid, VideoId, VideoLink};
use self::network::{HttpError, Request, ResponseRead, Transport};
use self::video::{WireStaff, WireVideoStats};
use app_core::cache::{CacheStats, Kind, ResponseCache};

pub const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const ANDROID_USER_AGENT: &str = "Mozilla/5.0 BiliDroid/8.43.0 (bbcallen@gmail.com) os/android model/android mobi_app/android build/8430300 channel/master innerVer/8430300 osVer/15 network/2";

/// The value after the numeric reference marker. Search and legacy replies
/// differ in how they recognize markup and handle control characters.
fn numeric_entity(digits: &str) -> Option<char> {
    let (digits, radix) = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (digits, 10),
    };
    if digits.starts_with('+') {
        return None;
    }
    char::from_u32(u32::from_str_radix(digits, radix).ok()?)
}

const WEB_ORIGIN: &str = "https://www.bilibili.com";
const API: &str = "https://api.bilibili.com";
const SEARCH_SITE: &str = "https://search.bilibili.com";
const LIVE_SITE: &str = "https://live.bilibili.com";
const LIVE_API: &str = "https://api.live.bilibili.com";
const ALREADY_LIKED: i32 = 65006;

#[derive(Clone, Copy)]
enum Origin {
    Api,
    Web,
    Search,
    Manga,
}

impl Origin {
    fn with_path(self, path: &str) -> Url {
        let origin = match self {
            Self::Api => API,
            Self::Web => SITE,
            Self::Search => SEARCH_SITE,
            Self::Manga => "https://manga.bilibili.com/",
        };
        #[expect(clippy::expect_used, reason = "all origins are fixed, valid HTTPS URLs")]
        let mut url = Url::parse(origin).expect("Bilibili origin");
        url.set_path(path);
        url
    }
}

type FavoriteSubscriptionsCache = cache::KeyedReads<
    (NonZeroU64, cache::CredentialDigest),
    Arc<HashSet<app_core::favorites::SubscriptionId>>,
    RequestError,
>;

type RelationListsCache = cache::KeyedReads<
    (space::relations::CachedRelationList, NonZeroU64, cache::CredentialDigest),
    Arc<[space::relations::RawUser]>,
    RequestError,
>;

#[derive(Clone)]
pub(crate) struct Api {
    budget: crate::MediaBudget,
    transport: Transport,
    cache: Arc<dyn ResponseCache>,
    recent_details: Arc<cache::RecentDetails>,
    wbi_keys: Arc<cache::CookieReads<[u8; 64], signing::WbiError>>,
    blocklists: Arc<cache::CookieReads<HashSet<NonZeroU64>, RequestError>>,
    favorite_subscriptions: Arc<FavoriteSubscriptionsCache>,
    watch_later_aids: Arc<cache::CookieReads<Arc<HashSet<NonZeroU64>>, RequestError>>,
    relation_lists: Arc<RelationListsCache>,
    play_infos: Arc<cache::TimedReads<cache::PlayInfoKey, Arc<subtitles::WirePlayInfo>, RequestError>>,
}

#[derive(Clone, Copy)]
enum PublicEndpoint {
    VideoDetail,
    Popular,
}

impl PublicEndpoint {
    fn path(self) -> &'static str {
        match self {
            Self::VideoDetail => "/x/web-interface/view",
            Self::Popular => "/x/web-interface/popular",
        }
    }
}

impl app_core::Remote for Api {
    fn configure_guest(&mut self, repositories: Arc<dyn app_core::Repositories>) {
        let api = self.clone();
        let bootstrap = app_core::accounts::GuestBootstrap::default();
        self.transport.guest = Some(Arc::new(move || {
            bootstrap
                .cookie(repositories.as_ref(), |id| api.bootstrap_guest(id))
                .inspect_err(|e| eprintln!("游客会话初始化失败：{e}"))
                .ok()
                .flatten()
        }));
    }

    fn set_network(&self, prefs: &NetworkPrefs) {
        self.transport.set_network(prefs);
    }
}

impl Api {
    pub(super) fn web_post(
        &self,
        endpoint: &str,
        cookie: &HeaderValue,
        csrf: &str,
        fields: impl IntoIterator<Item = (&'static str, String)>,
        params: impl IntoIterator<Item = (&'static str, &'static str)>,
    ) -> Result<(), RequestError> {
        self.web_post_envelope::<serde::de::IgnoredAny>(endpoint, cookie, csrf, fields, params)?
            .checked()
            .map(|_| ())
    }

    fn web_post_envelope<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &str,
        cookie: &HeaderValue,
        csrf: &str,
        fields: impl IntoIterator<Item = (&'static str, String)>,
        params: impl IntoIterator<Item = (&'static str, &'static str)>,
    ) -> Result<Envelope<T>, RequestError> {
        self.web_post_envelope_with_timeout(endpoint, cookie, csrf, fields, params, None)
    }

    fn web_post_envelope_with_timeout<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &str,
        cookie: &HeaderValue,
        csrf: &str,
        fields: impl IntoIterator<Item = (&'static str, String)>,
        params: impl IntoIterator<Item = (&'static str, impl AsRef<str>)>,
        timeout: Option<Duration>,
    ) -> Result<Envelope<T>, RequestError> {
        if csrf.is_empty() {
            return Err(RequestError::SignIn("当前登录缺少 CSRF 凭据，请重新登录。".into()));
        }
        let mut request = self
            .transport
            .post(format!("{API}{endpoint}"))
            .header(header::ACCEPT, "application/json")
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, WEB_ORIGIN)
            .header(header::REFERER, SITE)
            .query_pairs(params);
        if let Some(timeout) = timeout {
            request = request.timeout(timeout);
        }
        let response = request.send_form(fields.into_iter().chain([("csrf", csrf.to_owned())]));
        self.read_envelope(response.map_err(http_error)?)
    }

    pub(crate) fn with_network(
        prefs: &NetworkPrefs,
        cache: Arc<dyn ResponseCache>,
        budget: crate::MediaBudget,
    ) -> Self {
        Self {
            budget,
            transport: Transport::new(prefs),
            cache,
            recent_details: Arc::default(),
            wbi_keys: Arc::new(cache::CookieReads::new(signing::WBI_KEY_TTL)),
            blocklists: Arc::new(cache::CookieReads::new(Duration::from_secs(60))),
            favorite_subscriptions: Arc::new(cache::KeyedReads::new(Duration::from_secs(60), 16)),
            watch_later_aids: Arc::new(cache::CookieReads::new(Duration::from_secs(60))),
            relation_lists: Arc::new(cache::KeyedReads::new(Duration::from_secs(60), 16)),
            play_infos: Arc::new(cache::TimedReads::new(Duration::from_secs(15), 16)),
        }
    }

    fn fetch_cover(&self, url: Option<Url>, size_limit: u64) -> Result<Arc<[u8]>, RequestError> {
        let url = url.ok_or_else(|| RequestError::Unavailable("此视频没有可用的封面。".into()))?;
        self.fetch_asset(url, size_limit, Kind::Image)
    }

    fn fetch_asset(&self, url: Url, size_limit: u64, kind: Kind) -> Result<Arc<[u8]>, RequestError> {
        let public = bili_image_host(&url) && url.query().is_none() && network::public_url(&url);
        let key = cache::key(kind, &url, SITE);
        let generation = if public {
            let (generation, cached) = self.cache.lookup(key);
            if let Some(bytes) = cached
                && self.cache.generation() == generation
            {
                if bytes.len() as u64 > size_limit {
                    return Err(http_error(HttpError::InvalidResponse));
                }
                return Ok(bytes);
            }
            generation
        } else {
            self.cache.generation()
        };
        let (response, bytes) = self
            .transport
            .get(url.clone())
            .header(header::REFERER, SITE)
            .limit(size_limit)
            .asset(generation)
            .map_err(http_error)?;
        if public
            && let Some(expires) = cache::expiry(&response, &url, kind)
            && (kind == Kind::Network || image::guess_format(&bytes).is_ok())
        {
            self.cache.store(generation, key, bytes.clone(), expires);
        }
        Ok(bytes)
    }

    fn public_envelope<T: DeserializeOwned>(
        &self,
        endpoint: PublicEndpoint,
        query: impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)>,
    ) -> Result<Envelope<T>, RequestError> {
        let mut url = Origin::Api.with_path(endpoint.path());
        url.query_pairs_mut().extend_pairs(query);
        let key = cache::key(Kind::Network, &url, SITE);
        let (generation, cached) = self.cache.lookup(key);
        if let Some(bytes) = cached {
            let result = serde_json::from_slice(&bytes)
                .map_err(|error| http_error(error.into()))
                .and_then(Envelope::decode);
            if self.cache.generation() == generation {
                return result;
            }
        }
        let mut request = self
            .transport
            .get(url.clone())
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "application/json");
        if let PublicEndpoint::Popular = endpoint {
            request = request.no_redirect().header(header::ORIGIN, WEB_ORIGIN);
        }
        let (response, bytes) = request.bytes().map_err(http_error)?;
        if !response.status().is_success() {
            return Err(http_error(HttpError::StatusCode(response.status().as_u16())));
        }
        let expires = cache::expiry(&response, &url, Kind::Network);
        let wire = serde_json::from_slice(&bytes).map_err(|error| http_error(error.into()))?;
        let envelope = Envelope::decode(wire)?;
        self.transport.observe_api_code(response.url(), envelope.code);
        if let Some(expires) = expires
            && envelope.code == 0
            && envelope.data.is_some()
        {
            self.cache.store(generation, key, bytes, expires);
        }
        Ok(envelope)
    }

    fn get<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        referer: &str,
        query: &[(&str, &str)],
        cookie: Option<&HeaderValue>,
    ) -> Result<T, RequestError> {
        self.get_envelope(endpoint, referer, query.iter().copied(), cookie)?
            .into_data()
    }

    fn get_envelope<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        referer: &str,
        query: impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)>,
        cookie: Option<&HeaderValue>,
    ) -> Result<Envelope<T>, RequestError> {
        let request = self.envelope_request(endpoint, referer, query, cookie);
        self.read_envelope(request.call().map_err(http_error)?)
    }

    fn read_envelope<T: DeserializeOwned>(
        &self,
        response: Response,
    ) -> Result<Envelope<T>, RequestError> {
        let url = response.url().clone();
        let envelope = Envelope::read(response)?;
        self.transport.observe_api_code(&url, envelope.code);
        Ok(envelope)
    }

    fn envelope_request(
        &self,
        endpoint: &str,
        referer: &str,
        query: impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)>,
        cookie: Option<&HeaderValue>,
    ) -> Request<'_> {
        let mut request = self
            .transport
            .get(format!("{API}{endpoint}"))
            .query_pairs(query)
            .header("Referer", referer)
            .header("Accept", "application/json");
        if let Some(cookie) = cookie {
            request = request.no_redirect().header(header::COOKIE, cookie);
        }
        request
    }
}

impl app_core::Catalog for Api {
    fn user_agent(&self) -> &'static str {
        USER_AGENT
    }

    fn cache_stats(&self) -> CacheStats {
        self.cache.stats()
    }

    fn cache_generation(&self) -> u64 {
        self.cache.generation()
    }

    fn clear_cache(&self) {
        self.cache.clear();
        self.transport.invalidate();
        self.recent_details.clear();
        self.wbi_keys.clear();
        self.blocklists.clear();
        self.favorite_subscriptions.clear();
        self.watch_later_aids.clear();
        self.relation_lists.clear();
        self.play_infos.clear();
    }

    fn release_disk_backed_cache(&self) {
        self.cache.release_disk_backed();
    }

    fn set_cache_max_bytes(&self, max_bytes: u64) {
        self.cache.set_max_bytes(max_bytes);
        self.recent_details.clear();
    }

    fn set_persist_enabled(&self, enabled: bool) {
        self.cache.set_persist_enabled(enabled);
        self.transport.invalidate();
        self.recent_details.clear();
        self.play_infos.clear();
    }

    fn detail_for_playback(
        &self,
        id: &VideoId,
        cookie: Option<&HeaderValue>,
        authenticated: bool,
    ) -> Result<VideoDetail, RequestError> {
        self.video_detail(id, cookie, authenticated)?.into_video(authenticated)
    }
}

impl Api {
    fn video_detail(
        &self,
        id: &VideoId,
        cookie: Option<&HeaderValue>,
        authenticated: bool,
    ) -> Result<Detail, RequestError> {
        let aid;
        let query = match id {
            VideoId::Bv(bvid) => ("bvid", bvid.as_str()),
            VideoId::Av(id) => {
                aid = id.to_string();
                ("aid", aid.as_str())
            }
        };
        if cookie.is_none() && !authenticated {
            return self
                .public_envelope::<Detail>(PublicEndpoint::VideoDetail, [query])?
                .into_data()?
                .checked_id(id);
        }
        let key = cache::DetailKey::new(id, cookie, self.cache.generation(), self.transport.revision());
        let decode = |bytes: &[u8]| {
            let wire = serde_json::from_slice(bytes).map_err(|err| http_error(err.into()))?;
            Envelope::<Detail>::decode(wire)
        };
        if let Some(bytes) = self.recent_details.get(&key) {
            return decode(&bytes)?.into_data();
        }
        let request = self.envelope_request(PublicEndpoint::VideoDetail.path(), SITE, [query], cookie);
        let (response, bytes) = request.no_redirect().bytes().map_err(http_error)?;
        if !response.status().is_success() {
            return Err(http_error(HttpError::StatusCode(response.status().as_u16())));
        }
        let envelope = decode(&bytes)?;
        self.transport.observe_api_code(response.url(), envelope.code);
        let detail = envelope.into_data()?.checked_id(id)?;
        if let Some(expires) = cache::expiry(&response, response.url(), Kind::Network) {
            self.recent_details
                .store(key, expires, bytes, self.cache.stats().max_bytes);
        }
        Ok(detail)
    }
}

impl app_core::Assets for Api {
    fn cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError> {
        self.fetch_cover(cover_url(url), 4 * 1024 * 1024)
    }

    fn sized_cover(&self, url: &str, size: CoverSize) -> Result<Arc<[u8]>, RequestError> {
        let request = sized_cover_url(url, size);
        let limit = 4 * 1024 * 1024;
        if size.is_video()
            && size.width < CoverSize::VIDEO.width
            && let Some(full) = cover_url(url)
            && request.as_ref() != Some(&full)
            && bili_image_host(&full)
            && full.query().is_none()
            && network::public_url(&full)
        {
            let (generation, bytes) = self.cache.lookup(cache::key(Kind::Image, &full, SITE));
            if let Some(bytes) = bytes
                && bytes.len() as u64 <= limit
                && generation == self.cache.generation()
            {
                return Ok(bytes);
            }
        }
        self.fetch_cover(request, limit)
    }

    fn width_cover(&self, url: &str, width: std::num::NonZeroU16) -> Result<Arc<[u8]>, RequestError> {
        self.fetch_cover(width_cover_url(url, width), 4 * 1024 * 1024)
    }

    fn original_cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError> {
        self.fetch_cover(original_image_url(url), 32 * 1024 * 1024)
    }

    fn write_live_photo(&self, url: &Url, output: &mut dyn std::io::Write) -> Result<(), RequestError> {
        let url = https_url(url.as_str())
            .ok_or_else(|| RequestError::Unavailable("无效的 Live Photo 视频链接。".into()))?;
        let mut response = self
            .transport
            .get(url.as_str())
            .independent()
            .header("Referer", SITE)
            .call()
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(http_error(HttpError::StatusCode(response.status().as_u16())));
        }
        std::io::copy(&mut response, output)
            .map_err(|error| RequestError::Retryable(error.to_string()))?;
        Ok(())
    }
}

pub(super) struct PagedBatch<T> {
    pub(super) items: Vec<T>,
    pub(super) has_more: bool,
    pub(super) total: Option<u64>,
}

pub(super) fn collect_pages_parallel<T: Send>(
    concurrency: usize,
    page_size: u64,
    fetch: impl Fn(u64) -> Result<PagedBatch<T>, RequestError> + Sync,
) -> Result<Vec<T>, RequestError> {
    const MAX_PLANNED_PAGES: u64 = 200;
    let first = fetch(1)?;
    let mut items = first.items;
    if !first.has_more {
        return Ok(items);
    }
    let workers = concurrency.max(1);
    let context = app_core::network::ReadContext::current();
    let fetch_range = |start: u64, end: u64| -> Vec<(u64, Result<PagedBatch<T>, RequestError>)> {
        let count = usize::try_from(end.saturating_sub(start).saturating_add(1)).unwrap_or(workers);
        let threads = workers.min(count).max(1);
        let next = AtomicU64::new(start);
        let earliest_error = AtomicU64::new(u64::MAX);
        let results = Mutex::new(Vec::with_capacity(count));
        thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    context.run(|| {
                        loop {
                            if context.cancelled() {
                                break;
                            }
                            let page = next.fetch_add(1, Ordering::Relaxed);
                            if page > end || page >= earliest_error.load(Ordering::Relaxed) {
                                break;
                            }
                            let result = fetch(page);
                            if result.is_err() {
                                earliest_error.fetch_min(page, Ordering::Relaxed);
                            }
                            let mut guard =
                                results.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            guard.push((page, result));
                        }
                    });
                });
            }
        });
        let mut collected = results.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
        collected.sort_unstable_by_key(|(page, _)| *page);
        collected
    };

    let mut next_page = 2_u64;
    if let Some(total) = first.total
        && page_size > 0
    {
        let planned_last = total
            .div_ceil(page_size)
            .min(next_page.saturating_add(MAX_PLANNED_PAGES - 1));
        if planned_last >= next_page {
            let pages = fetch_range(next_page, planned_last);
            if context.cancelled() {
                return Err(http_error(HttpError::Cancelled));
            }
            for (_, result) in pages {
                let batch = result?;
                items.extend(batch.items);
                if !batch.has_more {
                    return Ok(items);
                }
            }
            next_page = planned_last.saturating_add(1);
        }
    }

    loop {
        if context.cancelled() {
            return Err(http_error(HttpError::Cancelled));
        }
        let batch_end = next_page.saturating_add(workers as u64 - 1);
        let pages = fetch_range(next_page, batch_end);
        if context.cancelled() {
            return Err(http_error(HttpError::Cancelled));
        }
        for (_, result) in pages {
            let batch = result?;
            items.extend(batch.items);
            if !batch.has_more {
                return Ok(items);
            }
        }
        next_page = batch_end
            .checked_add(1)
            .ok_or_else(|| RequestError::InvalidResponse("分页页码超出范围。".into()))?;
    }
}

#[derive(Deserialize)]
struct Envelope<T> {
    code: i32,
    message: Option<String>,
    data: Option<T>,
}

impl<T> Envelope<T> {
    fn checked(self) -> Result<Option<T>, RequestError> {
        if self.code == 0 {
            Ok(self.data)
        } else {
            Err(api_error(self.code, self.message))
        }
    }

    fn into_data(self) -> Result<T, RequestError> {
        self.checked()?
            .ok_or_else(|| RequestError::InvalidResponse("哔哩哔哩未返回所需的数据。".into()))
    }
}

impl Envelope<Box<RawValue>> {
    fn read_raw(mut response: Response) -> Result<Self, RequestError> {
        if !response.status().is_success() {
            return Err(http_error(HttpError::StatusCode(response.status().as_u16())));
        }
        response.read_json().map_err(http_error)
    }
}

impl<T: DeserializeOwned> Envelope<T> {
    fn read(response: Response) -> Result<Self, RequestError> {
        Self::decode(Envelope::read_raw(response)?)
    }

    fn decode(Envelope { code, message, data }: Envelope<Box<RawValue>>) -> Result<Self, RequestError> {
        let data = if code == 0 {
            data.map(|data| serde_json::from_str(data.get()))
                .transpose()
                .map_err(|error| http_error(error.into()))?
        } else {
            None
        };
        Ok(Self { code, message, data })
    }
}

#[derive(Deserialize)]
struct Owner {
    name: String,
    mid: Option<NonZeroU64>,
    face: Option<String>,
}

#[derive(Deserialize)]
struct Detail {
    bvid: String,
    aid: Option<u64>,
    title: String,
    owner: Owner,
    pubdate: Option<u64>,
    stat: Option<WireVideoStats>,
    staff: Option<Vec<WireStaff>>,
    argue_info: Option<ArgueInfo>,
    desc: Option<String>,
    pic: Option<String>,
    cid: Option<u64>,
    pages: Option<Vec<Page>>,
    ugc_season: Option<Season>,
    redirect_url: Option<String>,
    rights: Option<Rights>,
    is_chargeable_season: Option<bool>,
    is_upower_exclusive: Option<Flag>,
    is_charge_video: Option<Flag>,
    is_upower_preview: Option<Flag>,
    is_upower_play: Option<Flag>,
}

impl Detail {
    fn supporter_access(&self) -> SupporterAccess {
        if !self.is_upower_exclusive.is_some_and(Flag::enabled)
            && !self.is_charge_video.is_some_and(Flag::enabled)
            && !self.is_upower_preview.is_some_and(Flag::enabled)
        {
            SupporterAccess::Unspecified
        } else if self.is_upower_play.is_some_and(Flag::enabled) {
            SupporterAccess::Unlocked
        } else if self.is_upower_preview.is_some_and(Flag::enabled) {
            SupporterAccess::Preview
        } else {
            SupporterAccess::Exclusive
        }
    }

    fn checked_id(self, id: &VideoId) -> Result<Self, RequestError> {
        let matches = match id {
            VideoId::Bv(bvid) => self.bvid == bvid.as_str(),
            VideoId::Av(aid) => self.aid == Some(aid.get()),
        };
        matches
            .then_some(self)
            .ok_or_else(|| RequestError::InvalidResponse("哔哩哔哩返回了其他视频的详情。".into()))
    }

    fn into_video(self, authenticated: bool) -> Result<VideoDetail, RequestError> {
        let bvid = canonical_bvid(&self.bvid)
            .ok_or_else(|| RequestError::Retryable("哔哩哔哩未返回有效的 BV 号。".into()))?;
        let interactive = self.rights.as_ref().is_some_and(|rights| rights.is_stein_gate != 0);
        let redirected_episode = self.redirected_episode();
        let access = if authenticated {
            self.check_redirect()
        } else {
            self.check_playback()
        };
        let supporter = self.supporter_access();
        let mut pages = self.pages.unwrap_or_default();
        pages.sort_unstable_by_key(|page| page.page);
        let parts = pages
            .chunk_by(|left, right| left.page == right.page)
            .filter_map(|pages| {
                let [page] = pages else { return None };
                let number = NonZeroU32::new(page.page?)?;
                if interactive && number != NonZeroU32::MIN {
                    return None;
                }
                let cid = NonZeroU64::new(page.cid?)?;
                (number != NonZeroU32::MIN || self.cid == page.cid).then(|| VideoPart {
                    number,
                    cid,
                    title: page.part.clone().unwrap_or_default(),
                    duration: page
                        .duration
                        .filter(|&seconds| seconds > 0)
                        .map(std::time::Duration::from_secs),
                })
            })
            .collect();
        let preview = supporter == SupporterAccess::Unspecified
            && self.rights.as_ref().is_some_and(|rights| rights.ugc_pay_preview != 0);
        Ok(VideoDetail {
            supporter,
            bvid,
            aid: self.aid.and_then(NonZeroU64::new),
            title: self.title,
            owner: self.owner.name,
            owner_id: self.owner.mid,
            owner_avatar: self.owner.face.as_deref().and_then(image_url).map(Into::into),
            published_at: self.pubdate.filter(|value| *value != 0),
            stats: self.stat.map(Into::into),
            staff: self.staff.into_iter().flatten().map(Into::into).collect(),
            warning: self
                .argue_info
                .and_then(|info| info.argue_msg)
                .filter(|message| !message.trim().is_empty())
                .or_else(|| preview.then(|| "该视频为专属视频，仅提供试看。".into())),
            description: self.desc.unwrap_or_default(),
            cover: self.pic.as_deref().and_then(image_url).map(Into::into),
            collection: self.ugc_season.and_then(Season::into_collection),
            interactive,
            redirected_episode,
            parts,
            playback: access,
        })
    }

    fn partial_reason(&self) -> streams::PartialReason {
        use streams::PartialReason;
        if self.supporter_access() == SupporterAccess::Preview {
            PartialReason::SupporterPreview
        } else if self.rights.as_ref().is_some_and(|rights| rights.ugc_pay_preview != 0) {
            PartialReason::PaidPreview
        } else {
            PartialReason::Unknown
        }
    }

    fn check_redirect(&self) -> Result<(), &'static str> {
        if self.redirect_url.as_ref().is_some_and(|url| !url.is_empty()) {
            return Err("此视频需要跳转到哔哩哔哩的其他页面。");
        }
        Ok(())
    }

    fn redirected_episode(&self) -> Option<NonZeroU64> {
        let url = https_url(self.redirect_url.as_deref()?)?;
        if url.host_str() != Some("www.bilibili.com") {
            return None;
        }
        url.path()
            .trim_end_matches('/')
            .strip_prefix("/bangumi/play/ep")?
            .parse()
            .ok()
    }

    fn check_playback(&self) -> Result<(), &'static str> {
        self.check_redirect()?;
        let rights = self.rights.as_ref();
        if matches!(self.supporter_access(), SupporterAccess::Preview | SupporterAccess::Unlocked)
            || rights.is_some_and(|rights| rights.ugc_pay_preview != 0)
        {
            return Ok(());
        }
        if self.supporter_access() == SupporterAccess::Exclusive {
            return Err("此视频为充电专属。");
        }
        if self.is_chargeable_season == Some(true) || rights.is_some_and(Rights::requires_payment) {
            return Err("此视频需要购买或开通会员。");
        }

        Ok(())
    }
}

#[derive(Deserialize)]
struct ArgueInfo {
    argue_msg: Option<String>,
}

#[derive(Deserialize)]
struct Page {
    cid: Option<u64>,
    page: Option<u32>,
    part: Option<String>,
    duration: Option<u64>,
}

#[derive(Deserialize)]
struct Season {
    id: Option<u64>,
    mid: Option<u64>,
    title: Option<String>,
    sections: Option<Vec<Section>>,
}

impl Season {
    fn into_collection(self) -> Option<Collection> {
        let episodes: Vec<_> = self
            .sections?
            .into_iter()
            .flat_map(|section| section.episodes.into_iter().flatten())
            .filter_map(SeasonEpisode::into_episode)
            .collect();
        (!episodes.is_empty()).then(|| Collection {
            id: self.id.and_then(NonZeroU64::new),
            owner: self.mid.and_then(NonZeroU64::new),
            title: self.title.unwrap_or_default(),
            episodes,
        })
    }
}

#[derive(Deserialize)]
struct Section {
    title: Option<String>,
    episodes: Option<Vec<SeasonEpisode>>,
}

#[derive(Deserialize)]
struct SeasonEpisode {
    bvid: Option<String>,
    aid: Option<u64>,
    cid: Option<u64>,
    title: Option<String>,
    page: Option<Page>,
    pages: Option<Vec<Page>>,
    arc: Option<SeasonArchive>,
}

impl SeasonEpisode {
    fn into_episode(self) -> Option<Episode> {
        let id = self
            .bvid
            .as_deref()
            .and_then(canonical_bvid)
            .map(VideoId::Bv)
            .or_else(|| {
                self.aid
                    .and_then(NonZeroU64::new)
                    .or_else(|| self.arc.as_ref()?.aid.and_then(NonZeroU64::new))
                    .map(VideoId::Av)
            })?;
        let page = self
            .page
            .filter(|page| page.page.and_then(NonZeroU32::new).is_some())
            .or_else(|| {
                let cid = NonZeroU64::new(self.cid?)?;
                self.pages?.into_iter().find(|page| page.cid == Some(cid.get()))
            });
        let part = page.as_ref().and_then(|page| page.page).and_then(NonZeroU32::new);
        let cid = page
            .as_ref()
            .map_or(self.cid, |page| page.cid)
            .and_then(NonZeroU64::new);
        let duration = page
            .and_then(|page| page.duration)
            .or_else(|| self.arc.as_ref().and_then(|arc| arc.duration))
            .filter(|&seconds| seconds > 0)
            .map(std::time::Duration::from_secs);
        let cover = self
            .arc
            .as_ref()
            .and_then(|arc| arc.pic.as_deref())
            .and_then(image_url)
            .map(Into::into);
        let title = self
            .title
            .filter(|title| !title.trim().is_empty())
            .or_else(|| self.arc.and_then(|arc| arc.title))
            .unwrap_or_else(|| match &id {
                VideoId::Bv(bvid) => bvid.to_string(),
                VideoId::Av(aid) => format!("av{aid}"),
            });
        Some(Episode {
            cover,
            cid,
            link: VideoLink { id, part, start: None },
            title,
            duration,
        })
    }
}

#[derive(Deserialize)]
struct SeasonArchive {
    aid: Option<u64>,
    title: Option<String>,
    pic: Option<String>,
    duration: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Rights {
    download: Option<u8>,
    pay: u8,
    ugc_pay: u8,
    ugc_pay_preview: u8,
    arc_pay: u8,
    free_watch: u8,
    is_stein_gate: u8,
}

impl Rights {
    fn requires_payment(&self) -> bool {
        self.free_watch == 0 && (self.pay != 0 || self.ugc_pay != 0 || self.arc_pay != 0)
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum Flag {
    Boolean(bool),
    Number(u8),
}

impl Flag {
    fn enabled(self) -> bool {
        match self {
            Self::Boolean(value) => value,
            Self::Number(value) => value != 0,
        }
    }
}

fn canonical_bvid(bvid: &str) -> Option<Bvid> {
    Bvid::parse(bvid).filter(|parsed| parsed.as_str() == bvid)
}

fn cover_url(url: &str) -> Option<Url> {
    sized_cover_url(url, CoverSize::VIDEO)
}

fn avatar_url(url: &str) -> Option<Url> {
    let side = std::num::NonZeroU16::new(128)?;
    sized_cover_url(url, CoverSize { width: side, height: side })
}

fn cover_dimensions(size: CoverSize) -> (u16, u16) {
    const VIDEO_WIDTHS: &[u16] = &[
        96, 112, 128, 144, 160, 176, 192, 224, 256, 288, 320, 384, 448, 512, 576, 640, 704, 768, 864,
        960, 1088, 1216, 1360, 1536,
    ];
    const POSTER_WIDTHS: &[u16] = &[
        96, 108, 120, 144, 168, 192, 216, 240, 288, 336, 360, 432, 504, 576, 648, 720, 816, 912, 1020,
        1152, 1296, 1440, 1536,
    ];
    let (width, height) = (size.width.get(), size.height.get());
    if width < 96 {
        return (width, height);
    }
    if width == height {
        let step = if width < 192 { 8 } else { 16 };
        let side = width.checked_next_multiple_of(step).unwrap_or(width);
        return (side, side);
    }
    let (widths, x, y) = if size.is_video() {
        (VIDEO_WIDTHS, 16, 9)
    } else if (u32::from(width) * 4).abs_diff(u32::from(height) * 3) <= 5 {
        (POSTER_WIDTHS, 3, 4)
    } else {
        return (width, height);
    };
    widths
        .iter()
        .map(|&w| (w, w / x * y))
        .find(|&(w, h)| w >= width && h >= height)
        .unwrap_or((width, height))
}

pub fn sized_cover_url(url: &str, size: CoverSize) -> Option<Url> {
    let (width, height) = cover_dimensions(size);
    Some(resize_cover_url(image_url(url)?, &format!("{width}w_{height}h_1c")))
}

pub fn width_cover_url(url: &str, width: std::num::NonZeroU16) -> Option<Url> {
    Some(resize_cover_url(original_image_url(url)?, &format!("{width}w")))
}

fn resize_cover_url(mut url: Url, resize: &str) -> Url {
    let path = url.path();
    let path = path
        .split_once('@')
        .and_then(|(original, suffix)| {
            let dimensions = suffix.strip_suffix("_1c.webp")?;
            let (width, height) = dimensions.split_once("w_")?;
            width.parse::<std::num::NonZeroU16>().ok()?;
            height.strip_suffix('h')?.parse::<std::num::NonZeroU16>().ok()?;
            Some(original)
        })
        .unwrap_or(path);
    let is_image = path.ends_with(".jpg")
        || path.ends_with(".jpeg")
        || path.ends_with(".png")
        || path.ends_with(".webp");
    if bili_image_host(&url) && is_image && !path.contains('@') && url.query().is_none() {
        url.set_path(&format!("{path}@{resize}.webp"));
    }
    url
}

fn http_error(error: HttpError) -> RequestError {
    match error {
        HttpError::Cooldown(reason, delay) => RequestError::Cooldown {
            reason: reason.explanation(),
            retry_after: Some(delay),
        },
        HttpError::StatusCode(401) => RequestError::SignIn("请登录或重新登录哔哩哔哩。".into()),
        HttpError::StatusCode(404 | 410 | 451) => {
            RequestError::Unavailable("此内容在哔哩哔哩上不可用。".into())
        }
        HttpError::StatusCode(403) => RequestError::PermissionDenied,
        HttpError::Timeout | HttpError::StatusCode(408 | 504) => {
            RequestError::Network(NetworkFailure::Timeout)
        }
        HttpError::Offline => RequestError::Network(NetworkFailure::Offline),
        HttpError::Transport => RequestError::Network(NetworkFailure::Unreachable),
        HttpError::Cancelled => RequestError::Unavailable(error.to_string()),
        HttpError::InvalidResponse | HttpError::InvalidJson { .. } => {
            RequestError::InvalidResponse("哔哩哔哩返回的数据不完整或格式有误。".into())
        }
        HttpError::StatusCode(_) => RequestError::Retryable("哔哩哔哩接口请求失败，请稍后重试。".into()),
    }
}

fn api_error(code: i32, message: Option<String>) -> RequestError {
    match code {
        -401 => return RequestError::RiskControl,
        -101 => return RequestError::SignIn("请登录或重新登录哔哩哔哩。".into()),
        -111 => return RequestError::Unavailable("操作未完成。".into()),
        -10403 => {
            return RequestError::Unavailable(
                "哔哩哔哩限制了此内容的播放，请在 B 站查看大会员或地区要求。".into(),
            );
        }
        ALREADY_LIKED => return RequestError::Unavailable("已经点过赞啦~".into()),
        -403 => return RequestError::PermissionDenied,
        -404 | 62002 | 62004 | 62012 => return RequestError::Unavailable("此内容不可用".into()),
        60004 => return RequestError::Unavailable("直播间不存在".into()),
        87008 => return RequestError::Unavailable("付费后可观看".into()),
        _ => {}
    }
    if let Some(reason) = network::CooldownReason::from_api_code(code) {
        return RequestError::Cooldown { reason: reason.explanation(), retry_after: None };
    }
    let reason = message
        .as_deref()
        .map(str::trim)
        .filter(|message| {
            !message.is_empty()
                && !message.eq_ignore_ascii_case("success")
                && !message.eq_ignore_ascii_case("ok")
        })
        .unwrap_or("请求失败");
    RequestError::Retryable(reason.into())
}

#[cfg(test)]
mod tests {
    use super::{
        CoverSize, Detail, Envelope, HttpError, RequestError, canonical_bvid, http_error,
        links::VideoLink, avatar_url, original_image_url, sized_cover_url, width_cover_url,
    };

    #[test]
    fn required_data_distinguishes_invalid_responses_from_platform_rejection() {
        let decode = |json| Envelope::<u64>::decode(serde_json::from_str(json).unwrap());
        assert_eq!(decode(r#"{"code":0,"data":42}"#).unwrap().into_data().unwrap(), 42);
        assert!(
            decode(r#"{"code":0,"data":null}"#)
                .unwrap()
                .checked()
                .unwrap()
                .is_none()
        );
        let missing = decode(r#"{"code":0,"data":null}"#).unwrap().into_data().unwrap_err();
        let malformed = decode(r#"{"code":0,"data":[]}"#).err().unwrap();
        for error in [missing, malformed] {
            assert!(matches!(error, RequestError::InvalidResponse(_)));
            assert!(error.can_retry());
        }
        let denied = decode(r#"{"code":-101,"data":[]}"#).unwrap().into_data().unwrap_err();
        assert!(denied.needs_sign_in());
        assert!(!denied.can_retry());
    }

    #[test]
    fn risk_control_does_not_prompt_for_login() {
        let wire =
            serde_json::from_str(r#"{"code":-401,"message":"非法访问","data":{"v_voucher":"private"}}"#)
                .unwrap();
        let error = Envelope::<u64>::decode(wire).unwrap().into_data().unwrap_err();
        assert!(!error.needs_sign_in());
        assert!(!error.can_retry());
        assert!(error.to_string().contains("安全验证"));
    }

    #[test]
    fn network_failures_and_permission_denials_have_distinct_retry_paths() {
        use super::NetworkFailure;
        assert!(matches!(
            http_error(HttpError::Offline),
            RequestError::Network(NetworkFailure::Offline)
        ));
        assert!(matches!(
            http_error(HttpError::Timeout),
            RequestError::Network(NetworkFailure::Timeout)
        ));
        assert!(matches!(http_error(HttpError::StatusCode(503)), RequestError::Retryable(_)));
        assert!(http_error(HttpError::StatusCode(401)).needs_sign_in());
        for error in [http_error(HttpError::StatusCode(403)), super::api_error(-403, None)] {
            assert!(matches!(error, RequestError::PermissionDenied));
            assert!(!error.can_retry());
            assert!(!error.needs_sign_in());
        }
    }

    #[test]
    fn request_validation_rejection_does_not_require_sign_in() {
        let error = Envelope::<u64>::decode(
            serde_json::from_str(r#"{"code":-111,"message":"csrf check failed"}"#).unwrap(),
        )
        .unwrap()
        .checked()
        .unwrap_err();
        assert!(!error.needs_sign_in(), "{error:?}");
        assert!(!error.can_retry(), "{error:?}");
        assert_eq!(error.to_string(), "操作未完成。");
    }

    #[test]
    fn duplicate_like_shows_friendly_feedback_without_the_api_error_code() {
        let error = Envelope::<u64>::decode(
            serde_json::from_str(r#"{"code":65006,"message":"重复点赞（65006）"}"#).unwrap(),
        )
        .unwrap()
        .checked()
        .unwrap_err();
        assert_eq!(error.to_string(), "已经点过赞啦~");
    }

    #[test]
    fn request_errors_prefer_actionable_reasons() {
        for message in [None, Some(" "), Some("Success"), Some("OK")] {
            assert_eq!(super::api_error(12345, message.map(str::to_owned)).to_string(), "请求失败");
        }
        let paid = super::api_error(87008, Some("付费观看".into()));
        assert!(!paid.can_retry());
        assert_eq!(paid.to_string(), "付费后可观看");
        let limited = super::api_error(-429, Some("too many requests".into()));
        assert!(matches!(limited, RequestError::Cooldown { retry_after: None, .. }));
        let blocked = http_error(HttpError::Cooldown(
            super::network::CooldownReason::RateLimited,
            std::time::Duration::from_millis(1001),
        ));
        assert_eq!(blocked.to_string(), "请求过于频繁，请在 2 秒后重试。");
        assert!(limited.can_retry());
        assert!(!limited.can_auto_retry());
        assert!(!blocked.can_auto_retry());
        assert!(RequestError::Retryable(String::new()).can_auto_retry());
        assert_eq!(limited.to_string(), "请求过于频繁，请稍后重试");
    }

    #[test]
    fn generic_request_errors_do_not_add_status_codes_to_user_messages() {
        let error = Envelope::<u64>::decode(
            serde_json::from_str(r#"{"code":12345,"message":"服务暂不可用"}"#).unwrap(),
        )
        .unwrap()
        .checked()
        .unwrap_err();
        assert_eq!(error.to_string(), "服务暂不可用");
        assert_eq!(
            http_error(HttpError::StatusCode(503)).to_string(),
            "哔哩哔哩接口请求失败，请稍后重试。"
        );
    }

    #[test]
    fn playback_restriction_shows_guidance_without_the_api_error_code() {
        for json in [
            r#"{"code":-10403}"#,
            r#"{"code":-10403,"message":"播放受限（-10403）"}"#,
        ] {
            let error = Envelope::<u64>::decode(serde_json::from_str(json).unwrap())
                .unwrap()
                .into_data()
                .unwrap_err();
            assert!(matches!(error, RequestError::Unavailable(_)), "{error:?}");
            assert_eq!(
                error.to_string(),
                "哔哩哔哩限制了此内容的播放，请在 B 站查看大会员或地区要求。"
            );
        }
    }

    fn cover_size(width: u16, height: u16) -> CoverSize {
        CoverSize {
            width: width.try_into().unwrap(),
            height: height.try_into().unwrap(),
        }
    }

    #[test]
    fn nearby_cover_sizes_share_cdn_requests_without_changing_crops() {
        let cover = "//i0.hdslb.com/cover.jpg";
        let request = |width, height| sized_cover_url(cover, cover_size(width, height)).unwrap();
        for (width, height) in [(384, 512), (398, 529), (423, 564), (432, 576)] {
            assert_eq!(request(width, height).path(), "/cover.jpg@432w_576h_1c.webp");
        }
        assert_ne!(request(433, 577), request(432, 576));
        assert_eq!(request(433, 244), request(434, 244));
        assert_eq!(request(192, 109), request(193, 109));
        assert_eq!(request(575, 323), request(576, 324));
        assert_eq!(request(612, 345), request(640, 360));
        for side in 369..=384 {
            assert_eq!(request(side, side), request(384, 384));
        }
        assert_ne!(request(385, 385), request(384, 384));
        assert_eq!(request(376, 375).path(), "/cover.jpg@376w_375h_1c.webp");
        assert_eq!(request(384, 384).path(), "/cover.jpg@384w_384h_1c.webp");
        assert_eq!(request(384, 480).path(), "/cover.jpg@384w_480h_1c.webp");
    }

    #[test]
    fn display_sizes_replace_prior_cover_crops_without_rewriting_other_transforms() {
        let cover = "//i0.hdslb.com/cover.jpg@300w_400h_1c.webp";
        assert_eq!(
            sized_cover_url(cover, cover_size(240, 320)).unwrap().as_str(),
            "https://i0.hdslb.com/cover.jpg@240w_320h_1c.webp"
        );
        for url in [
            "https://i0.hdslb.com/cover.jpg@300w_400h_1c.webp?token=fixture",
            "https://example.com/cover.jpg@300w_400h_1c.webp",
            "https://i0.hdslb.com/cover.jpg@other.webp",
        ] {
            assert_eq!(sized_cover_url(url, cover_size(240, 320)).unwrap().as_str(), url);
        }
    }

    #[test]
    fn uses_the_original_bilibili_image_for_cover_exports() {
        assert_eq!(
            original_image_url("//i0.hdslb.com/bfs/archive/cover.jpg@640w_360h_1c.webp")
                .unwrap()
                .as_str(),
            "https://i0.hdslb.com/bfs/archive/cover.jpg"
        );
        for url in [
            "https://i0.hdslb.com/bfs/archive/cover.jpg@640w.webp?token=fixture",
            "https://example.com/cover.jpg@640w.webp",
        ] {
            assert_eq!(original_image_url(url).unwrap().as_str(), url);
        }
    }

    #[test]
    fn width_cover_resizes_static_images_and_preserves_gif_animations() {
        let width = std::num::NonZeroU16::new(128).unwrap();
        assert_eq!(
            width_cover_url("//i0.hdslb.com/bfs/emote/smile.png", width)
                .unwrap()
                .as_str(),
            "https://i0.hdslb.com/bfs/emote/smile.png@128w.webp"
        );
        assert_eq!(
            width_cover_url("https://i0.hdslb.com/bfs/emote/sticker.webp", width)
                .unwrap()
                .as_str(),
            "https://i0.hdslb.com/bfs/emote/sticker.webp@128w.webp"
        );
        assert_eq!(
            width_cover_url("https://i0.hdslb.com/bfs/emote/animated.gif", width)
                .unwrap()
                .as_str(),
            "https://i0.hdslb.com/bfs/emote/animated.gif"
        );
        assert_eq!(
            avatar_url("//i0.hdslb.com/bfs/face/user.jpg").unwrap().as_str(),
            "https://i0.hdslb.com/bfs/face/user.jpg@128w_128h_1c.webp"
        );
    }

    fn detail() -> serde_json::Value {
        serde_json::json!({
            "aid": 64831882,
            "bvid": "BV1B7411m7LV",
            "title": "多 P 投稿",
            "owner": {"name": "UP 主"},
            "cid": 11,
            "pages": [{"page": 1, "cid": 11}, {"page": 2, "cid": 22}]
        })
    }

    #[test]
    fn supporter_preview_requires_explicit_detail_flags() {
        use app_core::streams::PartialReason;
        let mut data: Detail = serde_json::from_value(detail()).unwrap();
        assert_eq!(data.partial_reason(), PartialReason::Unknown);
        data.is_upower_exclusive = Some(super::Flag::Boolean(true));
        assert_eq!(data.partial_reason(), PartialReason::Unknown);
        data.is_upower_preview = Some(super::Flag::Boolean(true));
        data.is_upower_play = Some(super::Flag::Boolean(false));
        assert_eq!(data.partial_reason(), PartialReason::SupporterPreview);
        data.is_upower_play = Some(super::Flag::Boolean(true));
        assert_eq!(data.partial_reason(), PartialReason::Unknown);
    }

    #[test]
    fn api_requires_a_canonical_bvid() {
        assert!(canonical_bvid("BV1B7411m7LV").is_some());
        for invalid in ["bV1B7411m7LV", "BV1B7411m7L", "BV1B7411m7L-"] {
            assert!(canonical_bvid(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn matches_requested_ids_and_selects_the_requested_part() {
        let examples = [
            ("BV1B7411m7LV", 1, 11),
            ("https://www.bilibili.com/video/av64831882?p=2", 2, 22),
        ];
        for (link, number, cid) in examples {
            let link = VideoLink::parse(link).unwrap();
            let data: Detail = serde_json::from_value(detail()).unwrap();
            let video = data.checked_id(&link.id).unwrap().into_video(false).unwrap();
            assert_eq!(video.bvid.as_str(), "BV1B7411m7LV");
            let part = video.part(link.part).unwrap();
            assert_eq!(part.number.get(), number);
            assert_eq!(part.cid.get(), cid);
        }

        for link in ["av1", "BV1Q541167Qg"] {
            let link = VideoLink::parse(link).unwrap();
            let data: Detail = serde_json::from_value(detail()).unwrap();
            assert!(matches!(
                data.checked_id(&link.id),
                Err(RequestError::InvalidResponse(message)) if message.contains("其他视频")
            ));
        }
    }

    #[test]
    fn interactive_video_can_play_its_root() {
        let link = VideoLink::parse("BV1B7411m7LV").unwrap();
        let mut data = detail();
        data["rights"] = serde_json::json!({"is_stein_gate": 1});
        let data: Detail = serde_json::from_value(data).unwrap();
        let video = data.into_video(false).unwrap();
        assert!(video.interactive);
        assert_eq!(video.part(link.part).unwrap().cid.get(), 11);
        assert_eq!(video.parts.len(), 1);
    }

    #[test]
    fn explicit_parts_respect_video_restrictions() {
        let link = VideoLink::parse("https://www.bilibili.com/video/BV1B7411m7LV?p=2").unwrap();
        let mut data = detail();
        data["rights"] = serde_json::json!({"ugc_pay": 1});
        let data: Detail = serde_json::from_value(data).unwrap();
        let video = data.into_video(false).unwrap();
        assert!(matches!(video.part(link.part), Err(message) if message.contains("购买")));
        assert_eq!(video.parts.iter().map(|part| part.cid.get()).collect::<Vec<_>>(), [11, 22]);
    }

    #[test]
    fn unavailable_parts_do_not_fall_back_to_the_first_part() {
        let link = VideoLink::parse("https://www.bilibili.com/video/BV1B7411m7LV?p=3").unwrap();
        let data: Detail = serde_json::from_value(detail()).unwrap();
        let video = data.into_video(false).unwrap();
        assert!(matches!(
            video.part(link.part),
            Err(message) if message.contains("第 3 P")
        ));
    }

    #[test]
    fn keeps_only_unambiguous_parts_in_part_number_order() {
        let mut data = detail();
        data["pages"] = serde_json::json!([
            {"page": 4, "cid": 44, "part": "结尾"},
            {"page": 1, "cid": 99},
            {"page": 3, "cid": 0},
            {"page": 2, "cid": 22},
            {"page": 3, "cid": 33}
        ]);
        let data: Detail = serde_json::from_value(data).unwrap();
        let video = data.into_video(false).unwrap();

        assert!(video.part(None).is_err());
        assert_eq!(
            video
                .parts
                .iter()
                .map(|part| (part.number.get(), part.cid.get()))
                .collect::<Vec<_>>(),
            [(2, 22), (4, 44)]
        );
        assert_eq!(video.parts[1].title, "结尾");
    }

    #[test]
    fn flattens_collection_sections_and_preserves_the_target_part() {
        let mut data = detail();
        data["ugc_season"] = serde_json::json!({
            "title": "实况合集",
            "sections": [
                {"episodes": [
                    {"bvid": "BV1B7411m7LV", "title": "前篇", "cid": 22,
                     "page": {"page": 1}, "pages": [{"page": 2, "cid": 22}]},
                    {"bvid": "无效", "title": "失效"}
                ]},
                {"episodes": [
                    {"aid": 64831882, "title": "后篇", "cid": 22,
                     "pages": [{"page": 1, "cid": 11}, {"page": 2, "cid": 22}]},
                    {"bvid": "BV1Q541167Qg", "arc": {"title": "附录", "pic": "//i0.hdslb.com/bfs/archive/extra.jpg"}}
                ]}
            ]
        });
        let data: Detail = serde_json::from_value(data).unwrap();
        let collection = data.into_video(false).unwrap().collection.unwrap();

        assert_eq!(collection.title, "实况合集");
        let episodes = collection.episodes;
        assert_eq!(
            episodes[2].cover.as_deref(),
            Some("https://i0.hdslb.com/bfs/archive/extra.jpg")
        );
        assert_eq!(
            episodes
                .iter()
                .map(|episode| episode.title.as_str())
                .collect::<Vec<_>>(),
            ["前篇", "后篇", "附录"]
        );
        assert_eq!(
            episodes[0].link,
            VideoLink::parse("https://www.bilibili.com/video/BV1B7411m7LV?p=1").unwrap()
        );
        assert_eq!(
            episodes[1].link,
            VideoLink::parse("https://www.bilibili.com/video/av64831882?p=2").unwrap()
        );
        assert_eq!(episodes[2].link, VideoLink::parse("BV1Q541167Qg").unwrap());
    }

    mod api_batch_cache_tests {
        use std::{
            collections::HashMap,
            convert::Infallible,
            net::SocketAddr,
            num::NonZeroU64,
            sync::{
                Arc, Mutex,
                atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
            },
            thread,
            time::SystemTime,
        };

        use app_core::{
            Catalog, NetworkPrefs,
            accounts::{Account, Cookies, LoginMethod, Session},
            cache::{CacheStats, Key, ResponseCache},
            danmaku::DanmakuService,
            favorites::{Favorites, SubscriptionId},
            feed::FeedActions,
            history::{WatchPoint, WatchProgress},
            links::{Bvid, VideoId},
            list::{HistoryKey, Library, WatchLaterCleanup, WatchLaterTransfer},
            network::{Priority, ReadScope},
            space::relations::{ConnectionEdit, RelationEdit, RelationList, RelationshipChange},
            subtitles::Subtitles,
            timeline::Timeline,
            video::VideoAccount,
            watch_sync::{WatchRemote, WatchReport},
        };
        use http::{HeaderValue, Request, Response, StatusCode};
        use http_body_util::Full;
        use hyper::{
            body::{Bytes, Incoming},
            server::conn::http1,
            service::service_fn,
        };
        use hyper_util::rt::TokioIo;
        use serde_json::json;
        use tokio::net::TcpListener;

        use crate::bilibili::{Api, space::SpaceClient};

        struct StubCache(AtomicU64);

        impl ResponseCache for StubCache {
            fn stats(&self) -> CacheStats {
                CacheStats {
                    image_bytes: 0,
                    network_bytes: 0,
                    memory_bytes: 0,
                    disk_bytes: 0,
                    max_bytes: 64 * 1024 * 1024,
                }
            }
            fn generation(&self) -> u64 {
                self.0.load(Ordering::Relaxed)
            }
            fn clear(&self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
            fn set_max_bytes(&self, _: u64) {}
            fn set_persist_enabled(&self, _: bool) {}
            fn lookup(&self, _: Key) -> (u64, Option<Arc<[u8]>>) {
                (self.generation(), None)
            }
            fn store(&self, _: u64, _: Key, _: Arc<[u8]>, _: SystemTime) {}
        }

        struct MockState {
            requests: Mutex<HashMap<String, usize>>,
            omit_fav_count: AtomicBool,
            fail_fav: AtomicBool,
            fail_writes: AtomicBool,
            guest_nav_no_keys: AtomicBool,
            fav_total: AtomicUsize,
            watch_later_total: AtomicUsize,
            mutual_total: AtomicUsize,
            quiet_total: AtomicUsize,
            last_play_time: AtomicU64,
        }

        impl MockState {
            fn new() -> Self {
                Self {
                    requests: Mutex::new(HashMap::new()),
                    omit_fav_count: AtomicBool::new(false),
                    fail_fav: AtomicBool::new(false),
                    fail_writes: AtomicBool::new(false),
                    guest_nav_no_keys: AtomicBool::new(false),
                    fav_total: AtomicUsize::new(85),
                    watch_later_total: AtomicUsize::new(85),
                    mutual_total: AtomicUsize::new(85),
                    quiet_total: AtomicUsize::new(45),
                    last_play_time: AtomicU64::new(12_000),
                }
            }

            fn count(&self, path: &str) -> usize {
                *self.requests.lock().unwrap().get(path).unwrap_or(&0)
            }

            fn total_requests(&self) -> usize {
                self.requests.lock().unwrap().values().sum()
            }

            fn reset(&self) {
                self.requests.lock().unwrap().clear();
            }
        }

        struct MockApi {
            addr: SocketAddr,
            state: Arc<MockState>,
            stop: Option<tokio::sync::oneshot::Sender<()>>,
            thread: Option<thread::JoinHandle<()>>,
        }

        impl Drop for MockApi {
            fn drop(&mut self) {
                if let Some(stop) = self.stop.take() {
                    let _ = stop.send(());
                }
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
            }
        }

        impl MockApi {
            fn start() -> Self {
                let state = Arc::new(MockState::new());
                let server_state = Arc::clone(&state);
                let (addr_tx, addr_rx) = std::sync::mpsc::channel();
                let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel();
                let thread = thread::spawn(move || {
                    let rt = tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .unwrap();
                    rt.block_on(async move {
                        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                        let _ = addr_tx.send(listener.local_addr().unwrap());
                        loop {
                            tokio::select! {
                                _ = &mut stop_rx => break,
                                accepted = listener.accept() => {
                                    let Ok((stream, _)) = accepted else { break };
                                    let st = Arc::clone(&server_state);
                                    tokio::spawn(async move {
                                        let io = TokioIo::new(stream);
                                        let svc = service_fn(move |req| {
                                            let st = Arc::clone(&st);
                                            async move { serve(req, st).await }
                                        });
                                        let _ = http1::Builder::new()
                                            .keep_alive(true)
                                            .serve_connection(io, svc)
                                            .await;
                                    });
                                }
                            }
                        }
                    });
                });
                let addr = addr_rx.recv().unwrap();
                Self {
                    addr,
                    state,
                    stop: Some(stop_tx),
                    thread: Some(thread),
                }
            }

            fn api(&self) -> Api {
                let prefs = NetworkPrefs { http2: false, retry_count: 0, ..Default::default() };
                let mut api = Api::with_network(
                    &prefs,
                    Arc::new(StubCache(AtomicU64::new(1))),
                    crate::MediaBudget::Standard,
                );
                api.transport.api_origin = Some(format!("http://{}", self.addr));
                api
            }
        }

        async fn serve(
            req: Request<Incoming>,
            state: Arc<MockState>,
        ) -> Result<Response<Full<Bytes>>, Infallible> {
            let path = req.uri().path().to_owned();
            let params: HashMap<String, String> = req
                .uri()
                .query()
                .map(|q| {
                    url::form_urlencoded::parse(q.as_bytes())
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect()
                })
                .unwrap_or_default();
            let has_cookie = req.headers().contains_key(http::header::COOKIE);
            *state.requests.lock().unwrap().entry(path.clone()).or_insert(0) += 1;

            let body = match path.as_str() {
                "/x/web-interface/nav" => {
                    if !has_cookie && state.guest_nav_no_keys.load(Ordering::Relaxed) {
                        json!({ "code": -101, "data": {} }).to_string()
                    } else {
                        json!({
                            "code": if has_cookie { 0 } else { -101 },
                            "data": {
                                "wbi_img": {
                                    "img_url": "https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png",
                                    "sub_url": "https://i0.hdslb.com/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png"
                                }
                            }
                        })
                        .to_string()
                    }
                }
                "/x/v3/fav/folder/collected/list" => {
                    if state.fail_fav.load(Ordering::Relaxed) {
                        json!({ "code": -500, "message": "temporary error" }).to_string()
                    } else {
                        let up_mid: u64 = params.get("up_mid").and_then(|v| v.parse().ok()).unwrap_or(1);
                        let pn: usize = params.get("pn").and_then(|v| v.parse().ok()).unwrap_or(1);
                        let ps: usize = params.get("ps").and_then(|v| v.parse().ok()).unwrap_or(20);
                        let total = state.fav_total.load(Ordering::Relaxed);
                        let start = (pn.saturating_sub(1)) * ps;
                        let end = (start + ps).min(total);
                        let base = up_mid * 1000;
                        let list: Vec<_> = (start..end)
                            .map(|i| json!({ "id": base + i as u64 + 1, "type": 21, "state": 0 }))
                            .collect();
                        let mut data = json!({ "list": list, "has_more": end < total });
                        if !state.omit_fav_count.load(Ordering::Relaxed) {
                            data["count"] = json!(total);
                        }
                        json!({ "code": 0, "data": data }).to_string()
                    }
                }
                "/x/v2/history/toview/web" => {
                    let pn: usize = params.get("pn").and_then(|v| v.parse().ok()).unwrap_or(1);
                    let ps: usize = params.get("ps").and_then(|v| v.parse().ok()).unwrap_or(20);
                    let total = state.watch_later_total.load(Ordering::Relaxed);
                    let start = (pn.saturating_sub(1)) * ps;
                    let end = (start + ps).min(total);
                    let list: Vec<_> =
                        (start..end).map(|i| json!({ "aid": 20_000 + i as u64 })).collect();
                    json!({ "code": 0, "data": { "count": total, "list": list } }).to_string()
                }
                "/x/relation/friends" | "/x/relation/whispers" => {
                    let total = if path.ends_with("friends") {
                        state.mutual_total.load(Ordering::Relaxed)
                    } else {
                        state.quiet_total.load(Ordering::Relaxed)
                    };
                    let base = if path.ends_with("friends") {
                        100_000_u64
                    } else {
                        200_000_u64
                    };
                    let list: Vec<_> = (0..total)
                        .map(|i| json!({ "mid": base + i as u64 + 1, "uname": format!("u{i}") }))
                        .collect();
                    json!({ "code": 0, "data": { "list": list, "total": total } }).to_string()
                }
                "/x/player/wbi/v2" | "/x/player/v2" => {
                    let cid: u64 = params.get("cid").and_then(|v| v.parse().ok()).unwrap_or(11);
                    let login_mid = if has_cookie { 42 } else { 0 };
                    let subtitles = if has_cookie && path.ends_with("/wbi/v2") {
                        json!([{
                            "lan": "zh-CN",
                            "lan_doc": "中文",
                            "subtitle_url": "//i0.hdslb.com/sub.json",
                            "type": 0
                        }])
                    } else {
                        json!([])
                    };
                    json!({
                        "code": 0,
                        "data": {
                            "aid": 64831882,
                            "cid": cid,
                            "login_mid": login_mid,
                            "last_play_cid": cid,
                            "last_play_time": state.last_play_time.load(Ordering::Relaxed),
                            "subtitle": { "subtitles": subtitles },
                            "view_points": [{ "type": 2, "from": 0, "to": 30, "content": "Intro" }],
                            "dm_mask": { "cid": cid, "fps": 30, "mask_url": "" }
                        }
                    })
                    .to_string()
                }
                "/x/v3/fav/season/fav"
                | "/x/v3/fav/season/unfav"
                | "/x/v2/history/toview/add"
                | "/x/v2/history/toview/v2/dels"
                | "/x/v2/history/toview/clear"
                | "/x/v2/history/toview/copy"
                | "/x/v2/history/toview/move"
                | "/x/v2/history/delete"
                | "/x/v2/history/clear"
                | "/x/relation/modify"
                | "/x/v2/history/report" => {
                    if state.fail_writes.load(Ordering::Relaxed) {
                        return Ok(Response::builder()
                            .status(StatusCode::INTERNAL_SERVER_ERROR)
                            .header("content-type", "application/json")
                            .body(Full::new(Bytes::from_static(b"{}")))
                            .unwrap());
                    }
                    json!({ "code": 0, "data": null }).to_string()
                }
                _ => json!({ "code": -404, "message": "not found" }).to_string(),
            };
            Ok(Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/json")
                .body(Full::new(Bytes::from(body)))
                .unwrap())
        }

        #[test]
        fn favorite_subscriptions_cache_isolates_accounts_and_invalidates_on_write_and_clear() {
            let server = MockApi::start();
            let api = server.api();
            let cookie_a = HeaderValue::from_static("SESSDATA=acct_a; bili_jct=csrf_a");
            let cookie_b = HeaderValue::from_static("SESSDATA=acct_b; bili_jct=csrf_b");
            let acct_a = VideoAccount {
                mid: NonZeroU64::new(1).unwrap(),
                cookie: &cookie_a,
                csrf: Some("csrf_a"),
                access_key: None,
            };
            let acct_b = VideoAccount {
                mid: NonZeroU64::new(2).unwrap(),
                cookie: &cookie_b,
                csrf: Some("csrf_b"),
                access_key: None,
            };

            let target_a = SubscriptionId::Season(NonZeroU64::new(1085).unwrap());
            let target_b = SubscriptionId::Season(NonZeroU64::new(2085).unwrap());
            let missing = SubscriptionId::Season(NonZeroU64::new(999_999).unwrap());

            assert!(api.is_favorite_subscription(&acct_a, target_a).unwrap());
            assert_eq!(server.state.count("/x/v3/fav/folder/collected/list"), 5);
            assert!(!api.is_favorite_subscription(&acct_a, missing).unwrap());
            assert!(!api.is_favorite_subscription(&acct_a, target_b).unwrap());
            assert_eq!(server.state.count("/x/v3/fav/folder/collected/list"), 5);

            assert!(api.is_favorite_subscription(&acct_b, target_b).unwrap());
            assert_eq!(server.state.count("/x/v3/fav/folder/collected/list"), 10);

            api.set_favorite_subscription(&acct_a, target_a, false).unwrap();
            server.state.reset();
            assert!(api.is_favorite_subscription(&acct_b, target_b).unwrap());
            assert_eq!(server.state.count("/x/v3/fav/folder/collected/list"), 0);
            assert!(api.is_favorite_subscription(&acct_a, target_a).unwrap());
            assert_eq!(server.state.count("/x/v3/fav/folder/collected/list"), 5);

            api.clear_cache();
            server.state.omit_fav_count.store(true, Ordering::Relaxed);
            server.state.fail_fav.store(true, Ordering::Relaxed);
            assert!(api.is_favorite_subscription(&acct_a, target_a).is_err());
            server.state.fail_fav.store(false, Ordering::Relaxed);
            server.state.reset();
            assert!(api.is_favorite_subscription(&acct_a, target_a).unwrap());
            assert!(server.state.count("/x/v3/fav/folder/collected/list") >= 5);
            let after_refill = server.state.count("/x/v3/fav/folder/collected/list");
            assert!(api.is_favorite_subscription(&acct_a, target_a).unwrap());
            assert_eq!(server.state.count("/x/v3/fav/folder/collected/list"), after_refill);
        }

        #[test]
        fn watch_later_contains_cache_invalidates_on_mutations_but_not_copy() {
            let server = MockApi::start();
            let api = server.api();
            let cookie = HeaderValue::from_static("SESSDATA=wl_acct; bili_jct=wl_csrf");
            let uid = NonZeroU64::new(42).unwrap();
            let present = NonZeroU64::new(20_084).unwrap();
            let missing = NonZeroU64::new(999_999).unwrap();

            assert!(api.watch_later_contains(&cookie, present).unwrap());
            assert_eq!(server.state.count("/x/v2/history/toview/web"), 5);
            assert!(!api.watch_later_contains(&cookie, missing).unwrap());
            assert_eq!(server.state.count("/x/v2/history/toview/web"), 5);

            api.transfer_watch_later(
                &cookie,
                "wl_csrf",
                &[present],
                NonZeroU64::MIN,
                WatchLaterTransfer::Copy,
                uid,
            )
            .unwrap();
            assert!(api.watch_later_contains(&cookie, present).unwrap());
            assert_eq!(server.state.count("/x/v2/history/toview/web"), 5);

            for mutate in [
                Box::new(|api: &Api| api.watch_later(&cookie, "wl_csrf", &VideoId::Av(present)))
                    as Box<dyn Fn(&Api) -> Result<(), app_core::RequestError>>,
                Box::new(|api: &Api| api.delete_watch_later(&cookie, "wl_csrf", &[present])),
                Box::new(|api: &Api| {
                    api.clear_watch_later(&cookie, "wl_csrf", WatchLaterCleanup::Completed)
                }),
                Box::new(|api: &Api| {
                    api.transfer_watch_later(
                        &cookie,
                        "wl_csrf",
                        &[present],
                        NonZeroU64::MIN,
                        WatchLaterTransfer::Move,
                        uid,
                    )
                }),
            ] {
                mutate(&api).unwrap();
                server.state.reset();
                assert!(api.watch_later_contains(&cookie, present).unwrap());
                assert_eq!(server.state.count("/x/v2/history/toview/web"), 5);
            }

            api.clear_cache();
            server.state.reset();
            assert!(api.watch_later_contains(&cookie, present).unwrap());
            assert_eq!(server.state.count("/x/v2/history/toview/web"), 5);
        }

        #[test]
        fn mutual_fans_and_quiet_following_cache_and_invalidate_on_relation_edits() {
            let server = MockApi::start();
            let api = server.api();
            let uid = NonZeroU64::new(42).unwrap();
            let target = NonZeroU64::new(99).unwrap();
            let cookies = Cookies::parse("SESSDATA=rel_sess; bili_jct=rel_csrf").unwrap();
            let session = Session::new(
                Account {
                    mid: uid,
                    name: "user".into(),
                    method: LoginMethod::Cookie,
                },
                cookies,
                None,
            );
            let space = SpaceClient::new(api.clone(), Some(session), None);

            let mut total_mutual = 0;
            for page in 1..=5_u64 {
                let result = space
                    .relation_list(&RelationList::MutualFans(uid), NonZeroU64::new(page).unwrap())
                    .unwrap();
                assert_eq!(result.has_more, page < 5);
                total_mutual += result.users.len();
            }
            assert_eq!(total_mutual, 85);
            assert_eq!(server.state.count("/x/relation/friends"), 1);

            let mut total_quiet = 0;
            for page in 1..=3_u64 {
                let result = space
                    .relation_list(&RelationList::QuietFollowing(uid), NonZeroU64::new(page).unwrap())
                    .unwrap();
                assert_eq!(result.has_more, page < 3);
                total_quiet += result.users.len();
            }
            assert_eq!(total_quiet, 45);
            assert_eq!(server.state.count("/x/relation/whispers"), 1);

            space
                .edit_relations(uid, RelationEdit::Relationship(target, RelationshipChange::Unfollow))
                .unwrap();
            server.state.reset();
            let _ = space
                .relation_list(&RelationList::MutualFans(uid), NonZeroU64::MIN)
                .unwrap();
            let _ = space
                .relation_list(&RelationList::QuietFollowing(uid), NonZeroU64::MIN)
                .unwrap();
            assert_eq!(server.state.count("/x/relation/friends"), 1);
            assert_eq!(server.state.count("/x/relation/whispers"), 1);

            let batch = space
                .edit_connections(
                    uid,
                    ConnectionEdit::Relationship(RelationshipChange::RemoveFan),
                    [target].into(),
                )
                .unwrap();
            assert_eq!(batch.completed.len(), 1);
            server.state.reset();
            let _ = space
                .relation_list(&RelationList::MutualFans(uid), NonZeroU64::MIN)
                .unwrap();
            assert_eq!(server.state.count("/x/relation/friends"), 1);

            api.clear_cache();
            server.state.reset();
            let _ = space
                .relation_list(&RelationList::MutualFans(uid), NonZeroU64::MIN)
                .unwrap();
            assert_eq!(server.state.count("/x/relation/friends"), 1);
        }

        #[test]
        fn video_open_consumers_share_single_player_request_with_guest_fallback_and_invalidation() {
            let server = MockApi::start();
            let api = server.api();
            let uid = NonZeroU64::new(42).unwrap();
            let bvid = Bvid::parse("BV1B7411m7LV").unwrap();
            let cid = NonZeroU64::new(11).unwrap();
            let other_cid = NonZeroU64::new(22).unwrap();
            let cookie = HeaderValue::from_static("SESSDATA=play_sess; bili_jct=play_csrf");

            thread::scope(|scope| {
                let h1 = scope.spawn(|| api.read_watch_point(uid, &bvid, cid, &cookie).unwrap());
                let h2 = scope.spawn(|| {
                    api.subtitle_tracks(&bvid, NonZeroU64::new(64831882), cid, Some(&cookie))
                        .unwrap()
                });
                let h3 = scope.spawn(|| api.video_chapters(&bvid, cid, Some(&cookie)).unwrap());
                let h4 = scope.spawn(|| api.danmaku_mask(&bvid, cid, Some(&cookie)).unwrap());
                let h5 = scope.spawn(|| api.last_watched_part(&bvid, cid, &cookie).unwrap());
                assert_eq!(
                    h1.join().unwrap(),
                    Some(WatchPoint {
                        cid,
                        progress: WatchProgress::At(std::time::Duration::from_secs(12)),
                    })
                );
                assert_eq!(h2.join().unwrap().len(), 1);
                assert_eq!(h3.join().unwrap().len(), 1);
                assert!(h4.join().unwrap().is_none());
                assert_eq!(h5.join().unwrap(), Some(cid));
            });
            assert_eq!(server.state.count("/x/player/wbi/v2"), 1);
            assert_eq!(server.state.count("/x/player/v2"), 0);

            assert_eq!(api.video_chapters(&bvid, cid, Some(&cookie)).unwrap().len(), 1);
            assert_eq!(server.state.count("/x/player/wbi/v2"), 1);

            assert_eq!(api.video_chapters(&bvid, other_cid, Some(&cookie)).unwrap().len(), 1);
            assert_eq!(server.state.count("/x/player/wbi/v2"), 2);

            server.state.last_play_time.store(45_000, Ordering::Relaxed);
            api.report_watch(
                &WatchReport {
                    season: None,
                    bvid: bvid.clone(),
                    aid: NonZeroU64::new(64831882).unwrap(),
                    point: WatchPoint {
                        cid,
                        progress: WatchProgress::At(std::time::Duration::from_secs(45)),
                    },
                },
                &cookie,
                "play_csrf",
            )
            .unwrap();
            assert_eq!(
                api.read_watch_point(uid, &bvid, cid, &cookie).unwrap(),
                Some(WatchPoint {
                    cid,
                    progress: WatchProgress::At(std::time::Duration::from_secs(45)),
                })
            );
            assert_eq!(server.state.count("/x/player/wbi/v2"), 3);

            server.state.reset();
            assert_eq!(api.video_chapters(&bvid, cid, None).unwrap().len(), 1);
            assert!(api.danmaku_mask(&bvid, cid, None).unwrap().is_none());
            assert_eq!(server.state.count("/x/player/wbi/v2"), 1);
            assert_eq!(server.state.count("/x/player/v2"), 0);

            api.clear_cache();
            server.state.guest_nav_no_keys.store(true, Ordering::Relaxed);
            server.state.reset();
            assert_eq!(api.video_chapters(&bvid, cid, None).unwrap().len(), 1);
            assert!(api.danmaku_mask(&bvid, cid, None).unwrap().is_none());
            assert_eq!(server.state.count("/x/player/wbi/v2"), 0);
            assert_eq!(server.state.count("/x/player/v2"), 1);
        }

        #[test]
        fn pre_cancelled_context_avoids_network_io_and_write_errors_still_invalidate() {
            let server = MockApi::start();
            let api = server.api();
            let uid = NonZeroU64::new(42).unwrap();
            let target = NonZeroU64::new(99).unwrap();
            let bvid = Bvid::parse("BV1B7411m7LV").unwrap();
            let cid = NonZeroU64::new(11).unwrap();
            let cookie = HeaderValue::from_static("SESSDATA=cancel_sess; bili_jct=cancel_csrf");
            let account = VideoAccount {
                mid: uid,
                cookie: &cookie,
                csrf: Some("cancel_csrf"),
                access_key: None,
            };
            let cookies = Cookies::parse("SESSDATA=cancel_sess; bili_jct=cancel_csrf").unwrap();
            let session = Session::new(
                Account {
                    mid: uid,
                    name: "user".into(),
                    method: LoginMethod::Cookie,
                },
                cookies,
                None,
            );
            let space = SpaceClient::new(api.clone(), Some(session), None);

            let scope = ReadScope::default();
            scope.cancel();
            scope.context(Priority::Interactive).run(|| {
                assert!(
                    api.is_favorite_subscription(&account, SubscriptionId::Season(target))
                        .is_err()
                );
                assert!(api.watch_later_contains(&cookie, target).is_err());
                assert!(
                    space
                        .relation_list(&RelationList::MutualFans(uid), NonZeroU64::MIN)
                        .is_err()
                );
                assert!(
                    space
                        .relation_list(&RelationList::QuietFollowing(uid), NonZeroU64::MIN)
                        .is_err()
                );
                assert!(api.read_watch_point(uid, &bvid, cid, &cookie).is_err());
                assert!(api.video_chapters(&bvid, cid, Some(&cookie)).is_err());
            });
            assert_eq!(server.state.total_requests(), 0);

            assert!(api.read_watch_point(uid, &bvid, cid, &cookie).unwrap().is_some());
            assert_eq!(server.state.count("/x/player/wbi/v2"), 1);

            api.delete_history(
                &cookie,
                "cancel_csrf",
                &[HistoryKey { business: "archive".into(), kid: cid }],
            )
            .unwrap();
            assert!(api.read_watch_point(uid, &bvid, cid, &cookie).unwrap().is_some());
            assert_eq!(server.state.count("/x/player/wbi/v2"), 2);

            api.clear_history(&cookie, "cancel_csrf").unwrap();
            assert!(api.read_watch_point(uid, &bvid, cid, &cookie).unwrap().is_some());
            assert_eq!(server.state.count("/x/player/wbi/v2"), 3);

            server.state.fail_writes.store(true, Ordering::Relaxed);
            assert!(
                api.report_watch(
                    &WatchReport {
                        season: None,
                        bvid: bvid.clone(),
                        aid: NonZeroU64::new(64831882).unwrap(),
                        point: WatchPoint {
                            cid,
                            progress: WatchProgress::At(std::time::Duration::from_secs(30)),
                        },
                    },
                    &cookie,
                    "cancel_csrf",
                )
                .is_err()
            );
            assert!(api.read_watch_point(uid, &bvid, cid, &cookie).unwrap().is_some());
            assert_eq!(server.state.count("/x/player/wbi/v2"), 4);

            server.state.reset();
            let _ = space
                .relation_list(&RelationList::MutualFans(uid), NonZeroU64::MIN)
                .unwrap();
            assert_eq!(server.state.count("/x/relation/friends"), 1);
            assert!(
                space
                    .edit_relations(
                        uid,
                        RelationEdit::Relationship(target, RelationshipChange::Unfollow),
                    )
                    .is_err()
            );
            let _ = space
                .relation_list(&RelationList::MutualFans(uid), NonZeroU64::MIN)
                .unwrap();
            assert_eq!(server.state.count("/x/relation/friends"), 2);
        }
    }
}
