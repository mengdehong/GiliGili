use std::{num::NonZeroU64, ops::Range, sync::LazyLock};

use app_core::dynamics::{DynamicId, Post, Segment, Topic};
use gpui_kit::{
    App, Bounds, Context, HighlightStyle, InteractiveText, ObjectFit, StyledText, WeakEntity,
    Window, canvas, div, point, prelude::*, px, rgb, size, transparent_black,
};
use regex::Regex;
use url::Url;

use crate::{
    content_links,
    dynamics_view::{DynamicsEvent, DynamicsView, Screen, actions::segment_text},
    ui,
};

const SLOT: char = '\u{fffc}';
const EMOJI_SIZE: gpui_kit::Pixels = px(20.);
const EMOJI_PADDING: gpui_kit::Pixels = px(1.);

static TOPICS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"#[\p{L}\p{N}_·]+(?:\.[\p{L}\p{N}_·]+)*#?").expect("dynamic topic")
});

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
enum TextAction {
    User(NonZeroU64),
    Topic(Topic),
    Search(String),
    Link(Url),
    Emoji(String),
}

fn plain_actions(plain: &str, topic: Option<&Topic>) -> Vec<(Range<usize>, TextAction)> {
    let topics = |range: Range<usize>| {
        let start = range.start;
        TOPICS.find_iter(&plain[range]).filter_map(move |tag| {
            let range = start + tag.start()..start + tag.end();
            if plain[..range.start].ends_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '/') {
                return None;
            }
            let name = tag.as_str().trim_matches('#');
            let action = topic.filter(|topic| topic.name == name).map_or_else(
                || TextAction::Search(name.into()),
                |topic| TextAction::Topic(topic.clone()),
            );
            Some((range, action))
        })
    };
    let mut actions = Vec::new();
    let mut start = 0;
    for (range, url) in content_links::in_prose(plain) {
        actions.extend(topics(start..range.start));
        start = range.end;
        actions.push((range, TextAction::Link(url)));
    }
    actions.extend(topics(start..plain.len()));
    actions
}

#[derive(IntoElement)]
pub(super) struct BodyText {
    id: DynamicId,
    segments: Vec<Segment>,
    topic: Option<Topic>,
    accent: u32,
    emote_hints: bool,
    view: WeakEntity<DynamicsView>,
}

impl DynamicsView {
    pub(super) fn rich_text(&self, post: &Post, cx: &Context<Self>) -> BodyText {
        BodyText {
            id: post.id,
            segments: post.body.clone(),
            topic: post.topic.clone(),
            accent: self.palette.accent,
            emote_hints: self.interactions.emote_hints,
            view: cx.weak_entity(),
        }
    }
}

