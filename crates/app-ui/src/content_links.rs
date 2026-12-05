use std::{ops::Range, sync::LazyLock};

use app_core::links::LinkTarget;
use regex::{Match, Regex};
use url::Url;

const LINK_START: &str = r"(?i:[a-z][a-z0-9+.-]*://|(?://)?(?:[a-z0-9-]+\.)+[a-z][a-z0-9-]*/)";

static COMMENT_LINKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"{LINK_START}[a-zA-Z0-9%/_~:?#\[\]@!$&'()*+,;=.-]+"
    ))
    .expect("valid comment link pattern")
});

static DESCRIPTION_PARTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"{LINK_START}[^\s<>"'，。！？；：、）】》]+|[0-9]{{1,3}}:(?:[0-5][0-9]:)?[0-5][0-9]"#
    ))
    .expect("valid description link pattern")
});

pub(crate) fn parse(input: &str) -> Option<Url> {
    let url = Url::parse(input).ok().or_else(|| {
        LinkTarget::from_web(input)?;
        let address = input.strip_prefix("//").unwrap_or(input);
        Url::parse(&format!("https://{address}")).ok()
    })?;
    match url.scheme() {
        "http" | "https" if url.has_host() => Some(url),
        "bilibili" => LinkTarget::parse_app_url(input).map(|_| url),
        _ => None,
    }
}

pub(crate) fn in_comment(text: &str) -> impl Iterator<Item = (Range<usize>, Url)> {
    COMMENT_LINKS.find_iter(text).filter_map(|part| {
        let (label, url) = matched_link(text, part)?;
        Some((part.start()..part.start() + label.len(), url))
    })
}

fn matched_link<'a>(text: &'a str, part: Match<'a>) -> Option<(&'a str, Url)> {
    let label = part
        .as_str()
        .trim_end_matches(['.', ',', ';', '!', '?', ')', ']', '}']);
    if !label.contains("://")
        && text[..part.start()].chars().next_back().is_some_and(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '.' | '/' | '@' | '_' | '-')
        })
    {
        return None;
    }
    Some((label, parse(label)?))
}

pub(crate) fn description_markup(description: &str) -> Option<String> {
    let mut html = String::from("<p>");
    let mut end = 0;
    for part in DESCRIPTION_PARTS.find_iter(description) {
        let (label, href) = if let Some((label, url)) = matched_link(description, part) {
            (label, String::from(url))
        } else if let Some(seconds) = seek_seconds(description, part) {
            (part.as_str(), format!("#time-{seconds}"))
        } else {
            continue;
        };

        html.push_str(&escape(&description[end..part.start()]).replace('\n', "<br>"));
        html.push_str(&format!(
            "<a href=\"{}\">{}</a>",
            escape(&href),
            escape(label)
        ));
        end = part.start() + label.len();
    }
    if end == 0 {
        return None;
    }
    html.push_str(&escape(&description[end..]).replace('\n', "<br>"));
    html.push_str("</p>");
    Some(html)
}

fn seek_seconds(text: &str, part: Match<'_>) -> Option<u64> {
    let in_number = |ch: char| ch.is_ascii_digit() || ch == ':';
    if text[..part.start()]
        .chars()
        .next_back()
        .is_some_and(in_number)
        || text[part.end()..].chars().next().is_some_and(in_number)
    {
        return None;
    }
    part.as_str().split(':').try_fold(0_u64, |seconds, value| {
        Some(seconds * 60 + value.parse::<u64>().ok()?)
    })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::links::SHORT_LINK_HOSTS;

    #[test]
    fn recognizes_native_content_and_exact_bare_short_hosts() {
        let app = "bilibili://video/123?p=2&t=37";
        assert_eq!(parse(app).unwrap().as_str(), app);
        for host in SHORT_LINK_HOSTS {
            let text = format!("前文{host}/a-b_1。");
            let [(range, url)] = in_comment(&text).collect::<Vec<_>>().try_into().unwrap();
            assert_eq!(&text[range], format!("{host}/a-b_1"));
            assert_eq!(url.as_str(), format!("https://{host}/a-b_1"));
        }
        let false_links =
            "bilibili://unsupported/123 fakeb23.tv/abc example.b23.tv/abc other://b23.tv/abc";
        assert_eq!(in_comment(false_links).count(), 0);
    }

    #[test]
    fn only_autolinks_unschemed_web_addresses_with_native_targets() {
        let text = "//www.bilibili.com/v/topic/detail?topic_id=456 space.bilibili.com/123/lists/456?type=series example.org/path";
        let targets = in_comment(text)
            .map(|(_, url)| String::from(url))
            .collect::<Vec<_>>();
        assert_eq!(
            targets,
            [
                "https://www.bilibili.com/v/topic/detail?topic_id=456",
                "https://space.bilibili.com/123/lists/456?type=series",
            ]
        );
    }

    #[test]
    fn escapes_description_text_and_links_without_changing_seek_targets() {
        let description = "<片段 & \"说明\">\n1:02:03 和 0:15 bilibili://video/123?p=2&t=37, BILI22.CN/abc。 https://example.com/?a=1&b=2";
        assert_eq!(
            description_markup(description).as_deref(),
            Some(concat!(
                "<p>&lt;片段 &amp; &quot;说明&quot;&gt;<br>",
                "<a href=\"#time-3723\">1:02:03</a> 和 <a href=\"#time-15\">0:15</a> ",
                "<a href=\"bilibili://video/123?p=2&amp;t=37\">bilibili://video/123?p=2&amp;t=37</a>, ",
                "<a href=\"https://bili22.cn/abc\">BILI22.CN/abc</a>。 ",
                "<a href=\"https://example.com/?a=1&amp;b=2\">https://example.com/?a=1&amp;b=2</a></p>",
            )),
        );
        assert_eq!(
            description_markup("file://path/00:15 bilibili://unsupported/123"),
            None
        );
    }
}
