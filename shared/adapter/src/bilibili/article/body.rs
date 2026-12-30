pub(crate) use app_core::article::{ArticleBlock, ArticleImage, ArticleSpan, TextKind};
use html5ever::{QualName, local_name, namespace_url, ns, parse_fragment, tendril::TendrilSink};

use markup5ever_rcdom::{Handle, NodeData, RcDom};

use serde_json::Value;

use url::Url;

use crate::bilibili::{
    dynamics::read::response::{array, asset, emoji_asset, first_text, flag, ident, number},
    image_url,
    links::LinkTarget,
};

pub(super) fn photo(value: &Value) -> Option<ArticleImage> {
    Some(ArticleImage {
        still: asset(&value["url"]).or_else(|| asset(&value["src"]))?,
        motion: value["live_url"].as_str().and_then(image_url),
        size: number(&value["width"])
            .and_then(|width| u32::try_from(width).ok())
            .zip(number(&value["height"]).and_then(|height| u32::try_from(height).ok()))
            .filter(|(width, height)| *width != 0 && *height != 0),
    })
}

pub(super) fn cover(blocks: &[ArticleBlock]) -> Option<String> {
    blocks.iter().find_map(|block| match block {
        ArticleBlock::Image(image) => Some(image.still.clone()),
        _ => None,
    })
}

