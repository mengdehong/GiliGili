//! Read-only columns and Opus posts. Turn the desktop parser's blocks into
//! bounded paragraphs on the worker. No HTML or arbitrary URL reaches a webview.
mod post;
use image::RgbaImage;
pub use post::{PostCache, document as document_for_post};
pub(crate) use post::{social_card, video_card};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use url::Url;

use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    article::{ArticleBlock, ArticleSource, ArticleSpan, TextKind},
    dynamics::{AlbumId, DetailTarget, DynamicId, Person},
    links::{CommentAnchor, LinkTarget, PageLink},
};

use crate::{
    catalog::{Target, image_source},
    replies::Topic,
};

const MAX_BLOCKS: usize = 8192;
const MAX_RUNS: usize = 16_384;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINKS: usize = 256;
const RUNS_PER_BLOCK: usize = 64;
const CHARS_PER_BLOCK: usize = 768;

#[derive(Clone, Debug)]
pub struct ExportRow {
    pub author: String,
    pub timestamp: String,
    pub title: String,
    pub topic: Option<String>,
    pub message: String,
    pub media_label: Option<String>,
    pub depth: usize,
    pub images: Vec<RgbaImage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedImage {
    pub path: PathBuf,
    pub filename: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Article(ArticleSource),
    Post(DetailTarget),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub kind: Kind,
    pub anchor: Option<CommentAnchor>,
}

impl From<ArticleSource> for Source {
    fn from(article: ArticleSource) -> Self {
        Self {
            kind: Kind::Article(article),
            anchor: None,
        }
    }
}

impl Source {
    pub fn post(id: DynamicId) -> Self {
        Self {
            kind: Kind::Post(DetailTarget::Dynamic(id)),
            anchor: None,
        }
    }

    pub fn from_url(url: &Url) -> Option<Self> {
        if !matches!(url.scheme(), "http" | "https")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        let kind = if let Some(article) = ArticleSource::from_url(url) {
            Kind::Article(article)
        } else if let Some(id) = AlbumId::from_url(url) {
            Kind::Post(DetailTarget::Album(id))
        } else if let Some(app_core::comments::Source::Dynamic(id)) =
            app_core::comments::Source::from_url(url)
        {
            Kind::Post(DetailTarget::Dynamic(DynamicId(id)))
        } else {
            return None;
        };
        Some(Self {
            kind,
            anchor: CommentAnchor::parse(url),
        })
    }

    pub fn as_post(self) -> Self {
        match self.kind {
            Kind::Article(ArticleSource::Opus(id)) => Self {
                kind: Kind::Post(DetailTarget::Dynamic(DynamicId(id))),
                ..self
            },
            _ => self,
        }
    }

    pub fn url(self) -> Url {
        match self.kind {
            Kind::Article(source) => source.url(),
            Kind::Post(DetailTarget::Dynamic(id)) => id.url(),
            Kind::Post(DetailTarget::Album(id)) => id.url(),
        }
    }

    pub fn label(self) -> &'static str {
        match self.kind {
            Kind::Article(ArticleSource::Read(_)) => "专栏",
            Kind::Article(ArticleSource::Opus(_)) => "图文",
            Kind::Post(DetailTarget::Album(_)) => "相簿",
            Kind::Post(DetailTarget::Dynamic(_)) => "动态",
        }
    }

    pub fn dynamic_id(self) -> Option<DynamicId> {
        match self.kind {
            Kind::Post(DetailTarget::Dynamic(id)) => Some(id),
            Kind::Article(ArticleSource::Opus(id)) => Some(DynamicId(id)),
            _ => None,
        }
    }

