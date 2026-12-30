//! Convert shared prose into a bounded presentation model. URL parsing stays
//! off the UI thread. External URLs and unresolved short links remain inert.
use std::collections::BTreeMap;

use app_core::{
    VideoDetail,
    comments::{Comment, Emote, EmoteSize},
    links::{LinkTarget, PageLink},
};
use ui_model::comments::{self, Fragment, InlineAction, InlineIcon};

use crate::catalog::{self, Target};

const MAX_RUNS: usize = 192;
const MAX_ACTIONS: usize = 64;
const MAX_MESSAGE: usize = 16 * 1024;
const MAX_META: usize = 96;
const MAX_IMAGES: usize = 9;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Jump(u64),
    Open(Target),
    Search(String),
    Web(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkIcon {
    Search,
    Link,
    Video,
    Comment,
}

impl LinkIcon {
    fn from_inline(icon: Option<InlineIcon<'_>>) -> Option<Self> {
        match icon? {
            InlineIcon::Search => Some(Self::Search),
            InlineIcon::Link | InlineIcon::Remote(_) => Some(Self::Link),
            InlineIcon::Video => Some(Self::Video),
            InlineIcon::Comment => Some(Self::Comment),
        }
    }
}

impl Action {
    fn from_inline(action: InlineAction) -> Option<Self> {
        Some(match action {
            InlineAction::Seek(seconds) => Self::Jump(seconds),
            InlineAction::Mention(uid) => Self::Open(Target::Creator(uid.into())),
            InlineAction::Open(url) => {
                if url.as_str().len() > 4096 {
                    return None;
                }
                if let Some(target) = LinkTarget::parse(url.as_str()).and_then(Target::from_link) {
                    return Some(Self::Open(target));
                }
                if let Some(PageLink::Search(term)) = PageLink::from_url(&url) {
                    return Some(Self::Search(term));
                }
                if matches!(url.scheme(), "http" | "https") && url.host_str().is_some() {
                    return Some(Self::Web(url.to_string()));
                }
                return None;
            }
        })
    }
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub action: Action,
}

#[derive(Clone, Debug)]
pub enum Run {
    Text(String),
    Link {
        label: String,
        icon: Option<LinkIcon>,
        index: usize,
    },
    Emote {
        source: String,
        large: bool,
        label: String,
    },
}

#[derive(Default)]
pub struct Prose {
    pub runs: Vec<Run>,
    pub choices: Vec<Choice>,
}

impl Prose {
    pub fn plain(message: &str) -> Self {
        Self {
            runs: vec![Run::Text(message.chars().take(MAX_MESSAGE).collect())],
            choices: vec![],
        }
    }

    pub fn has_large_emote(&self) -> bool {
        self.runs
            .iter()
            .any(|run| matches!(run, Run::Emote { large: true, .. }))
    }

    pub fn description(video: &VideoDetail, follow: bool) -> Self {
        let mut prose = Self::build(&video.description, None, true, follow);
        if follow {
            for staff in video.staff.iter().take(30) {
                if let Some(mid) = staff.mid {
                    prose.choice(
                        &format!("{}  {}", staff.name, staff.role),
                        Action::Open(Target::Creator(mid.into())),
                    );
                }
            }
        }
        prose
    }

    pub fn comment(comment: &Comment, timestamps: bool, follow: bool) -> Self {
        Self::build(&comment.message, Some(comment), timestamps, follow)
    }

    fn choice(&mut self, label: &str, action: Action) -> Option<usize> {
        if let Some(index) = self
            .choices
            .iter()
            .position(|existing| existing.action == action)
        {
            return Some(index);
        }
        if self.choices.len() >= MAX_ACTIONS {
            return None;
        }
        let index = self.choices.len();
        self.choices.push(Choice {
            label: label.trim().chars().take(96).collect(),
            action,
        });
        Some(index)
    }

    fn build(message: &str, comment: Option<&Comment>, timestamps: bool, follow: bool) -> Self {
        if message.len() > MAX_MESSAGE
            || comment.is_some_and(|c| {
                c.links.len() + c.emotes.len() + c.mentions.len() > MAX_META
                    || c.links.iter().any(|(k, l)| {
                        k.len() > 4096
                            || l.url.as_str().len() > 4096
                            || l.title.as_ref().is_some_and(|t| t.len() > 1024)
                    })
            })
        {
            return Self::plain(message);
        }
        let empty_emotes = BTreeMap::new();
        let empty_mentions = BTreeMap::new();
        let empty_links = BTreeMap::new();
        let body = comments::comment_body(
            message,
            comment.map_or(&empty_emotes, |c| &c.emotes),
            comment.map_or(&empty_mentions, |c| &c.mentions),
            comment.map_or(&empty_links, |c| &c.links),
            timestamps,
        );
        Self::from_body(message, body, follow)
    }

    pub fn preview(message: &str, emotes: &BTreeMap<String, Emote>) -> Self {
        if message.len() > MAX_MESSAGE || emotes.len() > MAX_META {
            return Self::plain(message);
        }
        let body = comments::CommentBody {
            fragments: comments::emote_parts(message, emotes),
            additional_links: vec![],
        };
        Self::from_body(message, body, false)
    }

    fn from_body(message: &str, body: comments::CommentBody<'_>, follow: bool) -> Self {
        if body.fragments.len() > MAX_RUNS {
            return Self::plain(message);
        }
        let mut result = Self::default();
        let allow = |action: &Action| matches!(action, Action::Jump(_)) || follow;
        for part in body.fragments {
            let span = match part {
                Fragment::Text(t) => Run::Text(if t.contains('$') {
                    comments::unicode_math(t)
                } else {
                    t.into()
                }),
                Fragment::Link {
                    label,
                    icon,
                    action,
                } => {
                    if let Some(act) = Action::from_inline(action).filter(allow)
                        && let Some(index) = result.choice(&label, act)
                    {
                        Run::Link {
                            label: label.into_owned(),
                            icon: LinkIcon::from_inline(icon),
                            index,
                        }
                    } else {
                        Run::Text(label.into_owned())
                    }
                }
                Fragment::Emote(emote) => {
                    if let Some(source) = emote_source(&emote.url) {
                        Run::Emote {
                            source,
                            large: emote.size == EmoteSize::Large,
                            label: emote.token.clone(),
                        }
                    } else {
                        Run::Text(emote.token.clone())
                    }
                }
            };
            result.runs.push(span);
        }
        if follow {
            for (label, action) in body.additional_links {
                if let Some(target) = Action::from_inline(action) {
                    result.choice(&label, target);
                }
            }
        }
        result
    }
}

/// Keep dimensions alongside the original source so a gallery can request
/// a useful decode size before the view receives its first bitmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub url: String,
    pub size: Option<(u32, u32)>,
}

