use std::num::NonZeroU64;

use serde::{
    Deserialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::value::RawValue;
use ureq::http::{HeaderValue, header};
use url::Url;

use crate::bilibili::network::{HttpError, ResponseRead};
use super::{
    API, Api, Envelope, RequestError, api_error, cover_url, http_error,
    links::{Bvid, LinkTarget},
};

const SEARCH_SITE: &str = "https://search.bilibili.com";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Category {
    #[default]
    All,
    Bangumi,
    Film,
    Live,
    User,
    Article,
}

impl Category {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Bangumi,
        Self::Film,
        Self::Live,
        Self::User,
        Self::Article,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::All => "综合",
            Self::Bangumi => "番剧",
            Self::Film => "影视",
            Self::Live => "直播间",
            Self::User => "用户",
            Self::Article => "专栏",
        }
    }

    fn search_type(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Bangumi => "media_bangumi",
            Self::Film => "media_ft",
            Self::Live => "live_room",
            Self::User => "bili_user",
            Self::Article => "article",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    pub order: Option<&'static str>,
    pub duration: Option<u8>,
    pub tids: Option<u32>,
    pub published: Option<(u64, u64)>,
    pub user_type: Option<u8>,
    pub order_sort: Option<u8>,
    pub category_id: Option<u32>,
}

pub struct SearchItem {
    pub target: LinkTarget,
    pub title: String,
    pub subtitle: String,
    pub author: Option<String>,
    pub cover: Option<String>,
    pub uid: Option<NonZeroU64>,
}

pub struct SearchPage {
    pub items: Vec<SearchItem>,
    pub has_next: bool,
}

