use std::sync::LazyLock;

use app_core::messages::SystemNoticeSegment;
use regex::Regex;

use super::notice_link;

pub(super) fn segments(content: &str) -> Vec<SystemNoticeSegment> {
    #[expect(
        clippy::expect_used,
        reason = "the inline markup regex is a fixed valid pattern"
    )]
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"#\{([^{}]+)\}\{\s*(?:"([^"{}]+)"|([^"{}]+))\s*\}"#)
            .expect("system notice inline links")
    });
    let mut segments = Vec::new();
    let mut position = 0;
    for capture in MARKUP.captures_iter(content) {
        let (Some(span), Some(label)) = (capture.get(0), capture.get(1)) else {
            continue;
        };
        let label = label.as_str().trim();
        let Some(raw_url) = capture.get(2).or_else(|| capture.get(3)) else {
            continue;
        };
        let Some(url) = notice_link(raw_url.as_str().trim().replace("&amp;", "&")) else {
            continue;
        };
        if label.is_empty() {
            continue;
        }
        if span.start() > position {
            segments.push(SystemNoticeSegment::Text(content[position..span.start()].to_owned()));
        }
        segments.push(SystemNoticeSegment::Link { label: label.to_owned(), url });
        position = span.end();
    }
    if position < content.len() {
        segments.push(SystemNoticeSegment::Text(content[position..].to_owned()));
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_text_and_parses_quoted_and_unquoted_links_in_order() {
        let parts = segments(
            r#"请阅读#{《社区公约》}{"https://www.bilibili.com/p?a=1&amp;b=2"}，再#{查看详情>>}{https://www.bilibili.com/d}。"#,
        );
        assert!(matches!(&parts[..], [
            SystemNoticeSegment::Text(first),
            SystemNoticeSegment::Link { label, url },
            SystemNoticeSegment::Text(between),
            SystemNoticeSegment::Link { label: second, url: destination },
            SystemNoticeSegment::Text(last),
        ] if first == "请阅读" && label == "《社区公约》"
            && url == "https://www.bilibili.com/p?a=1&b=2" && between == "，再"
            && second == "查看详情>>" && destination == "https://www.bilibili.com/d" && last == "。"));
    }

    #[test]
    fn leaves_malformed_or_unsupported_markup_as_text() {
        let content =
            r#"#{查看}{javascript:alert(1)} #{其他}{"https://example.com} https://example.com"#;
        assert!(matches!(&segments(content)[..], [SystemNoticeSegment::Text(text)] if text == content));
    }
}
