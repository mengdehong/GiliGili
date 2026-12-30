use crate::{
    cache::CacheStats,
    links::{Bvid, VideoId, VideoLink},
    video::{Staff, VideoStats, VideoTarget},
};
use http::HeaderValue;
use media_core::playlist::EndBehavior;
use std::{
    fmt,
    sync::Arc,
    num::{NonZeroU16, NonZeroU32, NonZeroU64},
    time::Duration,
};
use url::Url;
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct VideoCard {
    pub bvid: Bvid,
    pub title: String,
    pub owner: String,
    pub owner_id: Option<NonZeroU64>,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub views: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SupporterAccess {
    #[default]
    Unspecified,
    Exclusive,
    Preview,
    Unlocked,
}

#[derive(Clone)]
pub struct VideoDetail {
    pub supporter: SupporterAccess,
    pub bvid: Bvid,
    pub aid: Option<NonZeroU64>,
    pub title: String,
    pub owner: String,
    pub owner_id: Option<NonZeroU64>,
    pub owner_avatar: Option<String>,
    pub published_at: Option<u64>,
    pub stats: Option<VideoStats>,
    pub staff: Vec<Staff>,
    pub warning: Option<String>,
    pub description: String,
    pub cover: Option<String>,
    pub collection: Option<Collection>,
    pub interactive: bool,
    pub redirected_episode: Option<NonZeroU64>,
    pub parts: Vec<VideoPart>,
    pub playback: Result<(), &'static str>,
}

#[derive(Clone)]
pub struct VideoPart {
    pub number: NonZeroU32,
    pub cid: NonZeroU64,
    pub title: String,
    pub duration: Option<Duration>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Episode {
    pub cover: Option<String>,
    pub link: VideoLink,
    pub cid: Option<NonZeroU64>,
    pub title: String,
    pub duration: Option<Duration>,
}

impl Episode {
    pub fn is_whole_video(&self) -> bool {
        self.link.part.is_none() && self.cid.is_none()
    }

    pub fn next_part(
        &self,
        video: &VideoDetail,
        current: NonZeroU32,
        behavior: EndBehavior,
        queue_len: usize,
    ) -> Option<NonZeroU32> {
        if !self.is_whole_video()
            || matches!(behavior, EndBehavior::Stop | EndBehavior::RepeatCurrent)
            || video.interactive
            || video.parts.len() < 2
            || !video.matches_id(&self.link.id)
        {
            return None;
        }
        let index = video.parts.iter().position(|part| part.number == current)?;
        let next = video.parts.get(index + 1).or_else(|| {
            (behavior == EndBehavior::RepeatList && queue_len == 1).then(|| &video.parts[0])
        })?;
        (next.number != current).then_some(next.number)
    }

    pub fn playback_link(&self, from_beginning: bool) -> VideoLink {
        let mut link = self.link.clone();
        if from_beginning {
            link.start = Some(std::time::Duration::ZERO);
        }
        link
    }
}

#[derive(Clone)]
pub struct Collection {
    pub id: Option<NonZeroU64>,
    pub owner: Option<NonZeroU64>,
    pub title: String,
    pub episodes: Vec<Episode>,
}

impl VideoDetail {
    /// Build a public page link from canonical metadata, without inheriting
    /// redirect, tracking or stream parameters from the incoming URL.
    pub fn share_link(&self, part: Option<NonZeroU32>, start: Option<Duration>) -> VideoLink {
        VideoLink { id: VideoId::Bv(self.bvid.clone()), part, start }
    }

    pub fn target(&self) -> Option<VideoTarget> {
        Some(VideoTarget { aid: self.aid?, bvid: self.bvid.clone() })
    }

    pub fn matches_id(&self, id: &VideoId) -> bool {
        match id {
            VideoId::Bv(bvid) => bvid == &self.bvid,
            VideoId::Av(aid) => Some(*aid) == self.aid,
        }
    }

    pub fn part(&self, requested: Option<NonZeroU32>) -> Result<&VideoPart, String> {
        self.playback.map_err(str::to_owned)?;
        let number = requested.unwrap_or(NonZeroU32::MIN);
        self.parts
            .iter()
            .find(|part| part.number == number)
            .ok_or_else(|| match requested {
                Some(number) => format!("此视频没有可播放的第 {number} P。"),
                None => "哔哩哔哩未提供可播放的分 P。".into(),
            })
    }
}

#[derive(Clone, Debug)]
pub enum RequestError {
    Network(crate::network::NetworkFailure),
    PermissionDenied,
    /// Service throttling. Only local descriptions are safe to present.
    Cooldown {
        reason: &'static str,
        retry_after: Option<Duration>,
    },
    RiskControl,
    Retryable(String),
    InvalidResponse(String),
    Unavailable(String),
    SignIn(String),
    PlaybackRestricted(crate::streams::PlaybackRestriction),
}

impl RequestError {
    pub fn diagnostic(&self) -> &'static str {
        match self {
            Self::Network(reason) => reason.explanation(),
            Self::PermissionDenied => "权限不足",
            Self::Cooldown { .. } => "请求受限",
            Self::RiskControl => "请求被风控拦截",
            Self::Retryable(_) => "请求失败",
            Self::InvalidResponse(_) => "响应格式有误",
            Self::Unavailable(_) | Self::PlaybackRestricted(_) => "内容不可用",
            Self::SignIn(_) => "需要登录",
        }
    }

    pub fn can_retry(&self) -> bool {
        self.can_auto_retry() || matches!(self, Self::Cooldown { .. })
    }

    pub fn can_auto_retry(&self) -> bool {
        matches!(self, Self::Network(_) | Self::Retryable(_) | Self::InvalidResponse(_))
    }

    pub fn needs_sign_in(&self) -> bool {
        matches!(self, Self::SignIn(_))
    }
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(failure) => f.write_str(failure.explanation()),
            Self::RiskControl => f.write_str("B 站拦截了本次请求，可能需要安全验证。"),
            Self::PermissionDenied => f.write_str("没有权限访问此内容。"),
            Self::Cooldown { reason, retry_after } => match retry_after {
                Some(delay) => {
                    let seconds = delay.as_secs().saturating_add(u64::from(delay.subsec_nanos() > 0));
                    write!(f, "{reason}，请在 {seconds} 秒后重试。")
                }
                None => write!(f, "{reason}，请稍后重试"),
            },
            Self::Retryable(message)
            | Self::InvalidResponse(message)
            | Self::Unavailable(message)
            | Self::SignIn(message) => f.write_str(message),
            Self::PlaybackRestricted(restriction) => f.write_str(restriction.explanation()),
        }
    }
}

