//! Adapt desktop dynamic details to the native reader. Preserve the ownership
//! of the outer post's discussion while showing the original text and media.
use app_core::{
    article::ArticleImage,
    dynamics::{Media, MediaKind, Post, Segment, Topic as DynamicTopic},
};
use ui_model::dynamics::{PlainAction, plain_actions};

use super::*;
use crate::social::{PostMedia, PostPreview};

const MAX_PREVIEW_SPANS: usize = 192;

fn push_plain_spans(plain: &str, topic: Option<&DynamicTopic>, spans: &mut Vec<ArticleSpan>) {
    let actions = plain_actions(plain, topic);
    if actions.is_empty() {
        if !plain.is_empty() {
            spans.push(ArticleSpan {
                text: plain.to_owned(),
                ..Default::default()
            });
        }
        return;
    }
    let mut start = 0;
    for (range, action) in actions {
        if range.start > start {
            spans.push(ArticleSpan {
                text: plain[start..range.start].to_owned(),
                ..Default::default()
            });
        }
        let link = match action {
            PlainAction::Topic(topic) => Some(topic.url()),
            PlainAction::Search(term) => Some(PageLink::search_url(&term)),
            PlainAction::Link(url) => Some(url),
        };
        spans.push(ArticleSpan {
            text: plain[range.clone()].to_owned(),
            link,
            ..Default::default()
        });
        start = range.end;
    }
    if start < plain.len() {
        spans.push(ArticleSpan {
            text: plain[start..].to_owned(),
            ..Default::default()
        });
    }
}

fn push_segment(segment: Segment, topic: Option<&DynamicTopic>, spans: &mut Vec<ArticleSpan>) {
    if let Segment::Text(s) = segment {
        push_plain_spans(&s, topic, spans);
        return;
    }
    let mut span = ArticleSpan::default();
    match segment {
        Segment::Text(_) => unreachable!(),
        Segment::Emoji { token, url, size } => {
            span.emoji_size = size;
            span.text = token;
            span.emoji = url;
        }
        Segment::Mention(person) => {
            span.text = format!("@{}", person.name.trim_start_matches('@'));
            span.link = Some(LinkTarget::user_home(person.id));
        }
        Segment::Topic(topic) => {
            span.text = format!("#{}#", topic.name.trim_matches('#'));
            span.link = Some(topic.url());
        }
        Segment::Link { label, url } => {
            span.text = label;
            span.link = Some(url);
        }
        Segment::Lottery { label, url } => {
            span.text = format!("🎁 {label}");
            span.link = url;
        }
    }
    spans.push(span);
}

fn text(kind: TextKind, value: String, link: Option<Url>) -> ArticleBlock {
    ArticleBlock::Text {
        kind,
        spans: vec![ArticleSpan {
            text: value,
            link,
            ..Default::default()
        }],
    }
}

#[derive(Default)]
struct Parts {
    blocks: Vec<ArticleBlock>,
    media: Vec<(usize, Media)>,
    reposts: Vec<RepostMeta>,
    originals: Vec<DynamicId>,
}

fn published_byline(published: &str, action: Option<&str>) -> Option<String> {
    let text = [Some(published.trim()), action.map(str::trim)]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    (!text.is_empty()).then_some(text)
}

fn format_duration(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds % 3600) / 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

fn strip_unit<'a>(raw: &'a str, unit: &str) -> Option<&'a str> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_suffix(unit)
        .or_else(|| trimmed.strip_prefix(unit))
        .unwrap_or(trimmed)
        .trim();
    (!stripped.is_empty()).then_some(stripped)
}

