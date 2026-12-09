use std::collections::BTreeMap;

use app_core::{comments::NewComment, dynamics::Segment};
use gpui_kit::{
    AppContext, Context, Entity, Window,
    base::input::{InlineToken, InlineTokenError, InputContent, TextareaState},
};

use super::ComposerView;

pub(super) struct RichText {
    input: Entity<TextareaState>,
    tokens: Vec<Segment>,
}

impl RichText {
    pub(super) fn new(
        body: &[Segment],
        repost: bool,
        window: &mut Window,
        cx: &mut Context<ComposerView>,
    ) -> Self {
        let mut text = String::new();
        let mut tokens = Vec::new();
        let mut spans = Vec::new();
        for segment in body {
            let start = text.len();
            text.push_str(&display_text(segment));
            if !matches!(segment, Segment::Text(_)) {
                let range = start..text.len();
                let token = InlineToken::new(tokens.len().to_string(), &text[range.clone()]);
                spans.push((range, token));
                tokens.push(segment.clone());
            }
        }
        let mut value = InputContent::new(text);
        for (range, token) in spans {
            if let Ok(tagged) = value.clone().with_token(range, token) {
                value = tagged;
            }
        }
        let input = cx.new(|cx| {
            let mut input =
                TextareaState::new(window, cx)
                    .auto_grow(4, 10)
                    .placeholder(if repost {
                        "转发留言选填"
                    } else {
                        "分享你的动态…"
                    });
            input.set_value(value, window, cx);
            input
        });
        Self { input, tokens }
    }

    pub(super) fn input(&self) -> &Entity<TextareaState> {
        &self.input
    }

    pub(super) fn insert(
        &mut self,
        segment: Segment,
        window: &mut Window,
        cx: &mut Context<ComposerView>,
    ) -> Result<(), InlineTokenError> {
        let token = InlineToken::new(self.tokens.len().to_string(), display_text(&segment));
        let space = matches!(segment, Segment::Mention(_));
        self.input.update(cx, |input, cx| {
            input.replace_with_token(token, window, cx)?;
            if space {
                input.insert(" ", window, cx);
            }
            input.focus(window, cx);
            Ok(())
        })?;
        self.tokens.push(segment);
        Ok(())
    }

    pub(super) fn segments(&self, cx: &Context<ComposerView>) -> Vec<Segment> {
        let content = self.input.read(cx).content();
        let text = content.text();
        let mut body = Vec::new();
        let mut end = 0;
        for span in content.tokens() {
            let range = span.range();
            let Some(segment) = span
                .token()
                .id()
                .parse::<usize>()
                .ok()
                .and_then(|index| self.tokens.get(index))
            else {
                continue;
            };
            if range.start > end {
                body.push(Segment::Text(text[end..range.start].to_owned()));
            }
            body.push(segment.clone());
            end = range.end;
        }
        if end < text.len() {
            body.push(Segment::Text(text[end..].to_owned()));
        }
        body
    }
}

pub(super) fn as_comment(body: &[Segment]) -> Result<NewComment, String> {
    let message = plain_text(body).trim().to_owned();
    if message.is_empty() {
        return Err("同时评论时，请输入转发留言。".into());
    }
    if message.chars().count() > 1000 {
        return Err("原动态评论最多 1000 字。".into());
    }
    let mentions = body
        .iter()
        .filter_map(|segment| match segment {
            Segment::Mention(person) => Some((person.name.clone(), person.id)),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    Ok(NewComment {
        message,
        mentions,
        ..Default::default()
    })
}

pub(super) fn plain_text(body: &[Segment]) -> String {
    body.iter().map(display_text).collect()
}

fn display_text(segment: &Segment) -> String {
    match segment {
        Segment::Text(text)
        | Segment::Emoji { token: text, .. }
        | Segment::Link { label: text, .. }
        | Segment::Lottery { label: text, .. } => text.clone(),
        Segment::Mention(person) => format!("@{}", person.name),
        Segment::Topic(topic) => format!("#{}#", topic.name),
    }
}