const MAX_MOTION_ENTRIES: usize = 512;

fn motion_store() -> &'static std::sync::Mutex<std::collections::VecDeque<(String, String)>> {
    static STORE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::VecDeque<(String, String)>>,
    > = std::sync::OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()))
}

pub fn motion_source(url: &url::Url) -> Option<String> {
    let raw = url.as_str();
    if raw.len() > 4096 {
        return None;
    }
    app_core::https_url(raw).map(|u| u.to_string())
}

pub fn register_motion(still_url: &str, motion: &url::Url) -> Option<String> {
    let valid = motion_source(motion)?;
    let mut store = motion_store().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = store.iter().position(|(k, _)| k == still_url) {
        store.remove(pos);
    }
    if store.len() >= MAX_MOTION_ENTRIES {
        store.pop_front();
    }
    store.push_back((still_url.to_owned(), valid.clone()));
    Some(valid)
}

pub fn motion_for(still_url: &str) -> Option<String> {
    let store = motion_store().lock().unwrap_or_else(|e| e.into_inner());
    store
        .iter()
        .rev()
        .find(|(k, _)| k == still_url)
        .map(|(_, v)| v.clone())
}

impl Picture {
    pub fn motion(&self) -> Option<String> {
        motion_for(&self.url)
    }

    pub fn badge(&self) -> Option<&'static str> {
        ui_model::comments::picture_badge(&self.url, self.size)
    }
}

pub fn pictures(comment: &Comment) -> Vec<Picture> {
    images(&comment.pictures, MAX_IMAGES)
}