impl std::error::Error for RequestError {}

pub fn https_url(url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    (url.scheme() == "https"
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

pub fn image_url(url: &str) -> Option<Url> {
    if url.starts_with("//") {
        https_url(&format!("https:{url}"))
    } else if let Some(path) = url.strip_prefix("http://") {
        https_url(&format!("https://{path}"))
    } else {
        https_url(url)
    }
}

pub fn original_image_url(address: &str) -> Option<Url> {
    let mut url = image_url(address)?;
    if bili_image_host(&url)
        && url.query().is_none()
        && let Some((path, _)) = url.path().split_once('@')
    {
        let path = path.to_owned();
        url.set_path(&path);
    }
    Some(url)
}

pub fn bili_image_host(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|host| host == "hdslb.com" || host.ends_with(".hdslb.com"))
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

pub fn width_cover_url(url: &str, width: NonZeroU16) -> Option<Url> {
    Some(resize_cover_url(original_image_url(url)?, &format!("{width}w")))
}

fn resize_cover_url(mut url: Url, resize: &str) -> Url {
    let path = url.path();
    let path = path
        .split_once('@')
        .and_then(|(original, suffix)| {
            let dimensions = suffix.strip_suffix("_1c.webp")?;
            let (width, height) = dimensions.split_once("w_")?;
            width.parse::<NonZeroU16>().ok()?;
            height.strip_suffix('h')?.parse::<NonZeroU16>().ok()?;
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CoverSize {
    pub width: NonZeroU16,
    pub height: NonZeroU16,
}

impl CoverSize {
    pub const VIDEO: Self = Self {
        width: NonZeroU16::new(640).unwrap(),
        height: NonZeroU16::new(360).unwrap(),
    };

    pub fn is_video(self) -> bool {
        let width = u32::from(self.width.get());
        let height = u32::from(self.height.get());
        (width * 9).abs_diff(height * 16) <= 16
    }

    pub fn rgba_bytes(self) -> usize {
        usize::from(self.width.get())
            .saturating_mul(usize::from(self.height.get()))
            .saturating_mul(4)
    }

    pub fn satisfies(self, requested: Self) -> bool {
        let matches = |cached: NonZeroU16, requested: NonZeroU16| {
            (requested.get()..=requested.get().saturating_add(1)).contains(&cached.get())
        };
        matches(self.width, requested.width) && matches(self.height, requested.height)
    }
}

pub trait Assets {
    fn cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError>;
    fn sized_cover(&self, url: &str, size: CoverSize) -> Result<Arc<[u8]>, RequestError>;
    fn width_cover(&self, url: &str, width: NonZeroU16) -> Result<Arc<[u8]>, RequestError>;
    fn original_cover(&self, url: &str) -> Result<Arc<[u8]>, RequestError>;
    fn write_live_photo(&self, url: &Url, output: &mut dyn std::io::Write) -> Result<(), RequestError>;
}

pub trait Catalog: Assets {
    fn detail_for_playback(
        &self,
        id: &VideoId,
        cookie: Option<&HeaderValue>,
        authenticated: bool,
    ) -> Result<VideoDetail, RequestError>;
    fn cache_stats(&self) -> CacheStats;
    fn cache_generation(&self) -> u64;
    fn clear_cache(&self);
    fn release_disk_backed_cache(&self);
    fn set_cache_max_bytes(&self, max_bytes: u64);
    fn set_persist_enabled(&self, enabled: bool);
    fn user_agent(&self) -> &'static str;
}

#[cfg(test)]
mod tests {
    use super::{CoverSize, NonZeroU16, original_image_url, sized_cover_url, width_cover_url};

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
        let width = NonZeroU16::new(128).unwrap();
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
            sized_cover_url("//i0.hdslb.com/bfs/face/user.jpg", cover_size(128, 128))
                .unwrap()
                .as_str(),
            "https://i0.hdslb.com/bfs/face/user.jpg@128w_128h_1c.webp"
        );
    }
}