impl RenderOnce for BodyText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut text = String::new();
        let mut clickable = Vec::new();
        let mut highlights = Vec::new();
        let mut images = Vec::new();
        let accent = HighlightStyle {
            color: Some(rgb(self.accent).into()),
            ..Default::default()
        };
        let emoji_width = EMOJI_SIZE + EMOJI_PADDING * 2.;
        for segment in &self.segments {
            let start = text.len();
            if let Segment::Emoji {
                token,
                url: Some(url),
            } = segment
                && let Some(image) = ui::load_original_image(url, window, cx)
            {
                text.push(SLOT);
                images.push((start, image));
                let range = start..text.len();
                if self.emote_hints {
                    clickable.push((range.clone(), TextAction::Emoji(token.clone())));
                }
                highlights.push((
                    range,
                    HighlightStyle {
                        color: Some(transparent_black()),
                        ..Default::default()
                    },
                ));
                continue;
            }
            if matches!(segment, Segment::Lottery { .. }) {
                text.push_str("🎁 ");
            }
            text.push_str(&segment_text(segment));
            if start == text.len() {
                continue;
            }
            let range = start..text.len();
            let action = match segment {
                Segment::Text(plain) => {
                    for (range, action) in plain_actions(plain, self.topic.as_ref()) {
                        let range = start + range.start..start + range.end;
                        highlights.push((range.clone(), accent));
                        clickable.push((range, action));
                    }
                    continue;
                }
                Segment::Mention(person) => Some(TextAction::User(person.id)),
                Segment::Topic(topic) => Some(TextAction::Topic(topic.clone())),
                Segment::Link { url, .. } => Some(TextAction::Link(url.clone())),
                Segment::Lottery { url, .. } => url.clone().map(TextAction::Link),
                Segment::Emoji { token, .. } if self.emote_hints => {
                    Some(TextAction::Emoji(token.clone()))
                }
                _ => None,
            };
            if action.is_some() || matches!(segment, Segment::Lottery { .. }) {
                highlights.push((range.clone(), accent));
            }
            if let Some(action) = action {
                clickable.push((range, action));
            }
        }

        let (ranges, actions): (Vec<_>, Vec<_>) = clickable.into_iter().unzip();
        let styled = StyledText::new(text)
            .with_highlights(highlights)
            .with_inline_widths(
                images
                    .iter()
                    .map(|(offset, _)| (*offset, emoji_width))
                    .collect(),
            );
        let layout = styled.layout().clone();
        let view = self.view;
        let text = InteractiveText::new(format!("dynamic-body-{}", self.id.0), styled).on_click(
            ranges,
            move |index, _, cx| {
                let _ = view.update(cx, |view, cx| match &actions[index] {
                    TextAction::User(id) => cx.emit(DynamicsEvent::User(*id)),
                    TextAction::Topic(topic) => {
                        cx.emit(DynamicsEvent::Open(Screen::Topic(topic.clone())))
                    }
                    TextAction::Search(query) => cx.emit(DynamicsEvent::Search(query.clone())),
                    TextAction::Link(url) => cx.emit(DynamicsEvent::Link(url.clone())),
                    TextAction::Emoji(token) => {
                        view.notice = Some(token.clone());
                        cx.notify();
                    }
                });
            },
        );
        div()
            .relative()
            .child(text)
            .when(!images.is_empty(), |body| {
                body.child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, _| {
                            let visible = layout.text();
                            let clip = window.content_mask().bounds;
                            for (offset, image) in images {
                                let end = offset + SLOT.len_utf8();
                                if visible
                                    .get(offset..end)
                                    .is_none_or(|text| !text.starts_with(SLOT))
                                {
                                    continue;
                                }
                                let Some(end) = layout.position_for_index(end) else {
                                    continue;
                                };
                                let bounds = Bounds::new(
                                    point(
                                        end.x - emoji_width + EMOJI_PADDING,
                                        end.y + (layout.line_height() - EMOJI_SIZE) / 2.,
                                    ),
                                    size(EMOJI_SIZE, EMOJI_SIZE),
                                );
                                if bounds.intersects(&clip) {
                                    let image_bounds =
                                        ObjectFit::Contain.get_bounds(bounds, image.size(0));
                                    let _ = window.paint_image(
                                        bounds,
                                        image_bounds,
                                        Default::default(),
                                        image,
                                        0,
                                        false,
                                    );
                                }
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topic_tags_allow_internal_periods() {
        let tags: Vec<_> = TOPICS
            .find_iter("更新 #鸣潮4.0版本#、#鸣潮4.0版本. 和 #句末。")
            .map(|matched| matched.as_str())
            .collect();
        assert_eq!(tags, ["#鸣潮4.0版本#", "#鸣潮4.0版本", "#句末"]);
    }

    #[test]
    fn dynamic_plain_text_links_keep_fragments_and_surrounding_topics() {
        let address = "https://example.com/survey?a=1&b=2#survey";
        let text = format!("#问卷#\n链接见{address}，备用 http://example.net/。");
        let actions = plain_actions(&text, None)
            .into_iter()
            .map(|(range, action)| (&text[range], action))
            .collect::<Vec<_>>();
        assert_eq!(
            actions,
            [
                ("#问卷#", TextAction::Search("问卷".into())),
                (address, TextAction::Link(Url::parse(address).unwrap())),
                (
                    "http://example.net/",
                    TextAction::Link(Url::parse("http://example.net/").unwrap()),
                ),
            ]
        );
    }
}