fn media_badge_and_meta(media: &Media, target: &Target) -> (Option<String>, Option<String>) {
    if matches!(target, Target::Live(_)) {
        return (Some("直播".into()), None);
    }
    match &media.kind {
        MediaKind::Video {
            duration,
            views,
            danmaku,
        } => {
            let badge = duration.map(format_duration);
            let stats = [
                views
                    .as_deref()
                    .and_then(|v| strip_unit(v, "播放"))
                    .map(|v| format!("播放 {v}")),
                danmaku
                    .as_deref()
                    .and_then(|v| strip_unit(v, "弹幕"))
                    .map(|v| format!("弹幕 {v}")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            (badge, (!stats.is_empty()).then_some(stats))
        }
        MediaKind::GameShare | MediaKind::Attachment(app_core::dynamics::AttachmentKind::Game) => {
            (None, Some("游戏".into()))
        }
        MediaKind::Attachment(app_core::dynamics::AttachmentKind::Product) => {
            (None, Some("商品".into()))
        }
        MediaKind::Attachment(_) | MediaKind::Other => (None, None),
    }
}

impl Parts {
    fn append(&mut self, post: Post, depth: usize) -> Result<(), RequestError> {
        if depth > 0 {
            self.blocks.push(ArticleBlock::Rule);
            self.reposts.push(RepostMeta {
                source: Source::post(post.id),
                author: post.author.as_ref().map(|p| Person {
                    id: p.id,
                    name: p.name.trim().chars().take(128).collect(),
                    avatar: p.avatar.as_deref().and_then(image_source),
                }),
                published: published_byline(&post.published, post.published_action.as_deref())
                    .map(|s| s.chars().take(128).collect()),
                title: post.title.trim().chars().take(256).collect(),
                topic: post.topic.clone(),
            });
            self.originals.push(post.id);
        }
        if post.commercial {
            self.blocks
                .push(text(TextKind::Quote, "含推广内容".into(), None));
        }
        if let Some(reason) = post.folded.filter(|s| !s.is_empty()) {
            self.blocks.push(text(TextKind::Quote, reason, None));
            return Ok(());
        }
        if !post.body.is_empty() {
            if post.body.len() > MAX_RUNS {
                return Err(unavailable());
            }
            let mut spans = Vec::with_capacity(post.body.len());
            for segment in post.body {
                push_segment(segment, post.topic.as_ref(), &mut spans);
                if spans.len() > MAX_RUNS {
                    return Err(unavailable());
                }
            }
            if !spans.is_empty() {
                self.blocks.push(ArticleBlock::Text {
                    kind: TextKind::Paragraph,
                    spans,
                });
            }
        }
        if post.full_text_in_opus {
            self.blocks.push(text(
                TextKind::Paragraph,
                "打开完整图文 ›".into(),
                Some(post.id.url()),
            ));
        }
        if let Some(caption) = post.caption.filter(|s| !s.is_empty()) {
            let mut spans = Vec::new();
            push_plain_spans(&caption, post.topic.as_ref(), &mut spans);
            if !spans.is_empty() {
                self.blocks.push(ArticleBlock::Text {
                    kind: TextKind::Quote,
                    spans,
                });
            }
        }
        if depth > 0 {
            if let Some(vote) = post.vote_title.filter(|s| !s.is_empty()) {
                self.blocks
                    .push(text(TextKind::Quote, format!("投票 · {vote}"), None));
            }
            if let Some(reservation) = post.reservation {
                let time = reservation
                    .time
                    .map_or_else(String::new, |t| format!(" · {t}"));
                self.blocks.push(text(
                    TextKind::Quote,
                    format!("预约 · {}{time}", reservation.title),
                    None,
                ));
            }
        }
        for image in post.pictures {
            self.blocks.push(ArticleBlock::Image(ArticleImage {
                still: image.url,
                motion: image.motion,
                size: Some((image.width, image.height)),
            }));
        }
        if let Some(media) = post.media {
            self.media.push((depth, media));
        }
        if depth < 2
            && let Some(original) = post.original
        {
            self.append(*original, depth + 1)?;
        }
        Ok(())
    }

    fn finish(self) -> Result<Body, RequestError> {
        let mut body = if self.blocks.is_empty() {
            Body::default()
        } else {
            Body::from_blocks(self.blocks, true)?
        };
        for link in &mut body.references {
            if let Link::Target(Target::Reading(source)) = &mut link.target
                && let Kind::Article(ArticleSource::Opus(id)) = source.kind
                && self.originals.contains(&DynamicId(id))
            {
                *source = source.as_post();
            }
        }
        for (depth, media) in self.media.into_iter().rev() {
            let at = body
                .blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| matches!(b, Block::Rule))
                .nth(depth)
                .map_or(body.blocks.len(), |(i, _)| i);
            let label = media.label.trim().chars().take(256).collect::<String>();
            if body.blocks.len() >= MAX_BLOCKS {
                break;
            }
            let Some(target) = media_target(&media) else {
                if !label.is_empty() {
                    body.blocks.insert(at, Block::Tag(label));
                }
                continue;
            };
            if body.references.len() >= MAX_LINKS {
                break;
            }
            let label = if label.trim().is_empty() {
                "相关内容".into()
            } else {
                label
            };
            let (badge, meta) = media_badge_and_meta(&media, &target);
            let cover = media
                .cover
                .as_deref()
                .and_then(image_source)
                .and_then(|url| crate::catalog::cover_url(Some(&url), 480, false));
            let reference = body.references.len();
            body.references.push(Reference {
                label,
                target: Link::Target(target),
            });
            body.blocks.insert(
                at,
                Block::Media {
                    reference,
                    cover,
                    badge,
                    meta,
                },
            );
        }
        let mut reposts = self.reposts;
        while let Some(at) = body.blocks.iter().rposition(|b| matches!(b, Block::Rule)) {
            let blocks = body.blocks.split_off(at + 1);
            let meta = reposts.pop().ok_or_else(unavailable)?;
            body.blocks[at] = Block::Repost { meta, blocks };
            body.headings.retain(|(i, _)| *i < at);
        }
        if body.blocks.is_empty() || body.blocks.len() > MAX_BLOCKS {
            return Err(unavailable());
        }
        Ok(body)
    }
}

pub fn document(
    source: Source,
    mut post: Post,
    identity: Identity,
) -> Result<Document, RequestError> {
    if let Kind::Post(DetailTarget::Dynamic(requested)) = source.kind
        && post.id != requested
    {
        return Err(unavailable());
    }
    let snapshot = Arc::new(post.clone());
    let owned = post
        .author
        .as_ref()
        .is_some_and(|author| identity == Identity::Saved(author.id));
    let dynamic_meta = DynamicMeta {
        id: post.id,
        owned,
        pinned: post.pinned,
        private: post.private,
        topic: post.topic.clone(),
        vote: post.vote.map(|id| (id, post.vote_title.clone())),
        reservation: post.reservation.clone(),
        comments_closed: post.comments_closed,
        comments_selected: post.comments_selected,
        forwards: post.stats.forwards,
        post: snapshot,
    };
    let share_card = Some(app_core::messages::ShareCard {
        title: if post.title.is_empty() {
            post.author
                .as_ref()
                .map_or_else(|| "动态".into(), |author| format!("{} 的动态", author.name))
        } else {
            post.title.clone()
        },
        description: post
            .body
            .iter()
            .map(|seg| match seg {
                Segment::Text(s) | Segment::Emoji { token: s, .. } => s.as_str(),
                Segment::Mention(p) => p.name.as_str(),
                Segment::Topic(t) => t.name.as_str(),
                Segment::Link { label, .. } | Segment::Lottery { label, .. } => label.as_str(),
            })
            .collect::<String>()
            .chars()
            .take(160)
            .collect(),
        cover: post
            .pictures
            .first()
            .map(|picture| picture.url.clone())
            .or_else(|| post.media.as_ref().and_then(|media| media.cover.clone())),
        url: post.id.url().to_string(),
        source: app_core::messages::ShareSource::Dynamic,
    });
    let author = post.author.take();
    let title = std::mem::take(&mut post.title);
    let topic = post
        .comment_subject
        .filter(|_| !post.comments_closed)
        .map(|subject| Topic::main(subject, identity, author.as_ref().map(|a| a.id)));
    let published = published_byline(&post.published, post.published_action.as_deref());
    post.published.clear();
    post.published_action = None;
    let comments = Some(post.stats.comments);
    let interactions = Interactions {
        identity,
        dynamic: Some(post.id),
        source: None,
        likes: Some(app_core::article::Toggle {
            active: post.stats.liked,
            count: Some(post.stats.likes),
        }),
        favorites: None,
    }
    .into();
    let mut parts = Parts::default();
    parts.append(post, 0)?;
    let body = parts.finish()?;
    Ok(Document {
        source,
        title,
        author,
        published,
        comments,
        interactions,
        topic,
        dynamic: Some(dynamic_meta),
        share_card,
        body,
    })
}

/// Bounded by both document count and an estimate of the Rust allocations.
/// Only the active grid (or one of the limited back-stack grids) owns a cache.
/// Its documents never go to a serialized snapshot.
#[derive(Default, Clone)]
pub struct PostCache {
    entries: std::collections::VecDeque<(Arc<Document>, usize)>,
    bytes: usize,
}

const MAX_PREPARED_BYTES: usize = 4 * 1024 * 1024;
const MAX_PREPARED_POSTS: usize = 96;
const MAX_PREPARED_ITEM: usize = 96 * 1024;

fn weight(document: &Document) -> usize {
    use std::mem::size_of;
    let b = &document.body;
    let mut total = size_of::<Document>()
        + document.title.capacity()
        + document.published.as_ref().map_or(0, String::capacity)
        + document.author.as_ref().map_or(0, |p| {
            p.name.capacity() + p.avatar.as_ref().map_or(0, String::capacity)
        });
    total += b.blocks.capacity() * size_of::<Block>()
        + b.references.capacity() * size_of::<Reference>()
        + b.images.capacity() * size_of::<Image>()
        + b.headings.capacity() * size_of::<(usize, String)>();
    fn extra(block: &Block) -> usize {
        match block {
            Block::Tag(label) => label.capacity(),
            Block::Repost {
                meta,
                blocks: items,
            } => {
                meta.title.capacity()
                    + meta.published.as_ref().map_or(0, String::capacity)
                    + meta.author.as_ref().map_or(0, |p| {
                        p.name.capacity() + p.avatar.as_ref().map_or(0, String::capacity)
                    })
                    + items.capacity() * size_of::<Block>()
                    + items.iter().map(extra).sum::<usize>()
            }
            Block::Paragraph(_, runs) => {
                runs.capacity() * size_of::<Run>()
                    + runs
                        .iter()
                        .map(|r| {
                            r.span.text.capacity()
                                + r.span.emoji.as_ref().map_or(0, String::capacity)
                        })
                        .sum::<usize>()
            }
            Block::Media {
                cover, badge, meta, ..
            } => {
                cover.as_ref().map_or(0, String::capacity)
                    + badge.as_ref().map_or(0, String::capacity)
                    + meta.as_ref().map_or(0, String::capacity)
            }
            _ => 0,
        }
    }
    total
        + b.blocks.iter().map(extra).sum::<usize>()
        + b.images
            .iter()
            .map(|item| item.url.capacity())
            .sum::<usize>()
        + b.headings.iter().map(|(_, s)| s.capacity()).sum::<usize>()
        + b.references
            .iter()
            .map(|r| r.label.capacity() + 64)
            .sum::<usize>()
}

impl PostCache {
    pub fn insert(&mut self, doc: Arc<Document>) {
        let size = weight(&doc);
        if size > MAX_PREPARED_ITEM {
            return;
        }
        while self.entries.len() >= MAX_PREPARED_POSTS || self.bytes + size > MAX_PREPARED_BYTES {
            let Some((_, old)) = self.entries.pop_front() else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(old);
        }
        self.bytes += size;
        self.entries.push_back((doc, size));
    }

    pub fn get(&self, source: Source) -> Option<Arc<Document>> {
        self.entries
            .iter()
            .rev()
            .find(|(doc, _)| doc.source == source)
            .map(|(doc, _)| doc.clone())
    }
}

fn media_target(media: &Media) -> Option<Target> {
    let url = media
        .target
        .as_ref()
        .filter(|url| url.as_str().len() <= 4096)?;
    Target::from_link(LinkTarget::parse(url.as_str())?)
}

fn preview_media(media: &Media) -> PostMedia {
    let (duration, views, danmaku, detail) = match &media.kind {
        MediaKind::Video {
            duration,
            views,
            danmaku,
        } => {
            let count = |v: &String| v.chars().take(32).collect();
            (
                *duration,
                views.as_ref().map(count),
                danmaku.as_ref().map(count),
                None,
            )
        }
        MediaKind::GameShare | MediaKind::Attachment(app_core::dynamics::AttachmentKind::Game) => {
            (None, None, None, Some("游戏"))
        }
        MediaKind::Attachment(app_core::dynamics::AttachmentKind::Product) => {
            (None, None, None, Some("商品"))
        }
        _ => (None, None, None, None),
    };
    PostMedia {
        label: media.label.trim().chars().take(256).collect(),
        target: media_target(media),
        cover: media.cover.as_deref().and_then(image_source),
        duration,
        views,
        danmaku,
        detail,
    }
}

fn append_preview_spans(
    source: Vec<ArticleSpan>,
    remaining: &mut usize,
    spans: &mut Vec<ArticleSpan>,
) {
    for mut item in source {
        if *remaining == 0 || spans.len() >= MAX_PREVIEW_SPANS {
            break;
        }
        item.text = item.text.chars().take(*remaining).collect();
        if item.text.is_empty() {
            continue;
        }
        *remaining -= item.text.chars().count();
        item.emoji = item.emoji.as_deref().and_then(crate::rich::emote_source);
        item.link = item.link.filter(|url| url.as_str().len() <= 4096);
        spans.push(item);
    }
}

fn preview_spans(post: &Post) -> Vec<ArticleSpan> {
    let mut remaining = CHARS_PER_BLOCK;
    let mut spans = Vec::new();
    for part in post.body.iter().take(MAX_PREVIEW_SPANS) {
        if remaining == 0 || spans.len() >= MAX_PREVIEW_SPANS {
            break;
        }
        let mut expanded = Vec::new();
        push_segment(part.clone(), post.topic.as_ref(), &mut expanded);
        append_preview_spans(expanded, &mut remaining, &mut spans);
    }
    if remaining > 0
        && spans.len() < MAX_PREVIEW_SPANS
        && let Some(caption) = post.caption.as_deref().filter(|s| {
            !s.is_empty() && *s != spans.iter().map(|s| s.text.as_str()).collect::<String>()
        })
    {
        let mut expanded = Vec::new();
        if !spans.is_empty() {
            expanded.push(ArticleSpan {
                text: "\n".into(),
                ..Default::default()
            });
        }
        push_plain_spans(caption, post.topic.as_ref(), &mut expanded);
        append_preview_spans(expanded, &mut remaining, &mut spans);
    }
    spans
}

fn preview(post: &Post, include_original: bool, identity: Identity) -> PostPreview {
    let folded = post.folded.as_deref().filter(|s| !s.is_empty());
    let hidden = folded.is_some();
    let spans = if hidden { vec![] } else { preview_spans(post) };
    let owned = post
        .author
        .as_ref()
        .is_some_and(|author| identity == Identity::Saved(author.id));
    PostPreview {
        source: Source::post(post.id),
        author: post.author.as_ref().map(|p| Person {
            id: p.id,
            name: p.name.trim().chars().take(128).collect(),
            avatar: p
                .avatar
                .as_deref()
                .and_then(|url| crate::rich::thumbnail(url, 128)),
        }),
        published: post.published.trim().chars().take(64).collect(),
        action: post
            .published_action
            .as_ref()
            .map(|s| s.trim().chars().take(64).collect()),
        title: if hidden {
            String::new()
        } else {
            post.title.trim().chars().take(256).collect()
        },
        text: spans
            .iter()
            .map(|s| s.text.as_str())
            .collect::<String>()
            .trim()
            .to_owned(),
        spans,
        pictures: if hidden {
            Vec::new()
        } else {
            crate::rich::images(&post.pictures, 100)
        },
        media: post.media.as_ref().filter(|_| !hidden).map(preview_media),
        original: post
            .original
            .as_deref()
            .filter(|_| include_original && !hidden)
            .map(|source| Box::new(preview(source, false, identity))),
        stats: post.stats,
        commercial: post.commercial,
        folded: folded.map(|s| s.chars().take(128).collect()),
        pinned: post.pinned,
        private: post.private,
        owned,
        topic: post.topic.clone(),
        vote: (!hidden)
            .then(|| post.vote.map(|id| (id, post.vote_title.clone())))
            .flatten(),
        reservation: (!hidden).then(|| post.reservation.clone()).flatten(),
        post: Some(Arc::new(post.clone())),
    }
}

pub(crate) fn social_card(post: Post, identity: Identity) -> crate::catalog::Card {
    let preview = Arc::new(preview(&post, true, identity));
    let mut card = post_card(post, identity);
    card.post = Some(preview);
    card
}

pub(crate) fn video_card(post: Post) -> Option<crate::catalog::Card> {
    if post.original.is_some() || post.folded.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        return None;
    }
    let media = post.media.as_ref()?;
    let MediaKind::Video { duration, .. } = &media.kind else {
        return None;
    };
    let target = media_target(media)?;
    if !matches!(
        target,
        Target::Online(_) | Target::Series(_) | Target::TimedSeries(..)
    ) {
        return None;
    }
    let title = {
        let label = media.label.trim();
        if !label.is_empty() && label != "查看内容" {
            label.chars().take(150).collect()
        } else {
            summary(&post).filter(|s| !s.is_empty())?
        }
    };
    let owner = match (
        post.author
            .as_ref()
            .map(|p| p.name.trim().chars().take(128).collect::<String>())
            .filter(|s| !s.is_empty()),
        Some(post.published.trim()).filter(|s| !s.is_empty()),
    ) {
        (Some(name), Some(when)) => format!("{name} · {when}"),
        (Some(name), None) => name,
        (None, Some(when)) => when.chars().take(64).collect(),
        (None, None) => String::new(),
    };
    let owner_id = post.author.as_ref().map(|p| p.id);
    let cover = crate::catalog::cover_url(media.cover.as_deref(), 640, false);
    Some(crate::catalog::Card {
        target,
        title,
        owner,
        cover,
        badge: None,
        document: None,
        post: None,
        published: None,
        progress: None,
        duration: *duration,
        views: None,
        owner_id,
        danmaku: None,
        viewed_at: None,
        history_key: None,
    })
}