    pub fn key(self) -> String {
        match self.kind {
            Kind::Article(ArticleSource::Read(id)) => format!("cv{id}"),
            Kind::Article(ArticleSource::Opus(id)) => format!("opus/{id}"),
            Kind::Post(DetailTarget::Album(id)) => format!("album/{}", id.0),
            Kind::Post(DetailTarget::Dynamic(id)) => format!("post/{}", id.0),
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Interactions {
    identity: Identity,
    dynamic: Option<DynamicId>,
    source: Option<ArticleSource>,
    likes: Option<app_core::article::Toggle>,
    favorites: Option<app_core::article::Toggle>,
}

impl Interactions {
    pub fn like_count(self) -> Option<u64> {
        self.likes.and_then(|t| t.count)
    }

    pub fn actions(
        self,
    ) -> impl Iterator<Item = (app_core::article::ArticleUpdate, app_core::article::Toggle)> {
        use app_core::article::ArticleUpdate;
        self.dynamic
            .zip(self.likes)
            .map(|(id, t)| (ArticleUpdate::Like(!t.active, id), t))
            .into_iter()
            .chain(
                self.source
                    .zip(self.favorites)
                    .map(|(id, t)| (ArticleUpdate::Favorite(!t.active, id), t)),
            )
    }
}

#[derive(Clone, Debug)]
pub struct DynamicMeta {
    pub id: DynamicId,
    pub owned: bool,
    pub pinned: bool,
    pub private: bool,
    pub topic: Option<app_core::dynamics::Topic>,
    pub vote: Option<(std::num::NonZeroU64, Option<String>)>,
    pub reservation: Option<app_core::dynamics::Reservation>,
    pub comments_closed: bool,
    pub comments_selected: bool,
    pub forwards: u64,
    pub post: Arc<app_core::dynamics::Post>,
}

pub struct Document {
    pub source: Source,
    pub title: String,
    pub author: Option<Person>,
    pub published: Option<String>,
    pub interactions: std::sync::Mutex<Interactions>,
    pub comments: Option<u64>,
    pub topic: Option<Topic>,
    pub dynamic: Option<DynamicMeta>,
    pub share_card: Option<app_core::messages::ShareCard>,
    pub body: Body,
}

#[derive(Default)]
pub struct Body {
    pub blocks: Vec<Block>,
    pub images: Vec<Image>,
    pub references: Vec<Reference>,
    pub headings: Vec<(usize, String)>,
}

#[derive(Clone, Debug)]
pub struct RepostMeta {
    pub source: Source,
    pub author: Option<Person>,
    pub published: Option<String>,
    pub title: String,
    pub topic: Option<app_core::dynamics::Topic>,
}

pub enum Block {
    Repost {
        meta: RepostMeta,
        blocks: Vec<Block>,
    },
    Tag(String),
    Paragraph(TextKind, Vec<Run>),
    Image(usize),
    Album(std::ops::Range<usize>),
    Media {
        reference: usize,
        cover: Option<String>,
        badge: Option<String>,
        meta: Option<String>,
    },
    Rule,
}

pub struct Run {
    pub span: ArticleSpan,
    pub reference: Option<usize>,
}

pub use crate::rich::Picture as Image;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Target(Target),
    Search(String),
    Web(String),
}

pub struct Reference {
    pub label: String,
    pub target: Link,
}

impl Document {
    pub fn interaction_state(&self) -> Interactions {
        *self.interactions.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn update(
        &self,
        app: &Application,
        action: app_core::article::ArticleUpdate,
    ) -> Result<(), RequestError> {
        let current = self.interaction_state();
        let (session, buvid) = app.selected_session(Purpose::Main)?;
        let session = session.ok_or_else(|| RequestError::SignIn("登录主账号后可互动".into()))?;
        if current.identity != Identity::Saved(session.account().mid)
            || !current.actions().any(|(update, _)| update == action)
        {
            return Err(RequestError::Unavailable(
                "账号或互动状态已变化，请重新打开内容".into(),
            ));
        }
        action.submit(app, &session, &session.cookie_header(buvid.as_ref()))?;
        let mut state = self.interactions.lock().unwrap_or_else(|e| e.into_inner());
        let stat = match action {
            app_core::article::ArticleUpdate::Like(..) => &mut state.likes,
            app_core::article::ArticleUpdate::Favorite(..) => &mut state.favorites,
        };
        if let Some(toggle) = stat {
            toggle.toggle();
        }
        Ok(())
    }
}

pub fn read(app: &Application, source: Source) -> Result<Arc<Document>, RequestError> {
    read_filtered(app, source, &Default::default())
}

pub fn read_filtered(
    app: &Application,
    source: Source,
    filters: &app_core::dynamics::Filters,
) -> Result<Arc<Document>, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    let identity = account.uid.map_or(Identity::Guest, Identity::Saved);
    let cookie = account.cookie.as_ref();
    let article = match source.kind {
        Kind::Article(article) => app.articles().article(article, cookie)?,
        Kind::Post(target) => {
            let mut post = app.dynamic_feed().dynamic_detail(target, cookie)?;
            crate::social::apply_cards(filters, &mut post);
            app.verify_reader(Purpose::Main, identity)?;
            return post::document(source, post, identity).map(Arc::new);
        }
    };
    app.verify_reader(Purpose::Main, identity)?;
    let title = article.display_title();
    let share_card = article.share_card();
    let topic = article
        .subject
        .filter(|_| !article.comments_closed)
        .map(|subject| Topic::main(subject, identity, article.author.as_ref().map(|a| a.id)));
    let body = Body::prepare(article.blocks)?;
    Ok(Arc::new(Document {
        source,
        title,
        author: article.author,
        published: article.published,
        comments: article.comments,
        interactions: Interactions {
            identity,
            dynamic: article.dynamic,
            source: Some(article.source),
            likes: article.likes,
            favorites: article.favorites,
        }
        .into(),
        topic,
        dynamic: None,
        share_card,
        body,
    }))
}

fn unavailable() -> RequestError {
    RequestError::InvalidResponse("无法显示这篇图文。".into())
}

fn link(span: &mut ArticleSpan) -> Option<Link> {
    let url = span.link.take()?;
    if url.as_str().len() > 4096 {
        return None;
    }
    if let Some(target) = LinkTarget::parse(url.as_str()).and_then(Target::from_link) {
        return Some(Link::Target(target));
    }
    if let Some(PageLink::Search(term)) = PageLink::from_url(&url) {
        return Some(Link::Search(term));
    }
    if matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
    {
        return Some(Link::Web(url.into()));
    }
    None
}

impl Body {
    fn prepare(blocks: Vec<ArticleBlock>) -> Result<Self, RequestError> {
        Self::from_blocks(blocks, false)
    }

    fn from_blocks(blocks: Vec<ArticleBlock>, group_photos: bool) -> Result<Self, RequestError> {
        if blocks.len() > MAX_BLOCKS {
            return Err(unavailable());
        }
        let mut doc = Self::default();
        let mut runs = 0;
        let mut bytes = 0;
        for block in blocks {
            match block {
                ArticleBlock::Rule => doc.blocks.push(Block::Rule),
                ArticleBlock::Image(image) => {
                    if let Some(url) = image_source(&image.still) {
                        let motion = image
                            .motion
                            .as_ref()
                            .and_then(|m| crate::rich::register_motion(&url, m));
                        bytes += url.len() + motion.as_ref().map_or(0, String::len);
                        let i = doc.images.len();
                        match doc.blocks.last_mut() {
                            Some(last @ Block::Image(_)) if group_photos => {
                                *last = Block::Album(i - 1..i + 1)
                            }
                            Some(Block::Album(range)) => range.end = i + 1,
                            _ => doc.blocks.push(Block::Image(i)),
                        }
                        doc.images.push(Image {
                            url,
                            size: image.size.filter(|(w, h)| *w > 0 && *h > 0),
                        });
                    }
                }
                ArticleBlock::Text { kind, spans } => {
                    runs += spans.len();
                    bytes += spans
                        .iter()
                        .map(|span| span.text.len() + span.emoji.as_ref().map_or(0, String::len))
                        .sum::<usize>();
                    if runs > MAX_RUNS || bytes > MAX_BYTES {
                        return Err(unavailable());
                    }
                    doc.paragraph(kind, spans);
                }
            }
            if bytes > MAX_BYTES || doc.blocks.len() > MAX_BLOCKS {
                return Err(unavailable());
            }
        }
        if doc.blocks.is_empty() {
            return Err(unavailable());
        }
        Ok(doc)
    }

    fn paragraph(&mut self, kind: TextKind, spans: Vec<ArticleSpan>) {
        let start = self.blocks.len();
        let mut group = Vec::new();
        let mut count = 0;
        for mut span in spans {
            span.emoji = span
                .emoji
                .as_deref()
                .filter(|_| span.text.len() <= 256)
                .and_then(crate::rich::emote_source);
            if span.emoji.is_some() {
                span.link = None;
                if count + span.text.chars().count() > CHARS_PER_BLOCK {
                    self.blocks
                        .push(Block::Paragraph(kind, std::mem::take(&mut group)));
                    count = 0;
                }
            }
            let reference = link(&mut span).and_then(|target| {
                if let Some(at) = self.references.iter().position(|r| r.target == target) {
                    return Some(at);
                }
                if self.references.len() >= MAX_LINKS {
                    return None;
                }
                let label = span.text.trim().chars().take(80).collect();
                self.references.push(Reference { label, target });
                Some(self.references.len() - 1)
            });
            let text = std::mem::take(&mut span.text);
            let mut rest = text.as_str();
            while !rest.is_empty() {
                if count >= CHARS_PER_BLOCK || group.len() >= RUNS_PER_BLOCK {
                    self.blocks
                        .push(Block::Paragraph(kind, std::mem::take(&mut group)));
                    count = 0;
                }
                let bytes = rest
                    .char_indices()
                    .nth(CHARS_PER_BLOCK - count)
                    .map_or(rest.len(), |(pos, _)| pos);
                let (chunk, tail) = rest.split_at(bytes);
                count += chunk.chars().count();
                let mut part = span.clone();
                part.text = chunk.to_owned();
                group.push(Run {
                    span: part,
                    reference,
                });
                rest = tail;
            }
        }
        if !group.is_empty() {
            self.blocks.push(Block::Paragraph(kind, group));
        }
        if matches!(kind, TextKind::Heading)
            && let Some(Block::Paragraph(_, title)) = self.blocks.get(start)
            && self.headings.len() < MAX_LINKS
        {
            let label = title
                .iter()
                .flat_map(|r| r.span.text.chars())
                .take(100)
                .collect();
            self.headings.push((start, label));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_unicode_spans_keep_styles_links_and_a_single_outline_entry() {
        let source = "长段落🍉".repeat(600);
        let body = Body::prepare(vec![ArticleBlock::Text {
            kind: TextKind::Heading,
            spans: vec![ArticleSpan {
                text: source.clone(),
                bold: true,
                link: Some(
                    "https://www.bilibili.com/read/cv1234?extra=1"
                        .parse()
                        .unwrap(),
                ),
                ..ArticleSpan::default()
            }],
        }])
        .unwrap();
        assert_eq!(body.blocks.len(), 4);
        assert_eq!(body.headings.len(), 1);
        assert_eq!(body.references.len(), 1);
        assert!(matches!(
            &body.references[0].target,
            Link::Target(target) if target.key() == "cv1234"
        ));
        let mut rebuilt = String::new();
        for block in body.blocks {
            let Block::Paragraph(_, runs) = block else {
                panic!()
            };
            assert_eq!(runs.len(), 1);
            let run = &runs[0];
            assert!(run.span.bold && run.span.link.is_none() && run.reference == Some(0));
            assert!(run.span.text.chars().count() <= CHARS_PER_BLOCK);
            rebuilt.push_str(&run.span.text);
        }
        assert_eq!(source, rebuilt);
    }

    #[test]
    fn external_links_keep_safe_web_urls_and_images_obey_the_hdslb_boundary() {
        let mut span = ArticleSpan {
            text: "网页链接".into(),
            link: Some("https://example.org/p".parse().unwrap()),
            ..ArticleSpan::default()
        };
        assert_eq!(
            link(&mut span),
            Some(Link::Web("https://example.org/p".into()))
        );
        assert!(span.link.is_none());
        let mut unsafe_span = ArticleSpan {
            text: "bad".into(),
            link: Some("https://user@example.org/p".parse().unwrap()),
            ..ArticleSpan::default()
        };
        assert!(link(&mut unsafe_span).is_none());
        let mut file_span = ArticleSpan {
            text: "file".into(),
            link: Some("file:///private".parse().unwrap()),
            ..ArticleSpan::default()
        };
        assert!(link(&mut file_span).is_none());
        let mut search = ArticleSpan {
            text: "#鸣潮#".into(),
            link: Some(PageLink::search_url("鸣潮")),
            ..ArticleSpan::default()
        };
        assert_eq!(link(&mut search), Some(Link::Search("鸣潮".into())));
        assert!(image_source("https://i0.hdslb.com/a.jpg").is_some());
        for value in [
            "file:///private",
            "https://hdslb.com.evil.invalid/x",
            "https://i0.hdslb.com/x?p=1",
        ] {
            assert!(image_source(value).is_none());
        }
        assert!(Body::prepare(vec![ArticleBlock::Rule; MAX_BLOCKS + 1]).is_err());
    }
}