pub(super) fn summary(blocks: &[ArticleBlock]) -> String {
    blocks
        .iter()
        .filter_map(|block| match block {
            ArticleBlock::Text { spans, .. } => Some(spans.as_slice()),
            _ => None,
        })
        .flat_map(|spans| spans.iter().flat_map(|span| span.text.chars()).chain([' ']))
        .take(180)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn paragraphs(value: &Value, base: &Url) -> Vec<ArticleBlock> {
    let mut blocks = Vec::new();
    for paragraph in array(value) {
        append_paragraph(paragraph, TextKind::Paragraph, base, &mut blocks);
    }
    blocks
}

fn append_paragraph(value: &Value, kind: TextKind, base: &Url, blocks: &mut Vec<ArticleBlock>) {
    for (key, kind) in [("text", kind), ("heading", TextKind::Heading)] {
        let spans = nodes(&value[key]["nodes"], base);
        push_text(kind, spans, blocks);
    }
    if let Some(code) = value["code"]["content"].as_str() {
        push_text(TextKind::Code, vec![plain(code)], blocks);
    }
    blocks.extend(
        array(&value["pic"]["pics"])
            .iter()
            .filter_map(photo)
            .map(ArticleBlock::Image),
    );
    if value["line"].is_object() {
        blocks.push(ArticleBlock::Rule);
    }
    let card = &value["link_card"]["card"];
    if let Some(card) = card["type"]
        .as_str()
        .map(|kind| kind.to_ascii_lowercase())
        .and_then(|kind| card.get(kind))
        && let Some(title) =
            first_text(&[&card["title"], &card["name"], &card["desc"], &card["head_text"]])
    {
        push_text(
            kind,
            vec![ArticleSpan {
                text: title.into(),
                link: card["jump_url"].as_str().and_then(|url| link(base, url)),
                ..ArticleSpan::default()
            }],
            blocks,
        );
    }
    for (index, item) in array(&value["list"]["items"]).iter().enumerate() {
        let mut spans = nodes(&item["nodes"], base);
        if !spans.is_empty() {
            spans.insert(0, plain(&list_marker(&value["list"], item, index)));
            push_text(kind, spans, blocks);
        }
    }
    for (index, item) in array(&value["list"]["children"]).iter().enumerate() {
        let start = blocks.len();
        for child in array(&item["children"]) {
            append_paragraph(child, kind, base, blocks);
        }
        if let Some(ArticleBlock::Text { spans, .. }) = blocks.get_mut(start) {
            spans.insert(0, plain(&list_marker(&value["list"], item, index)));
        }
    }
    for child in array(&value["blockquote"]["children"]) {
        append_paragraph(child, TextKind::Quote, base, blocks);
    }
}

fn list_marker(list: &Value, item: &Value, index: usize) -> String {
    let indent = number(&item["level"]).unwrap_or(0).min(5) as usize;
    let marker = if number(&list["style"]) == Some(2) {
        format!(
            "{}. ",
            number(&item["order"])
                .filter(|order| *order != 0)
                .unwrap_or(index as u64 + 1)
        )
    } else {
        "• ".into()
    };
    format!("{}{marker}", "  ".repeat(indent))
}

fn nodes(value: &Value, base: &Url) -> Vec<ArticleSpan> {
    array(value)
        .iter()
        .filter_map(|node| {
            let word = &node["word"];
            let rich = &node["rich"];
            let style = word.get("style").or_else(|| rich.get("style")).unwrap_or(&Value::Null);
            if rich["type"] == "RICH_TEXT_NODE_TYPE_EMOJI" {
                return Some(ArticleSpan {
                    text: first_text(&[&rich["orig_text"], &rich["text"]])?.to_owned(),
                    emoji: emoji_asset(rich),
                    emoji_size: crate::bilibili::comments::emote_size(&rich["emoji"]),
                    ..ArticleSpan::default()
                });
            }
            Some(ArticleSpan {
                emoji: None,
                emoji_size: Default::default(),
                text: word["words"]
                    .as_str()
                    .or_else(|| {
                        first_text(&[
                            &rich["text"],
                            &rich["orig_text"],
                            &node["formula"]["latex_content"],
                        ])
                    })?
                    .into(),
                link: rich["jump_url"].as_str().and_then(|url| link(base, url)).or_else(|| {
                    (rich["type"] == "RICH_TEXT_NODE_TYPE_AT").then_some(())?;
                    Some(LinkTarget::user_home(ident(&rich["rid"])?))
                }),
                bold: flag(&style["bold"]),
                italic: flag(&style["italic"]),
                strike: flag(&style["strikethrough"]),
            })
        })
        .collect()
}

pub(super) fn ops(value: &Value, base: &Url) -> Vec<ArticleBlock> {
    let mut blocks = Vec::new();
    let mut spans = Vec::new();
    for op in array(value) {
        let insert = &op["insert"];
        if let Some(text) = insert.as_str() {
            for (index, part) in text.split('\n').enumerate() {
                if index != 0 {
                    flush(TextKind::Paragraph, &mut spans, &mut blocks);
                }
                spans.push(ArticleSpan {
                    text: part.into(),
                    emoji: None,
                    emoji_size: Default::default(),
                    link: op["attributes"]["link"].as_str().and_then(|url| link(base, url)),
                    bold: flag(&op["attributes"]["bold"]),
                    italic: flag(&op["attributes"]["italic"]),
                    strike: flag(&op["attributes"]["strike"]),
                });
            }
        } else if let Some(entries) = insert.as_object() {
            for (key, card) in entries {
                flush(TextKind::Paragraph, &mut spans, &mut blocks);
                if key == "native-image" {
                    if let Some(image) = photo(card) {
                        blocks.push(ArticleBlock::Image(image));
                    }
                } else if let Some(label) = first_text(&[&card["title"], &card["alt"]]) {
                    push_text(
                        TextKind::Paragraph,
                        vec![ArticleSpan {
                            text: label.into(),
                            link: card["url"].as_str().and_then(|url| link(base, url)),
                            ..ArticleSpan::default()
                        }],
                        &mut blocks,
                    );
                }
            }
        }
    }
    flush(TextKind::Paragraph, &mut spans, &mut blocks);
    blocks
}

pub(super) fn html(raw: &str, base: &Url) -> Vec<ArticleBlock> {
    let dom = parse_fragment(
        RcDom::default(),
        Default::default(),
        QualName::new(None, ns!(html), local_name!("body")),
        Vec::new(),
    )
    .one(raw);
    let mut spans = Vec::new();
    let mut blocks = Vec::new();
    visit_html(
        &dom.document,
        base,
        &ArticleSpan::default(),
        TextKind::Paragraph,
        &mut spans,
        &mut blocks,
    );
    flush(TextKind::Paragraph, &mut spans, &mut blocks);
    blocks
}

fn visit_html(
    node: &Handle,
    base: &Url,
    style: &ArticleSpan,
    kind: TextKind,
    spans: &mut Vec<ArticleSpan>,
    blocks: &mut Vec<ArticleBlock>,
) {
    if let NodeData::Text { contents } = &node.data {
        spans.push(ArticleSpan {
            text: contents.borrow().to_string(),
            ..style.clone()
        });
        return;
    }
    let mut style = style.clone();
    let mut inner_kind = kind;
    let mut is_block = false;
    if let NodeData::Element { name, attrs, .. } = &node.data {
        let attrs = attrs.borrow();
        let attr = |key| {
            attrs
                .iter()
                .find(|attr| attr.name.local.as_ref() == key)
                .map(|attr| attr.value.as_ref())
        };
        match name.local.as_ref() {
            "script" | "style" | "iframe" | "object" | "template" => return,
            "p" | "div" | "figure" => is_block = true,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                is_block = true;
                inner_kind = TextKind::Heading;
            }
            "blockquote" | "figcaption" => {
                is_block = true;
                inner_kind = TextKind::Quote;
            }
            "pre" => {
                is_block = true;
                inner_kind = TextKind::Code;
            }
            "li" => {
                is_block = true;
                flush(kind, spans, blocks);
                spans.push(plain("• "));
            }
            "strong" | "b" => style.bold = true,
            "em" | "i" => style.italic = true,
            "s" | "del" => style.strike = true,
            "a" => style.link = attr("href").and_then(|url| link(base, url)),
            "br" => spans.push(plain("\n")),
            "hr" => {
                flush(kind, spans, blocks);
                blocks.push(ArticleBlock::Rule);
            }
            "img" => {
                flush(kind, spans, blocks);
                if let Some(still) = attr("data-src")
                    .and_then(image_url)
                    .or_else(|| attr("src").and_then(image_url))
                {
                    blocks.push(ArticleBlock::Image(ArticleImage {
                        still: still.into(),
                        motion: attr("data-live-url").and_then(image_url),
                        size: attr("width")
                            .and_then(|value| value.parse::<u32>().ok())
                            .zip(attr("height").and_then(|value| value.parse::<u32>().ok()))
                            .filter(|(width, height)| *width != 0 && *height != 0),
                    }));
                } else if let Some(alt) = attr("alt") {
                    spans.push(plain(alt));
                }
                return;
            }
            _ => {}
        }
    }
    if is_block && !matches!(&node.data, NodeData::Element { name, .. } if name.local.as_ref() == "li") {
        flush(kind, spans, blocks);
    }
    for child in node.children.borrow().iter() {
        visit_html(child, base, &style, inner_kind, spans, blocks);
    }
    if is_block {
        flush(inner_kind, spans, blocks);
    }
}

