mod body;

use std::num::NonZeroU64;

use chrono::{DateTime, Local};
use serde_json::{Value, json};
use ureq::http::HeaderValue;
use url::Url;

use super::{
    Api, RequestError, SITE,
    comments::{Content, Subject},
    dynamics::{
        DynamicId, Person,
        read::response::{
            array, asset, comment_subject, flag, ident, matching_item, number, person,
        },
    },
    links::{is_main_host, number as path_id, page_path},
    messages::{ShareCard, ShareSource},
    video::VideoAccount,
};

pub use body::{ArticleBlock, ArticleImage, ArticleSpan, TextKind};

const ARTICLE_COMMENTS: u32 = 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArticleSource {
    Read(NonZeroU64),
    Opus(NonZeroU64),
}

impl ArticleSource {
    pub fn from_url(url: &Url) -> Option<Self> {
        if !matches!(url.scheme(), "https" | "http")
            || !is_main_host(url.host_str()?)
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return None;
        }
        let path = page_path(url.path().trim_matches('/'));
        if path == "note-app/view" {
            return url.query_pairs().find_map(|(key, value)| {
                if key == "cvid" {
                    path_id(&value).map(Self::Read)
                } else {
                    None
                }
            });
        }
        if let Some(id) = path.strip_prefix("read/cv") {
            return Some(Self::Read(path_id(id)?));
        }
        Some(Self::Opus(path_id(path.strip_prefix("opus/")?)?))
    }

    pub fn url(self) -> Url {
        match self {
            Self::Read(id) => Url::parse(&format!("{SITE}read/cv{id}")).expect("valid article ID"),
            Self::Opus(id) => DynamicId(id).url(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Article {
    pub source: ArticleSource,
    pub title: String,
    pub author: Option<Person>,
    pub published: Option<String>,
    pub blocks: Vec<ArticleBlock>,
    pub dynamic: Option<DynamicId>,
    pub subject: Option<Subject>,
    pub comments: Option<u64>,
    pub comments_closed: bool,
    pub likes: Option<Toggle>,
    pub favorites: Option<Toggle>,
    pub forwards: Option<u64>,
    pub cover: Option<String>,
    summary: String,
}

#[derive(Clone, Copy, Debug)]
pub struct Toggle {
    pub active: bool,
    pub count: Option<u64>,
}

impl Toggle {
    pub fn toggle(&mut self) {
        self.active = !self.active;
        self.count = self.count.map(|count| {
            if self.active {
                count.saturating_add(1)
            } else {
                count.saturating_sub(1)
            }
        });
    }
}

impl Article {
    pub fn comment_content(&self) -> Option<Content> {
        Some(Content {
            subject: self.subject?,
            title: self.title.clone(),
            owner: self.author.as_ref().map(|author| author.id),
            description: self.summary.clone(),
            episodes: Vec::new(),
            emotes: Default::default(),
        })
    }

    pub fn column_id(&self) -> Option<NonZeroU64> {
        self.subject
            .filter(|subject| subject.kind == ARTICLE_COMMENTS)
            .map(|subject| subject.oid)
    }

    pub fn share_card(&self) -> ShareCard {
        let source = self
            .column_id()
            .map_or(ShareSource::Dynamic, ShareSource::Article);
        ShareCard {
            title: self.title.clone(),
            description: self.summary.clone(),
            cover: self.cover.clone(),
            url: self.source.url().to_string(),
            source,
        }
    }
}

impl Api {
    pub fn article(
        &self,
        source: ArticleSource,
        cookie: Option<&HeaderValue>,
    ) -> Result<Article, RequestError> {
        match source {
            ArticleSource::Read(id) => self.read_article(id, cookie),
            ArticleSource::Opus(id) => {
                let dynamic = DynamicId(id);
                let item = match self.opus_detail_response(dynamic, cookie) {
                    Ok(mut data) => {
                        if let Some(id) = ident(&data["fallback"]["id"]) {
                            return self.read_article(id, cookie);
                        }
                        matching_item(data["item"].take(), dynamic)?
                    }
                    Err(error) => self.dynamic_opus_page(dynamic, cookie).or(Err(error))?,
                };
                opus_document(&item, id)
            }
        }
    }

    fn read_article(
        &self,
        id: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Article, RequestError> {
        let source = ArticleSource::Read(id);
        let referer = source.url();
        let query = self.sign_wbi_query(
            [
                ("id", id.to_string()),
                ("gaia_source", "main_web".into()),
                ("web_location", "333.976".into()),
            ],
            cookie,
        )?;
        let data: Value = self
            .get_envelope("/x/article/view", referer.as_str(), query, cookie)?
            .into_data()?;
        let info = self.read_article_info(id, &referer, cookie).ok();
        read_document(&data, info.as_ref(), id)
    }

    fn read_article_info(
        &self,
        id: NonZeroU64,
        referer: &Url,
        cookie: Option<&HeaderValue>,
    ) -> Result<Value, RequestError> {
        let query = self.sign_wbi_query(
            [
                ("id", id.to_string()),
                ("mobi_app", "pc".into()),
                ("from", "web".into()),
                ("gaia_source", "main_web".into()),
            ],
            cookie,
        )?;
        self.get_envelope("/x/article/viewinfo", referer.as_str(), query, cookie)?
            .into_data()
    }

    pub fn set_article_favorite(
        &self,
        source: ArticleSource,
        favorite: bool,
        account: &VideoAccount<'_>,
    ) -> Result<(), RequestError> {
        match source {
            ArticleSource::Read(id) => self.web_post(
                if favorite {
                    "/x/article/favorites/add"
                } else {
                    "/x/article/favorites/del"
                },
                account.cookie,
                account.csrf()?,
                [("id", id.to_string())],
                [],
            ),
            ArticleSource::Opus(id) => self.favorite_json(
                "/x/community/cosmo/interface/simple_action",
                account,
                &[],
                json!({
                    "entity": { "object_id_str": id.to_string(), "type": { "biz": 2 } },
                    "action": if favorite { 3 } else { 4 },
                }),
            ),
        }
    }
}

fn read_document(
    data: &Value,
    info: Option<&Value>,
    id: NonZeroU64,
) -> Result<Article, RequestError> {
    if ident(&data["id"]) != Some(id) {
        return Err(missing_body());
    }
    let source = ArticleSource::Read(id);
    let mut blocks = body::paragraphs(&data["opus"]["content"]["paragraphs"], &source.url());
    if blocks.is_empty()
        && let Some(content) = data["content"].as_str()
    {
        blocks = if number(&data["type"]) == Some(3) {
            let content: Value = serde_json::from_str(content).unwrap_or_default();
            body::ops(&content["ops"], &source.url())
        } else {
            body::html(content, &source.url())
        };
    }
    if blocks.is_empty() {
        return Err(missing_body());
    }
    let stats = &data["stats"];
    let cover = array(&data["origin_image_urls"])
        .iter()
        .find_map(asset)
        .or_else(|| asset(&data["banner_url"]))
        .or_else(|| body::cover(&blocks));
    Ok(Article {
        source,
        title: text(&data["title"]).unwrap_or("专栏").into(),
        author: person(&data["author"]),
        published: publish_time(&data["publish_time"]),
        blocks,
        dynamic: ident(&data["dyn_id_str"])
            .or_else(|| ident(&data["opus"]["opus_id"]))
            .map(DynamicId),
        subject: Some(Subject {
            kind: ARTICLE_COMMENTS,
            oid: id,
        }),
        comments: number(&stats["reply"]),
        comments_closed: false,
        likes: data["is_like"].as_bool().map(|active| Toggle {
            active,
            count: number(&stats["like"]),
        }),
        favorites: info.and_then(|info| {
            Some(Toggle {
                active: info["favorite"].as_bool()?,
                count: number(&info["stats"]["favorite"]),
            })
        }),
        forwards: number(&stats["share"]),
        cover,
        summary: text(&data["summary"]).unwrap_or_default().into(),
    })
}

fn opus_document(item: &Value, id: NonZeroU64) -> Result<Article, RequestError> {
    let modules = array(&item["modules"]);
    let module = |key| {
        modules
            .iter()
            .find_map(|value| value.get(key).filter(|v| !v.is_null()))
    };
    if let Some(blocked) = module("module_blocked") {
        let error = text(&blocked["hint"]["message"])
            .or_else(|| text(&blocked["desc"]))
            .unwrap_or("此图文暂时无法阅读。");
        return Err(RequestError::Unavailable(error.into()));
    }
    let source = ArticleSource::Opus(id);
    let mut blocks = Vec::new();
    for module in modules {
        let album = &module["module_top"]["display"]["album"]["pics"];
        blocks.extend(
            array(album)
                .iter()
                .filter_map(body::photo)
                .map(ArticleBlock::Image),
        );
        blocks.extend(body::paragraphs(
            &module["module_content"]["paragraphs"],
            &source.url(),
        ));
    }
    if blocks.is_empty() {
        return Err(missing_body());
    }
    let basic = &item["basic"];
    let subject = comment_subject(basic);
    let author = module("module_author").unwrap_or(&Value::Null);
    let stat = module("module_stat").unwrap_or(&Value::Null);
    let toggle = |value: &Value| {
        let active = value["status"].as_bool()?;
        (!flag(&value["disabled"]) && !flag(&value["forbidden"]) && !flag(&value["hidden"])).then(
            || Toggle {
                active,
                count: number(&value["count"]),
            },
        )
    };
    let summary = body::summary(&blocks);
    let title = module("module_title").and_then(|title| text(&title["text"]));
    let cover = body::cover(&blocks);
    Ok(Article {
        source,
        title: title.unwrap_or("图文").into(),
        author: person(author),
        published: publish_time(&author["pub_ts"]),
        blocks,
        dynamic: Some(DynamicId(id)),
        subject,
        comments: number(&stat["comment"]["count"]),
        comments_closed: flag(&stat["comment"]["forbidden"]) || flag(&basic["close_comment"]),
        likes: toggle(&stat["like"]),
        favorites: subject
            .filter(|subject| subject.kind == ARTICLE_COMMENTS)
            .and_then(|_| toggle(&stat["favorite"])),
        forwards: toggle(&stat["forward"]).and_then(|forward| forward.count),
        cover,
        summary,
    })
}

fn publish_time(value: &Value) -> Option<String> {
    Some(
        DateTime::from_timestamp(number(value)?.try_into().ok()?, 0)?
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    )
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|value| !value.trim().is_empty())
}

fn missing_body() -> RequestError {
    RequestError::Retryable("哔哩哔哩未返回可读取的图文正文。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_public_note_links_as_articles() {
        let target = crate::bilibili::links::LinkTarget::parse(
            "https://www.bilibili.com/h5/note-app/view?cvid=24&oid=205",
        );
        let Some(crate::bilibili::links::LinkTarget::Page(url)) = target else {
            panic!("expected a note page");
        };
        assert_eq!(
            ArticleSource::from_url(&url),
            Some(ArticleSource::Read(NonZeroU64::new(24).unwrap()))
        );
    }

    #[test]
    fn opus_comments_use_platform_subject_and_keep_body_order() {
        let id = NonZeroU64::new(700).unwrap();
        let article = opus_document(
            &json!({
                "basic": {"comment_type": 12, "comment_id_str": "42"},
                "modules": [
                    {"module_title": {"text": "标题"}},
                    {"module_content": {"paragraphs": [
                        {"text": {"nodes": [{"word": {"words": "前文"}}]}},
                        {"pic": {"pics": [
                            {"url": "//i0.hdslb.com/a.png", "live_url": "//i0.hdslb.com/a.mp4"},
                            {"url": "//i0.hdslb.com/b.png"}
                        ]}},
                        {"heading": {"nodes": [{"word": {"words": "后文"}}]}}
                    ]}}
                ]
            }),
            id,
        )
        .unwrap();
        let subject = article.comment_content().unwrap().subject;
        assert_eq!(
            subject,
            Subject {
                kind: 12,
                oid: NonZeroU64::new(42).unwrap()
            }
        );
        assert_eq!(
            article.share_card().source,
            ShareSource::Article(subject.oid)
        );
        let [
            ArticleBlock::Text { spans: before, .. },
            ArticleBlock::Image(motion),
            ArticleBlock::Image(_),
            ArticleBlock::Text {
                kind: TextKind::Heading,
                spans: after,
            },
        ] = article.blocks.as_slice()
        else {
            panic!("expected text, two images, and a heading");
        };
        assert_eq!(before[0].text, "前文");
        assert_eq!(
            motion.motion.as_ref().map(Url::as_str),
            Some("https://i0.hdslb.com/a.mp4")
        );
        assert_eq!(after[0].text, "后文");
    }

    #[test]
    fn legacy_html_keeps_lazy_images_between_paragraphs() {
        let id = NonZeroU64::new(42).unwrap();
        let article = read_document(&json!({
            "id": 42,
            "title": "标题",
            "content": "<p>前文 &amp; <b>强调</b></p><figure><img data-src=\"//i0.hdslb.com/a.png\"></figure><p>后文</p>"
        }), None, id).unwrap();
        let [
            ArticleBlock::Text { spans: before, .. },
            ArticleBlock::Image(image),
            ArticleBlock::Text { spans: after, .. },
        ] = article.blocks.as_slice()
        else {
            panic!("expected one image surrounded by text");
        };
        assert_eq!(before[0].text, "前文 & ");
        assert!(before[1].bold);
        assert_eq!(image.still, "https://i0.hdslb.com/a.png");
        assert_eq!(after[0].text, "后文");
    }
}