pub(crate) fn images(pictures: &[app_core::comments::Picture], limit: usize) -> Vec<Picture> {
    pictures
        .iter()
        .filter_map(|p| {
            let url = catalog::image_source(&p.url)?;
            if let Some(motion) = &p.motion {
                register_motion(&url, motion);
            }
            let size = (p.width > 0 && p.height > 0).then_some((p.width, p.height));
            Some(Picture { url, size })
        })
        .take(limit)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedMedia {
    pub path: std::path::PathBuf,
    pub filename: String,
    pub mime: String,
    pub is_video: bool,
}

pub fn media_stem_and_ext(
    address: &str,
    default_stem: &str,
    fallback_ext: &str,
) -> (String, String) {
    app_core::image_url(address)
        .and_then(|url| {
            let segment = url.path_segments()?.next_back()?.split('@').next()?;
            let (raw_stem, raw_ext) = segment.rsplit_once('.')?;
            if raw_stem.is_empty()
                || !(1..=10).contains(&raw_ext.len())
                || !raw_ext.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                return None;
            }
            let stem: String = raw_stem
                .chars()
                .take(80)
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            Some((stem, raw_ext.to_ascii_lowercase()))
        })
        .unwrap_or_else(|| (default_stem.to_owned(), fallback_ext.to_owned()))
}

pub fn image_format_meta(
    bytes: &[u8],
) -> Result<(&'static str, &'static str), app_core::RequestError> {
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => Ok(("png", "image/png")),
        Ok(image::ImageFormat::Jpeg) => Ok(("jpg", "image/jpeg")),
        Ok(image::ImageFormat::WebP) => Ok(("webp", "image/webp")),
        Ok(image::ImageFormat::Gif) => Ok(("gif", "image/gif")),
        Ok(image::ImageFormat::Avif) => Ok(("avif", "image/avif")),
        _ => Err(app_core::RequestError::InvalidResponse(
            "无法识别原图格式。".into(),
        )),
    }
}

pub fn live_photo_source(
    app: &app_core::Application,
    motion_url: &str,
    id: u64,
    muted: bool,
) -> Option<serde_json::Value> {
    let url = app_core::https_url(motion_url)
        .map(String::from)
        .or_else(|| catalog::safe_relative_media_url(motion_url).map(str::to_owned))?;
    Some(serde_json::json!({
        "id": id,
        "video": [url],
        "audio": [],
        "referer": "https://www.bilibili.com/",
        "userAgent": app.catalog().user_agent(),
        "videoMimeType": "video/mp4",
        "playing": true,
        "muted": muted,
        "systemMedia": false,
        "pauseOnDisconnect": false,
    }))
}

pub fn width_thumbnail(url: &str, width: u16) -> Option<String> {
    if let Some(path) = catalog::safe_relative_image_path(url) {
        return Some(path.to_owned());
    }
    let original = catalog::image_source(url)?;
    let resized = app_core::width_cover_url(&original, width.try_into().ok()?)?;
    app_core::bili_image_host(&resized).then(|| resized.into())
}

pub fn emote_source(url: &str) -> Option<String> {
    width_thumbnail(url, 128)
}

pub fn thumbnail(url: &str, side: u16) -> Option<String> {
    thumbnail_size(url, side, side)
}

pub fn thumbnail_size(url: &str, width: u16, height: u16) -> Option<String> {
    if let Some(path) = catalog::safe_relative_image_path(url) {
        return Some(path.to_owned());
    }
    let original = catalog::image_source(url)?;
    Some(
        app_core::sized_cover_url(
            &original,
            app_core::CoverSize {
                width: width.try_into().ok()?,
                height: height.try_into().ok()?,
            },
        )?
        .into(),
    )
}