impl Api {
    pub fn search(
        &self,
        keyword: &str,
        category: Category,
        filters: Filters,
        page: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<SearchPage, RequestError> {
        let order = filters
            .order
            .filter(|order| !matches!(*order, "" | "totalrank"));
        let duration = filters.duration.filter(|&value| value != 0);
        let tids = filters.tids.filter(|&value| value != 0);
        let filtered_video = category == Category::All
            && (order.is_some()
                || duration.is_some()
                || tids.is_some()
                || filters.published.is_some());
        let search_type = if filtered_video {
            "video"
        } else {
            category.search_type()
        };
        let endpoint = if search_type == "all" {
            "/x/web-interface/wbi/search/all/v2"
        } else {
            "/x/web-interface/wbi/search/type"
        };
        let page = page.max(1);
        let mut query = vec![
            ("keyword", keyword.to_owned()),
            ("page", page.to_string()),
            ("page_size", "20".into()),
            ("platform", "pc".into()),
            ("web_location", "1430654".into()),
            ("search_type", search_type.into()),
        ];
        if matches!(category, Category::All | Category::User | Category::Article)
            && let Some(order) = order
        {
            query.push(("order", order.into()));
        }

        let numeric = match category {
            Category::All => &[
                ("duration", duration.map(u64::from)),
                ("tids", tids.map(u64::from)),
                ("pubtime_begin_s", filters.published.map(|(begin, _)| begin)),
                ("pubtime_end_s", filters.published.map(|(_, end)| end)),
            ][..],
            Category::User => &[
                ("user_type", filters.user_type.map(u64::from)),
                ("order_sort", filters.order_sort.map(u64::from)),
            ],
            Category::Article => &[("category_id", filters.category_id.map(u64::from))],
            _ => &[],
        };
        query.extend(
            numeric
                .iter()
                .filter_map(|(key, value)| value.map(|value| (*key, value.to_string()))),
        );

        let mut referer =
            Url::parse(&format!("{SEARCH_SITE}/{search_type}")).expect("valid search referrer");
        referer.query_pairs_mut().append_pair("keyword", keyword);
        let query = self.sign_wbi_query(query, cookie)?;
        let mut url = Url::parse(&format!("{API}{endpoint}")).expect("valid search API URL");
        url.query_pairs_mut().extend_pairs(query);
        let data: Results = self
            .search_data(url.as_str(), &[], referer.as_str(), cookie)?
            .unwrap_or_default();
        Ok(data.into_page(page))
    }

    pub fn search_suggestions(
        &self,
        keyword: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<String>, RequestError> {
        let data: SuggestData = self
            .search_data(
                concat!("https://api.bilibili.com", "/x/web-interface/suggest"),
                &[
                    ("term", keyword),
                    ("highlight", "0"),
                    ("spmid", "333.1365"),
                    ("web_location", "333.1365"),
                ],
                SEARCH_SITE,
                cookie,
            )?
            .unwrap_or_default();
        Ok(data
            .result
            .and_then(|result| result.tag)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| item.value.or(item.term).and_then(|word| nonempty(&word)))
            .collect())
    }

    pub fn search_hot(&self, cookie: Option<&HeaderValue>) -> Result<Vec<String>, RequestError> {
        let data: Words = self
            .search_data(
                "https://api.bilibili.com/x/v2/search/trending/ranking",
                &[("limit", "30")],
                SEARCH_SITE,
                cookie,
            )?
            .unwrap_or_default();
        Ok(words(
            data.top_list
                .into_iter()
                .flatten()
                .chain(data.list.into_iter().flatten()),
        ))
    }

    pub fn search_discovery(
        &self,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<String>, RequestError> {
        let data: Words = self
            .search_data(
                "https://app.bilibili.com/x/v2/search/recommend",
                &[
                    ("build", "8430300"),
                    ("channel", "master"),
                    ("version", "8.43.0"),
                    ("c_locale", "zh_CN"),
                    ("mobi_app", "android"),
                    ("platform", "android"),
                    ("s_locale", "zh_CN"),
                    ("from", "2"),
                ],
                SEARCH_SITE,
                cookie,
            )?
            .unwrap_or_default();
        Ok(words(data.list.into_iter().flatten()))
    }

    pub fn search_default(
        &self,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<String>, RequestError> {
        let data: Option<DefaultWord> = self.search_data(
            "https://api.bilibili.com/x/web-interface/search/default",
            &[],
            SEARCH_SITE,
            cookie,
        )?;
        Ok(data
            .and_then(|data| data.name.or(data.show_name))
            .and_then(|word| nonempty(&word)))
    }

    fn search_data<T: DeserializeOwned>(
        &self,
        url: &str,
        query: &[(&str, &str)],
        referer: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<T>, RequestError> {
        let mut request = self
            .transport
            .get(url)
            .no_redirect()
            .query_pairs(query.iter().copied())
            .header(header::ORIGIN, SEARCH_SITE)
            .header(header::REFERER, referer)
            .header(header::ACCEPT, "application/json");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }

        let mut response = request.call().map_err(|error| match error {
            HttpError::StatusCode(412 | 429) => risk_error(),
            _ => http_error(error),
        })?;
        if !response.status().is_success() {
            return Err(http_error(HttpError::StatusCode(
                response.status().as_u16(),
            )));
        }
        let envelope = response.read_json().map_err(http_error)?;
        decode(envelope)
    }
}

fn decode<T: DeserializeOwned>(
    envelope: Envelope<Box<RawValue>>,
) -> Result<Option<T>, RequestError> {
    match envelope.code {
        0 => {}
        -352 | -412 | -429 | -509 | -799 => return Err(risk_error()),
        code => return Err(api_error(code, envelope.message)),
    }
    let Some(data) = envelope.data else {
        return Ok(None);
    };
    let payload: Payload<T> =
        serde_json::from_str(data.get()).map_err(|error| http_error(error.into()))?;
    if payload.v_voucher.is_some() {
        return Err(risk_error());
    }
    Ok(Some(payload.content))
}

fn risk_error() -> RequestError {
    RequestError::Retryable("哔哩哔哩搜索触发了风控，请稍后重试。".into())
}

#[derive(Deserialize)]
struct Payload<T> {
    v_voucher: Option<IgnoredAny>,
    #[serde(flatten)]
    content: T,
}

#[derive(Default, Deserialize)]
struct Results {
    #[serde(rename = "numPages")]
    num_pages: Option<u32>,
    next: Option<u32>,
    result: Option<Vec<ResultRow>>,
}

impl Results {
    fn into_page(self, page: u32) -> SearchPage {
        let mut items = Vec::new();
        for row in self.result.into_iter().flatten() {
            match row {
                ResultRow::Item(entry) => items.extend(entry.into_item()),
                ResultRow::Group(Group::Items { data }) => {
                    items.extend(data.into_iter().flatten().filter_map(Entry::into_item));
                }
                ResultRow::Group(Group::Ignored) => {}
            }
        }
        SearchPage {
            items,
            has_next: self.num_pages.map_or_else(
                || self.next.is_some_and(|next| next > page),
                |last| page < last,
            ),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ResultRow {
    Group(Group),
    Item(Entry),
}

#[derive(Deserialize)]
#[serde(tag = "result_type")]
enum Group {
    #[serde(
        rename = "video",
        alias = "media_bangumi",
        alias = "media_ft",
        alias = "live_room",
        alias = "bili_user",
        alias = "article"
    )]
    Items { data: Option<Vec<Entry>> },
    #[serde(other)]
    Ignored,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Entry {
    #[serde(rename = "video")]
    Video {
        bvid: Option<String>,
        title: Option<String>,
        author: Option<String>,
        duration: Option<String>,
        pic: Option<String>,
        mid: Option<u64>,
    },
    #[serde(rename = "media_bangumi", alias = "media_ft")]
    Season {
        season_id: Option<u64>,
        title: Option<String>,
        season_type_name: Option<String>,
        index_show: Option<String>,
        cover: Option<String>,
    },
    #[serde(rename = "live_room")]
    Live {
        roomid: Option<u64>,
        title: Option<String>,
        uname: Option<String>,
        cate_name: Option<String>,
        cover: Option<String>,
        pic: Option<String>,
        uid: Option<u64>,
    },
    #[serde(rename = "bili_user")]
    User {
        mid: Option<u64>,
        uname: Option<String>,
        upic: Option<String>,
        fans: Option<u64>,
        level: Option<u32>,
    },
    #[serde(rename = "article")]
    Article {
        id: Option<u64>,
        title: Option<String>,
        author: Option<String>,
        category_name: Option<String>,
        image_urls: Option<Vec<String>>,
        mid: Option<u64>,
    },
    #[serde(other)]
    Ignored,
}

impl Entry {
    fn into_item(self) -> Option<SearchItem> {
        let (url, title, subtitle, cover, uid) = match self {
            Self::Video {
                bvid,
                title,
                author,
                duration,
                pic,
                mid,
            } => (
                format!(
                    "https://www.bilibili.com/video/{}",
                    Bvid::parse(bvid.as_deref()?)?
                ),
                title,
                [author, duration],
                pic.as_deref().and_then(search_cover),
                mid.and_then(NonZeroU64::new),
            ),
            Self::Season {
                season_id,
                title,
                season_type_name,
                index_show,
                cover,
            } => (
                format!(
                    "https://www.bilibili.com/bangumi/play/ss{}",
                    NonZeroU64::new(season_id?)?
                ),
                title,
                [season_type_name, index_show],
                cover.as_deref().and_then(search_cover),
                None,
            ),
            Self::Live {
                roomid,
                title,
                uname,
                cate_name,
                cover,
                pic,
                uid,
            } => (
                format!("https://live.bilibili.com/{}", NonZeroU64::new(roomid?)?),
                title,
                [uname, cate_name],
                cover
                    .as_deref()
                    .and_then(search_cover)
                    .or_else(|| pic.as_deref().and_then(search_cover)),
                uid.and_then(NonZeroU64::new),
            ),
            Self::User {
                mid,
                uname,
                upic,
                fans,
                level,
            } => {
                let uid = NonZeroU64::new(mid?)?;
                (
                    format!("https://space.bilibili.com/{uid}"),
                    uname,
                    [
                        fans.map(|fans| format!("{fans} 粉丝")),
                        level.map(|level| format!("Lv{level}")),
                    ],
                    upic.as_deref().and_then(search_cover),
                    Some(uid),
                )
            }
            Self::Article {
                id,
                title,
                author,
                category_name,
                image_urls,
                mid,
            } => (
                format!("https://www.bilibili.com/read/cv{}", NonZeroU64::new(id?)?),
                title,
                [author, category_name],
                image_urls
                    .into_iter()
                    .flatten()
                    .find_map(|url| search_cover(&url)),
                mid.and_then(NonZeroU64::new),
            ),
            Self::Ignored => return None,
        };
        let target = LinkTarget::parse(&url)?;
        let author = matches!(target, LinkTarget::Video(_))
            .then(|| subtitle[0].as_deref().and_then(nonempty))
            .flatten();
        Some(SearchItem {
            target,
            author,
            title: nonempty(title.as_deref()?)?,
            subtitle: subtitle
                .iter()
                .flatten()
                .filter_map(|text| nonempty(text))
                .collect::<Vec<_>>()
                .join(" · "),
            cover,
            uid,
        })
    }
}

fn search_cover(url: &str) -> Option<String> {
    let url = cover_url(url)?;
    let host = url.host_str()?;
    (url.port().is_none() && (host == "hdslb.com" || host.ends_with(".hdslb.com")))
        .then(|| url.into())
}

#[derive(Default, Deserialize)]
struct SuggestData {
    result: Option<SuggestResult>,
}

#[derive(Deserialize)]
struct SuggestResult {
    tag: Option<Vec<Suggestion>>,
}

#[derive(Deserialize)]
struct Suggestion {
    value: Option<String>,
    term: Option<String>,
}

#[derive(Default, Deserialize)]
struct Words {
    top_list: Option<Vec<Keyword>>,
    list: Option<Vec<Keyword>>,
}

#[derive(Deserialize)]
struct Keyword {
    keyword: Option<String>,
}

#[derive(Deserialize)]
struct DefaultWord {
    name: Option<String>,
    show_name: Option<String>,
}

fn words(entries: impl Iterator<Item = Keyword>) -> Vec<String> {
    let mut words = Vec::new();
    for word in entries.filter_map(|entry| nonempty(entry.keyword.as_deref()?)) {
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

pub(super) fn nonempty(text: &str) -> Option<String> {
    let mut output = String::with_capacity(text.len());
    let mut remaining = text;
    while let Some(index) = remaining.find(['<', '&']) {
        output.push_str(&remaining[..index]);
        remaining = &remaining[index..];
        if let Some(rest) = [
            "<em class=\"keyword\">",
            "<em class=\"suggest_high_light\">",
            "<em>",
            "</em>",
        ]
        .into_iter()
        .find_map(|tag| remaining.strip_prefix(tag))
        {
            remaining = rest;
        } else if remaining.starts_with('&')
            && let Some(end) = remaining.bytes().take(16).position(|byte| byte == b';')
            && let Some(character) = entity(&remaining[1..end])
        {
            output.push(character);
            remaining = &remaining[end + 1..];
        } else {
            output.push(char::from(remaining.as_bytes()[0]));
            remaining = &remaining[1..];
        }
    }
    output.push_str(remaining);
    let text = output.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        name => {
            let number = name.strip_prefix('#')?;
            let code = if let Some(hex) = number.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                number.parse().ok()?
            };
            char::from_u32(code)?
        }
    })
}
