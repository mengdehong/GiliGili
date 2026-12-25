use std::{ops::Range, sync::LazyLock};

use app_core::{links::LinkTarget, messages::MessageTarget};
use ui_core::content_links;
use ui_nsh_widgets::rich_text::Run;
use crate::Command;
use super::{Chat, Load};
const INLINE_OBJECT: char = '\u{fffc}';

impl Chat {
    pub(super) fn emote_url(&self, token: &str) -> Option<&str> {
        self.history_emotes.get(token).map(String::as_str).or_else(|| {
            let Some(Load::Ready(emotes)) = &self.emotes else {
                return None;
            };
            emotes
                .iter()
                .find(|emote| emote.token == token)
                .map(|emote| emote.url.as_str())
        })
    }
}

fn inline_emotes<'a>(
    source: &str,

    lookup: impl Fn(&str) -> Option<&'a str>,
) -> (String, Vec<(usize, String, String)>) {
    #[expect(
        clippy::expect_used,
        reason = "the emote pattern is a fixed regular expression"
    )]
    static TOKENS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\[[^\[\]\r\n]+\]").expect("emote token"));
    let mut text = String::with_capacity(source.len());
    let mut images = Vec::new();
    let mut end = 0;
    for token in TOKENS.find_iter(source) {
        let Some(url) = lookup(token.as_str()) else {
            continue;
        };
        text.push_str(&source[end..token.start()]);
        images.push((text.len(), token.as_str().to_owned(), url.to_owned()));
        text.push(INLINE_OBJECT);
        end = token.end();
    }
    text.push_str(&source[end..]);
    (text, images)
}

fn links(text: &str) -> Vec<(Range<usize>, MessageTarget)> {
    let mut links: Vec<_> = content_links::in_prose_with_video_ids(text)
        .filter_map(|(range, url)| Some((range, MessageTarget::parse(url.as_str())?)))
        .collect();
    if links.is_empty() {
        let value = text.trim();
        if !value.contains(char::is_whitespace)
            && let Some(target) = MessageTarget::parse(value)
                .or_else(|| LinkTarget::parse(value).map(MessageTarget::Content))
        {
            let start = text.len() - text.trim_start().len();
            links.push((start..start + value.len(), target));
        }
    }
    links
}

pub(crate) fn runs<'a>(source: &str, lookup: impl Fn(&str) -> Option<&'a str>) -> Vec<Run<Command>> {
    let (text, images) = inline_emotes(source, lookup);
    let mut parts = links(&text)
        .into_iter()
        .map(|(range, target)| {
            let run = Run::link(text[range.clone()].to_owned(), Command::Open(target));
            (range, run)
        })
        .collect::<Vec<_>>();
    parts.extend(images.into_iter().map(|(at, label, source)| {
        (at..at + INLINE_OBJECT.len_utf8(), Run::Emote { source, label, large: false })
    }));
    parts.sort_by_key(|(range, _)| range.start);
    let mut end = 0;
    let mut runs = vec![];
    for (range, run) in parts {
        if range.start < end {
            continue;
        }
        if end < range.start {
            runs.push(Run::Plain(text[end..range.start].into()));
        }
        runs.push(run);
        end = range.end;
    }
    if end < text.len() {
        runs.push(Run::Plain(text[end..].into()));
    }
    runs
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_emotes_keep_paragraphs_and_link_offsets_in_reading_order() {
        let source = "欢迎[给心]，谢谢关注。\n\n订阅：https://example.org/rss.xml\n视频：https://www.bilibili.com/video/BV1gciBYWE8H[给心]。\n[未知]";
        let (text, images) = inline_emotes(source, |token| {
            (token == "[给心]").then_some("https://i0.hdslb.com/emote.png")
        });
        assert_eq!(images.len(), 2);
        assert_eq!(text, source.replace("[给心]", &INLINE_OBJECT.to_string()));
        let links = links(&text);
        assert_eq!(links.len(), 2);
        assert_eq!(&text[links[0].0.clone()], "https://example.org/rss.xml");
        assert!(matches!(&links[0].1, MessageTarget::Web(url) if url.path() == "/rss.xml"));
        assert_eq!(&text[links[1].0.clone()], "https://www.bilibili.com/video/BV1gciBYWE8H");
        assert!(matches!(links[1].1, MessageTarget::Content(LinkTarget::Video(_))));
    }

    #[test]
    fn standalone_message_links_keep_their_destinations() {
        let text = "  bilibili://im/group/assistant\n";
        let links_found = links(text);
        assert!(
            matches!(&links_found[..], [(range, MessageTarget::FanGroupAssistant)] if &text[range.clone()] == text.trim())
        );
        assert!(matches!(
            &links("cv123")[..],
            [(_, MessageTarget::Content(LinkTarget::Page(_)))]
        ));
        assert!(links("javascript:invalid https://user@example.org/").is_empty());
    }
}
