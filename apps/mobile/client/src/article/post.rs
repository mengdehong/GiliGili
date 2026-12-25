//! Adapt desktop dynamic details to the native reader. Preserve the ownership
//! of the outer post's discussion while showing the original text and media.
use app_core::{
    article::ArticleImage,
    dynamics::{Media, MediaKind, Post, Segment},
};

use super::*;
use crate::social::{PostMedia, PostPreview};

fn span(segment: Segment) -> ArticleSpan {
    let mut span = ArticleSpan::default();
    match segment {
        Segment::Text(s) => span.text = s,
        Segment::Emoji { token, url } => {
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
            span.text = label;
            span.link = url;
        }
    }
    span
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
    originals: Vec<DynamicId>,
}

impl Parts {
    fn append(&mut self, post: Post, depth: usize) -> Result<(), RequestError> {
        if depth > 0 {
            let name = post.author.as_ref().map_or("原动态", |a| a.name.as_str());
            self.blocks.push(ArticleBlock::Rule);
            self.blocks.push(text(
                TextKind::Paragraph,
                format!("转发自  {name}"),
                Some(post.id.url()),
            ));
            self.originals.push(post.id);
            if !post.title.is_empty() {
                self.blocks.push(text(TextKind::Heading, post.title, None));
            }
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
            self.blocks.push(ArticleBlock::Text {
                kind: TextKind::Paragraph,
                spans: post.body.into_iter().map(span).collect(),
            });
        }
        if post.full_text_in_opus {
            self.blocks.push(text(
                TextKind::Heading,
                "打开完整图文  ›".into(),
                Some(post.id.url()),
            ));
        }
        if let Some(caption) = post.caption.filter(|s| !s.is_empty()) {
            self.blocks.push(text(TextKind::Quote, caption, None));
        }
        if let Some(vote) = post.vote_title.filter(|s| !s.is_empty()) {
            self.blocks
                .push(text(TextKind::Quote, format!("投票  ·  {vote}"), None));
        }
        if let Some(reservation) = post.reservation {
            let time = reservation
                .time
                .map_or_else(String::new, |t| format!("  {t}"));
            self.blocks.push(text(
                TextKind::Quote,
                format!("预约  ·  {}{time}", reservation.title),
                None,
            ));
        }
        for image in post.pictures {
            self.blocks.push(ArticleBlock::Image(ArticleImage {
                still: image.url,
                motion: None,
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
            if let Target::Reading(source) = &mut link.target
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
            let cover = media
                .cover
                .as_deref()
                .and_then(image_source)
                .and_then(|url| crate::catalog::cover_url(Some(&url), 480, false));
            let reference = body.references.len();
            body.references.push(Reference { label, target });
            body.blocks.insert(at, Block::Media { reference, cover });
        }
        while let Some(at) = body.blocks.iter().rposition(|b| matches!(b, Block::Rule)) {
            let quoted = body.blocks.split_off(at + 1);
            body.blocks[at] = Block::Repost(quoted);
            body.headings.retain(|(i, _)| *i < at);
        }
        if body.blocks.is_empty() || body.blocks.len() > MAX_BLOCKS {
            return Err(unavailable());
        }
        Ok(body)
    }
}

pub(super) fn document(
    source: Source,
    mut post: Post,
    identity: Identity,
) -> Result<Document, RequestError> {
    if let Kind::Post(DetailTarget::Dynamic(requested)) = source.kind
        && post.id != requested
    {
        return Err(unavailable());
    }
    let author = post.author.take();
    let title = std::mem::take(&mut post.title);
    let topic = post
        .comment_subject
        .filter(|_| !post.comments_closed)
        .map(|subject| Topic::main(subject, identity));
    let published = (!post.published.is_empty()).then(|| std::mem::take(&mut post.published));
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
            Block::Repost(items) => {
                items.capacity() * size_of::<Block>() + items.iter().map(extra).sum::<usize>()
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
            Block::Media { cover, .. } => cover.as_ref().map_or(0, String::capacity),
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
    let (duration, views, danmaku) = match &media.kind {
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
            )
        }
        _ => (None, None, None),
    };
    PostMedia {
        label: media.label.trim().chars().take(256).collect(),
        target: media_target(media),
        cover: media.cover.as_deref().and_then(image_source),
        duration,
        views,
        danmaku,
    }
}

fn preview_spans(post: &Post) -> Vec<ArticleSpan> {
    let mut remaining = CHARS_PER_BLOCK;
    let mut spans = Vec::new();
    for part in post.body.iter().take(192) {
        if remaining == 0 {
            break;
        }
        let mut item = span(part.clone());
        item.text = item.text.chars().take(remaining).collect();
        remaining -= item.text.chars().count();
        item.emoji = item.emoji.as_deref().and_then(image_source);
        item.link = item.link.filter(|url| url.as_str().len() <= 4096);
        spans.push(item);
    }
    if remaining > 0
        && let Some(caption) = post.caption.as_deref().filter(|s| {
            !s.is_empty() && *s != spans.iter().map(|s| s.text.as_str()).collect::<String>()
        })
    {
        spans.push(ArticleSpan {
            text: if spans.is_empty() {
                caption.chars().take(remaining).collect()
            } else {
                format!(
                    "\n{}",
                    caption.chars().take(remaining - 1).collect::<String>()
                )
            },
            ..Default::default()
        });
    }
    spans
}

fn preview(post: &Post, include_original: bool) -> PostPreview {
    let folded = post.folded.as_deref().filter(|s| !s.is_empty());
    let hidden = folded.is_some();
    let spans = if hidden { vec![] } else { preview_spans(post) };
    PostPreview {
        source: Source::post(post.id),
        author: post.author.as_ref().map(|p| Person {
            id: p.id,
            name: p.name.trim().chars().take(128).collect(),
            avatar: p.avatar.as_deref().and_then(image_source),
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
            .map(|source| Box::new(preview(source, false))),
        stats: post.stats,
        commercial: post.commercial,
        folded: folded.map(|s| s.chars().take(128).collect()),
    }
}

pub(crate) fn social_card(post: Post, identity: Identity) -> crate::catalog::Card {
    let preview = Arc::new(preview(&post, true));
    let mut card = post_card(post, identity, true);
    card.post = Some(preview);
    card
}

fn post_cover(post: &Post) -> Option<String> {
    post.pictures
        .first()
        .and_then(|p| image_source(&p.url))
        .or_else(|| post.media.as_ref()?.cover.as_deref().and_then(image_source))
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

pub fn post_card(post: Post, identity: Identity, show_author: bool) -> crate::catalog::Card {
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
    let owner = if show_author {
        post.author.as_ref().map_or_else(
            || post.published.clone(),
            |p| format!("{}   ·   {}", p.name, post.published),
        )
    } else {
        format!("{}   ·   {} 赞", post.published, post.stats.likes)
    };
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
        assert!(
            matches!(doc.body.blocks.last(),Some(Block::Repost(items)) if matches!(items.last(),Some(Block::Media{..})))
        );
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
        let visible = preview(&entry, true);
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
        entry.folded = Some("已折叠".into());
        let hidden = preview(&entry, true);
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
        let parts = Parts {
            media: vec![(0, media)],
            originals: vec![],
            blocks: vec![ArticleBlock::Text {
                kind: TextKind::Paragraph,
                spans: vec![
                    span(Segment::Mention(Person {
                        id: NonZeroU64::MIN,
                        name: "作者".into(),
                        avatar: None,
                    })),
                    span(Segment::Text("测试".into())),
                ],
            }],
        };
        let body = parts.finish().unwrap();
        assert_eq!(body.references.len(), 2);
        assert!(matches!(body.references[0].target, Target::Creator(_)));
        assert!(
            matches!(&body.references[1].target,Target::Online(link) if link.start.is_some_and(|duration|duration.as_secs()==42))
        );
        assert!(matches!(
            body.blocks[1],
            Block::Media {
                cover: None,
                reference: 1
            }
        ));
    }
}