fn link(base: &Url, raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with("bilibili://") {
        return match LinkTarget::parse(raw)? {
            LinkTarget::Page(url) | LinkTarget::Short(url) => Some(url),
            LinkTarget::Video(video) => Some(video.to_url()),
            LinkTarget::VideoComment(video, anchor) => Some(anchor.url(&video.to_url())),
        };
    }
    let url = base.join(raw).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn plain(text: &str) -> ArticleSpan {
    ArticleSpan { text: text.into(), ..ArticleSpan::default() }
}

fn flush(kind: TextKind, spans: &mut Vec<ArticleSpan>, blocks: &mut Vec<ArticleBlock>) {
    push_text(kind, std::mem::take(spans), blocks);
}

fn push_text(kind: TextKind, spans: Vec<ArticleSpan>, blocks: &mut Vec<ArticleBlock>) {
    if spans.iter().any(|span| !span.text.trim().is_empty()) {
        blocks.push(ArticleBlock::Text { kind, spans });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_jump_does_not_turn_a_sticker_into_a_link_to_the_current_post() {
        let base = Url::parse("https://www.bilibili.com/opus/7").unwrap();
        let spans = nodes(
            &serde_json::json!([
                {"rich":{"type":"RICH_TEXT_NODE_TYPE_EMOJI","orig_text":"[OK]","jump_url":"",
                    "emoji":{"icon_url":"//i0.hdslb.com/ok.png","webp_url":"//i0.hdslb.com/ok.webp","size":2}}},
                {"rich":{"orig_text":"plain","jump_url":" "}},
                {"rich":{"type":"RICH_TEXT_NODE_TYPE_AT","text":"@UP","rid":"5","jump_url":""}}
            ]),
            &base,
        );
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].emoji.as_deref(), Some("https://i0.hdslb.com/ok.webp"));
        assert_eq!(spans[0].emoji_size, app_core::comments::EmoteSize::Large);
        assert!(spans[0].link.is_none() && spans[1].link.is_none());
        assert_eq!(spans[2].link, Some(LinkTarget::user_home(NonZeroU64::new(5).unwrap())));
    }

    use std::num::NonZeroU64;
}
