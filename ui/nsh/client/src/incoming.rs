//! Parse operating-system input without contacting a service. Only an
//! accepted short link may reach the existing, restricted link resolver.
//! Neither arbitrary prose nor an address goes through keyword search.

use app_core::{
    Application, RequestError,
    links::{CommentAnchor, LinkTarget, SHORT_LINK_HOSTS, VideoId},
    pgc::SeasonLink,
};
use url::Url;

use crate::catalog::Target;

const MAX_TEXT_BYTES: usize = 8192;

pub fn web_hosts() -> impl Iterator<Item = &'static str> {
    [
        "bilibili.com",
        "www.bilibili.com",
        "m.bilibili.com",
        "t.bilibili.com",
        "space.bilibili.com",
        "live.bilibili.com",
    ]
    .into_iter()
    .chain(SHORT_LINK_HOSTS)
}

#[derive(Clone, PartialEq, Eq)]
pub enum Incoming {
    Content(Target),
    Short(ShortLink),
}

/// Only a link admitted by the desktop grammar, without the supplied
/// query, fragment or surrounding text. No arbitrary URL constructor.
#[derive(Clone, PartialEq, Eq)]
pub struct ShortLink {
    url: Url,
    comment: Option<CommentAnchor>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Preview {
    pub title: String,
    pub cover: Option<String>,
    pub owner: String,
    pub duration: Option<std::time::Duration>,
}

pub fn preview(app: &Application, target: &Target) -> Option<Preview> {
    let Target::Online(link) = target else {
        return None;
    };
    let account = app.playback_account().ok()?;
    let video = app
        .catalog()
        .detail_for_playback(&link.id, account.cookie.as_ref(), account.authenticated)
        .ok()?;
    if !video.matches_id(&link.id) || video.redirected_episode.is_some() {
        return None;
    }
    let part = video
        .parts
        .iter()
        .find(|part| link.part.is_none_or(|n| n == part.number))?;
    Some(Preview {
        title: video.title,
        cover: crate::catalog::thumbnail(video.cover.as_deref(), 240),
        owner: video.owner,
        duration: part.duration,
    })
}

fn content(target: Target) -> Option<Incoming> {
    if let Target::Online(video) | Target::Comment(video, _) = &target
        && video
            .start
            .is_some_and(|t| t.as_micros() > i64::MAX as u128)
    {
        return None;
    }
    Some(Incoming::Content(target))
}

pub fn parse(input: &str) -> Option<Incoming> {
    if input.len() > MAX_TEXT_BYTES
        || input
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return None;
    }
    let text = input.trim();
    if let Some(link) = LinkTarget::parse(text) {
        if let LinkTarget::Short(mut url) = link {
            if let Some(series) = SeasonLink::from_short_url(&url) {
                return content(Target::series_at(series, &url)?);
            }
            let comment = CommentAnchor::parse(&url);
            url.set_query(None);
            url.set_fragment(None);
            return Some(Incoming::Short(ShortLink { url, comment }));
        }
        return content(Target::from_link(link)?);
    }
    // Standalone episode/season IDs are common in text shares.
    if text.starts_with("ep") || text.starts_with("ss") {
        return content(Target::Series(crate::series::direct(text)?));
    }
    None
}

impl ShortLink {
    pub fn host(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }

    pub fn resolve(&self, app: &Application) -> Result<Target, RequestError> {
        let resolved = app.links().resolve_short_link(&self.url)?;
        self.destination(resolved)
            .ok_or_else(|| RequestError::Unavailable("此短链接未指向可打开的内容。".into()))
    }

    fn destination(&self, link: LinkTarget) -> Option<Target> {
        let link = match (link, self.comment) {
            (LinkTarget::Video(video), Some(anchor)) => LinkTarget::VideoComment(video, anchor),
            (LinkTarget::Page(url), Some(anchor)) => LinkTarget::Page(anchor.url(&url)),
            (other, _) => other,
        };
        match content(Target::from_link(link)?)? {
            Incoming::Content(target) => Some(target),
            Incoming::Short(_) => None,
        }
    }
}