pub fn posted(seconds: u64) -> String {
    if seconds == 0 {
        String::new()
    } else {
        comments::timestamp_label(seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_video_ids_web_links_keywords_and_math_are_rendered() {
        let mut links = BTreeMap::new();
        links.insert(
            "老吴".into(),
            app_core::comments::CommentLink {
                url: "https://search.bilibili.com/all?keyword=%E8%80%81%E5%90%B4"
                    .parse()
                    .unwrap(),
                title: None,
                icon: None,
                kind: app_core::comments::CommentLinkKind::WordSearch { match_once: true },
            },
        );
        let comment = Comment {
            id: std::num::NonZeroU64::MIN,
            root: None,
            parent: None,
            author: app_core::comments::Author::default(),
            message: "老吴 1:02:03 和 0:15，av123 0:15，https://example.org/11:23，$x^2$。".into(),
            posted_at: 0,
            ip_location: None,
            likes: 0,
            vote: app_core::comments::Vote::None,
            reply_count: 0,
            previews: vec![],
            pictures: vec![],
            emotes: BTreeMap::new(),
            mentions: BTreeMap::new(),
            links,
            folded: false,
            pin: None,
            author_liked: false,
            author_replied: false,
            commercial: false,
        };
        let text = Prose::comment(&comment, true, true);
        assert_eq!(text.choices.len(), 5);
        assert_eq!(text.choices[0].action, Action::Search("老吴".into()));
        assert_eq!(text.choices[1].action, Action::Jump(3723));
        assert_eq!(text.choices[2].action, Action::Jump(15));
        assert!(matches!(
            text.choices[3].action,
            Action::Open(Target::Online(_))
        ));
        assert_eq!(
            text.choices[4].action,
            Action::Web("https://example.org/11:23".into())
        );
        assert!(text.runs.iter().any(|r| matches!(
            r,
            Run::Link {
                label,
                icon: Some(LinkIcon::Search),
                ..
            } if label == "老吴"
        )));
        assert!(text.runs.iter().any(|r| matches!(
            r,
            Run::Link {
                label,
                icon: Some(LinkIcon::Link),
                ..
            } if label == "https://example.org/11:23"
        )));
        assert!(
            text.runs
                .iter()
                .any(|r| matches!(r, Run::Text(t) if t.contains("x²")))
        );
    }

    #[test]
    fn comment_anchor_remains_distinct_and_relative_seek_is_scoped() {
        let raw = "00:30 https://www.bilibili.com/video/av123?comment_root_id=123&comment_secondary_id=456";
        let text = Prose::build(raw, None, false, true);
        assert!(
            matches!(&text.choices[..],[Choice{action:Action::Open(Target::Comment(_,anchor)),..}] if anchor.id.get()==456&&anchor.root.is_some_and(|r|r.get()==123))
        );
        let local = Prose::build(raw, None, true, false);
        assert!(matches!(
            &local.choices[..],
            [Choice {
                action: Action::Jump(30),
                ..
            }]
        ));
        assert!(
            Prose::build(&"av123 ".repeat(500), None, true, true)
                .choices
                .is_empty()
        );
    }

    #[test]
    fn pictures_preserve_valid_https_motion_urls_and_export_media_uniquely() {
        let input = vec![
            app_core::comments::Picture {
                url: "https://i0.hdslb.com/bfs/new_dyn/live.jpg".into(),
                width: 1080,
                height: 1440,
                motion: Some("https://i0.hdslb.com/bfs/new_dyn/live.mp4".parse().unwrap()),
            },
            app_core::comments::Picture {
                url: "https://i0.hdslb.com/bfs/new_dyn/still.jpg".into(),
                width: 800,
                height: 600,
                motion: Some("http://insecure.example.com/bad.mp4".parse().unwrap()),
            },
        ];
        let converted = images(&input, 9);
        assert_eq!(converted.len(), 2);
        assert_eq!(
            converted[0].motion().as_deref(),
            Some("https://i0.hdslb.com/bfs/new_dyn/live.mp4")
        );
        assert_eq!(converted[1].motion(), None);
    }

    #[test]
    fn emote_source_resizes_static_emotes_and_preserves_gif_and_lightbox_originals() {
        assert_eq!(
            emote_source("https://i0.hdslb.com/bfs/emote/smile.png").as_deref(),
            Some("https://i0.hdslb.com/bfs/emote/smile.png@128w.webp")
        );
        assert_eq!(
            emote_source("https://i0.hdslb.com/bfs/emote/anim.gif").as_deref(),
            Some("https://i0.hdslb.com/bfs/emote/anim.gif")
        );
        let original = images(
            &[app_core::comments::Picture {
                url: "https://i0.hdslb.com/bfs/new_dyn/full.jpg".into(),
                width: 3840,
                height: 2160,
                motion: None,
            }],
            9,
        );
        assert_eq!(original[0].url, "https://i0.hdslb.com/bfs/new_dyn/full.jpg");
    }
}