fn post_cover(post: &Post) -> Option<String> {
    post.pictures
        .first()
        .and_then(|p| crate::catalog::cover_url(Some(&p.url), 640, false))
        .or_else(|| crate::catalog::cover_url(post.media.as_ref()?.cover.as_deref(), 640, false))
}

fn summary(post: &Post) -> Option<String> {
    let body = if !post.title.trim().is_empty() {
        post.title.chars().take(150).collect::<String>()
    } else {
        post.body
            .iter()
            .flat_map(|part| part.text().chars())
            .take(150)
            .collect()
    };
    if body.trim().is_empty() {
        return post
            .media
            .as_ref()
            .map(|media| media.label.chars().take(150).collect());
    }
    Some(body.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn post_card(post: Post, identity: Identity) -> crate::catalog::Card {
    let source = Source::post(post.id);
    let cover = post_cover(&post).or_else(|| post.original.as_deref().and_then(post_cover));
    let title = summary(&post)
        .or_else(|| post.original.as_deref().and_then(summary))
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| "查看动态".to_owned());
    let badge = if post.pinned {
        "置顶"
    } else if post.original.is_some() {
        "转发"
    } else if post.commercial {
        "推广"
    } else if post.full_text_in_opus {
        "长文"
    } else if matches!(
        post.media.as_ref().map(|m| &m.kind),
        Some(app_core::dynamics::MediaKind::Video { .. })
    ) {
        "视频动态"
    } else {
        "动态"
    };
    let owner = post.author.as_ref().map_or_else(
        || post.published.clone(),
        |p| format!("{}   ·   {}", p.name, post.published),
    );
    let prepared = document(source, post, identity)
        .ok()
        .filter(|d| weight(d) <= MAX_PREPARED_ITEM)
        .map(Arc::new);
    crate::catalog::Card {
        target: Target::Reading(source),
        title,
        owner,
        cover,
        badge: Some(badge.to_owned()),
        document: prepared,
        post: None,
        published: None,
        progress: None,
        duration: None,
        views: None,
        owner_id: None,
        danmaku: None,
        viewed_at: None,
        history_key: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::dynamics::MediaKind;
    use std::num::NonZeroU64;

    fn sample(index: u64, bytes: usize) -> Arc<Document> {
        Arc::new(Document {
            source: Source::post(DynamicId(NonZeroU64::new(index).unwrap())),
            title: "x".repeat(bytes),
            author: None,
            published: None,
            topic: None,
            interactions: Default::default(),
            comments: None,
            dynamic: None,
            share_card: None,
            body: Body::default(),
        })
    }

    fn post(id: u64) -> Post {
        Post {
            id: DynamicId(NonZeroU64::new(id).unwrap()),
            author: Some(Person {
                id: NonZeroU64::MIN,
                name: "示例".into(),
                avatar: Some("https://example.invalid/avatar.jpg".into()),
            }),
            published: "昨天".into(),
            published_action: Some("投稿了视频".into()),
            title: String::new(),
            body: vec![Segment::Text("正文".into())],
            caption: None,
            commercial: false,
            pictures: Vec::new(),
            topic: None,
            original: None,
            media: Some(Media {
                owner: None,
                label: "演示视频".into(),
                target: Some("https://www.bilibili.com/video/av123?t=5".parse().unwrap()),
                cover: Some("https://i0.hdslb.com/cover.jpg".into()),
                kind: MediaKind::Video {
                    duration: Some(std::time::Duration::from_secs(120)),
                    views: Some("3万".into()),
                    danmaku: Some("123".into()),
                },
            }),
            stats: Default::default(),
            pinned: false,
            private: false,
            vote: None,
            vote_title: None,
            reservation: None,
            comment_subject: None,
            folded: None,
            folded_ids: vec![],
            full_text_in_opus: false,
            comments_closed: false,
            comments_selected: false,
        }
    }

    #[test]
    fn quoted_promotions_obey_post_filters_before_the_card_and_document_are_built() {
        use app_core::dynamics::{AttachmentKind, Filters};
        let mut outer = post(1);
        let mut quoted = post(2);
        quoted.media.as_mut().unwrap().kind = MediaKind::Attachment(AttachmentKind::Product);
        quoted.title = "Special OFFER".into();
        outer.original = Some(Box::new(quoted));
        let mut filters = Filters {
            keywords: vec!["offer".to_owned()],
            ..Default::default()
        };
        assert!(!filters.allows(&outer, &|_| false));
        filters.keywords.clear();
        filters.hidden_cards.insert(AttachmentKind::Product);
        assert!(filters.allows(&outer, &|_| false));
        crate::social::apply_cards(&filters, &mut outer);
        let preview = social_card(outer, Identity::Guest).post.unwrap();
        assert!(preview.media.is_some());
        assert!(preview.original.as_ref().unwrap().media.is_none());
        assert_eq!(preview.original.as_ref().unwrap().title, "Special OFFER");
    }

    #[test]
    fn repost_keeps_distinct_discussions_and_direct_video_target() {
        let mut outer = post(1);
        outer.media = None;
        outer.original = Some(Box::new(post(2)));
        let card = social_card(outer, Identity::Guest);
        let preview = card.post.as_ref().unwrap();
        assert_eq!(card.target, Target::Reading(preview.source));
        assert_eq!(card.document.as_ref().unwrap().source, preview.source);
        let doc = card.document.as_ref().unwrap();
        assert!(doc.title.is_empty());
        assert!(matches!(
            doc.body.blocks.last(),
            Some(Block::Repost { meta, blocks: items })
                if meta.source.key() == "post/2"
                    && meta.published.as_deref() == Some("昨天 · 投稿了视频")
                    && matches!(
                        items.last(),
                        Some(Block::Media {
                            badge: Some(badge),
                            meta: Some(stats),
                            ..
                        }) if badge == "02:00" && stats == "播放 3万 · 弹幕 123"
                    )
        ));
        let original = preview.original.as_ref().unwrap();
        assert_eq!(original.source.key(), "post/2");
        assert!(original.author.as_ref().unwrap().avatar.is_none());
        let media = original.media.as_ref().unwrap();
        assert!(
            matches!(&media.target, Some(Target::Online(link)) if link.start.unwrap().as_secs() == 5)
        );
        assert_eq!(media.duration.unwrap().as_secs(), 120);
        assert_eq!(media.views.as_deref(), Some("3万"));
        assert_eq!(media.danmaku.as_deref(), Some("123"));
        let snapshot = serde_json::to_value(card).unwrap();
        assert!(snapshot.get("post").is_none());
    }

    #[test]
    fn preview_limits_images_and_does_not_expand_folded_content() {
        let mut entry = post(1);
        entry.pictures = (0..15)
            .map(|i| app_core::comments::Picture {
                url: format!("https://i0.hdslb.com/{i}.jpg"),
                width: 720,
                height: 480,
                motion: None,
            })
            .collect();
        entry.pictures[0].url = "file:///private".into();
        entry.original = Some(Box::new(post(2)));
        let visible = preview(&entry, true, Identity::Guest);
        assert_eq!(visible.pictures.len(), 14);
        let doc = document(visible.source, entry.clone(), Identity::Guest).unwrap();
        assert!(
            doc.body
                .blocks
                .iter()
                .any(|b| matches!(b,Block::Album(range) if *range==(0..14)))
        );
        assert_eq!(visible.pictures[0].url, "https://i0.hdslb.com/1.jpg");
        assert_eq!(visible.pictures[0].size, Some((720, 480)));
        entry.pictures[1].motion = Some("https://i0.hdslb.com/1.mp4".parse().unwrap());
        let with_live = preview(&entry, true, Identity::Guest);
        assert_eq!(
            with_live.pictures[0].motion().as_deref(),
            Some("https://i0.hdslb.com/1.mp4")
        );
        let live_doc = document(with_live.source, entry.clone(), Identity::Guest).unwrap();
        assert_eq!(
            live_doc.body.images[0].motion().as_deref(),
            Some("https://i0.hdslb.com/1.mp4")
        );
        entry.folded = Some("已折叠".into());
        let hidden = preview(&entry, true, Identity::Guest);
        assert!(hidden.text.is_empty() && hidden.pictures.is_empty());
        assert!(hidden.media.is_none() && hidden.original.is_none());
    }

    #[test]
    fn retained_post_estimates_obey_count_and_byte_limits() {
        let mut store = PostCache::default();
        let first = sample(1, 128);
        for i in 1..=100 {
            store.insert(sample(i, 128));
        }
        assert_eq!(store.entries.len(), MAX_PREPARED_POSTS);
        assert!(store.get(first.source).is_none());
        for i in 101..=200 {
            store.insert(sample(i, 70000));
        }
        assert!(store.bytes <= MAX_PREPARED_BYTES);
        assert!(store.entries.len() < MAX_PREPARED_POSTS);
        assert!(store.get(sample(200, 1).source).is_some());
        let oversized = sample(201, MAX_PREPARED_ITEM);
        store.insert(oversized.clone());
        assert!(store.get(oversized.source).is_none());
    }

    #[test]
    fn transient_document_is_never_part_of_a_serialized_card() {
        let doc = sample(7, 128);
        let card = crate::catalog::Card {
            target: Target::Reading(doc.source),
            title: "test".into(),
            owner: String::new(),
            cover: None,
            views: None,
            progress: None,
            badge: None,
            duration: None,
            document: Some(doc),
            post: None,
            published: None,
            owner_id: None,
            danmaku: None,
            viewed_at: None,
            history_key: None,
        };
        let encoded = serde_json::to_string(&card).unwrap();
        assert!(!encoded.contains("document") && !encoded.contains("xxxxx"));
        let decoded: crate::catalog::Card = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.document.is_none());
    }

    #[test]
    fn regular_opus_share_album_and_activity_remain_distinct() {
        for (link, key) in [
            ("https://www.bilibili.com/opus/12", "opus/12"),
            ("https://t.bilibili.com/12", "post/12"),
            ("https://t.bilibili.com/12?type=2", "album/12"),
            ("https://www.bilibili.com/dynamic/12", "post/12"),
        ] {
            assert_eq!(
                Source::from_url(&Url::parse(link).unwrap()).unwrap().key(),
                key
            );
        }
        let source = Source::from_url(
            &Url::parse("https://www.bilibili.com/opus/12?comment_root_id=7").unwrap(),
        )
        .unwrap();
        assert_eq!(source.as_post().key(), "post/12");
        assert_eq!(source.anchor.unwrap().id.get(), 7);
        assert!(Source::from_url(&Url::parse("https://user@t.bilibili.com/12").unwrap()).is_none());
    }

    #[test]
    fn post_keeps_author_link_video_start_and_formatted_text() {
        let media = Media {
            owner: None,
            label: "片段".into(),
            target: Some("https://www.bilibili.com/video/av123?t=42".parse().unwrap()),
            cover: Some("https://example.com/no.png".into()),
            kind: MediaKind::Other,
        };
        let mut spans = Vec::new();
        push_segment(
            Segment::Mention(Person {
                id: NonZeroU64::MIN,
                name: "作者".into(),
                avatar: None,
            }),
            None,
            &mut spans,
        );
        push_segment(Segment::Text("测试".into()), None, &mut spans);
        let parts = Parts {
            media: vec![(0, media)],
            reposts: vec![],
            originals: vec![],
            blocks: vec![ArticleBlock::Text {
                kind: TextKind::Paragraph,
                spans,
            }],
        };
        let body = parts.finish().unwrap();
        assert_eq!(body.references.len(), 2);
        assert!(matches!(
            body.references[0].target,
            Link::Target(Target::Creator(_))
        ));
        assert!(
            matches!(&body.references[1].target, Link::Target(Target::Online(link)) if link.start.is_some_and(|duration| duration.as_secs() == 42))
        );
        assert!(matches!(
            body.blocks[1],
            Block::Media {
                cover: None,
                reference: 1,
                badge: None,
                meta: None,
            }
        ));
    }

    #[test]
    fn post_preview_and_document_keep_large_animated_emotes() {
        use app_core::comments::EmoteSize;
        let mut entry = post(9);
        let url = "https://i0.hdslb.com/bfs/emote/large.gif";
        entry.body = vec![Segment::Emoji {
            token: "[测试_开心]".into(),
            url: Some(format!("{url}@160w.webp")),
            size: EmoteSize::Large,
        }];
        let card = social_card(entry, Identity::Guest);
        let preview = &card.post.as_ref().unwrap().spans[0];
        assert_eq!(preview.emoji.as_deref(), Some(url));
        assert_eq!(preview.emoji_size, EmoteSize::Large);
        let doc = card.document.as_ref().unwrap();
        let span = doc
            .body
            .blocks
            .iter()
            .find_map(|block| match block {
                Block::Paragraph(_, runs) => runs
                    .iter()
                    .map(|run| &run.span)
                    .find(|span| span.text == "[测试_开心]"),
                _ => None,
            })
            .unwrap();
        assert_eq!(span.emoji.as_deref(), Some(url));
        assert_eq!(span.emoji_size, EmoteSize::Large);
    }

    #[test]
    fn post_preview_and_document_turn_inline_tags_into_topic_and_search_links() {
        let topic = DynamicTopic {
            id: NonZeroU64::new(7).unwrap(),
            name: "鸣潮".into(),
        };
        let mut entry = post(9);
        entry.topic = Some(topic.clone());
        entry.body = vec![Segment::Text(
            "#鸣潮# 更新 #崩坏：星穹铁道# 详情见 https://example.com/a".into(),
        )];
        let card = social_card(entry, Identity::Guest);
        let preview = card.post.as_ref().unwrap();
        assert_eq!(preview.spans.len(), 5);
        assert_eq!(preview.spans[0].text, "#鸣潮#");
        assert_eq!(preview.spans[0].link, Some(topic.url()));
        assert_eq!(preview.spans[2].text, "#崩坏：星穹铁道#");
        assert_eq!(
            preview.spans[2].link,
            Some(PageLink::search_url("崩坏：星穹铁道"))
        );
        assert_eq!(preview.spans[4].text, "https://example.com/a");
        assert_eq!(
            preview.spans[4].link.as_ref().map(Url::as_str),
            Some("https://example.com/a")
        );
        let doc = card.document.as_ref().unwrap();
        assert_eq!(doc.body.references.len(), 4);
        assert_eq!(
            doc.body.references[0].target,
            Link::Target(Target::Social(crate::social::Link::Topic(topic.id)))
        );
        assert_eq!(
            doc.body.references[1].target,
            Link::Search("崩坏：星穹铁道".into())
        );
        assert_eq!(
            doc.body.references[2].target,
            Link::Web("https://example.com/a".into())
        );
    }
}