impl Incoming {
    /// A consent prompt must not echo free text, URL parameters or titles
    /// supplied by another application.
    pub fn description(&self) -> String {
        let target = match self {
            Self::Short(short) => {
                return format!(
                    "短链接来自 {}。确认后联网解析，仅打开支持的站内内容。",
                    short.url.host_str().unwrap_or_default()
                );
            }
            Self::Content(target) => target,
        };
        match target {
            Target::Online(link) | Target::Comment(link, _) => {
                let id = match &link.id {
                    VideoId::Bv(id) => id.to_string(),
                    VideoId::Av(id) => format!("av{id}"),
                };
                let kind = if matches!(target, Target::Comment(_, _)) {
                    "视频评论"
                } else {
                    "视频"
                };
                let part = link.part.map_or_else(String::new, |n| format!("  ·  P{n}"));
                let at = link
                    .start
                    .map_or_else(String::new, |t| format!("  ·  {} 秒", t.as_secs()));
                format!("{kind}  {id}{part}{at}")
            }
            Target::Live(room) => format!("直播间  {room}"),
            Target::Reading(doc) => format!("{}  {}", doc.label(), doc.key()),
            Target::Creator(at) => format!("UP 主空间  UID {}", at.uid),
            Target::Social(_) => "话题动态".into(),
            Target::Series(SeasonLink::Episode(id)) => format!("剧集  ep{id}"),
            Target::Series(SeasonLink::Season(id)) => format!("剧集  ss{id}"),
            Target::TimedSeries(_, time) => format!("番剧或影视 · {} 秒", time.as_secs()),
            Target::Series(_) => "番剧或影视".into(),
            Target::Offline(_) => "离线内容".into(),
            Target::Course(_) => "课堂".into(),
            Target::Note(_) => "笔记".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_retains_only_supported_identifiers_and_time() {
        let item = parse(
            "【示例标题】 https://www.bilibili.com/video/BV1B7411m7LV?p=2&t=73&tag=discard#reply12",
        )
        .unwrap();
        assert!(
            matches!(parse("https://www.bilibili.com/bangumi/play/ep42?t=73"),
            Some(Incoming::Content(Target::TimedSeries(SeasonLink::Episode(id), time))) if id.get() == 42 && time.as_secs() == 73)
        );
        let summary = item.description();
        assert!(
            summary.contains("视频评论") && summary.contains("P2") && summary.contains("73 秒")
        );
        assert!(!summary.contains("discard") && !summary.contains("标题"));
        assert!(matches!(item, Incoming::Content(Target::Comment(_, c)) if c.id.get()==12));
        assert!(matches!(
            parse("av64831882"),
            Some(Incoming::Content(Target::Online(_)))
        ));
        assert!(matches!(
            parse("https://b23.tv/ep123"),
            Some(Incoming::Content(Target::Series(_)))
        ));
        assert!(matches!(
            parse("https://live.bilibili.com/99"),
            Some(Incoming::Content(Target::Live(_)))
        ));
    }

    #[test]
    fn short_links_drop_sender_parameters_and_restore_typed_comment_after_resolution() {
        let Some(Incoming::Short(short)) = parse("https://b23.tv/abc12?tracking=discard#reply6")
        else {
            panic!()
        };
        assert_eq!(short.url.as_str(), "https://b23.tv/abc12");
        let link = LinkTarget::parse("av64831882").unwrap();
        assert!(matches!(short.destination(link), Some(Target::Comment(_, c)) if c.id.get()==6));
        assert!(
            short
                .destination(LinkTarget::parse("https://b23.tv/loop").unwrap())
                .is_none()
        );
        assert!(
            short
                .destination(LinkTarget::Page(Url::parse("https://example.org").unwrap()))
                .is_none()
        );
    }

    #[test]
    fn other_apps_cannot_submit_a_keyword_or_open_a_local_file() {
        for raw in [
            "Rust 编程",
            "1234",
            "https://search.bilibili.com/all?keyword=abc",
            "https://example.org/video/BV1B7411m7LV",
            "https://a@www.bilibili.com/video/BV1B7411m7LV",
            "https://www.bilibili.com:2345/video/av1",
            "file:///data/video/av1",
            "content://app/files/av23",
            "https://b23.tv.evil.example/abc",
            "b23.tv/path/to",
            "https://www.bilibili.com/video/av123?t=18446744073709551615",
            "bad\0 https://b23.tv/abc",
        ] {
            assert!(parse(raw).is_none());
        }
        assert!(
            parse(&format!(
                "{} https://b23.tv/abc",
                "a".repeat(MAX_TEXT_BYTES)
            ))
            .is_none()
        );
    }
}
